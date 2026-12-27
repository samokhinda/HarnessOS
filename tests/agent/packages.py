#!/usr/bin/env python3
"""Stage 3 gate: trust store, signed tool/runtime packages, dependencies, audit."""
import os
import re
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402

AGENT_SEED = "22" * 32
TOOL_SEED = "33" * 32
TOOL_NEXT_SEED = "55" * 32
RUNTIME_SEED = "44" * 32


def pubkey(guest, seed):
    out = guest.run(f"harnessctl pkg pubkey --seed {seed}", timeout=30)
    values = [line.strip() for line in out.splitlines() if re.fullmatch(r"[0-9a-f]{64}", line.strip())]
    assert values, out[-400:]
    return values[-1]


def sh_quote(value):
    return "'" + value.replace("'", "'\"'\"'") + "'"


def run_success(guest, command, timeout=120):
    out = guest.run(f"{command}; echo __rc=$?", timeout=timeout)
    assert "__rc=0" in out, f"{command}: failed: {out[-1500:]}"
    return out


def run_ok(guest, command, timeout=120, marker=None):
    out = guest.run(command, timeout=timeout)
    if marker:
        assert marker in out, f"{command}: missing {marker!r}: {out[-1200:]}"
    return out


def make_tool(guest, path, name, version, body):
    guest.run(
        f"rm -rf /work/{path} && mkdir -p /work/{path}",
        timeout=30,
    )
    lines = [
        f'name = "{name}"',
        f'version = "{version}"',
        'description = "stage3 demo"',
        f'exec = "/usr/lib/harness/tools/{name}/{name}"',
        'transport = "stdio"',
        '[permissions]',
        'read = []',
        'write = []',
        'net = false',
        '[limits]',
        'mem_mb = 32',
        'cpu_ms = 1000',
        'pids = 2',
        'fsize_mb = 1',
    ]
    quoted = " ".join("'" + line + "'" for line in lines)
    guest.run(
        f"printf '%s\\n' {quoted} > /work/{path}/tool.toml",
        timeout=30,
    )
    guest.run(
        f"cp /usr/lib/harness/tools/calc/calc /work/{path}/{name} && chmod +x /work/{path}/{name}",
        timeout=30,
    )
    sizes = guest.run(
        f"sync; wc -c /work/{path}/tool.toml /work/{path}/{name}",
        timeout=30,
    )
    assert not re.search(r"\s0\s", sizes), sizes
    guest.run(
        f"tar -czf /work/{name}-{version}.tool -C /work/{path} .",
        timeout=60,
    )
    listing = guest.run(f"tar -tzvf /work/{name}-{version}.tool", timeout=30)
    assert "tool.toml" in listing
    entries = [line for line in listing.splitlines() if "tool.toml" in line or f"/{name}" in line]
    assert entries and all(not re.search(r"\s0\s", line) for line in entries), listing
    return f"/work/{name}-{version}.tool"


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
            raise GuestError("health timeout")

        guest.run("mkdir -p /etc/harness/trust /work/pkgs", timeout=30)
        guest.run(f"harnessctl pkg pubkey --seed {AGENT_SEED} > /etc/harness/trust/oci.pub", timeout=30)
        guest.run(f"harnessctl pkg pubkey --seed {AGENT_SEED} > /etc/harness/trust/agent.pub", timeout=30)
        guest.run(f"harnessctl pkg pubkey --seed {TOOL_SEED} > /etc/harness/trust/tool.pub", timeout=30)
        guest.run(f"harnessctl pkg pubkey --seed {RUNTIME_SEED} > /etc/harness/trust/runtime.pub", timeout=30)

        # --- tool: unsigned denied, signed install, update/rollback, revocation
        v1 = make_tool(guest, "tool-v1", "calc", "1.0.0", "tool-ok-v1")
        denied = guest.run(f"harnessctl pkg install {v1}", timeout=120)
        assert "missing" in denied.lower() or "verify" in denied.lower() or "denied" in denied.lower(), denied[-1200:]
        run_ok(guest, f"harnessctl pkg sign tool {v1} --key-id tool --seed {TOOL_SEED}", timeout=60, marker='"signature"')
        run_ok(guest, f"harnessctl pkg install {v1}", timeout=180, marker='"result": "ok"')
        assert "RC=0" in guest.run("test -x /var/lib/harness/tools/calc/calc; echo RC=$?", timeout=30)

        called = run_ok(guest, "harnessctl tool-call calc '{\"expression\":\"17*23\"}'", timeout=120, marker="391")
        assert "391" in called

        v2 = make_tool(guest, "tool-v2", "calc", "1.1.0", "tool-ok-v2")
        run_ok(guest, f"harnessctl pkg sign tool {v2} --key-id tool --seed {TOOL_SEED}", timeout=60)
        run_ok(guest, f"harnessctl pkg update {v2}", timeout=180)
        listed = guest.run("toold list", timeout=60)
        assert "1.1.0" in listed and "calc" in listed, listed[-1000:]
        run_ok(guest, "harnessctl pkg rollback calc --kind tool", timeout=120)
        rolled = guest.run("harnessctl tool-call calc '{\"expression\":\"17*23\"}'", timeout=120)
        assert "391" in rolled, rolled[-1000:]

        # rotation: add tool-next, sign with it, revoke, then deny new installs
        next_pub = pubkey(guest, TOOL_NEXT_SEED)
        run_ok(guest, f"harnessctl trust add tool-next --pubkey {next_pub}", timeout=60)
        v3 = make_tool(guest, "tool-v3", "pkg-next", "1.0.0", "tool-ok-next")
        run_ok(guest, f"harnessctl pkg sign tool {v3} --key-id tool-next --seed {TOOL_NEXT_SEED}", timeout=60)
        run_ok(guest, f"harnessctl pkg install {v3}", timeout=180, marker='"result": "ok"')
        run_ok(guest, "harnessctl trust revoke tool-next", timeout=60)
        v4 = make_tool(guest, "tool-v4", "pkg-revoked", "1.0.0", "never")
        run_ok(guest, f"harnessctl pkg sign tool {v4} --key-id tool-next --seed {TOOL_NEXT_SEED}", timeout=60)
        revoked = guest.run(f"harnessctl pkg install {v4}", timeout=120)
        assert "revoked" in revoked.lower(), revoked[-1200:]
        assert "pkg-revoked" not in guest.run("toold list", timeout=60)
        run_ok(guest, "harnessctl trust unrevoke tool-next", timeout=60)

        # --- runtime package: install, use from bash, remove
        guest.run(
            "rm -rf /work/rtpkg && mkdir -p /work/rtpkg/bin && "
            "printf '{\"name\":\"demo\",\"version\":\"1.0.0\"}' > /work/rtpkg/runtime.json && "
            "printf '#!/bin/sh\\necho runtime-ok\\n' > /work/rtpkg/bin/rt-demo && "
            "chmod +x /work/rtpkg/bin/rt-demo && "
            "tar -czf /work/demo.runtime.tar.gz -C /work/rtpkg .",
            timeout=60,
        )
        sizes = guest.run(
            "sync; wc -c /work/rtpkg/runtime.json /work/rtpkg/bin/rt-demo",
            timeout=30,
        )
        assert not re.search(r"\s0\s", sizes), sizes
        rt_denied = guest.run("harnessctl pkg install /work/demo.runtime.tar.gz", timeout=120)
        assert "missing" in rt_denied.lower() or "verify" in rt_denied.lower(), rt_denied[-1000:]
        run_ok(guest, f"harnessctl pkg sign runtime /work/demo.runtime.tar.gz --key-id runtime --seed {RUNTIME_SEED}", timeout=60)
        run_ok(guest, "harnessctl pkg install /work/demo.runtime.tar.gz", timeout=180, marker='"installed": true')
        assert "RC=0" in guest.run("test -x /var/lib/harness/runtimes/demo/1.0.0/bin/rt-demo; echo RC=$?", timeout=30)
        status = guest.run("harnessctl runtime status", timeout=60)
        assert "1.0.0" in status and "demo" in status, status[-1000:]
        used = guest.run("harnessctl tool-call bash '{\"command\":\"rt-demo\"}'", timeout=120)
        assert "runtime-ok" in used, used[-1200:]
        run_ok(guest, "harnessctl pkg remove demo --kind runtime", timeout=60)
        assert "1.0.0" not in guest.run("harnessctl runtime status", timeout=60)

        # --- agent dependencies: app auto-installs its dependency first
        run_success(guest, "harnessctl agent template > /work/dep.json", timeout=60)
        guest.run(
            "sed -i 's/\"name\": \"example-agent\"/\"name\": \"stage3-dep\"/; "
            "s/\"version\": \"0.1.0\"/\"version\": \"1.0.0\"/; "
            "s/\"trust\": \"T3\"/\"trust\": \"T2\"/' /work/dep.json",
            timeout=30,
        )
        run_success(guest, f"harnessctl manifest sign /work/dep.json --seed {AGENT_SEED}", timeout=60)
        guest.run("mkdir -p /work/dep-root/bin && echo dep >/work/dep-root/bin/dep", timeout=30)
        run_success(
            guest,
            f"harnessctl agent package /work/dep.json /work/dep-root /work/dep-pkg --seed {AGENT_SEED}",
            timeout=120,
        )
        guest.run("mkdir -p /var/lib/harness/packages && rm -rf /var/lib/harness/packages/stage3-dep.oci", timeout=30)
        guest.run("cp -a /work/dep-pkg /var/lib/harness/packages/stage3-dep.oci", timeout=30)

        run_success(guest, "harnessctl agent template > /work/app.json", timeout=60)
        guest.run(
            "sed -i 's/\"name\": \"example-agent\"/\"name\": \"stage3-app\"/; "
            "s/\"version\": \"0.1.0\"/\"version\": \"1.0.0\"/; "
            "s/\"trust\": \"T3\"/\"trust\": \"T2\"/; "
            "s|\"dependencies\": \\[\\]|\"dependencies\": [{\"kind\":\"agent\",\"name\":\"stage3-dep\",\"version\":\"^1.0.0\"}]|' /work/app.json",
            timeout=30,
        )
        run_success(guest, f"harnessctl manifest sign /work/app.json --seed {AGENT_SEED}", timeout=60)
        guest.run("mkdir -p /work/app-root/bin && echo app >/work/app-root/bin/app", timeout=30)
        run_success(
            guest,
            f"harnessctl agent package /work/app.json /work/app-root /work/app-pkg --seed {AGENT_SEED}",
            timeout=120,
        )
        run_success(guest, "harnessctl pkg install /work/app-pkg", timeout=300)
        agents = guest.run("harnessctl agent catalog", timeout=60)
        assert "a-stage3-dep" in agents and "a-stage3-app" in agents, agents[-1500:]
        verified = guest.run("harnessctl pkg verify agent /work/app-pkg", timeout=60)
        assert "key_id" in verified and "agent" in verified and "digest" in verified, verified[-1200:]
        catalog = run_success(guest, "harnessctl pkg list", timeout=60)
        assert "stage3-dep" in catalog and "key_id" in catalog, catalog[-1500:]
        searched = run_success(guest, "harnessctl pkg search stage3", timeout=60)
        assert "stage3-dep" in searched, searched[-1200:]
        shown = run_success(guest, "harnessctl pkg show stage3-dep", timeout=60)
        assert "stage3-dep" in shown, shown[-1200:]

        # dependency cycle is rejected before any installation
        for cyc_name, cyc_dep in [("stage3-cyc-a", "stage3-cyc-b"), ("stage3-cyc-b", "stage3-cyc-a")]:
            run_success(guest, f"harnessctl agent template > /work/{cyc_name}.json", timeout=60)
            guest.run(
                "sed -i 's/\"name\": \"example-agent\"/\"name\": \"%s\"/; "
                "s/\"version\": \"0.1.0\"/\"version\": \"1.0.0\"/; "
                "s/\"trust\": \"T3\"/\"trust\": \"T2\"/; "
                "s|\"dependencies\": \\[\\]|\"dependencies\": [{\"kind\":\"agent\",\"name\":\"%s\",\"version\":\"^1.0.0\"}]|' /work/%s.json"
                % (cyc_name, cyc_dep, cyc_name),
                timeout=30,
            )
            run_success(guest, f"harnessctl manifest sign /work/{cyc_name}.json --seed {AGENT_SEED}", timeout=60)
            guest.run(f"mkdir -p /work/{cyc_name}-root/bin && echo x >/work/{cyc_name}-root/bin/x", timeout=30)
            run_success(
                guest,
                f"harnessctl agent package /work/{cyc_name}.json /work/{cyc_name}-root /work/{cyc_name}-pkg --seed {AGENT_SEED}",
                timeout=120,
            )
            guest.run(
                f"rm -rf /var/lib/harness/packages/{cyc_name}.oci && cp -a /work/{cyc_name}-pkg /var/lib/harness/packages/{cyc_name}.oci",
                timeout=30,
            )
        cycle = guest.run("harnessctl pkg install /work/stage3-cyc-a-pkg", timeout=300)
        assert "cycle" in cycle.lower(), cycle[-1500:]

        # removal of a dependency still required by another agent is denied
        protected = guest.run("harnessctl pkg remove a-stage3-dep --kind agent", timeout=120)
        assert "required by" in protected.lower() or "dependents" in protected.lower(), protected[-1200:]
        run_ok(guest, "harnessctl pkg remove a-stage3-app --kind agent", timeout=120)
        run_ok(guest, "harnessctl pkg remove a-stage3-dep --kind agent", timeout=120)

        audit = guest.run("cat /var/lib/harness/audit.jsonl", timeout=30)
        for event in ["package.verify", "package.install", "package.update", "package.rollback", "package.denied"]:
            assert event in audit, f"audit missing {event}"
        print("packages: PASS (trust, signed tool/runtime, dependencies, audit)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        print(f"packages: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
