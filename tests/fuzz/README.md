# Fuzzing

`fuzz.sh` runs deterministic random-input tests for the parsers:

- `harness.toml` parser (`harnessos-config`);
- `.tool` manifest parser (`harnessos-toold`);
- toold JSON-RPC (`harnessos-toold`);
- agent JSON action parser (`harnessos-agentd`);
- `calc` expression parser (`tools/calc`).

```bash
ITER=5000 ./tests/fuzz/fuzz.sh
```

It is a robustness smoke test, not coverage-guided fuzzing. For continuous
fuzzing, add `cargo-fuzz` targets that call `parse()` / `evaluate()` and run them
in nightly CI; inputs that panic should become regression tests here.

CI: the manual `hardening` workflow runs chaos, guest soak and this fuzz loop.
