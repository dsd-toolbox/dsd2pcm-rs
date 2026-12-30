#!/bin/bash
# The block "Tested before release" of the GitHub release's notes (release.yml), in two steps so
# that the script that reads the job records never runs beside the right to publish:
#
#     tested-block.sh make PLAN-URL NOT-COVERED OUT   job `tested` (read-only): writes the block to OUT
#     tested-block.sh append NOTES BLOCK              job `release`: adds the file BLOCK to the file NOTES
#
# The release never depends on the block: a missing script, a failure or no output is a warning
# and exit status 0, and the notes stay as they are. TESTED_SCRIPT names another script (tests).
set -euo pipefail
case "${1:-}" in
make)
    plan=$2 gap=$3 out=$4
    script=${TESTED_SCRIPT:-$(dirname "$0")/tested-before-release.sh}
    : > "$out"
    if [[ ! -f "$script" ]]; then
        echo "::warning::$(basename "$script") is not in this commit: the notes get no block \"Tested before release\""
        exit 0
    fi
    rc=0
    timeout "${TESTED_LIMIT:-900}" bash "$script" --plan "$plan" --not-covered "$gap" > "$out" || rc=$?
    if ((rc)); then
        : > "$out"  # half a block is no block
        echo "::warning::$(basename "$script") failed (exit $rc): the notes get no block \"Tested before release\""
    elif [[ ! -s "$out" ]]; then
        echo "::warning::$(basename "$script") had no figures: the notes get no block \"Tested before release\""
    else
        cat "$out"
    fi
    ;;
append)
    notes=$2 block=$3
    if [[ -s "$block" ]]; then
        { echo; cat "$block"; } >> "$notes"
    else
        echo "::warning::no block \"Tested before release\" from the job \`tested\`: the notes go out without it"
    fi
    ;;
*)
    echo "usage: tested-block.sh make PLAN-URL NOT-COVERED OUT | append NOTES BLOCK" >&2
    exit 2
    ;;
esac
