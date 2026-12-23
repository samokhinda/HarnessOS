#!/usr/bin/env python3
"""Validate HarnessOS configuration (harness.toml) and tool manifests.

Works on Python 3.9+ (tomli) and 3.11+ (tomllib). When the ``jsonschema``
package is installed the files are additionally checked against
``schemas/*.json``. The built-in checks are the source of truth for CI and
produce actionable messages.

Exit codes: 0 = valid, 1 = validation errors, 2 = usage/environment error.
"""

from __future__ import annotations

import argparse
import copy
import json
import re
import sys
from pathlib import Path
from typing import Any, Dict, List, Optional

REPO_ROOT = Path(__file__).resolve().parents[1]
HARNESS_SCHEMA = REPO_ROOT / "schemas" / "harness.schema.json"
TOOL_SCHEMA = REPO_ROOT / "schemas" / "tool.schema.json"

try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11
    try:
        import tomli as tomllib  # type: ignore[no-redef]
    except ModuleNotFoundError:
        print("error: Python 3.11+ or 'pip install tomli' is required", file=sys.stderr)
        raise SystemExit(2)

AUTONOMY = {"L0", "L1", "L2", "L3", "L4"}
CONTEXT_POLICIES = {"truncate", "truncate+summarize"}
HOSTNAME_RE = re.compile(r"^[a-z0-9][a-z0-9-]{0,62}$")
TOOL_NAME_RE = re.compile(r"^[a-z][a-z0-9_-]*(\.[a-z][a-z0-9_-]*)*$")
# [tools] entries additionally accept the global wildcard and namespace wildcard.
TOOL_ENTRY_RE = re.compile(r"^(?:\*|[a-z][a-z0-9_-]*(?:\.[a-z][a-z0-9_-]*)*(?:\.\*)?)$")
SEMVER_RE = re.compile(r"^\d+\.\d+\.\d+$")
NET_RE = re.compile(r"^[a-z0-9.*-]+(:[0-9]{1,5})?$")


class Problems:
    """Collects errors and warnings for one file."""

    def __init__(self, label: str) -> None:
        self.label = label
        self.errors: List[str] = []
        self.warnings: List[str] = []

    def err(self, where: str, message: str) -> None:
        self.errors.append("%s: %s" % (where, message))

    def warn(self, where: str, message: str) -> None:
        self.warnings.append("%s: %s" % (where, message))

    def ok(self) -> bool:
        return not self.errors


def _table(
    p: Problems, parent: Dict[str, Any], key: str, where: str
) -> Dict[str, Any]:
    value = parent.get(key)
    if value is None:
        p.err(where, "missing required table [%s]" % key)
        return {}
    if not isinstance(value, dict):
        p.err(where, "'%s' must be a table" % key)
        return {}
    return value


def _string(
    p: Problems,
    table: Dict[str, Any],
    key: str,
    where: str,
    pattern: Optional[re.Pattern] = None,
    min_len: int = 1,
    max_len: Optional[int] = None,
    required: bool = True,
) -> Optional[str]:
    if key not in table:
        if required:
            p.err(where, "missing key '%s'" % key)
        return None
    value = table[key]
    if not isinstance(value, str):
        p.err("%s.%s" % (where, key), "must be a string")
        return None
    if len(value) < min_len:
        p.err("%s.%s" % (where, key), "must be at least %d characters" % min_len)
        return None
    if max_len is not None and len(value) > max_len:
        p.err("%s.%s" % (where, key), "must be at most %d characters" % max_len)
    if pattern is not None and not pattern.match(value):
        p.err("%s.%s" % (where, key), "invalid format: %r" % value)
    return value


