#!/usr/bin/env python3
"""M5 gate: a production-trust image boots, rejects dev-signed packages and
accepts packages signed with the production keys."""
import os
import re
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

DEV = {"agent": "22" * 32, "tool": "33" * 32, "runtime": "44" * 32}
PROD = {"agent": "66" * 32, "tool": "77" * 32, "runtime": "88" * 32}


def pubkey(guest, seed):
    out = guest.run(f"harnessctl pkg pubkey --seed {seed}", timeout=30)
    values = [line.strip() for line in out.splitlines() if re.fullmatch(r"[0-9a-f]{64}", line.strip())]
    assert values, out[-400:]
    return values[-1]


def run(guest, command, timeout=120):
    out = guest.run(f"{command}; echo __rc=$?", timeout=timeout)
    match = re.search(r"__rc=(\d+)", out)
    assert match, out[-1200:]
    return int(match.group(1)), out


def make_tool(guest, path, name, version):
    guest.run(f"rm -rf /work/{path} && mkdir -p /work/{path}", timeout=30)
    lines = [
        f'name = "{name}"',
        f'version = "{version}"',
        'description = "production trust test"',
        f'exec = "/usr/lib/harness/tools/{name}/{name}"',
        'transport = "stdio"',
        '[permissions]', 'read = []', 'write = []', 'net = false',
        '[limits]', 'mem_mb = 32', 'cpu_ms = 1000', 'pids = 2', 'fsize_mb = 1',
    ]
    quoted = " ".join("'" + line + "'" for line in lines)
    guest.run(f"printf '%s\\n' {quoted} > /work/{path}/tool.toml", timeout=30)
    guest.run(
        f"cp /usr/lib/harness/tools/calc/calc /work/{path}/{name} && chmod +x /work/{path}/{name}",
        timeout=30,
    )
    archive = f"/work/{name}-{version}.tool"
    guest.run(f"tar -czf {archive} -C /work/{path} .", timeout=60)
    return archive


