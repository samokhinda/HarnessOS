#!/usr/bin/env python3
"""QEMU gate: local llama settings, reload without killing UI, thinking overlay."""
import http.server
import json
import os
import re
import shutil
import sys
import tempfile
import threading
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def wait_ready(guest):
    for _ in range(120):
        health = guest.run("harnessctl health", timeout=60)
        if "overall: ok" in health:
            return
        time.sleep(3)
    raise GuestError("harnessd health timeout")


def read_status(guest, token):
    last = ""
    for _ in range(60):
        out = guest.run(
            f'wget -qO /tmp/local-settings-status.json '
            f'"http://127.0.0.1:8090/api/status?token={token}" ; '
            "cat /tmp/local-settings-status.json 2>/dev/null",
            timeout=60,
        )
        start = out.find("{")
        end = out.rfind("}")
        if start >= 0 and end > start:
            try:
                return json.loads(out[start:end + 1])
            except json.JSONDecodeError as error:
                last = f"{error}: {out[start:end + 1][:200]}"
        else:
            last = out[-200:]
        time.sleep(2)
    raise GuestError(f"status unavailable: {last}")


DMR_REQUESTS = []


class DmrHandler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length) or b"{}")
        DMR_REQUESTS.append((self.path, body))
        if self.path != "/engines/v1/chat/completions":
            self.send_response(404)
            self.end_headers()
            return
        if body.get("model") != "ai/smollm2":
            self.send_response(400)
            self.end_headers()
            self.wfile.write(b'{"error":"model id was not translated"}')
            return
        response = json.dumps({
            "id": "cmpl-dmr",
            "object": "chat.completion",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "pong"}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
        }).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(response)))
        self.end_headers()
        self.wfile.write(response)

    def log_message(self, *_args):
        pass


