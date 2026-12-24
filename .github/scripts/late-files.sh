#!/bin/bash
# The macOS files of a release, which come after the others (release.yml: check-macos,
# release-macos, macos-issue). Needs VERSION; for publish and issue also TAG, GITHUB_REPOSITORY and
# GH_TOKEN, for issue RUN_URL.
#
#     late-files.sh check macos DIST REF   DIST holds exactly the four archives with their sums and
#                                          the two smoke hashes, and the hashes are that of the x86_64
#                                          Linux tool in REF (without one: equal to each other)
#     late-files.sh publish macos DIST     adds the files to the release, their lines to SHA256SUMS
#                                          and their names to the notes, and closes the issue
#     late-files.sh issue macos            opens the issue that they are late, once
set -euo pipefail
mode=${1:-} part=${2:-}
: "${VERSION:?}"
[[ "$part" == macos ]] || { echo "usage: late-files.sh check|publish|issue macos ..." >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
title="Release v$VERSION: the macOS files are not yet published"
open_issues() { gh issue list -R "$GITHUB_REPOSITORY" --state open --search "\"$title\" in:title" --json number --jq '.[].number'; }

case "$mode" in
check)
    dist=$3 ref=$4
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    (cd "$dist" && sha256sum -c ./*.tar.gz.sha256 && ls -l)
    for f in {dsd2pcm,libdsd2pcm}-"$VERSION"-{aarch64,x86_64}-macos.tar.gz; do
        [[ -f "$dist/$f" && -f "$dist/$f.sha256" ]] || { echo "::error::$f or its .sha256 is missing"; exit 1; }
    done
    for a in aarch64 x86_64; do
        [[ -s "$dist/smoke-$a-macos.sha256" ]] || { echo "::error::the smoke hash of $a is missing"; exit 1; }
        cp "$dist/smoke-$a-macos.sha256" "$work/"
    done
    n=$(find "$dist" -type f | wc -l)
    [[ "$n" -eq 10 ]] || { echo "::error::expected ten files (four archives, their sums, two smoke hashes), found $n"; exit 1; }
    pkg="dsd2pcm-$VERSION-x86_64-linux"
    if [[ -f "$ref/$pkg.tar.gz" ]]; then
        (cd "$ref" && sha256sum -c "$pkg.tar.gz.sha256")
        tar -C "$work" -xzf "$ref/$pkg.tar.gz"
        python3 -I "$here/make-test-dsf.py" "$work/test.dsf"
        "$work/$pkg/dsd2pcm" "$work/test.dsf" "$work/test.wav"
        (cd "$work" && sha256sum test.wav > smoke-x86_64-linux.sha256)
    else
        echo "::notice::no x86_64 Linux tool to compare with: the two macOS outputs are compared with each other"
    fi
    n=$(cat "$work"/smoke-*.sha256 | tr -d '\r' | tee /dev/stderr | awk '{print $1}' | sort -u | wc -l)
    [[ "$n" -eq 1 ]] || { echo "::error::the binaries converted the test file to $n different outputs"; exit 1; }
    ;;
publish)
    dist=$3
    # The files first; the sums and the notes last, so that a run that stops half way never
    # names a file that is not there.
    gh release upload "$TAG" -R "$GITHUB_REPOSITORY" --clobber "$dist"/*.tar.gz "$dist"/*.sha256 "$dist"/*.intoto.jsonl
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    gh release download "$TAG" -R "$GITHUB_REPOSITORY" -D "$work" -p SHA256SUMS
    # The released lines without any macOS line, then these.
    { grep -v -e '-macos\.tar\.gz$' "$work/SHA256SUMS" || true; cat "$dist"/*.tar.gz.sha256; } | LC_ALL=C sort -k2 > "$work/new"
    mv "$work/new" "$work/SHA256SUMS"
    cat "$work/SHA256SUMS"
    gh release upload "$TAG" -R "$GITHUB_REPOSITORY" --clobber "$work/SHA256SUMS"
    gh release view "$TAG" -R "$GITHUB_REPOSITORY" --json body --jq .body > "$work/old.md"
    "$here/release-notes.sh" macos > "$work/block.md"
    if grep -q 'macos-pending' "$work/old.md"; then
        "$here/release-notes.sh" replace "$work/block.md" macos < "$work/old.md" > "$work/new.md"
        gh release edit "$TAG" -R "$GITHUB_REPOSITORY" --notes-file "$work/new.md"
    else
        echo "::notice::the notes do not carry the marker (edited by hand?): left as they are"
    fi
    for n in $(open_issues); do
        gh issue close "$n" -R "$GITHUB_REPOSITORY" --comment "The macOS files of v$VERSION are on the release now."
    done
    ;;
issue)
    [[ -z "$(open_issues)" ]] || { echo "an issue is open already"; exit 0; }
    body=$(printf '%s\n' \
        "Release v$VERSION is published without its macOS files (the tool and the C library, Apple silicon and Intel). The notes say that they follow." \
        "" \
        "The macOS jobs of the release run did not finish green, or GitHub had no machine for them: $RUN_URL" \
        "" \
        "To do: when a job got no machine, re-run the failed jobs of that run. Otherwise find the cause, fix it on main if the code needs it, and run the macOS step again for v$VERSION from the tag, with no new version (Actions, release, Run workflow, from the tag, part: macos; docs/release.md). The files are added to the same release, and this issue closes when they are there." \
        "" \
        "🤖 AI agent (Claude Code) · dsd2pcm release")
    gh issue create -R "$GITHUB_REPOSITORY" --title "$title" --body "$body" --label "release follow-up" \
        || gh issue create -R "$GITHUB_REPOSITORY" --title "$title" --body "$body"
    ;;
*) echo "usage: late-files.sh check|publish|issue macos ..." >&2; exit 2 ;;
esac
