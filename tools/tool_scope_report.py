#!/usr/bin/env python3
"""Report tool-scope metrics from agentd session transcripts (before/after).

Usage:
  tools/tool_scope_report.py TRANSCRIPTS_DIR
  tools/tool_scope_report.py --before OLD_DIR --after NEW_DIR [--json]

Each transcript is `<session>.jsonl` written by agentd. The report measures
the model-visible scope: tools per step, serialized KB per step, steps per
session, tokens_in, and how often scope changed via search/load/auto_promote.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path
from typing import Any, Dict, List


def transcript_files(root: Path) -> List[Path]:
    if root.is_file():
        return [root]
    return sorted(
        path
        for path in root.rglob("*.jsonl")
        if path.is_file() and not path.name.endswith(".otel.jsonl")
    )


def analyze(path: Path) -> Dict[str, Any]:
    steps = 0
    tools_total = 0
    bytes_total = 0
    bytes_samples = 0
    tokens_in = 0
    tokens_out = 0
    tool_calls = 0
    reasons: Dict[str, int] = {}
    events: Dict[str, int] = {}
    for line in path.read_text(errors="replace").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        kind = event.get("type")
        data = event.get("data") or {}
        events[kind] = events.get(kind, 0) + 1
        if kind == "model.request":
            steps += 1
            tools = data.get("tools") or []
            tools_total += len(tools)
            if isinstance(data.get("tools_bytes"), int):
                bytes_total += data["tools_bytes"]
                bytes_samples += 1
        elif kind == "model.response":
            tokens_in += int(data.get("tokens_in") or 0)
            tokens_out += int(data.get("tokens_out") or 0)
        elif kind == "tool.call":
            tool_calls += 1
        elif kind == "tool.scope":
            reason = str(data.get("reason") or "unknown")
            reasons[reason] = reasons.get(reason, 0) + 1
    return {
        "session": path.stem,
        "steps": steps,
        "tools_per_step": round(tools_total / steps, 2) if steps else 0.0,
        "kb_per_step": round((bytes_total / bytes_samples) / 1024.0, 2)
        if bytes_samples
        else 0.0,
        "tool_calls": tool_calls,
        "tokens_in": tokens_in,
        "tokens_out": tokens_out,
        "scope_reasons": reasons,
        "search": reasons.get("search", 0),
        "load": reasons.get("load", 0),
        "auto_promote": reasons.get("auto_promote", 0),
        "events": events,
    }


def collect(root: Path) -> Dict[str, Any]:
    rows = [analyze(path) for path in transcript_files(root)]
    sessions = len(rows)
    steps = sum(row["steps"] for row in rows)
    scope_changes = sum(
        row["search"] + row["load"] + row["auto_promote"] for row in rows
    )
    return {
        "root": str(root),
        "sessions": sessions,
        "steps": steps,
        "avg_tools_per_step": round(
            sum(row["tools_per_step"] * row["steps"] for row in rows) / steps, 2
        )
        if steps
        else 0.0,
        "avg_kb_per_step": round(
            sum(row["kb_per_step"] * row["steps"] for row in rows) / steps, 2
        )
        if steps
        else 0.0,
        "avg_steps_per_session": round(steps / sessions, 2) if sessions else 0.0,
        "tokens_in": sum(row["tokens_in"] for row in rows),
        "scope_changes_per_step": round(scope_changes / steps, 3) if steps else 0.0,
        "scenarios": rows,
    }


def pct(delta: float, before: float) -> str:
    if before == 0:
        return "-"
    return "%+.1f%%" % ((delta / before) * 100.0)


def print_summary(title: str, report: Dict[str, Any]) -> None:
    print(f"{title}: {report['root']}")
    print(
        "  sessions=%d steps=%d tools/step=%.2f KB/step=%.2f steps/session=%.2f "
        "tokens_in=%d scope_changes/step=%.3f"
        % (
            report["sessions"],
            report["steps"],
            report["avg_tools_per_step"],
            report["avg_kb_per_step"],
            report["avg_steps_per_session"],
            report["tokens_in"],
            report["scope_changes_per_step"],
        )
    )
    for row in report["scenarios"]:
        print(
            "  %-24s steps=%-3d tools/step=%-5.2f KB/step=%-5.2f "
            "calls=%-3d tokens_in=%-7d auto_promote=%d search=%d load=%d"
            % (
                row["session"],
                row["steps"],
                row["tools_per_step"],
                row["kb_per_step"],
                row["tool_calls"],
                row["tokens_in"],
                row["auto_promote"],
                row["search"],
                row["load"],
            )
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?", help="transcript file or directory")
    parser.add_argument("--before")
    parser.add_argument("--after")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    if not args.before and not args.root:
        parser.error("provide TRANSCRIPTS_DIR or --before/--after")
    reports: Dict[str, Any] = {}
    if args.before:
        reports["before"] = collect(Path(args.before))
    if args.after:
        reports["after"] = collect(Path(args.after))
    if args.root:
        reports["current"] = collect(Path(args.root))
    if args.json:
        print(json.dumps(reports, ensure_ascii=False, indent=2))
        return 0
    for key in ("before", "current", "after"):
        if key in reports:
            print_summary(key, reports[key])
    if "before" in reports and "after" in reports:
        before, after = reports["before"], reports["after"]
        print("delta:")
        for field in (
            "avg_tools_per_step",
            "avg_kb_per_step",
            "avg_steps_per_session",
            "tokens_in",
        ):
            delta = after[field] - before[field]
            print(f"  {field}: {delta:+.2f} ({pct(delta, before[field])})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