def main():
    guest = Guest(slot="a", boot_timeout=600)
    try:
        guest.wait_prompt(timeout=600)
        for _ in range(120):
            health = guest.run("harnessctl health", timeout=60)
            if "overall: ok" in health:
                break
            time.sleep(3)
        else:
            raise GuestError(f"health timeout: {health[-800:]}")

        guest.run(
            "rm -rf /var/lib/harness/tools/calc /var/lib/harness/runtimes/prodrt "
            "/var/lib/harness/packages/* /var/lib/harness/manifests/a-prod-agent.json; sync",
            timeout=30,
        )
        # Production image has re-signed built-in manifests and exactly the
        # production trust roots (no dev/seed material).
        for name in ("worker-coder.json", "assistant.json", "app-manager.json"):
            rc, out = run(guest, f"test -f /usr/share/harness/manifests/{name}", 30)
            assert rc == 0, out[-400:]
        trust_files = guest.run("ls /etc/harness/trust", timeout=30)
        assert "agent.pub" in trust_files and "tool.pub" in trust_files and "runtime.pub" in trust_files
        assert ".seed" not in trust_files and ".key" not in trust_files and ".pem" not in trust_files
        for kind in ("agent", "tool", "runtime"):
            actual = guest.run(f"cat /etc/harness/trust/{kind}.pub", timeout=30)
            expected = pubkey(guest, PROD[kind])
            assert expected in actual, f"{kind}.pub is not the production key"
            dev_pub = pubkey(guest, DEV[kind])
            assert dev_pub not in actual, f"{kind}.pub is still the dev key"

        # Tool: dev-signed rejected, production-signed accepted.
        v1 = make_tool(guest, "prod-tool", "calc", "9.9.0")
        rc, out = run(guest, f"harnessctl pkg sign tool {v1} --key-id tool --seed {DEV['tool']}", 60)
        assert rc == 0, out[-800:]
        rc, out = run(guest, f"harnessctl pkg install {v1}", 120)
        assert rc != 0, f"dev-signed tool was installed: {out[-1000:]}"
        rc, out = run(guest, f"harnessctl pkg sign tool {v1} --key-id tool --seed {PROD['tool']}", 60)
        assert rc == 0, out[-800:]
        rc, out = run(guest, f"harnessctl pkg install {v1}", 180)
        assert rc == 0, out[-1200:]
        rc, out = run(guest, "harnessctl tool-call calc '{\"expression\":\"17*23\"}'", 120)
        assert rc == 0 and "391" in out, out[-1200:]

        # Runtime: dev-signed rejected, production-signed accepted.
        guest.run(
            "rm -rf /work/prodrt && mkdir -p /work/prodrt/bin && "
            "printf '{\"name\":\"prodrt\",\"version\":\"1.0.0\"}' > /work/prodrt/runtime.json && "
            "printf '#!/bin/sh\\necho prod-runtime\\n' > /work/prodrt/bin/prod-rt && "
            "chmod +x /work/prodrt/bin/prod-rt && "
            "tar -czf /work/prodrt.tar.gz -C /work/prodrt .",
            timeout=60,
        )
        rc, out = run(guest, f"harnessctl pkg sign runtime /work/prodrt.tar.gz --key-id runtime --seed {DEV['runtime']}", 60)
        assert rc == 0, out[-800:]
        rc, out = run(guest, "harnessctl pkg install /work/prodrt.tar.gz", 120)
        assert rc != 0, f"dev-signed runtime was installed: {out[-1000:]}"
        rc, out = run(guest, f"harnessctl pkg sign runtime /work/prodrt.tar.gz --key-id runtime --seed {PROD['runtime']}", 60)
        assert rc == 0, out[-800:]
        rc, out = run(guest, "harnessctl pkg install /work/prodrt.tar.gz", 180)
        assert rc == 0 and "installed" in out, out[-1200:]

        # Agent: dev-signed manifest rejected, production-signed manifest accepted.
        def make_agent(name, seed, expect_package_ok=True):
            guest.run(f"harnessctl agent template > /work/{name}.json", timeout=60)
            guest.run(
                "sed -i 's/\"name\": \"example-agent\"/\"name\": \"%s\"/; "
                "s/\"version\": \"0.1.0\"/\"version\": \"1.0.0\"/; "
                "s/\"trust\": \"T3\"/\"trust\": \"T2\"/' /work/%s.json" % (name, name),
                timeout=30,
            )
            rc, out = run(guest, f"harnessctl manifest sign /work/{name}.json --seed {seed}", 60)
            assert rc == 0, out[-800:]
            guest.run(f"mkdir -p /work/{name}-root/bin && echo x >/work/{name}-root/bin/x", timeout=30)
            rc, out = run(
                guest,
                f"harnessctl agent package /work/{name}.json /work/{name}-root /work/{name}-pkg --seed {seed}",
                120,
            )
            if expect_package_ok:
                assert rc == 0, out[-1200:]
            else:
                assert rc != 0, f"dev-signed agent package was accepted: {out[-1200:]}"
            return f"/work/{name}-pkg"

        # A dev-signed manifest is rejected already while packaging against
        # the production trust root.
        make_agent("prod-dev-agent", DEV["agent"], expect_package_ok=False)
        prod_agent = make_agent("prod-agent", PROD["agent"])
        rc, out = run(guest, f"harnessctl pkg verify agent {prod_agent}", 120)
        assert rc == 0, out[-1200:]
        rc, out = run(guest, f"harnessctl pkg install {prod_agent}", 300)
        assert rc == 0 and "a-prod-agent" in out, out[-1500:]
        catalog = guest.run("harnessctl agent catalog", timeout=60)
        assert "a-prod-agent" in catalog, catalog[-1200:]

        print("production_trust: PASS (production keys, built-ins, dev denied, prod accepted)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        print(f"production_trust: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
