#!/usr/bin/env python3
"""Serve the embedded harnessui HTML with a deterministic status fixture."""
import argparse
import json
import time
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HTML = Path("tests/ui/index.html")
STATUS = Path("tests/ui/status.json")
WEB = Path("crates/harnessui/web")
DEMO_SESSIONS = False
DEMO_APPS = False
DEMO_NOW_MS = 0
SPAWNED = set()
STOPPED = set()
AGENT_MODELS = {}
SESSION_MODELS = {}
SESSION_COUNTER = 0
UI_APPROVAL_PENDING = set()
UI_APPROVAL_DECIDED = {}
BOOT_READY_AFTER = 0.0
SERVER_START = 0.0
AUTH_TOKEN = ""
SESSION_GOALS = {}
SESSION_OPTIONS = {}
CANCEL_FLAGS = set()
PACKAGES = [
    {"kind": "tool", "name": "calc", "version": "1.0.0", "installed": True, "valid": True,
     "digest": "sha256:" + "c" * 64, "key_id": "tool"},
    {"kind": "runtime", "name": "python", "version": "3.12.0", "installed": False, "valid": True,
     "digest": "sha256:" + "d" * 64, "key_id": "runtime"},
]
TRUST_STATUS = {
    "agent": {"key_id": "agent", "status": "active", "revoked": False},
    "tool": {"key_id": "tool", "status": "active", "revoked": False},
    "runtime": {"key_id": "runtime", "status": "active", "revoked": False},
}
SCHEDULES = [
    {"id": "daily", "name": "daily", "prompt": "Проверь систему", "every_s": 3600,
     "active": True, "next_ms": int(time.time() * 1000) + 3600000,
     "last_ms": int(time.time() * 1000) - 60000, "last_result": "ok"},
]
SERVICES = [
    {"name": "notes-web", "agent": "a-notes", "state": "running", "port": 8091,
     "url": "http://127.0.0.1:8091", "log_name": "harnessui.log"},
]
AGENT_NETWORK = {}
AGENT_SKILLS = {}
AGENT_POLICIES = {}
USER_SKILLS = {}
AVAILABLE_SKILLS = [
    {"name": "harnessos-basics", "description": "How to inspect and edit files safely."},
    {"name": "harnessos-app-manager", "description": "Build and install application agents."},
    {"name": "harnessos-developer", "description": "Build, sign and install runtime/tool packages."},
]


