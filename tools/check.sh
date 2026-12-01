#!/bin/bash
# Tests in both build profiles, followed by clippy. Preserve Cargo's exit
# status even if the failure doesn't produce one of the usual log lines.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
status=0
log=$(mktemp) || exit 1
trap 'rm -f "$log"' EXIT

run_tests() {
    echo "== tests ($1)"
    if cargo test --locked -q --workspace --no-fail-fast ${2:+"$2"} >"$log" 2>&1; then
        grep -E "^test result|FAILED|panicked|^error" "$log" | grep -v "^test result: ok. 0 passed" || true
    else
        status=1
        tail -100 "$log"
    fi
}

[ "${1:-}" = release ] || run_tests debug
run_tests release --release

echo "== clippy"
if ! cargo clippy --locked -q --workspace --all-targets -- -D warnings >"$log" 2>&1; then
    status=1
    tail -100 "$log"
fi

[ "$status" = 0 ] && echo "== all passed" || echo "== something failed"
exit "$status"
