#!/bin/bash
# Whether a change is documentation only (docs/ci.md). The pre-merge code jobs compile
# only when this answers false.
#
#     .github/scripts/doc-only.sh BASE_SHA HEAD_SHA
#
# The last line is true when every path in the diff is a Markdown file other than
# docs/options.md (tested against the CLI help text by crates/dsd2pcm-cli/tests/options_doc.rs),
# and false otherwise. A rename counts at both paths. An empty diff, a missing commit, or any
# error answers false, so the code jobs run.
set -euo pipefail

answer() { printf '%s\n%s\n' "$1" "$2"; exit 0; } # REASON true|false

base=${1:-}
head=${2:-}
[[ -n $base && -n $head ]] || answer "missing commits: running the code jobs" false
git cat-file -e "$base^{commit}" 2>/dev/null || answer "commit '$base' not available: running the code jobs" false
git cat-file -e "$head^{commit}" 2>/dev/null || answer "commit '$head' not available: running the code jobs" false

list=$(mktemp) || answer "no temporary file: running the code jobs" false
trap 'rm -f "$list"' EXIT
# --no-renames: a moved file counts at its old path and its new path.
git diff --no-renames --name-only -z "$base...$head" > "$list" || answer "git diff failed: running the code jobs" false
[[ -s $list ]] || answer "empty diff: running the code jobs" false

while IFS= read -r -d '' f; do
    [[ $f == *.md && $f != docs/options.md ]] || answer "touches $f (not docs-only)" false
done < "$list"
answer "every changed file is Markdown" true
