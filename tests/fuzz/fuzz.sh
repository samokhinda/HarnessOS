#!/usr/bin/env bash
# Deterministic random-input fuzzing of the parsers (fuzz-lite).
#
#   ITER=5000 ./tests/fuzz/fuzz.sh
#
# This is not coverage-guided fuzzing: it runs the parsers over many random
# inputs and fails on panics. For continuous coverage-guided fuzzing install
# cargo-fuzz and run it against parse/evaluate targets (see README).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

ITER="${ITER:-2000}"
export HARNESSOS_FUZZ_ITERATIONS="$ITER"

echo "fuzz: $ITER random inputs per target"
cargo test -p harnessos-config random_inputs_do_not_panic
cargo test -p harnessos-toold random_inputs_do_not_panic
cargo test -p harnessos-agentd random_actions_do_not_panic
cargo test --manifest-path tools/calc/Cargo.toml random_expressions_do_not_panic
echo "fuzz: PASS"
