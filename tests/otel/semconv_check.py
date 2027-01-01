#!/usr/bin/env python3
"""Lightweight GenAI semconv conformance gate (v0.1.0 + safe main).

Validates a JSON array of HarnessOS spans against the subset of the
open-telemetry/semantic-conventions-genai v0.1.0 contract that HarnessOS
implements, plus the accepted `[M]` (safe-main) attributes. It is intentionally
self-contained (no network) so it can run in CI without a full OS boot.

Usage:
    python3 tests/otel/semconv_check.py tests/otel/fixtures/sample_spans.json
"""
import json
import sys

FORBIDDEN = ["gen_ai.system"]
BOOLEAN_NEVER_FALSE = [
    "gen_ai.request.stream",
    "gen_ai.conversation.compacted",
    "gen_ai.agent.invocation.root",
    "gen_ai.response.cached",
]
REQUIRED = {
    "invoke_agent": ["gen_ai.operation.name", "gen_ai.conversation.id"],
    "chat": [
        "gen_ai.operation.name",
        "gen_ai.provider.name",
        "gen_ai.request.model",
    ],
    "execute_tool": ["gen_ai.operation.name", "gen_ai.tool.name"],
    "embeddings": [
        "gen_ai.operation.name",
        "gen_ai.provider.name",
        "gen_ai.request.model",
    ],
}


def fail(message):
    print(f"semconv_check: FAIL: {message}", file=sys.stderr)
    sys.exit(1)


def main(path):
    with open(path, encoding="utf-8") as handle:
        spans = json.load(handle)
    if not isinstance(spans, list):
        fail("payload must be a JSON array of spans")

    roots = []
    for span in spans:
        attrs = span.get("attributes", {})
        for key in FORBIDDEN:
            if key in attrs:
                fail(f"span {span.get('name')!r} carries forbidden {key!r}")
        for key in BOOLEAN_NEVER_FALSE:
            if key in attrs and attrs[key] is not True:
                fail(f"span {span.get('name')!r}: {key!r} must be true/unset, got {attrs[key]!r}")

        name = span.get("name", "")
        if name.startswith("invoke_agent"):
            op = attrs.get("gen_ai.operation.name")
            if op == "invoke_agent":
                for required in REQUIRED["invoke_agent"]:
                    if required not in attrs:
                        fail(f"invoke_agent span {name!r} missing {required!r}")
                if span.get("parent_span_id") is None:
                    roots.append(span)
        elif name.startswith("chat "):
            op = attrs.get("gen_ai.operation.name")
            if op == "chat":
                for required in REQUIRED["chat"]:
                    if required not in attrs:
                        fail(f"chat span {name!r} missing {required!r}")
        elif name.startswith("execute_tool "):
            op = attrs.get("gen_ai.operation.name")
            if op == "execute_tool":
                for required in REQUIRED["execute_tool"]:
                    if required not in attrs:
                        fail(f"execute_tool span {name!r} missing {required!r}")
        elif name.startswith("embeddings "):
            op = attrs.get("gen_ai.operation.name")
            if op == "embeddings":
                for required in REQUIRED["embeddings"]:
                    if required not in attrs:
                        fail(f"embeddings span {name!r} missing {required!r}")

    # A root invoke_agent must be marked with the positive root flag.
    for span in roots:
        if span.get("attributes", {}).get("gen_ai.agent.invocation.root") is not True:
            fail(f"root invoke_agent span {span.get('name')!r} missing invocation.root=true")

    print(f"semconv_check: PASS ({len(spans)} spans, {len(roots)} root invoke_agent)")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    main(sys.argv[1])
