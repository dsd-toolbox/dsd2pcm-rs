#!/bin/bash
# Test of needs-long-checks.sh, in a scratch repository: which changes need the long checks, and that every
# error answers "true" (run them). Run from the repository root; no network.
set -euo pipefail

script=$(realpath .github/scripts/needs-long-checks.sh)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME=$tmp GIT_CONFIG_NOSYSTEM=1
cd "$tmp"
git init -q -b main repo
cd repo
git config user.name test
git config user.email test@example.invalid
mkdir -p crates/dsd2pcm/{src,tests} crates/dsd2pcm-cli/src docs .forgejo/workflows
echo 'fn a() {}' > crates/dsd2pcm/src/lib.rs
echo 'fn t() {}' > crates/dsd2pcm/tests/containers.rs
echo 'fn main() {}' > crates/dsd2pcm-cli/src/main.rs
echo 'fn f() { unsafe { g() } }' > crates/dsd2pcm-cli/src/raw.rs
echo text > docs/a.md
{ echo 'fn h() { unsafe { g() } }'; seq -f '// line %g of a long file' 1 60000; } > crates/dsd2pcm-cli/src/long.rs
echo 'on: push' > .forgejo/workflows/nightly-arm.yml
echo 'on: push' > .forgejo/workflows/ci.yml
git add -A; git commit -qm base
base=$(git rev-parse HEAD)

fails=0
expect() { # WANT NAME BASE HEAD
    local out got
    out=$("$script" "$3" "$4" 2>&1) || { echo "FAIL $2: exit status $?"; fails=1; return; }
    got=$(tail -n1 <<< "$out")
    if [[ $got == "$1" ]]; then echo "ok   $2: $got"; else echo "FAIL $2: got $got, want $1"; printf '%s\n' "$out"; fails=1; fi
}
change() { # WANT NAME COMMAND...: one commit on top of the base
    local want=$1 name=$2
    shift 2
    git checkout -q --detach "$base"
    "$@"
    git add -A; git commit -qm "$name"
    expect "$want" "$name" "$base" "$(git rev-parse HEAD)"
}
add() { echo "$2" >> "$1"; }

change false "documentation only" add docs/a.md more
change false "the ARM workflow only" add .forgejo/workflows/nightly-arm.yml '# x'
change false "command line code without unsafe" add crates/dsd2pcm-cli/src/main.rs 'fn b() {}'
change true "the core crate's source" add crates/dsd2pcm/src/lib.rs 'fn b() {}'
change true "the core crate's integration tests" add crates/dsd2pcm/tests/containers.rs 'fn b() {}'
change true "the workflow with these checks" add .forgejo/workflows/ci.yml '# x'
change true "a file with unsafe" add crates/dsd2pcm-cli/src/raw.rs '// x'
change true "a long file with unsafe at its start" add crates/dsd2pcm-cli/src/long.rs '// x'
change true "unsafe added" add crates/dsd2pcm-cli/src/main.rs 'fn b() { unsafe { c() } }'
change true "unsafe removed" sed -i 's/unsafe { g() }/g()/' crates/dsd2pcm-cli/src/raw.rs
change true "a core source moved away" git mv crates/dsd2pcm/src/lib.rs docs/lib.txt

none=0123456789012345678901234567890123456789
expect true "base commit missing" "$none" "$base"
expect true "head commit missing" "$base" "$none"
expect true "empty arguments" "" ""
git checkout -q --orphan other; git commit -qm unrelated
expect true "no common history" "$base" "$(git rev-parse HEAD)"
exit "$fails"