def _integer(
    p: Problems,
    table: Dict[str, Any],
    key: str,
    where: str,
    minimum: Optional[int] = None,
    maximum: Optional[int] = None,
) -> Optional[int]:
    if key not in table:
        p.err(where, "missing key '%s'" % key)
        return None
    value = table[key]
    if isinstance(value, bool) or not isinstance(value, int):
        p.err("%s.%s" % (where, key), "must be an integer")
        return None
    if minimum is not None and value < minimum:
        p.err("%s.%s" % (where, key), "must be >= %d" % minimum)
    if maximum is not None and value > maximum:
        p.err("%s.%s" % (where, key), "must be <= %d" % maximum)
    return value


def _string_list(
    p: Problems,
    table: Dict[str, Any],
    key: str,
    where: str,
    pattern: Optional[re.Pattern] = None,
    required: bool = True,
    min_items: int = 0,
) -> List[str]:
    if key not in table:
        if required:
            p.err(where, "missing key '%s'" % key)
        return []
    value = table[key]
    if not isinstance(value, list):
        p.err("%s.%s" % (where, key), "must be an array")
        return []
    if len(value) < min_items:
        p.err("%s.%s" % (where, key), "must contain at least %d item(s)" % min_items)
    result: List[str] = []
    for index, item in enumerate(value):
        if not isinstance(item, str):
            p.err("%s.%s[%d]" % (where, key, index), "must be a string")
            continue
        if pattern is not None and not pattern.match(item):
            p.err("%s.%s[%d]" % (where, key, index), "invalid format: %r" % item)
        result.append(item)
    if len(set(result)) != len(result):
        p.err("%s.%s" % (where, key), "must not contain duplicates")
    return result


