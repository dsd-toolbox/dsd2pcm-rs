#!/bin/bash
# The checks a change must pass before it is pushed: `make check`. Quiet when green (one
# line per step); the full output of the step that fails; non-zero exit on any failure.
# CI's lint job calls this, so the two cannot drift. Heavy checks (the tests at every SIMD
# level, soak, sanitizers, Miri, fuzzing, the C library, speed) stay CI jobs.
set -uo pipefail
cd "$(dirname "$0")/../.." || exit 1

# Tests are built optimised, as in CI (identity tests convert seconds of audio).
export CARGO_PROFILE_DEV_OPT_LEVEL=${CARGO_PROFILE_DEV_OPT_LEVEL:-2}
export CARGO_TERM_COLOR=never
export RUSTDOCFLAGS="-D warnings"

log=$(mktemp)
trap 'rm -f "$log"' EXIT
failed=0

step() {
    local name=$1; shift
    if "$@" >"$log" 2>&1; then
        echo "ok    $name"
    else
        echo "FAIL  $name"
        cat "$log"
        failed=1
        return 1
    fi
}

doc_no_warnings() {
    cargo doc --workspace --no-deps --locked 2>&1 | tee "$log.doc"
    local rc=${PIPESTATUS[0]}
    ! grep -q '^warning' "$log.doc" && [[ $rc -eq 0 ]]
}

scripts_parse() {
    local f
    for f in .github/scripts/*.sh; do bash -n "$f" || return 1; done
}

step "cargo fmt"      cargo fmt --all --check
step "cargo clippy"   cargo clippy --workspace --all-targets --locked -- -D warnings
step "cargo doc"      doc_no_warnings
rm -f "$log.doc"
step "shell scripts parse" scripts_parse
step "deep campaign memory sizes" bash .forgejo/scripts/deep-campaign.sh --self-test
step "unit tests"     cargo test --workspace --lib --bins --locked
step "quality comparison self-test" python3 -I .forgejo/gate/quality-compare.py --self-test

if [[ $failed -ne 0 ]]; then echo "make check: FAILED"; exit 1; fi
echo "make check: all green"
