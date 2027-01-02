#!/bin/bash
# Test of doc-only.sh, in a scratch repository. Run from the repository root; no network.
set -euo pipefail

script=$(realpath .github/scripts/doc-only.sh)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME=$tmp GIT_CONFIG_NOSYSTEM=1
cd "$tmp"
git init -q -b main repo
cd repo
git config user.name test
git config user.email test@example.invalid
mkdir -p docs crates/dsd2pcm/src
echo '# a' > docs/a.md
echo '# options' > docs/options.md
echo '# readme' > README.md
echo 'fn a() {}' > crates/dsd2pcm/src/lib.rs
git add -A
git commit -qm base
base=$(git rev-parse HEAD)

fails=0
expect() { # WANT NAME BASE HEAD
    local out got
    out=$("$script" "$3" "$4" 2>&1) || { echo "FAIL $2: exit status $?"; fails=1; return; }
    got=$(tail -n1 <<< "$out")
    if [[ $got == "$1" ]]; then echo "ok   $2: $got"; else echo "FAIL $2: got $got, want $1"; printf '%s\n' "$out"; fails=1; fi
}
change() { # WANT NAME COMMAND...
    local want=$1 name=$2
    shift 2
    git checkout -q --detach "$base"
    "$@"
    git add -A
    git commit -qm "$name"
    expect "$want" "$name" "$base" "$(git rev-parse HEAD)"
}
add() { echo "$2" >> "$1"; }

change true "one doc" add docs/a.md more
change true "readme and a doc" add README.md more
change false "docs/options.md alone" add docs/options.md more
change false "a source file" add crates/dsd2pcm/src/lib.rs 'fn b() {}'
change false "a doc and a source file" bash -c 'echo x >> docs/a.md; echo y >> crates/dsd2pcm/src/lib.rs'
change false "a renamed source file" git mv crates/dsd2pcm/src/lib.rs docs/was-code.md

none=0123456789012345678901234567890123456789
expect false "base commit missing" "$none" "$base"
expect false "head commit missing" "$base" "$none"
expect false "empty arguments" "" ""
exit "$fails"
