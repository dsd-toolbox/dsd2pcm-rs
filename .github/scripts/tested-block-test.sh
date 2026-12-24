#!/bin/bash
# Tests tested-block.sh as release.yml calls it: the block is made and added, and a missing
# script, a failing one, a slow one and one without output leave the notes as they are.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
fail() { echo "tested-block-test: $1" >&2; exit 1; }
one() { # NAME WANTED-WARNING: runs both steps with $t/script; the result is $t/notes
    printf 'the notes\n' > "$t/notes"
    TESTED_SCRIPT=$t/script TESTED_LIMIT=2 "$here/tested-block.sh" make https://plan "not this" "$t/block" > "$t/log" || fail "$1: make failed"
    "$here/tested-block.sh" append "$t/notes" "$t/block" >> "$t/log" || fail "$1: append failed"
    if [[ -n "$2" ]]; then
        grep -q "^::warning::.*$2" "$t/log" || fail "$1: no warning with '$2'"
        [[ "$(cat "$t/notes")" == "the notes" ]] || fail "$1: the notes changed"
    fi
}
one missing "is not in this commit"
echo 'echo "## half"; exit 3' > "$t/script"; one failing "failed (exit 3)"
echo 'echo "## half"; sleep 20' > "$t/script"; one slow "failed (exit 124)"
echo ':' > "$t/script"; one empty "had no figures"
# shellcheck disable=SC2016,SC2028  # the text of the script, not to be expanded here
echo 'printf "## Tested before release\n\n%s %s %s %s\n" "$@"' > "$t/script"; one block ""
[[ "$(cat "$t/notes")" == $'the notes\n\n## Tested before release\n\n--plan https://plan --not-covered not this' ]] || fail "block: $(cat "$t/notes")"
grep -q '^::warning' "$t/log" && fail "block: a warning"
rm "$t/block"; printf 'the notes\n' > "$t/notes"
"$here/tested-block.sh" append "$t/notes" "$t/block" | grep -q '^::warning' || fail "no artifact: no warning"
[[ "$(cat "$t/notes")" == "the notes" ]] || fail "no artifact: the notes changed"
echo "tested-block-test: ok"
