#!/usr/bin/env python3
"""QEMU gate for network tools: fetch/spill, download, git snapshot, webgw."""
import io
import json
import os
import re
import shutil
import ssl
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
OUT = os.environ.get("OUT_DIR", os.path.join(REPO, "image", "out"))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

BIG = b"X" * 80000
SMALL = b"hello-qemu-download\n"


def make_archive():
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tf:
        for name, data in [("repo/README.md", b"hello-qemu-repo\n"), ("repo/src/main.rs", b"fn main() {}\n")]:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = 0o644
            tf.addfile(info, io.BytesIO(data))
    return buf.getvalue()


ARCHIVE = make_archive()


def make_certs(directory):
    ca_key = os.path.join(directory, "ca.key")
    ca_pem = os.path.join(directory, "ca.pem")
    server_key = os.path.join(directory, "server.key")
    server_csr = os.path.join(directory, "server.csr")
    server_pem = os.path.join(directory, "server.pem")
    ext = os.path.join(directory, "server.ext")
    def run(args):
        subprocess.run(args, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-sha256",
         "-keyout", ca_key, "-out", ca_pem, "-subj", "/CN=HarnessOS QEMU Test CA",
         "-addext", "basicConstraints=critical,CA:TRUE"])
    run(["openssl", "req", "-newkey", "rsa:2048", "-nodes", "-keyout", server_key,
         "-out", server_csr, "-subj", "/CN=10.0.2.2"])
    with open(ext, "w") as handle:
        handle.write("subjectAltName=IP:10.0.2.2\nbasicConstraints=CA:FALSE\n")
    run(["openssl", "x509", "-req", "-in", server_csr, "-CA", ca_pem, "-CAkey", ca_key,
         "-CAcreateserial", "-days", "1", "-sha256", "-extfile", ext, "-out", server_pem])
    return ca_pem, server_pem, server_key


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def _send(self, body, ctype="application/octet-stream"):
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/big.txt":
            self._send(BIG, "text/plain")
        elif self.path == "/small.txt":
            self._send(SMALL, "text/plain")
        elif self.path == "/repo.tar.gz":
            self._send(ARCHIVE)
        else:
            self.send_response(404)
            self.end_headers()

    def do_POST(self):
        if self.path != "/v1/tools/search":
            self.send_response(404)
            self.end_headers()
            return
        length = int(self.headers.get("Content-Length", "0"))
        self.rfile.read(length)
        if self.headers.get("Authorization") != "Bearer qemu-web-key":
            self.send_response(401)
            self.end_headers()
            return
        body = json.dumps({"results": [
            {"url": "https://example.com/qemu", "title": "QEMU result", "snippet": "qemu snippet",
             "summary": "qemu summary", "date": "2026-01-01"},
        ]}).encode()
        self._send(body, "application/json")


