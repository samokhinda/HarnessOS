#!/usr/bin/env python3
"""B2 gate: transcript is the model-visible source; run --session-id resumes."""
import os
import re
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(REPO, "tests", "guest"))
from runner import Guest, GuestError  # noqa: E402


def run_with_retry(guest, command, timeout=300):
    last = ""
    for _ in range(10):
        last = guest.run(command, timeout=timeout)
        if "cannot connect" not in last:
            return last
        time.sleep(3)
    return last


def main():
    guest = Guest(slot="a", boot_timeout=300)
    try:
        guest.wait_prompt(timeout=300)
        # The beta image may have an active cloud profile while the local
        # llama-server is still warming up; the transcript/resume gate only
        # requires the agent and tool services.
        for _ in range(100):
            health = guest.run("harnessctl health", timeout=120)
            socket = guest.run(
                "test -S /run/harness/agent.sock && echo agent-socket-ok", timeout=30
            )
            if "agentd" in health and "toold" in health and "agent-socket-ok" in socket:
                break
            time.sleep(3)
        else:
            raise GuestError(f"agent/tool not ready: {health[-600:]}")

        first = run_with_retry(
            guest, 'harnessctl run --json "Reply with the single word ORANGE"', timeout=300
        )
        ids = re.findall(r'"session"\s*:\s*"([^"]+)"', first)
        assert ids, first[-1200:]
        session = ids[-1]

        # The full transcript is tens of KB (system prompt inside
        # model.request) and the serial capture can drop the head of a long
        # burst. Count compact markers in-guest instead of parsing the dump.
        summary_cmd = (
            "t=/var/lib/harness/agents/a-assistant/transcripts/" + session + ".jsonl; "
            'echo "UM=$(grep -c \'"type":"user.message"\' $t) '
            'PH=$(grep -c prompt_hash $t) PM=$(grep -c \'"profile"\' $t)"'
        )
        transcript = guest.run(summary_cmd, timeout=120)
        marks = re.search(r"UM=(\d+) PH=(\d+) PM=(\d+)", transcript)
        assert marks, transcript[-1000:]
        before = int(marks.group(1))
        assert before >= 1, transcript[-1000:]
        assert int(marks.group(2)) >= 1, transcript[-1000:]
        assert int(marks.group(3)) >= 1, transcript[-1000:]

        second = run_with_retry(
            guest,
            f'harnessctl run --json --session-id {session} "Reply with the single word AGAIN"',
            timeout=300,
        )
        assert session in second, second[-1200:]
        transcript2 = guest.run(summary_cmd, timeout=120)
        marks2 = re.search(r"UM=(\d+) PH=(\d+) PM=(\d+)", transcript2)
        assert marks2, transcript2[-1000:]
        after = int(marks2.group(1))
        assert after >= before + 1, transcript2[-1200:]
        print("session_resume: PASS (transcript prompt_hash, resume by id)")
        guest.poweroff()
    finally:
        guest.close()


if __name__ == "__main__":
    try:
        main()
    except (GuestError, AssertionError) as error:
        print(f"session_resume: FAIL: {error}", file=sys.stderr)
        sys.exit(1)
