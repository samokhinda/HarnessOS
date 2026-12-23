#!/bin/sh
# `docker` wrapper used by the Makefile guest gates.
#
# The QEMU gates run in the build container and read GUEST_TIMEOUT_SCALE from
# their own environment (tests/guest/runner.py), but `docker run` does not
# inherit the host environment. CI sets the multiplier for the x86 TCG guests;
# without it a model step that takes minutes never finishes inside the default
# wait. Forward the variable on `run` only: when it is unset on the host, an
# `-e NAME` without a value leaves it unset in the container as well.
set -eu

if [ "${1:-}" = "run" ]; then
    shift
    exec docker run -e GUEST_TIMEOUT_SCALE -e TOOL_SCOPES_PROFILES "$@"
fi
exec docker "$@"