def validate_harness(config: Dict[str, Any], p: Problems) -> None:
    """Structural validation of harness.toml."""

    if not isinstance(config, dict):
        p.err("harness.toml", "top level must be a table")
        return

    system = _table(p, config, "system", "system")
    _string(p, system, "hostname", "system", HOSTNAME_RE)
    autonomy = _string(p, system, "autonomy", "system")
    if autonomy is not None and autonomy not in AUTONOMY:
        p.err("system.autonomy", "must be one of %s" % sorted(AUTONOMY))
    _string(p, system, "console", "system", required=False)
    if "watchdog_s" in system:
        _integer(p, system, "watchdog_s", "system", 0, 86400)

    model = _table(p, config, "model", "model")
    _string(p, model, "name", "model", min_len=1, max_len=64)
    path = _string(p, model, "path", "model")
    if path is not None and not path.startswith("/"):
        p.err("model.path", "must be an absolute path")
    if path is not None and not path.endswith(".gguf"):
        p.err("model.path", "must point to a .gguf file")
    _integer(p, model, "ctx", "model", 128, 1048576)
    _integer(p, model, "threads", "model", 1, 256)
    socket = _string(p, model, "socket", "model")
    if socket is not None and not socket.startswith("/run/harness/"):
        p.err("model.socket", "must live under /run/harness/")
    _integer(p, model, "mem_budget_mb", "model", 256, 262144)

    agent = _table(p, config, "agent", "agent")
    _integer(p, agent, "max_steps", "agent", 1, 1000)
    _integer(p, agent, "max_tool_calls", "agent", 1, 1000)
    _integer(p, agent, "session_ttl_s", "agent", 60)
    context_policy = _string(p, agent, "context_policy", "agent")
    if context_policy is not None and context_policy not in CONTEXT_POLICIES:
        p.err("agent.context_policy", "must be one of %s" % sorted(CONTEXT_POLICIES))

    memory = config.get("memory")
    if memory is not None:
        if not isinstance(memory, dict):
            p.err("memory", "must be a table")
        else:
            for key in ("enabled", "team_enabled", "compaction_enabled"):
                if key in memory and not isinstance(memory[key], bool):
                    p.err("memory.%s" % key, "must be boolean")
            for key in ("l1_tokens", "l2_tokens", "recall_top_k"):
                if key in memory:
                    _integer(p, memory, key, "memory", 1, 4194304)
            if "artifact_inline_bytes" in memory:
                _integer(p, memory, "artifact_inline_bytes", "memory", 0, 1048576)
            for key, minimum, maximum in (
                ("embedding_ctx", 64, 8192),
                ("embedding_threads", 1, 64),
                ("embedding_mem_mb", 128, 8192),
                ("compaction_pressure_percent", 10, 95),
                ("compaction_retain_percent", 0, 80),
                ("compaction_reserve_tokens", 0, 1048576),
                ("context_window_tokens", 0, 4194304),
                ("tool_result_threshold_chars", 1, 1048576),
                ("tool_result_head_chars", 0, 1048576),
                ("tool_result_tail_chars", 0, 1048576),
            ):
                if key in memory:
                    _integer(p, memory, key, "memory", minimum, maximum)
            _string(p, memory, "embedding_path", "memory", required=False)
            _string(p, memory, "embedding_url", "memory", required=False)
            mode = _string(p, memory, "mode", "memory", required=False)
            if mode is not None and mode not in {"full-replay", "window"}:
                p.err("memory.mode", "must be one of ['full-replay', 'window']")
            eviction = _string(p, memory, "eviction", "memory", required=False)
            if eviction is not None and eviction not in {"lru", "lru+score", "none"}:
                p.err("memory.eviction", "must be one of ['lru', 'lru+score', 'none']")
            embedding = _string(p, memory, "embedding", "memory", required=False)
            if embedding is not None and embedding not in {"local", "chat-model", "none"}:
                p.err("memory.embedding", "must be one of ['local', 'chat-model', 'none']")

    budget_root = _table(p, config, "budget", "budget")
    budget = _table(p, budget_root, "default", "budget")
    for key in ("tokens_in", "tokens_out", "wall_ms", "cpu_ms", "tool_calls"):
        _integer(p, budget, key, "budget.default", 1)

    tools = _table(p, config, "tools", "tools")
    enabled = _string_list(
        p, tools, "enabled", "tools", TOOL_ENTRY_RE, min_items=1
    )
    approvals = _string_list(
        p, tools, "require_approval", "tools", TOOL_ENTRY_RE, required=False
    )
    _string_list(p, tools, "pinned", "tools", TOOL_ENTRY_RE, required=False)
    if "max_on_demand" in tools:
        _integer(p, tools, "max_on_demand", "tools", 0, 64)
    if "scope_budget_bytes" in tools:
        _integer(p, tools, "scope_budget_bytes", "tools", 512, 1048576)
    for name in approvals:
        covered = any(
            entry == "*"
            or entry == name
            or (entry == "mcp.*" and name.startswith("mcp."))
            or (entry.endswith(".*") and name.startswith(entry[:-1]))
            for entry in enabled
        )
        if not covered:
            p.warn(
                "tools.require_approval",
                "'%s' asks for approval but is not enabled" % name,
            )

    policies = _table(p, config, "policies", "policies")
    _string_list(p, policies, "deny_paths", "policies", required=False)
    for index, path in enumerate(policies.get("deny_paths", []) or []):
        if isinstance(path, str) and not path.startswith("/"):
            p.err("policies.deny_paths[%d]" % index, "must be absolute")
    _string_list(p, policies, "allow_net", "policies", NET_RE, required=False)