def _demo_status():
    status = json.loads(STATUS.read_text())
    if DEMO_APPS:
        status.setdefault("catalog", {})["manifests"] = [
            {"id": "a-ui-demo", "name": "ui-demo", "has_ui": True,
             "ui_protocol": "a2ui/1.0", "running": True, "exposure": "none",
             "icon": {"type": "svg", "value": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><rect x=\"3\" y=\"3\" width=\"18\" height=\"18\" rx=\"4\" fill=\"#f2b45e\"/></svg>"}},
            {"id": "a-mcp-demo", "name": "mcp-demo", "has_ui": True,
             "ui_protocol": "mcp-app/1", "running": True, "exposure": "none"},
            {"id": "a-app-manager", "name": "app-manager", "has_ui": False,
             "running": True, "exposure": "user", "lifecycle": "persistent",
             "origin": "package", "trust": "T2", "default": False},
            {"id": "a-xlsx-worker", "name": "xlsx-worker", "has_ui": False,
             "running": False, "exposure": "none", "lifecycle": "ephemeral"},
        ]
    manifests = status.setdefault("catalog", {}).setdefault("manifests", [])
    by_id = {item.get("id"): item for item in manifests if isinstance(item, dict)}
    agents = status.setdefault("harness", {}).setdefault("agents", [])
    for agent_id in sorted(SPAWNED):
        manifest = by_id.get(agent_id)
        if manifest is None:
            manifest = {"id": agent_id, "name": agent_id, "has_ui": False,
                        "running": True, "exposure": "none"}
            manifests.append(manifest)
            by_id[agent_id] = manifest
        manifest["running"] = True
        if not any(((rec or {}).get("acb") or {}).get("id") == agent_id for rec in agents):
            agents.append({"acb": {
                "id": agent_id, "kind": "app", "trust": "T2", "state": "running",
                "pid": 999, "cgroup_id": None, "generation": 1,
                "model": {"profile": "local", "max_tokens": 8192}, "parent": None,
            }})
    if STOPPED:
        for manifest in manifests:
            if manifest.get("id") in STOPPED:
                manifest["running"] = False
        status["harness"]["agents"] = [
            rec for rec in agents
            if ((rec or {}).get("acb") or {}).get("id") not in STOPPED
        ]
    for profile in status.get("models", {}).get("profiles", []) or []:
        if not isinstance(profile, dict):
            continue
        name = profile.get("name")
        if name == "deepseek":
            profile["supports_effort"] = True
            profile["context_window"] = 128000
            profile["options"] = {"effort_levels": ["low", "medium", "high"]}
        elif name == "local":
            profile["supports_effort"] = False
            profile["context_window"] = 8192
        else:
            profile["supports_effort"] = False
            profile["context_window"] = 4096
    status["harness"]["model_resolutions"] = status.get("harness", {}).get("model_resolutions", [])
    resolutions = status["harness"]["model_resolutions"]
    profile_names = [p.get("name") for p in (status.get("models", {}).get("profiles") or [])]
    for agent_id, profile in AGENT_MODELS.items():
        entry = next((item for item in resolutions if item.get("agent") == agent_id), None)
        if entry is None:
            entry = {"agent": agent_id, "data_egress": False, "thinking": None}
            resolutions.append(entry)
        entry["profile"] = profile
        entry["default_profile"] = profile
        entry["source"] = "agent_default"
        entry["allowed_profiles"] = profile_names
    for item in resolutions:
        item.setdefault("default_profile", item.get("profile"))
        item.setdefault("source", "agent_default")
        if "allowed_profiles" not in item:
            item["allowed_profiles"] = profile_names
    if BOOT_READY_AFTER and (time.monotonic() - SERVER_START) < BOOT_READY_AFTER:
        llm = status.setdefault("harness", {}).setdefault("llm", {})
        llm["ready"] = False
        llm["sample"] = None
        llm["last_error"] = None
    return status


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def _authorized(self):
        if not AUTH_TOKEN:
            return True
        token = None
        cookie = self.headers.get("Cookie", "")
        for part in cookie.split(";"):
            part = part.strip()
            if part.startswith("harnessui_token="):
                token = part.split("=", 1)[1]
        return token == AUTH_TOKEN or self.headers.get("X-HarnessUI-Token") == AUTH_TOKEN or self.headers.get("X-Harness-UI-Token") == AUTH_TOKEN

    def _json(self, status, payload, headers=None):
        data = json.dumps(payload, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        if self.path.startswith("/api/login"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            if not AUTH_TOKEN or body.get("token") == AUTH_TOKEN:
                self._json(200, {"ok": True}, {"Set-Cookie": "harnessui_token=" + AUTH_TOKEN + "; HttpOnly; SameSite=Strict; Path=/; Max-Age=86400"})
            else:
                self._json(401, {"code": "invalid_token", "message": "токен неверный или устарел",
                                 "hint": "возьмите токен в гостевой консоли: cat /run/harness/ui.token"})
            return
        if self.path.startswith("/api/logout"):
            self._json(200, {"ok": True}, {"Set-Cookie": "harnessui_token=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"})
            return
        if AUTH_TOKEN and not self.path.startswith("/api/healthz"):
            if not self._authorized():
                self._json(401, {"code": "unauthorized", "message": "требуется вход", "hint": "откройте / и введите токен"})
                return
        if self.path.startswith("/api/agents/spawn"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("manifest", ""))
            if agent_id:
                SPAWNED.add(agent_id)
                STOPPED.discard(agent_id)
            data = json.dumps({"ok": True, "manifest": agent_id}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agents/stop"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("id", ""))
            if agent_id:
                STOPPED.add(agent_id)
                SPAWNED.discard(agent_id)
            data = json.dumps({"ok": True, "id": agent_id}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/models/thinking"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            data = json.dumps({"ok": True, "thinking": bool(body.get("enabled"))}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agents/update"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            settings_body = body.get("settings") or {}
            profile = (settings_body.get("model") or {}).get("profile")
            if body.get("id") and profile:
                AGENT_MODELS[str(body["id"])] = profile
            data = json.dumps({"id": body.get("id", ""), "digest": "sha256:" + "b" * 64,
                               "restarted": True}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agents/model"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("id", ""))
            profile = body.get("profile") or None
            if agent_id and profile:
                AGENT_MODELS[agent_id] = profile
            data = json.dumps({"id": agent_id, "profile": profile, "source": "agent_default",
                               "restart_required": False}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/models/profile"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            data = json.dumps({"ok": True, "name": body.get("name", ""),
                               "key_updated": bool(body.get("api_key"))}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/models/local"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            fields = ("file", "ctx", "threads", "mem_mb", "batch_size", "ubatch_size",
                      "parallel", "threads_batch", "flash_attn", "load_mode", "seed",
                      "temperature", "top_p", "top_k", "repeat_penalty", "repeat_last_n",
                      "thinking")
            payload = {"ok": True}
            payload.update({field: body.get(field) for field in fields})
            data = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/models/add"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            data = json.dumps({"ok": True, "kind": body.get("kind", "profile"), "name": body.get("name", "")}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/shell"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            data = json.dumps({"output": "hello\n[exit code: 0]"}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/answer"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            data = json.dumps({"session": body.get("session"), "delivered": True}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/approvals/pending"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            session = (query.get("session") or [""])[0]
            pending = {}
            if session in UI_APPROVAL_PENDING:
                pending[session] = {
                    "session": session, "kind": "ui_action", "action": "approve_run",
                    "tool": "http.fetch", "state_digest": "a" * 64,
                    "question": "Выполнить действие 'approve_run' (http.fetch)?",
                }
            body = json.dumps(pending).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/approvals"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            session = str(body.get("session", ""))
            if session in UI_APPROVAL_PENDING:
                allow = bool(body.get("allow"))
                UI_APPROVAL_PENDING.discard(session)
                UI_APPROVAL_DECIDED[session] = allow
                data = json.dumps({"status": "action_result", "session": session, "action": "approve_run",
                    "result": {"status": "ok" if allow else "denied", "kind": "ui_action",
                               "action": "approve_run", "tool": "http.fetch",
                               "observation": "approved from card" if allow else "denied by user"}}).encode()
            elif "repeat" in session:
                data = json.dumps({"status": "approval_required", "session": "s-ui-approval-repeat",
                    "tool": "fs.write", "arguments": {"path": "/work/next.txt", "content": "next"},
                    "question": "tool 'fs.write' requires approval",
                    "state_digest": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}).encode()
            else:
                data = json.dumps({"status": "final", "answer": "approved" if body.get("allow") else "denied"}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agents/ui/validate"):
            length = int(self.headers.get("Content-Length", "0"))
            request = json.loads(self.rfile.read(length) or b"{}")
            valid = isinstance(request.get("ui"), dict) and request["ui"].get("protocol") == "a2ui/1.0"
            data = json.dumps({"valid": valid, **({} if valid else {"error": "unsupported ui"})}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agents/ui/tool"):
            length = int(self.headers.get("Content-Length", "0"))
            request = json.loads(self.rfile.read(length) or b"{}")
            tool = request.get("tool")
            if tool == "http.fetch":
                session = str(request.get("session") or "ui-a-mcp-demo")
                if session in UI_APPROVAL_PENDING:
                    result = {"status": "approval_required", "kind": "ui_action",
                              "session": session, "action": "mcp.tool.call", "tool": tool,
                              "target": "tool", "arguments": request.get("arguments", {}),
                              "context": {}, "question": "Выполнить mcp.tool.call (http.fetch)?",
                              "state_digest": "c" * 64}
                elif session in UI_APPROVAL_DECIDED:
                    allow = bool(UI_APPROVAL_DECIDED.get(session))
                    result = {"status": "ok" if allow else "denied", "kind": "ui_action",
                              "action": "mcp.tool.call", "tool": tool,
                              "observation": "approved from card" if allow else "denied by user"}
                else:
                    UI_APPROVAL_PENDING.add(session)
                    result = {"status": "approval_required", "kind": "ui_action",
                              "session": session, "action": "mcp.tool.call", "tool": tool,
                              "target": "tool", "arguments": request.get("arguments", {}),
                              "context": {}, "question": "Выполнить mcp.tool.call (http.fetch)?",
                              "state_digest": "c" * 64}
                data = json.dumps({"tool": tool, "result": result}).encode()
            else:
                data = json.dumps({"tool": tool, "result": {"status": "ok", "observation": "mcp hello"}}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agents/ui/action"):
            length = int(self.headers.get("Content-Length", "0"))
            request = json.loads(self.rfile.read(length) or b"{}")
            action = request.get("action", "")
            if action == "run":
                data = json.dumps({"action": action, "tool": "fs.read",
                    "result": {"status": "ok", "observation": "hello from tool"}}).encode()
                self.send_response(200)
            elif action == "approve_run":
                session = str(request.get("session") or "ui-a-ui-demo")
                UI_APPROVAL_PENDING.add(session)
                data = json.dumps({"action": action, "tool": "http.fetch",
                    "result": {"status": "approval_required", "kind": "ui_action",
                               "session": session, "action": action, "tool": "http.fetch",
                               "target": "tool", "arguments": request.get("context", {}),
                               "context": request.get("context", {}),
                               "question": "Выполнить действие 'approve_run' (http.fetch)?",
                               "state_digest": "a" * 64}}).encode()
                self.send_response(200)
            else:
                data = json.dumps({"error": "unknown ui action"}).encode()
                self.send_response(403)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/sessions/goal"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            session = str(body.get("session") or "ui-test")
            action = str(body.get("action") or "update")
            goal = SESSION_GOALS.get(session)
            if action == "clear":
                goal = None
            else:
                if goal is None:
                    goal = {"id": "goal-" + session, "objective": "", "status": "active", "phase": "active",
                            "kind": "task", "progress_done": 0, "progress_total": 0,
                            "updated_ms": int(time.time() * 1000)}
                if action == "pause":
                    goal["status"] = "paused"
                elif action == "resume":
                    goal["status"] = "active"
                elif action == "update":
                    for key in ("objective", "phase", "kind", "progress_done", "progress_total", "status"):
                        if key in body:
                            goal[key] = body[key]
                goal["updated_ms"] = int(time.time() * 1000)
            if goal is None:
                SESSION_GOALS.pop(session, None)
            else:
                SESSION_GOALS[session] = goal
            self._json(200, {"api_version": 1, "goal": goal})
            return
        if self.path.startswith("/api/sessions/options"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            session = str(body.get("session") or "ui-test")
            options = SESSION_OPTIONS.setdefault(session, {"effort": "", "team_enabled": False, "model": "local", "profile": "local"})
            for key in ("effort", "team_enabled", "model", "profile"):
                if key in body:
                    options[key] = body[key]
            self._json(200, {"api_version": 1, "options": options})
            return
        if self.path.startswith("/api/agui/cancel"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            session = str(body.get("session") or "")
            if session:
                CANCEL_FLAGS.add(session)
            self._json(200, {"api_version": 1, "cancelled": bool(session), "session": session})
            return
        if self.path.startswith("/api/packages/"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            action = self.path.split("/api/packages/", 1)[1].split("?", 1)[0]
            name = str(body.get("name") or "")
            item = next((p for p in PACKAGES if p.get("name") == name), None)
            if action == "verify":
                if not item:
                    self._json(404, {"code": "not_found", "message": "пакет не найден", "hint": "обновите список"})
                    return
                self._json(200, {"api_version": 1, "valid": bool(item.get("valid")), "name": name})
                return
            if action == "install":
                if not item:
                    item = {"kind": body.get("kind", "tool"), "name": name, "version": "1.0.0", "valid": True,
                            "digest": "sha256:" + "e" * 64, "key_id": body.get("kind", "tool")}
                    PACKAGES.append(item)
                item["installed"] = True
                self._json(200, {"api_version": 1, "result": "ok", "message": "установлено"})
                return
            if action == "remove":
                if item:
                    item["installed"] = False
                self._json(200, {"api_version": 1, "result": "ok", "message": "удалено"})
                return
            if action in ("update", "rollback"):
                if item:
                    item["installed"] = True
                self._json(200, {"api_version": 1, "result": "ok", "message": action})
                return
        if self.path.startswith("/api/schedules/"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            action = self.path.split("/api/schedules/", 1)[1].split("?", 1)[0]
            if action == "create":
                name = str(body.get("name") or "").strip()
                prompt = str(body.get("prompt") or "").strip()
                if not name or not prompt:
                    self._json(400, {"code": "invalid", "message": "нужно имя и запрос", "hint": "заполните поля"})
                    return
                SCHEDULES.append({"id": name, "name": name, "prompt": prompt,
                                  "every_s": int(body.get("every_s") or 3600), "active": bool(body.get("active", True)),
                                  "next_ms": int(time.time() * 1000) + int(body.get("every_s") or 3600) * 1000})
                self._json(200, {"api_version": 1, "result": "created", "name": name})
                return
            if action == "run-now":
                self._json(200, {"api_version": 1, "accepted": True})
                return
            name = str(body.get("name") or body.get("id") or "")
            item = next((s for s in SCHEDULES if s.get("name") == name or s.get("id") == name), None)
            if action == "toggle":
                if item:
                    item["active"] = bool(body.get("active"))
                self._json(200, {"api_version": 1, "result": "ok"})
                return
            if action == "remove":
                SCHEDULES[:] = [s for s in SCHEDULES if s is not item]
                self._json(200, {"api_version": 1, "result": "removed"})
                return
        if self.path.startswith("/api/services/"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            action = self.path.split("/api/services/", 1)[1].split("?", 1)[0]
            name = str(body.get("name") or "")
            item = next((s for s in SERVICES if s.get("name") == name), None)
            if item:
                if action == "stop": item["state"] = "stopped"
                if action == "start": item["state"] = "running"
                if action == "restart": item["state"] = "running"
            self._json(200, {"api_version": 1, "result": "ok", "name": name, "state": item.get("state") if item else "unknown"})
            return
        if self.path.startswith("/api/skills"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            name = str(body.get("name") or "").strip()
            if not name:
                self._json(400, {"code": "invalid_request", "message": "нужно имя", "hint": "укажите name"})
                return
            USER_SKILLS[name] = {"name": name, "description": str(body.get("description") or ""), "editable": True,
                                 "content": str(body.get("content") or "")}
            self._json(200, {"api_version": 1, "name": name, "editable": True})
            return
        if self.path.startswith("/api/agents/policy"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("id") or "")
            policy = body.get("policy")
            if not agent_id or not isinstance(policy, dict):
                self._json(400, {"code": "invalid_request", "message": "нужен id и policy", "hint": "передайте политику"})
                return
            AGENT_POLICIES[agent_id] = policy
            self._json(200, {"api_version": 1, "id": agent_id, "policy": policy})
            return
        if self.path.startswith("/api/agents/skills"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("id") or "")
            skills = body.get("skills")
            if not agent_id or not isinstance(skills, list):
                self._json(400, {"code": "invalid_request", "message": "нужен id и skills", "hint": "передайте список навыков или *"})
                return
            entries = [str(x).strip() for x in skills if str(x).strip()]
            if "*" in entries:
                entries = ["*"]
            AGENT_SKILLS[agent_id] = entries
            self._json(200, {"api_version": 1, "id": agent_id, "skills": entries,
                             "source": "override", "restarted": False, "restart_required": False})
            return
        if self.path.startswith("/api/agents/network"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("id") or "")
            network = body.get("network")
            if not agent_id or not isinstance(network, list):
                self._json(400, {"code": "invalid_request", "message": "нужен id и network", "hint": "передайте список host:port или *"})
                return
            entries = [str(x).strip() for x in network if str(x).strip()]
            if "*" in entries or "*:*" in entries:
                entries = ["*"]
            AGENT_NETWORK[agent_id] = entries
            self._json(200, {"api_version": 1, "id": agent_id, "network": entries,
                             "source": "override", "restarted": False, "restart_required": False})
            return
        if self.path.startswith("/api/access"):
            length = int(self.headers.get("Content-Length", "0"))
            request = json.loads(self.rfile.read(length) or b"{}")
            if request.get("access") == "full" and request.get("acknowledge") is not True:
                self._json(400, {"code": "ack_required", "message": "полный доступ требует подтверждения",
                                 "hint": "подтвердите риск в диалоге и повторите"})
                return
            self._json(200, {"api_version": 1, "access": request.get("access", "workspace")})
            return
        if self.path.startswith("/api/sessions/create"):
            global SESSION_COUNTER
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("agent") or "a-assistant")
            status = _demo_status()
            resolution = next((item for item in status["harness"].get("model_resolutions", [])
                               if item.get("agent") == agent_id), {})
            profile = (AGENT_MODELS.get(agent_id)
                       or resolution.get("default_profile") or resolution.get("profile")
                       or status.get("models", {}).get("active") or "local")
            SESSION_COUNTER += 1
            session = "s-mock-" + str(SESSION_COUNTER)
            SESSION_MODELS[session] = {"agent": agent_id, "profile": profile, "source": "agent_default"}
            data = json.dumps({"agent": agent_id, "session": session,
                               "profile": profile, "source": "agent_default"}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/sessions/model"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            agent_id = str(body.get("agent") or "a-assistant")
            session = str(body.get("session") or "")
            profile = str(body.get("profile") or "")
            SESSION_MODELS[session] = {"agent": agent_id, "profile": profile, "source": "user"}
            data = json.dumps({"agent": agent_id, "session": session,
                               "profile": profile, "source": "user"}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agui"):
            length = int(self.headers.get("Content-Length", "0"))
            request = json.loads(self.rfile.read(length) or b"{}")
            if "cancel-me" in str(request.get("message", "")).lower():
                session = str(request.get("session") or "ui-cancel")
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                frames = [
                    {"type": "RUN_STARTED", "threadId": session},
                    {"type": "STEP_STARTED", "step": 1},
                    {"type": "CUSTOM", "name": "harness.reasoning", "value": {"delta": "Жду остановки…"}},
                ]
                for event in frames:
                    self.wfile.write(("data: " + json.dumps(event, ensure_ascii=False) + "\n\n").encode())
                    self.wfile.flush()
                for _ in range(100):
                    if session in CANCEL_FLAGS:
                        break
                    time.sleep(0.05)
                CANCEL_FLAGS.discard(session)
                for event in ({"type": "CUSTOM", "name": "harness.cancelled", "value": {"session": session}},
                              {"type": "RUN_FINISHED", "result": {"answer": "", "steps": 1, "tokensIn": 0, "tokensOut": 0, "cancelled": True}}):
                    self.wfile.write(("data: " + json.dumps(event, ensure_ascii=False) + "\n\n").encode())
                    self.wfile.flush()
                return
            if "approval" in str(request.get("message", "")).lower():
                events = [
                    {"type": "RUN_STARTED", "threadId": "s-ui-approval"},
                    {"type": "CUSTOM", "name": "harness.approval.required", "value": {
                        "session": "s-ui-approval-repeat" if "repeat" in str(request.get("message", "")).lower() else "s-ui-approval", "tool": "fs.write",
                        "arguments": {"path": "/work/test.txt", "content": "hello"},
                        "question": "tool 'fs.write' requires approval",
                        "state_digest": "acc931d41190b3a248b02f2bedf50fd823467dca81c56bc88ee39afd47a7d766",
                    }},
                ]
            elif "question" in str(request.get("message", "")).lower():
                events = [
                    {"type": "RUN_STARTED", "threadId": "s-ui-question"},
                    {"type": "CUSTOM", "name": "harness.user.question", "value": {
                        "session": "s-ui-question",
                        "question": "Создавать файловый менеджер?",
                        "options": ["Да", "Нет"],
                    }},
                ]
            elif "reason" in str(request.get("message", "")).lower():
                events = [
                    {"type": "RUN_STARTED", "threadId": "ui-reasoning"},
                    {"type": "STEP_STARTED", "step": 1},
                    {"type": "CUSTOM", "name": "harness.reasoning", "value": {"delta": "Сначала разберу задачу."}},
                    {"type": "CUSTOM", "name": "harness.reasoning", "value": {"delta": "\n\nЗатем посчитаю бюджет и сроки.\n"}},
                    {"type": "TEXT_MESSAGE_CONTENT", "delta": "Готово: план ниже"},
                    {"type": "RUN_FINISHED", "result": {"answer": "Готово: план ниже", "steps": 1, "tokensIn": 120, "tokensOut": 30}},
                ]
            elif "markdown" in str(request.get("message", "")).lower():
                answer = ("MD-OK: **жирный** и `код`\n\n"
                          "- пункт 1\n- пункт 2\n\n"
                          "| A | B |\n|---|---|\n| 1 | 2 |\n\n"
                          "[ссылка](https://example.com)")
                events = [
                    {"type": "RUN_STARTED", "threadId": "ui-markdown"},
                    {"type": "STEP_STARTED", "step": 1},
                    {"type": "CUSTOM", "name": "harness.reasoning", "value": {"delta": "Проверю markdown."}},
                    {"type": "TOOL_CALL_START", "toolCallId": "md-1", "toolCallName": "fs.read"},
                    {"type": "TOOL_CALL_ARGS", "toolCallId": "md-1", "delta": "{\"path\":\"/work/ok.txt\"}"},
                    {"type": "TOOL_CALL_RESULT", "toolCallId": "md-1", "content": "ok", "isError": False},
                    {"type": "TEXT_MESSAGE_CONTENT", "delta": ""},
                    {"type": "TEXT_MESSAGE_CONTENT", "delta": "   "},
                    {"type": "TEXT_MESSAGE_CONTENT", "delta": answer},
                    {"type": "RUN_FINISHED", "result": {"answer": answer, "steps": 2, "tokensIn": 120, "tokensOut": 60}},
                ]
            else:
                events = [
                    {"type": "RUN_STARTED", "threadId": str(request.get("session") or "ui-test")},
                    {"type": "STEP_STARTED", "step": 1},
                    {"type": "TEXT_MESSAGE_CONTENT", "delta": "Привет"},
                    {"type": "RUN_FINISHED", "result": {"answer": "Привет", "steps": 1, "tokensIn": 12, "tokensOut": 3}},
                ]
            body = "".join("data: " + json.dumps(e, ensure_ascii=False) + "\n\n" for e in events).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        self.send_response(404)
        self.end_headers()

    def do_DELETE(self):
        if self.path.startswith("/api/skills"):
            length = int(self.headers.get("Content-Length", "0"))
            body = json.loads(self.rfile.read(length) or b"{}")
            name = str(body.get("name") or "").strip()
            if name in USER_SKILLS:
                USER_SKILLS.pop(name, None)
                self._json(200, {"api_version": 1, "name": name, "deleted": True})
            else:
                self._json(404, {"code": "not_found", "message": "навык не найден", "hint": "обновите список"})
            return
        self._json(404, {"code": "not_found", "message": "unknown route", "hint": "POST/GET only"})

    def do_GET(self):
        if AUTH_TOKEN and self.path.startswith("/api/") and not self.path.startswith("/api/healthz"):
            if not self._authorized():
                self._json(401, {"code": "unauthorized", "message": "требуется вход", "hint": "откройте / и введите токен"})
                return
        if self.path.startswith("/api/sessions/stats"):
            self._json(200, {"api_version": 1, "session": "ui-test", "profile": "local", "model": "qwen3-0.6b-local",
                             "turns": 1, "steps": 1,
                             "tokens": {"input": 120, "output": 30, "uncached_input": 100, "cache_read": 20, "cache_write": 0, "total": 150},
                             "speed": {"output_tokens": 30, "decode_ms": 1200, "tokens_per_second": 25},
                             "context": {"used_tokens": 150, "window_tokens": 8192, "percent": 1.83}})
            return
        if self.path.startswith("/api/sessions/goal"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            session = (query.get("session") or ["ui-test"])[0]
            self._json(200, {"api_version": 1, "goal": SESSION_GOALS.get(session)})
            return
        if self.path.startswith("/api/sessions/options"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            session = (query.get("session") or ["ui-test"])[0]
            options = SESSION_OPTIONS.get(session, {"effort": "", "team_enabled": False, "model": "local", "profile": "local"})
            self._json(200, {"api_version": 1, "options": options, **options})
            return
        if self.path.startswith("/api/packages"):
            self._json(200, {"api_version": 1, "packages": PACKAGES})
            return
        if self.path.startswith("/api/trust/status"):
            self._json(200, {"api_version": 1, "status": TRUST_STATUS, **TRUST_STATUS})
            return
        if self.path.startswith("/api/schedules"):
            self._json(200, {"api_version": 1, "schedules": SCHEDULES})
            return
        if self.path.startswith("/api/services/logs"):
            self._json(200, {"api_version": 1, "name": "notes-web", "lines": "mock service log line", "truncated": False})
            return
        if self.path.startswith("/api/services"):
            self._json(200, {"api_version": 1, "services": SERVICES, "app_services": SERVICES, "lifecycle": "read-only"})
            return
        if self.path.startswith("/api/audit/verify"):
            self._json(200, {"api_version": 1, "ok": True})
            return
        if self.path.startswith("/api/ssh"):
            self._json(200, {"api_version": 1, "sshd_state": "running",
                             "authorized_keys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMockUiKey example@host"],
                             "instruction": "SSH key is installed with --ssh-key-file."})
            return
        if self.path.startswith("/api/approvals/pending"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            session = (query.get("session") or [""])[0]
            pending = {}
            if session in UI_APPROVAL_PENDING:
                pending[session] = {
                    "session": session, "kind": "ui_action", "action": "approve_run",
                    "tool": "http.fetch", "state_digest": "a" * 64,
                    "question": "Выполнить действие 'approve_run' (http.fetch)?",
                }
            body = json.dumps(pending).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/api/catalog":
            payload = {
                "installed": [{
                    "id": "a-demo-app", "name": "demo-app", "version": "1.0.0",
                    "vendor": "local", "digest": "sha256:" + "a" * 64,
                    "origin": "local", "trust": "T3", "exposure": "none",
                    "lifecycle": "persistent", "goal": "Demo application",
                    "running": False, "default": False, "has_ui": True,
                    "ui_protocol": "a2ui/1.0",
                }],
                "packages": [{
                    "file": "demo-pkg.oci", "name": "demo-pkg", "version": "2.0.0",
                    "vendor": "harnessos", "digest": "sha256:" + "b" * 64,
                    "origin": "package", "trust": "T2", "exposure": "none",
                    "lifecycle": "persistent", "description": "Demo package",
                    "goal": "Demo package", "tools": ["fs.read"],
                    "paths": [{"path": "/work", "rights": {"read": True, "write": False, "execute": False}}],
                    "has_ui": True, "ui_protocol": "a2ui/1.0", "valid": True,
                    "installed": False, "installed_version": None,
                    "installed_digest": None, "update_available": False,
                    "bytes": 1234, "updated_ms": 0,
                }],
                "updates": [],
                "package_dir": "/var/lib/harness/packages",
                "trust_key": "/etc/harness/trust/agent.pub",
            }
            body = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/events"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            for seq in range(1, 100):
                payload = json.dumps(_demo_status(), separators=(",", ":"))
                self.wfile.write(f"id: {seq}\nevent: status\ndata: {payload}\n\n".encode())
                self.wfile.flush()
                time.sleep(1)
            return
        if self.path.startswith("/api/sessions/active"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            session = (query.get("session") or [""])[0]
            self._json(200, {"api_version": 1, "active": False, "session": session})
            return
        if self.path.startswith("/api/sessions/events"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            agent_id = (query.get("id") or ["a-assistant"])[0]
            session = (query.get("session") or [""])[0]
            events = [
                {"type": "user.message", "data": {"content": "What time is it in Moscow?"}},
                {"type": "assistant.message", "data": {"content": "It is 12:00 in Moscow."}},
            ]
            if session in UI_APPROVAL_DECIDED:
                allow = UI_APPROVAL_DECIDED[session]
                events.append({"type": "action.result", "data": {
                    "action": "approve_run",
                    "result": {"status": "ok" if allow else "denied", "kind": "ui_action",
                               "action": "approve_run", "tool": "http.fetch",
                               "observation": "approved from console" if allow else "denied by user"},
                }})
            body = json.dumps({"id": agent_id, "session": session, "events": events,
                               "truncated": False}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/sessions/model"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            agent_id = (query.get("id") or ["a-assistant"])[0]
            session = (query.get("session") or [""])[0]
            record = SESSION_MODELS.get(session)
            if record is None:
                status = _demo_status()
                resolution = next((item for item in status["harness"].get("model_resolutions", [])
                                   if item.get("agent") == agent_id), {})
                profile = (resolution.get("default_profile") or resolution.get("profile")
                           or status.get("models", {}).get("active") or "local")
                record = {"profile": profile, "source": "agent_default"}
            body = json.dumps({"agent": agent_id, "session": session,
                               "profile": record.get("profile"), "source": record.get("source")}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/sessions"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            agent_id = (query.get("id") or ["a-assistant"])[0]
            if DEMO_SESSIONS:
                now_ms = DEMO_NOW_MS or int(time.time() * 1000)
                sessions = {
                    "id": agent_id,
                    "sessions": [
                        {"session": "s-demo-3h", "events": 6,
                         "updated_ms": now_ms - 3 * 3600 * 1000,
                         "preview": "What time is it in Moscow?"},
                        {"session": "s-demo-30h", "events": 56,
                         "updated_ms": now_ms - 30 * 3600 * 1000,
                         "preview": "A very long prompt that must be clipped by the rail instead of wrapping"},
                    ],
                }
                body = json.dumps(sessions).encode()
            else:
                body = json.dumps({"id": agent_id, "sessions": []}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/trace"):
            body = b'{"spans":[]}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/logs/tail"):
            body = json.dumps({"name":"harnessd.log","lines":"harnessd: ready | services running | smoke ok","truncated":False}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/logs"):
            body = b'{"logs":[{"name":"harnessd.log","bytes":4096},{"name":"agentd.log","bytes":2048}]}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/audit"):
            body = b'{"ok":true,"events":0,"tail":[]}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/config"):
            body = b'{}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/agents/tools"):
            tools = {
                "tools": [
                    {"name": "fs.read", "group": "files", "enabled": True, "requires_approval": False},
                    {"name": "fs.write", "group": "files", "enabled": True, "requires_approval": True},
                    {"name": "bash", "group": "shell", "enabled": True, "requires_approval": True},
                    {"name": "pkg.install", "group": "packages", "enabled": True, "requires_approval": True},
                    {"name": "agent.define", "group": "agents", "enabled": True, "requires_approval": False},
                    {"name": "app.verify", "group": "apps", "enabled": True, "requires_approval": False},
                ]
            }
            body = json.dumps(tools).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/agents/mcp"):
            tools = {
                "servers": [
                    {
                        "name": "mcp-demo",
                        "tools": [
                            {"name": "mcp.mcp-demo.echo", "tool": "echo",
                             "description": "Echo text back", "requires_approval": True},
                            {"name": "mcp.mcp-demo.weather", "tool": "weather",
                             "description": "Demo weather by city", "requires_approval": True}
                        ],
                    }
                ]
            }
            body = json.dumps(tools).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/a2ui/catalog"):
            body = (Path("crates/agent-ui/catalog.json")).read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/ui/cap"):
            body = b'{"cap":"test-ui-cap"}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/ui/app/"):
            body = b'<!doctype html><html><body><h1>MCP app</h1><script>window.__rpc={};parent.postMessage({jsonrpc:"2.0",id:1,method:"ui/initialize",params:{}},"*");window.addEventListener("message",e=>{window.__rpc[e.data.id]=e.data;if(e.data.id===1){parent.postMessage({jsonrpc:"2.0",id:2,method:"tools/call",params:{name:"fs.read",arguments:{path:"/work/x"}}},"*")}})</script></body></html>'
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/api/catalog":
            payload = {
                "installed": [{
                    "id": "a-demo-app", "name": "demo-app", "version": "1.0.0",
                    "vendor": "local", "digest": "sha256:" + "a" * 64,
                    "origin": "local", "trust": "T3", "exposure": "none",
                    "lifecycle": "persistent", "goal": "Demo application",
                    "running": False, "default": False, "has_ui": True,
                    "ui_protocol": "a2ui/1.0",
                }],
                "packages": [{
                    "file": "demo-pkg.oci", "name": "demo-pkg", "version": "2.0.0",
                    "vendor": "harnessos", "digest": "sha256:" + "b" * 64,
                    "origin": "package", "trust": "T2", "exposure": "none",
                    "lifecycle": "persistent", "description": "Demo package",
                    "goal": "Demo package", "tools": ["fs.read"],
                    "paths": [{"path": "/work", "rights": {"read": True, "write": False, "execute": False}}],
                    "has_ui": True, "ui_protocol": "a2ui/1.0", "valid": True,
                    "installed": False, "installed_version": None,
                    "installed_digest": None, "update_available": False,
                    "bytes": 1234, "updated_ms": 0,
                }],
                "updates": [],
                "package_dir": "/var/lib/harness/packages",
                "trust_key": "/etc/harness/trust/agent.pub",
            }
            body = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/agents/settings"):
            query = self.path.split("?", 1)[1] if "?" in self.path else ""
            agent = dict(item.split("=", 1) for item in query.split("&") if "=" in item).get("id", "a-assistant")
            manifest = {
                "metadata": {"name": agent.removeprefix("a-"), "vendor": "local", "origin": "local", "digest": "sha256:" + "b" * 64},
                "spec": {
                    "goal": "Demo local agent", "exposure": "none", "lifecycle": "ephemeral",
                    "thinking": None, "model": {"profile": "local", "max_tokens": 8192},
                    "capabilities": [
                        {"type": "path", "path": "/work", "rights": {"read": True, "write": True, "execute": False}},
                        {"type": "tool", "name": "fs.read"}, {"type": "tool", "name": "http.fetch"}
                    ],
                    "resources": {"cpu_ms": 120000, "mem_mb": 512, "pids": 64, "tokens_in": 200000,
                                  "tokens_out": 20000, "wall_ms": 600000, "tool_calls": 50}
                }
            }
            if agent == "a-ui-demo":
                manifest["spec"]["window"] = {"chat": False, "sidebar": False}
                manifest["spec"]["ui"] = {
                    "protocol": "a2ui/1.0", "catalog": "harnessos/basic/v1",
                    "messages": [
                        {"version": "1.0", "createSurface": {"surfaceId": "main", "catalogId": "harnessos/basic/v1"}},
                        {"version": "1.0", "updateComponents": {"surfaceId": "main", "components": [
                            {"id": "root", "component": "Text", "text": "Demo blueprint"}
                        ]}},
                    ],
                    "blueprint": {
                        "version": 1, "window": {"chat": False, "sidebar": False},
                        "blocks": [{"id": "block1", "type": "heading", "text": "Demo blueprint"}],
                        "actions": {},
                    },
                }
            status = _demo_status()
            resolution = next((item for item in status["harness"].get("model_resolutions", [])
                               if item.get("agent") == agent), {})
            role_pinned = ["agent.define", "app.verify"] if agent == "a-app-manager" else []
            data = json.dumps({"id": agent, "editable": True, "tools_editable": True, "running": True,
                               "pinned": None, "role_pinned": role_pinned, "global_pinned": ["todo_write"],
                               "default_model": AGENT_MODELS.get(agent, resolution.get("default_profile") or resolution.get("profile")),
                               "available_models": [p.get("name") for p in status.get("models", {}).get("profiles", [])],
                               "manifest": manifest}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path.startswith("/api/agents/ui"):
            if "a-mcp-demo" in self.path:
                agent = "a-mcp-demo"
            elif "a-app-manager" in self.path:
                agent = "a-app-manager"
            else:
                agent = "a-ui-demo"
            if agent == "a-app-manager":
                widget_messages = [
                    {"version": "1.0", "deleteSurface": {"surfaceId": "main"}},
                    {"version": "1.0", "createSurface": {"surfaceId": "main",
                        "catalogId": "harnessos/basic/v1", "components": [
                            {"id": "root", "component": "Column", "children": ["card"]},
                            {"id": "card", "component": "Card", "child": "col"},
                            {"id": "col", "component": "Column",
                             "children": ["title", "table"]},
                            {"id": "title", "component": "Text",
                             "text": "Файловый менеджер · /work"},
                            {"id": "table", "component": "Table",
                             "columns": ["Файлы", "Папки"], "rows": [["5", "4"]]},
                        ]}},
                ]
                ui = {"protocol": "a2ui/1.0", "catalog": "harnessos/basic/v1",
                      "messages": widget_messages,
                      "widget_messages": widget_messages}
                body = json.dumps({"id": agent, "digest": "sha256:" + "b" * 64,
                    "name": "app-manager", "running": True, "ui": ui,
                    "ui_protocol": "a2ui/1.0", "asset_base": ""}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
                return
            if agent == "a-mcp-demo":
                ui = {"protocol": "mcp-app/1", "entry": "index.html",
                      "assets": {"index.html": "<html>MCP</html>"}}
                base = "/api/ui/app/" + "1" * 64
                protocol = "mcp-app/1"
            else:
                ui = {
                    "protocol": "a2ui/1.0", "catalog": "harnessos/basic/v1",
                    "messages": [
                        {"version": "1.0", "createSurface": {"surfaceId": "main", "catalogId": "harnessos/basic/v1"}},
                        {"version": "1.0", "updateComponents": {"surfaceId": "main", "components": [
                            {"id": "root", "component": "Column", "children": ["title", "note", "run"]},
                            {"id": "title", "component": "Text", "text": "Demo app", "variant": "h2"},
                            {"id": "note", "component": "Text", "text": "<img src=x onerror=alert(1)>"},
                            {"id": "run", "component": "Button", "child": "run_label",
                             "action": {"event": {"name": "run", "context": {"path": "/work/in.txt"}}}},
                            {"id": "run_label", "component": "Text", "text": "Run"},
                            {"id": "approve", "component": "Button", "child": "approve_label",
                             "action": {"event": {"name": "approve_run", "context": {"url": "https://example.test/data"}}}},
                            {"id": "approve_label", "component": "Text", "text": "Approve test"}
                        ]}},
                        {"version": "1.0", "updateDataModel": {"surfaceId": "main", "data": {}}}
                    ],
                    "actions": {"run": {"tool": "fs.read", "requires_approval": False},
                                "approve_run": {"tool": "http.fetch", "requires_approval": True}}
                }
                base = "/api/ui/app/" + "2" * 64
                protocol = "a2ui/1.0"
            body = json.dumps({"id": agent, "digest": "sha256:" + "a" * 64, "name": agent,
                "running": True, "ui": ui, "ui_protocol": protocol, "asset_base": base}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/api/skills"):
            rows = [{"name": "harnessos-basics", "description": "How to inspect and edit files safely.", "editable": False},
                    {"name": "harnessos-app-manager", "description": "Build and install application agents.", "editable": False}]
            rows.extend({"name": v["name"], "description": v["description"], "editable": True} for v in USER_SKILLS.values())
            self._json(200, {"api_version": 1, "skills": rows})
            return
        if self.path.startswith("/api/agents/policy"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            agent_id = (query.get("id") or [""])[0]
            default_policy = {"developer": False, "build": False, "package_install": [], "package_sign": [], "mcp_servers": [], "app_network": [], "app_tools": [], "app_runtimes": [], "app_services": False}
            self._json(200, {"api_version": 1, "id": agent_id, "policy": AGENT_POLICIES.get(agent_id, default_policy)})
            return
        if self.path.startswith("/api/agents/skills"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            agent_id = (query.get("id") or [""])[0]
            override = AGENT_SKILLS.get(agent_id)
            self._json(200, {"api_version": 1, "id": agent_id,
                             "skills": override if override is not None else ["*"],
                             "source": "override" if override is not None else "default",
                             "available": AVAILABLE_SKILLS})
            return
        if self.path.startswith("/api/agents/network"):
            from urllib.parse import parse_qs, urlparse
            query = parse_qs(urlparse(self.path).query)
            agent_id = (query.get("id") or [""])[0]
            override = AGENT_NETWORK.get(agent_id)
            self._json(200, {"api_version": 1, "id": agent_id,
                             "network": override if override is not None else [],
                             "manifest_network": [], "source": "override" if override is not None else "manifest",
                             "global_allow_net": ["*"]})
            return
        if self.path.startswith("/api/status"):
            body = json.dumps(_demo_status()).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/logo-spin.gif":
            body = (WEB / "logo-spin.gif").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "image/gif")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/logo-spin-frame.png":
            body = (WEB / "logo-spin-frame.png").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/favicon.svg":
            body = (WEB / "favicon.svg").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "image/svg+xml")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/styles.css":
            body = (WEB / "styles.css").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "text/css; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/i18n.js":
            body = (WEB / "i18n.js").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "application/javascript; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/a2ui.js":
            body = (WEB / "a2ui.js").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "application/javascript; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.split("?", 1)[0] == "/app.js":
            body = (WEB / "app.js").read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "application/javascript; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        body = HTML.read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main():
    global HTML, DEMO_SESSIONS, DEMO_APPS, DEMO_NOW_MS, SPAWNED, STOPPED, BOOT_READY_AFTER, SERVER_START, AUTH_TOKEN
    parser = argparse.ArgumentParser()
    parser.add_argument("--html", default=str(HTML))
    parser.add_argument("--demo-sessions", action="store_true")
    parser.add_argument("--demo-apps", action="store_true")
    parser.add_argument("--boot-ready-after", type=float, default=0.0)
    parser.add_argument("--port", type=int, default=18091)
    parser.add_argument("--auth-token", default="")
    args = parser.parse_args()
    HTML = Path(args.html)
    DEMO_SESSIONS = args.demo_sessions
    DEMO_APPS = args.demo_apps
    DEMO_NOW_MS = int(time.time() * 1000)
    SPAWNED.clear()
    STOPPED.clear()
    BOOT_READY_AFTER = args.boot_ready_after
    AUTH_TOKEN = args.auth_token
    SERVER_START = time.monotonic()
    ThreadingHTTPServer(("127.0.0.1", args.port), Handler).serve_forever()


if __name__ == "__main__":
    main()