def main():
    cert_dir = tempfile.mkdtemp(prefix="network-tools-certs-")
    ca_pem, server_pem, server_key = make_certs(cert_dir)
    server = ThreadingHTTPServer(("0.0.0.0", 0), Handler)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(server_pem, server_key)
    server.socket = context.wrap_socket(server.socket, server_side=True)
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()
    copies = {}
    try:
        for name in ("models.img", "harnessos.img", "state.img"):
            src = os.path.join(OUT, name)
            if not os.path.exists(src):
                continue
            copies[name] = tempfile.mktemp(prefix=f"network-tools-{name}-", suffix=".img")
            shutil.copyfile(src, copies[name])
        env = {"HARNESSOS_MODEL_IMG": copies["models.img"]}
        if "harnessos.img" in copies:
            env["HARNESSOS_DISK"] = copies["harnessos.img"]
        if "state.img" in copies:
            env["HARNESSOS_STATE_IMG"] = copies["state.img"]
        guest = Guest(slot="a", boot_timeout=1200, env=env)
        try:
            guest.wait_prompt(timeout=1200)
            for _ in range(120):
                health = guest.run("harnessctl health", timeout=60)
                if "overall: ok" in health:
                    break
                time.sleep(3)
            else:
                raise GuestError("harnessd health timeout")

            # Configure webgw to use the host-side mock Search API.
            config = {
                "default": "test",
                "profiles": {
                    "test": {
                        "provider": "QEMU Search",
                        "base_url": f"https://10.0.2.2:{port}/v1/tools",
                        "key_file": "/var/lib/harness/web/qemu.key",
                        "allow_host": f"10.0.2.2:{port}",
                        "timeout_s": 10,
                        "search_requests_per_second": 100,
                        "data_egress": True,
                    }
                },
            }
            pem_lines = open(ca_pem).read().splitlines()
            pem_cmd = "printf '%s\\n' " + " ".join("'" + line + "'" for line in pem_lines) + " > /etc/harness/tls/ca.pem"
            guest.run("mkdir -p /var/lib/harness/web /etc/harness/tls", timeout=30)
            guest.run(pem_cmd, timeout=30)
            guest.run("printf 'qemu-web-key\\n' > /var/lib/harness/web/qemu.key && chmod 600 /var/lib/harness/web/qemu.key", timeout=30)
            guest.run("printf '%s\\n' '" + json.dumps(config).replace("'", "") + "' > /etc/webgw.json", timeout=30)
            guest.run("harnessctl stop >/dev/null 2>&1 || true; harnessctl start >/dev/null 2>&1 || true", timeout=60)
            for _ in range(60):
                health = guest.run("harnessctl health", timeout=60)
                socket_ok = guest.run("test -S /run/harness/webgw.sock && echo sock-ok", timeout=30)
                if "overall: ok" in health and "sock-ok" in socket_ok:
                    break
                time.sleep(2)
            else:
                raise GuestError("webgw did not start")

            # http.fetch >64 KiB + spill.
            guest.run(
                f"harnessctl tool-call http.fetch '{{\"url\":\"https://10.0.2.2:{port}/big.txt\"}}' > /tmp/big.json",
                timeout=120,
            )
            excerpt = guest.run("grep -o 'full output: [^)]*' /tmp/big.json", timeout=30)
            markers = [
                line.strip()
                for line in excerpt.splitlines()
                if line.strip().startswith("full output: ")
            ]
            assert markers, excerpt[-800:]
            match = re.match(r"full output: (\S+)", markers[0])
            assert match, markers[0]
            spill = match.group(1)
            size_text = guest.run(f"wc -c {spill}", timeout=30)
            size = max(int(value) for value in re.findall(r"\d+", size_text))
            assert size >= len(BIG), size_text
            print(f"network_tools: fetch spill ok ({size} bytes)")

            # http.download to /work.
            guest.run(
                f"harnessctl tool-call http.download '{{\"url\":\"https://10.0.2.2:{port}/small.txt\",\"path\":\"/work/qemu-download.txt\"}}' > /tmp/dl.json",
                timeout=120,
            )
            downloaded = guest.run("cat /work/qemu-download.txt", timeout=30)
            assert "hello-qemu-download" in downloaded, downloaded[-300:]
            print("network_tools: http.download ok")

            # git.fetch snapshot archive.
            guest.run(
                f"harnessctl tool-call git.fetch '{{\"url\":\"https://10.0.2.2:{port}/repo.tar.gz\",\"path\":\"/work/qemu-repo\"}}' > /tmp/git.json",
                timeout=120,
            )
            readme = guest.run("cat /work/qemu-repo/repo/README.md", timeout=30)
            assert "hello-qemu-repo" in readme, readme[-300:]
            print("network_tools: git.fetch ok")

            # webgw through the root CLI with the mock provider.
            search = guest.run("harnessctl web search rust", timeout=120)
            assert "External web content follows" in search, search[-800:]
            assert "https://example.com/qemu" in search, search[-800:]
            print("network_tools: webgw search ok")

            # web.search is registered for the built-in assistant.
            caps = guest.run("harnessctl agent inspect a-assistant | grep -o 'web.search' | head -1", timeout=60)
            assert "web.search" in caps, caps[-400:]
            print("network_tools: web.search registration ok")

            # bash must stay offline.
            offline = guest.run(
                f"harnessctl tool-call bash '{{\"command\":\"wget -qO- http://10.0.2.2:{port}/small.txt\"}}' 2>&1 || true",
                timeout=60,
            )
            assert "hello-qemu-download" not in offline, offline[-800:]
            print("network_tools: bash remains offline")

            print("network_tools: PASS")
            guest.poweroff()
        finally:
            guest.close()
    finally:
        server.shutdown()
        shutil.rmtree(cert_dir, ignore_errors=True)
        for path in copies.values():
            if os.path.exists(path):
                os.unlink(path)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        traceback.print_exc()
        print(f"network_tools: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
