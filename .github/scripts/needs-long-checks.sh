#!/bin/bash
# Historical list of paths that used to select full Miri and the fuzz smoke on a pull request.
# The pre-merge workflow no longer calls it (docs/ci.md): every code change gets the short Miri
# and the short fuzz smoke, and the full run is on GitHub and in the release candidate gate.
# The test still runs, so the list does not rot.
# Usage: needs-long-checks.sh BASE_SHA HEAD_SHA   (prints "true" or "false" on the last line)
# Run from the repository root with both commits fetched.
#
# True when the change touches any of:
#   - the core crate's sources (crates/dsd2pcm/src/: parsers, decimator inner loops, dispatch, FFI-facing types),
#   - the core crate's integration tests (crates/dsd2pcm/tests/: miri-core.sh runs them),
#   - the C interface crate (crates/dsd2pcm-capi/: unsafe FFI, header, build script),
#   - the fuzz crate (fuzz/),
#   - the CLI's Windows code (crates/dsd2pcm-cli/src/windows.rs: unsafe),
#   - manifests, lock files and toolchain pins (dependencies change what Miri and the fuzzers run),
#   - the scripts and workflows that run these checks, and the image they run in,
#   - any other source file (.rs, .c, .h) whose old or new version contains the word `unsafe`.
# When in doubt a path is in the list, and any error answers "true": an unknown commit, no common history, a
# failing git command. The exit status is then 0 too, so the caller needs no error handling of its own.
set -euo pipefail

base=${1:-}
head=${2:-}

answer() { echo "$1"; echo "$2"; exit 0; } # REASON true|false

patterns='^(crates/dsd2pcm/(src|tests)/|crates/dsd2pcm-capi/|fuzz/|crates/dsd2pcm-cli/src/windows\.rs$|Cargo\.toml$|Cargo\.lock$|crates/[^/]+/Cargo\.toml$|rust-toolchain|\.cargo/|\.github/scripts/(miri-core|fuzz-smoke|release-test)\.sh$|\.github/scripts/needs-long-checks(-test)?\.sh$|\.forgejo/dsd2pcm-gate\.Containerfile$|\.forgejo/workflows/(ci|candidate-gate)\.yml$)'

for c in "$base" "$head"; do
    if [[ -z $c ]] || ! git cat-file -e "$c^{commit}" 2>/dev/null; then
        answer "commit '$c' not available: running the long checks" true
    fi
done

list=$(mktemp) || answer "no temporary file: running the long checks" true
trap 'rm -f "$list"' EXIT
# --no-renames: a moved file counts at its old and its new path.
git diff --no-renames --name-only -z "$base...$head" > "$list" || answer "git diff failed: running the long checks" true

while IFS= read -r -d '' f; do
    [[ $f =~ $patterns ]] && answer "touches $f (in the path list)" true
    [[ $f == *.rs || $f == *.c || $f == *.h ]] || continue
    if { git show "$head:$f" 2>/dev/null || true; git show "$base:$f" 2>/dev/null || true; } | grep -qaw unsafe; then
        answer "touches $f (contains unsafe)" true
    fi
done < "$list"
answer "no file needing Miri or fuzz changed" false