def validate_tool(manifest: Dict[str, Any], p: Problems, label: str) -> None:
    """Structural validation of tool.toml."""

    if not isinstance(manifest, dict):
        p.err(label, "top level must be a table")
        return

    _string(p, manifest, "name", "tool", TOOL_NAME_RE)
    version = _string(p, manifest, "version", "tool")
    if version is not None and not SEMVER_RE.match(version):
        p.err("tool.version", "must be semver (e.g. 0.1.0)")
    _string(p, manifest, "description", "tool", min_len=8, max_len=200)
    exe = _string(p, manifest, "exec", "tool")
    if exe is not None and not exe.startswith("/"):
        p.err("tool.exec", "must be an absolute path")
    transport = _string(p, manifest, "transport", "tool")
    if transport is not None and transport not in {"stdio", "unix", "mcp"}:
        p.err("tool.transport", "must be 'stdio', 'unix' or 'mcp'")
    if transport == "mcp":
        tool_name = manifest.get("name")
        if isinstance(tool_name, str) and "." in tool_name:
            p.err(
                "tool.name",
                "MCP server names must not contain dots (tools are mcp.<server>.<tool>)",
            )
    socket = _string(p, manifest, "socket", "tool", required=False)
    if transport == "unix" and socket is None:
        p.err("tool.socket", "required when transport = 'unix'")
    if socket is not None and not socket.startswith("/run/harness/tools/"):
        p.err("tool.socket", "must live under /run/harness/tools/")
    schema_path = _string(p, manifest, "schema", "tool", required=False)
    if schema_path is not None and not schema_path.startswith("/"):
        p.err("tool.schema", "must be an absolute path")

    permissions = _table(p, manifest, "permissions", "tool")
    for key in ("read", "write"):
        values = _string_list(p, permissions, key, "tool.permissions", required=True)
        for index, value in enumerate(values):
            if not value.startswith("/"):
                p.err(
                    "tool.permissions.%s[%d]" % (key, index),
                    "must be an absolute path",
                )
    if "net" not in permissions:
        p.err("tool.permissions", "missing key 'net'")
    elif not isinstance(permissions["net"], bool):
        p.err("tool.permissions.net", "must be a boolean")

    limits = _table(p, manifest, "limits", "tool")
    _integer(p, limits, "mem_mb", "tool.limits", 8, 32768)
    _integer(p, limits, "cpu_ms", "tool.limits", 100, 3600000)
    _integer(p, limits, "pids", "tool.limits", 1, 1024)
    _integer(p, limits, "fsize_mb", "tool.limits", 1, 65536)