def main():
    dmr_server = http.server.ThreadingHTTPServer(("0.0.0.0", 12434), DmrHandler)
    threading.Thread(target=dmr_server.serve_forever, daemon=True).start()
    copies = {}
    for name in ("models.img", "harnessos.img", "state.img"):
        src = os.path.join(REPO, "image", "out", name)
        if not os.path.exists(src):
            continue
        copies[name] = tempfile.mktemp(prefix=f"local-settings-{name}-", suffix=".img")
        shutil.copyfile(src, copies[name])
    env = {"HARNESSOS_MODEL_IMG": copies["models.img"]}
    if "harnessos.img" in copies:
        env["HARNESSOS_DISK"] = copies["harnessos.img"]
    if "state.img" in copies:
        env["HARNESSOS_STATE_IMG"] = copies["state.img"]
    guest = Guest(slot="a", boot_timeout=1200, env=env)
    try:
        guest.wait_prompt(timeout=1200)
        wait_ready(guest)
        initial = guest.run("cat /etc/harness.toml", timeout=30)
        assert 'name = "qwen3-0.6b-local"' in initial, initial[:800]
        guest.run("harnessctl llm use local", timeout=60)
        guest.run(
            "harnessctl model set --file model.gguf --ctx 8192 --threads 2 --mem-mb 2048 "
            "--batch-size 1024 --ubatch-size 256 --parallel 2 --threads-batch 4 "
            "--flash-attn on --load-mode mmap --seed 7 --temperature 0.2 --top-p 0.9 "
            "--top-k 80 --repeat-penalty 1.2 --repeat-last-n 64",
            timeout=120,
        )
        config = guest.run("cat /etc/harness.toml", timeout=30)
        for line in (
            "ctx = 8192",
            "batch_size = 1024",
            "ubatch_size = 256",
            "parallel = 2",
            "threads_batch = 4",
            'flash_attn = "on"',
            'load_mode = "mmap"',
            "seed = 7",
            "temperature = 0.2",
            "top_p = 0.9",
            "top_k = 80",
            "repeat_penalty = 1.2",
            "repeat_last_n = 64",
        ):
            assert line in config, config[-1500:]

        # The UI must survive model.reload; the freshly started llama-server
        # must have the new argument vector and the harness status must show it.
        for _ in range(60):
            listing = guest.run(
                "ps | grep 'llama-server' | grep -v grep",
                timeout=30,
            )
            match = re.search(r"\b(\d+)\b", listing)
            pid = match.group(1) if match else ""
            args = ""
            if pid:
                args = guest.run(f"tr '\\0' ' ' < /proc/{pid}/cmdline", timeout=30)
            if ("-c 8192" in args and "--parallel 2" in args
                    and "--kv-unified" in args and "--batch-size 1024" in args
                    and "--flash-attn on" in args):
                break
            time.sleep(2)
        else:
            raise GuestError(f"llama-server args not reloaded: {args[-800:]}")
        # Explicit --parallel must not shrink the effective context to ctx/slots.
        context = ""
        for _ in range(60):
            log = guest.run("tail -120 /var/log/harness/llama-server.log", timeout=30)
            if "n_ctx_slot = 8192" in log:
                context = log
                break
            time.sleep(2)
        assert context, log[-1000:]
        token = ""
        for _ in range(60):
            token_out = guest.run("cat /run/harness/ui.token 2>/dev/null", timeout=30)
            match = re.search(r"[0-9a-f]{64}", token_out)
            if match:
                token = match.group(0)
                break
            time.sleep(2)
        assert token, token_out[-400:]
        status = read_status(guest, token)
        model = status["harness"]["model"]
        assert model["ctx"] == 8192, model
        assert model["batch_size"] == 1024, model
        assert model["parallel"] == 2, model
        assert model["temperature"] == 0.2, model
        assert model["flash_attn"] == "on", model
        assert model["load_mode"] == "mmap", model
        print("local_model_settings: reload/status ok")

        # Global thinking overlay must be written and visible to status.
        guest.run("harnessctl llm use --thinking", timeout=60)
        overlay = guest.run("cat /var/lib/harness/llm/profiles.json", timeout=30)
        assert '"thinking": true' in overlay, overlay[-800:]
        status = read_status(guest, token)
        assert status["models"]["thinking"] is True, status.get("models")
        guest.run("harnessctl llm use --no-thinking", timeout=60)
        print("local_model_settings: thinking ok")

        # External-host mode: no in-guest llama-server, model setting is exposed
        # to llmgw, and switching back to managed restores the local process.
        out = guest.run(
            "harnessctl model set --local-url http://10.0.2.2:8081 --external",
            timeout=120,
        )
        assert "local_url=http://10.0.2.2:8081" in out, out[-1200:]
        assert "external=true" in out, out[-1200:]
        config = guest.run("cat /etc/harness.toml", timeout=30)
        assert 'local_url = "http://10.0.2.2:8081"' in config, out[-500:] + config[:800]
        assert "external = true" in config, out[-500:] + config[:800]
        external_ok = False
        for _ in range(60):
            status = read_status(guest, token)
            model = status["harness"]["model"]
            services = status["harness"].get("services", [])
            llama = next((s for s in services if s.get("name") == "llama-server"), {})
            if (model.get("external") is True
                    and model.get("local_url") == "http://10.0.2.2:8081"
                    and llama.get("state") == "external"):
                external_ok = True
                break
            time.sleep(2)
        assert external_ok, status
        outside = guest.run("ps | grep '[l]lama-server' || true", timeout=30)
        assert "llama-server" not in outside, outside[-800:]
        print("local_model_settings: external mode ok")

        out = guest.run(
            "harnessctl model set --managed --local-url http://127.0.0.1:8081",
            timeout=120,
        )
        assert "external=false" in out, out[-1200:]
        managed_ok = False
        for _ in range(60):
            status = read_status(guest, token)
            model = status["harness"]["model"]
            services = status["harness"].get("services", [])
            llama = next((s for s in services if s.get("name") == "llama-server"), {})
            if (model.get("external") is False
                    and llama.get("state") == "running"):
                managed_ok = True
                break
            time.sleep(2)
        assert managed_ok, status
        print("local_model_settings: managed mode restored")

        out = guest.run(
            "harnessctl llm add-profile dmr-smollm2 --protocol dmr "
            "--provider 'Docker Model Runner' "
            "--base-url http://10.0.2.2:12434 --model ai/smollm2 --use",
            timeout=120,
        )
        assert "type=dmr" in out, out[-1200:]
        status = read_status(guest, token)
        profiles = status["models"]["profiles"]
        dmr = next((p for p in profiles if p["name"] == "dmr-smollm2"), None)
        assert dmr is not None, profiles
        assert dmr.get("type") == "dmr", dmr
        assert dmr.get("model") == "ai/smollm2", dmr
        assert status["models"]["active"] == "dmr-smollm2", status["models"]
        listing = guest.run("harnessctl model list", timeout=60)
        assert "dmr-smollm2 (dmr)" in listing, listing
        assert "(local)" in listing, listing
        tested = guest.run("harnessctl llm test dmr-smollm2", timeout=120)
        assert '"ok":true' in tested and '"kind":"dmr"' in tested, tested[-1200:]
        assert DMR_REQUESTS, "DMR host did not receive a request"
        assert DMR_REQUESTS[-1][0] == "/engines/v1/chat/completions", DMR_REQUESTS[-1]
        assert DMR_REQUESTS[-1][1].get("model") == "ai/smollm2", DMR_REQUESTS[-1]
        guest.run("harnessctl llm use local", timeout=60)
        print("local_model_settings: DMR profile type ok")
        print("local_model_settings: PASS")
        guest.poweroff()
    finally:
        guest.close()
        dmr_server.shutdown()
        dmr_server.server_close()
        for path in copies.values():
            if os.path.exists(path):
                os.unlink(path)


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, KeyError, json.JSONDecodeError) as error:
        print(f"local_model_settings: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
