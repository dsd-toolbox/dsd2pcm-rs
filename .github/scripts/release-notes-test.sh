#!/bin/bash
# Test of release-notes.sh: the main notes, the arm block, and the replace mode (markers in place,
# an error when they are missing). Run from the repository root; no network.
set -euo pipefail

script=$(realpath .github/scripts/release-notes.sh)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fails=0
fail() { echo "FAIL $1"; fails=1; }

export VERSION=1.2.3 GITHUB_REPOSITORY=owner/repo GITHUB_SHA=abc123
"$script" main > "$tmp/main"
"$script" arm > "$tmp/arm"

# main: version, repository and commit are filled in; the markers appear once each, in order.
grep -q 'dsd2pcm-1.2.3-x86_64-linux.tar.gz' "$tmp/main" || fail "main: file name with the version"
grep -q 'github.com/owner/repo/blob/v1.2.3/docs/c-api.md' "$tmp/main" || fail "main: repository link"
grep -q '^Built from abc123\.$' "$tmp/main" || fail "main: commit line"
[ "$(grep -c '^<!-- aarch64-pending -->$' "$tmp/main")" = 1 ] || fail "main: one begin marker"
[ "$(grep -c '^<!-- /aarch64-pending -->$' "$tmp/main")" = 1 ] || fail "main: one end marker"
[ "$(grep -n 'aarch64-pending' "$tmp/main" | head -1 | cut -d: -f2)" = '<!-- aarch64-pending -->' ] \
    || fail "main: begin marker first"
if grep -q 'aarch64-linux.tar.gz' "$tmp/main"; then fail "main: names an aarch64 file"; fi

# arm: names the four aarch64 files.
for f in dsd2pcm-1.2.3-aarch64-linux.tar.gz dsd2pcm-1.2.3-aarch64-linux-musl.tar.gz \
    libdsd2pcm-1.2.3-aarch64-linux.tar.gz libdsd2pcm-1.2.3-aarch64-linux-musl.tar.gz; do
    grep -q "$f" "$tmp/arm" || fail "arm: $f"
done

# replace: markers and the pending text go, the arm block comes, the rest is unchanged.
"$script" replace "$tmp/arm" < "$tmp/main" > "$tmp/replaced"
if grep -q 'aarch64-pending' "$tmp/replaced"; then fail "replace: marker left"; fi
if grep -q 'Linux aarch64 files .* follow in this release' "$tmp/replaced"; then fail "replace: pending text left"; fi
grep -q 'dsd2pcm-1.2.3-aarch64-linux-musl.tar.gz' "$tmp/replaced" || fail "replace: arm block missing"
grep -q '^Built from abc123\.$' "$tmp/replaced" || fail "replace: tail lost"
grep -q 'Windows 10 or later' "$tmp/replaced" || fail "replace: head lost"

# "Tested before release" is appended to the main notes (release.yml): replace leaves it as it is.
{ cat "$tmp/main"; printf '\n## Tested before release\n\n- **Tests passed:** 1,234\n'; } > "$tmp/with-block"
"$script" replace "$tmp/arm" < "$tmp/with-block" > "$tmp/replaced-block"
[ "$(tail -n 3 "$tmp/replaced-block")" = "$(tail -n 3 "$tmp/with-block")" ] || fail "replace: the tested block changed"

# replace without markers fails and prints nothing.
if out=$("$script" replace "$tmp/arm" < "$tmp/replaced" 2>"$tmp/err"); then
    fail "replace: no markers must fail"
elif [ -n "$out" ] || ! grep -q 'markers are not in the notes' "$tmp/err"; then
    fail "replace: no markers: output or message"
fi

# errors: missing variables, unknown mode, missing file argument.
if (unset VERSION; "$script" main >/dev/null 2>&1); then fail "main without VERSION"; fi
if (unset GITHUB_SHA; "$script" main >/dev/null 2>&1); then fail "main without GITHUB_SHA"; fi
if (unset VERSION; "$script" arm >/dev/null 2>&1); then fail "arm without VERSION"; fi
"$script" bogus >/dev/null 2>&1 && fail "unknown mode" || [ $? = 2 ] || fail "unknown mode: exit 2"
"$script" replace </dev/null >/dev/null 2>&1 && fail "replace without file" || true

[ "$fails" = 0 ] && echo "release-notes-test: ok"
exit "$fails"
