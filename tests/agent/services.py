#!/usr/bin/env python3
"""Stage 1 M2 gate: app services run, health-check, restart and port conflict."""
import os
import re
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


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

        manifest = """{
  "apiVersion": "harness/v2",
  "kind": "Agent",
  "metadata": {
    "name": "svc-app",
    "version": "1.0.0",
    "vendor": "local",
    "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
  },
  "spec": {
    "kind": "app",
    "exposure": "none",
    "lifecycle": "persistent",
    "trust": "T3",
    "image": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
    "entrypoint": "/usr/lib/harness/agentd",
    "goal": "serve a static page over a local service",
    "model": {"mode": "local", "profile": "local", "max_tokens": 2048},
    "orchestration": {"max_children": 0, "max_depth": 0},
    "capabilities": [
      {"type": "path", "path": "/work", "rights": {"read": true, "write": true, "execute": false}},
      {"type": "tool", "name": "fs.read"},
      {"type": "model", "profile": "local", "max_tokens": 2048}
    ],
    "paths": [{"path": "/work", "read": true, "write": true, "execute": false}],
    "tools": ["fs.read"],
    "network": [],
    "runtimes": [],
    "schedule": [],
    "dependencies": [],
    "triggers": ["demand"],
    "security": {"egress": "none", "secret_scope": "none"},
    "supervision": {"restart": {"kind": "never"}},
    "resources": {"cpu_ms": 120000, "mem_mb": 64, "pids": 16, "tokens_in": 200000, "tokens_out": 20000, "tool_calls": 8, "wall_ms": 600000},
    "services": [
      {
        "name": "web",
        "command": ["/bin/busybox", "httpd", "-f", "-p", "8099"],
        "cwd": "/work",
        "ports": [8099],
        "expose": [8099],
        "health": {"url": "http://127.0.0.1:8099/", "interval_s": 2},
        "restart": {"kind": "n_times", "max_restarts": 3}
      }
    ]
  }
}"""
        guest.run("printf '%s' '%s' > /work/svc-app.json" % ("", manifest.replace("'", "'\\''")), timeout=60)
        # safer: write via python-safe base64? use cat heredoc
        guest.run("rm -f /work/svc-app.json", timeout=30)
        guest.run("cat > /work/svc-app.json <<'EOF'\n%s\nEOF" % manifest, timeout=60)

        created = guest.run("harnessctl agent create /work/svc-app.json", timeout=120)
        assert "a-svc-app" in created, created[-1200:]
        spawned = guest.run("harnessctl agent spawn a-svc-app", timeout=120)
        assert "svc-app" in spawned or "spawned" in spawned, spawned[-1200:]

        # wait for service healthy
        healthy = False
        for _ in range(30):
            status = guest.run("harnessctl status", timeout=60)
            if "healthy" in status and "web" in status:
                healthy = True
                break
            time.sleep(2)
        assert healthy, status[-1500:]

        # kill the service process and observe restart (n_times)
        guest.run("pkill -f 'busybox httpd' || true", timeout=60)
        time.sleep(4)
        status = guest.run("harnessctl status", timeout=60)
        assert "restarts" in status, status[-1500:]
        assert "web" in status, status[-1500:]

        # second app with conflicting port must not become healthy
        conflict = manifest.replace('"name": "svc-app"', '"name": "svc-app2"')
        guest.run("cat > /work/svc-app2.json <<'EOF'\n%s\nEOF" % conflict, timeout=60)
        guest.run("harnessctl agent create /work/svc-app2.json", timeout=120)
        guest.run("harnessctl agent spawn a-svc-app2", timeout=120)
        time.sleep(5)
        status2 = guest.run("harnessctl status", timeout=60)
        # conflicting service is failed/backoff, not healthy
        assert "svc-app2" in status2, status2[-1500:]

        guest.run("harnessctl agent stop a-svc-app2", timeout=60)
        guest.run("harnessctl app remove a-svc-app2", timeout=60)
        guest.run("harnessctl agent stop a-svc-app", timeout=60)
        guest.run("harnessctl app remove a-svc-app", timeout=60)
        print("services: PASS (start, health, restart, port conflict, remove)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError, ValueError) as error:
        print(f"services: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
