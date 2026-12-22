# Model/agent evaluation

Install HarnessOS with a real model (Qwen3.5-4B recommended) on a real x86 CPU
or ARM64 VM, then run inside the guest:

```sh
MAX_MS=120000 ./agent-eval.sh
```

Checks: health, JSON calc tool, unknown-tool rejection, Russian answer,
3-step ReAct (fs.read → calc → fs.write), latency.

This is not part of CI: the bundled Qwen3-0.6B Q4_K_M only smoke-boots the guest;
model quality is evaluated manually with a larger local or cloud profile.
