#!/usr/bin/env bash
# Live model/agent evaluation. Run INSIDE installed HarnessOS with the chosen
# model (not CI; requires a real CPU/VM and a loaded model).
set -euo pipefail
command -v harnessctl >/dev/null || { echo "agent-eval: run inside HarnessOS" >&2; exit 1; }
MAX_MS="${MAX_MS:-120000}"
fail=0
check() { if "$@"; then echo "PASS: $*"; else echo "FAIL: $*" >&2; fail=1; fi; }

echo "== health =="
harnessctl health | tee /tmp/agent-health.txt
grep -q "overall: ok" /tmp/agent-health.txt || { echo "FAIL: health not ok" >&2; fail=1; }

echo "== JSON tool call =="
calc=$(harnessctl tool-call calc '{"expression":"17*23"}')
echo "$calc"
echo "$calc" | grep -q "391" || { echo "FAIL: calc" >&2; fail=1; }

echo "== unknown tool =="
set +e
unknown=$(harnessctl tool-call no-such-tool '{}' 2>&1)
rc=$?
set -e
echo "$unknown"
[ "$rc" -ne 0 ] || { echo "FAIL: unknown tool accepted" >&2; fail=1; }

echo "== Russian prompt =="
start=$(date +%s%N)
ru=$(harnessctl ask --stream "По-русски: сколько будет 17 умножить на 23? Ответь одним числом." 2>&1)
end=$(date +%s%N)
echo "$ru"
echo "$ru" | grep -q "391" || { echo "FAIL: Russian answer" >&2; fail=1; }

echo "== 3-step ReAct (fs.read -> calc -> fs.write) =="
harnessctl ask --stream "Выполни три шага: 1) прочитай /etc/hostname инструментом fs.read; 2) посчитай длину строки через calc; 3) запиши результат в /work/agent-eval.txt через fs.write." 2>&1 | tee /tmp/agent-react.txt
[ -s /work/agent-eval.txt ] || { echo "FAIL: multi-step fs.write" >&2; fail=1; }

ms=$(( (end - start) / 1000000 ))
echo "latency Russian ask: ${ms} ms (limit ${MAX_MS})"
[ "$ms" -le "$MAX_MS" ] || { echo "FAIL: latency" >&2; fail=1; }

if [ "$fail" -eq 0 ]; then echo "agent-eval: PASS"; else echo "agent-eval: FAIL"; exit 1; fi