def _maybe_jsonschema(instance: Any, schema_path: Path, label: str, p: Problems) -> bool:
    """Run JSON Schema validation when the library is available."""

    try:
        import jsonschema  # type: ignore[import-not-found]
    except ModuleNotFoundError:
        return False
    if not schema_path.is_file():
        p.err(label, "schema file not found: %s" % schema_path)
        return True
    try:
        schema = json.loads(schema_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        p.err(label, "schema is not valid JSON: %s" % exc)
        return True
    try:
        jsonschema.validate(instance=instance, schema=schema)
    except jsonschema.ValidationError as exc:
        p.err(label, "schema validation failed: %s" % exc.message)
    return True


def _load_toml(path: Path) -> Dict[str, Any]:
    with path.open("rb") as handle:
        return tomllib.load(handle)


def run_self_test() -> int:
    """Prove that the checks catch representative mistakes."""

    harness_path = REPO_ROOT / "harness.toml"
    tool_path = REPO_ROOT / "tools" / "example-fs-read" / "tool.toml"
    if not harness_path.is_file() or not tool_path.is_file():
        print("self-test: missing %s or %s" % (harness_path, tool_path), file=sys.stderr)
        return 2

    base = _load_toml(harness_path)
    base_tool = _load_toml(tool_path)

    p = Problems("harness.toml")
    validate_harness(base, p)
    if not p.ok():
        print("self-test: baseline harness.toml is invalid: %s" % p.errors, file=sys.stderr)
        return 1

    cases = []

    def add_harness_case(name: str, mutate) -> None:
        config = copy.deepcopy(base)
        mutate(config)
        problems = Problems("harness.toml")
        validate_harness(config, problems)
        cases.append((name, bool(problems.errors)))

    def add_tool_case(name: str, mutate) -> None:
        manifest = copy.deepcopy(base_tool)
        mutate(manifest)
        problems = Problems("tool.toml")
        validate_tool(manifest, problems, "tool.toml")
        cases.append((name, bool(problems.errors)))

    add_harness_case("autonomy L9", lambda c: c["system"].__setitem__("autonomy", "L9"))
    add_harness_case("relative model path", lambda c: c["model"].__setitem__("path", "model.gguf"))
    add_harness_case("empty enabled tools", lambda c: c["tools"].__setitem__("enabled", []))
    add_harness_case("negative tools.max_on_demand", lambda c: c["tools"].__setitem__("max_on_demand", -1))
    add_harness_case("pinned bad name", lambda c: c["tools"].__setitem__("pinned", ["1bad"]))
    add_harness_case("ctx too small", lambda c: c["model"].__setitem__("ctx", 8))
    add_harness_case("bad socket prefix", lambda c: c["model"].__setitem__("socket", "/tmp/llm.sock"))
    add_harness_case("negative budget", lambda c: c["budget"]["default"].__setitem__("wall_ms", 0))

    add_tool_case("uppercase tool name", lambda m: m.__setitem__("name", "FS.Read"))
    add_tool_case("relative exec", lambda m: m.__setitem__("exec", "fs-read"))
    add_tool_case("net as string", lambda m: m["permissions"].__setitem__("net", "api.example.com"))
    add_tool_case("zero memory limit", lambda m: m["limits"].__setitem__("mem_mb", 0))
    add_tool_case("unix without socket", lambda m: m.__setitem__("transport", "unix"))
    add_tool_case(
        "MCP server name with dot",
        lambda m: (m.__setitem__("transport", "mcp"), m.__setitem__("name", "mcp.echo")),
    )

    failed = [name for name, caught in cases if not caught]
    if failed:
        print("self-test FAILED: checks missed: %s" % ", ".join(failed), file=sys.stderr)
        return 1
    print("self-test OK: %d negative cases caught" % len(cases))
    return 0


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="*", help="files to validate (default: repo config and tools)")
    parser.add_argument("--repo", default=str(REPO_ROOT), help="repository root")
    parser.add_argument("--strict", action="store_true", help="treat warnings as errors")
    parser.add_argument("--self-test", action="store_true", help="run built-in negative tests")
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    repo = Path(args.repo)
    if args.paths:
        paths = [Path(item) for item in args.paths]
    else:
        paths = []
        if (repo / "harness.toml").is_file():
            paths.append(repo / "harness.toml")
        paths.extend(sorted((repo / "tools").glob("*/tool.toml")))

    if not paths:
        print("error: nothing to validate", file=sys.stderr)
        return 2

    total_errors = 0
    total_warnings = 0

    for path in paths:
        label = str(path)
        p = Problems(label)
        if not path.is_file():
            p.err(label, "file not found")
        else:
            try:
                data = _load_toml(path)
            except Exception as exc:  # noqa: BLE001 - CLI boundary
                p.err(label, "cannot parse TOML: %s" % exc)
                data = None
            if data is not None:
                if path.name == "harness.toml":
                    validate_harness(data, p)
                    _maybe_jsonschema(data, HARNESS_SCHEMA, label, p)
                elif path.name == "tool.toml":
                    validate_tool(data, p, label)
                    _maybe_jsonschema(data, TOOL_SCHEMA, label, p)
                else:
                    p.err(label, "unknown file type (expected harness.toml or tool.toml)")

        if args.strict:
            p.errors.extend(p.warnings)
            p.warnings = []

        if p.errors:
            for message in p.errors:
                print("ERROR %s" % message, file=sys.stderr)
        if p.warnings:
            for message in p.warnings:
                print("WARN  %s" % message, file=sys.stderr)
        if p.ok() and not p.warnings:
            print("OK    %s" % label)
        elif p.ok():
            print("OK    %s (%d warning(s))" % (label, len(p.warnings)))

        total_errors += len(p.errors)
        total_warnings += len(p.warnings)

    if total_errors:
        print(
            "\nFAILED: %d error(s), %d warning(s)" % (total_errors, total_warnings),
            file=sys.stderr,
        )
        return 1
    print("\nPASSED: %d file(s), %d warning(s)" % (len(paths), total_warnings))
    return 0


if __name__ == "__main__":
    sys.exit(main())
