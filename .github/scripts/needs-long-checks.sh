#!/bin/bash
# Decides whether a pull request needs the long checks (Miri, fuzz smoke) of .forgejo/workflows/ci.yml.
# Usage: needs-long-checks.sh BASE_SHA HEAD_SHA   (prints "true" or "false" on the last line)
# Run from the repository root with both commits fetched.
#
# True when the change touches any of:
#   - the core crate's sources (crates/dsd2pcm/src/: parsers, decimator inner loops, dispatch, FFI-facing types),
#   - the C interface crate (crates/dsd2pcm-capi/: unsafe FFI, header, build script),
#   - the fuzz crate (fuzz/),
#   - the CLI's Windows code (crates/dsd2pcm-cli/src/windows.rs: unsafe),
#   - manifests, lock files and toolchain pins (dependencies change what Miri and the fuzzers run),
#   - the scripts and workflows that run these checks,
#   - any other source file (.rs, .c, .h) whose old or new version contains the word `unsafe`.
# When in doubt a path is in the list.
set -euo pipefail

base=${1:?base sha}
head=${2:?head sha}

patterns='^(crates/dsd2pcm/src/|crates/dsd2pcm-capi/|fuzz/|crates/dsd2pcm-cli/src/windows\.rs$|Cargo\.toml$|Cargo\.lock$|crates/[^/]+/Cargo\.toml$|rust-toolchain|\.cargo/|\.github/scripts/(miri-core|fuzz-smoke|release-test)\.sh$|\.github/scripts/needs-long-checks\.sh$|\.forgejo/workflows/(ci|candidate-gate)\.yml$)'

# A missing base (new branch, unrelated history) means everything counts as changed.
if ! git cat-file -e "$base^{commit}" 2>/dev/null; then
    echo "base $base not available: running the long checks"
    echo true; exit 0
fi

while IFS= read -r -d '' f; do
    if [[ $f =~ $patterns ]]; then
        echo "touches $f (in the path list)"
        echo true; exit 0
    fi
    [[ $f == *.rs || $f == *.c || $f == *.h ]] || continue
    if { git show "$head:$f" 2>/dev/null || true; git show "$base:$f" 2>/dev/null || true; } | grep -qaw unsafe; then
        echo "touches $f (contains unsafe)"
        echo true; exit 0
    fi
done < <(git diff --name-only -z "$base...$head")
echo "no file needing Miri or fuzz changed"
echo false
