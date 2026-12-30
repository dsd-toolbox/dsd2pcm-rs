#!/bin/bash
# Test of release-notes.sh: the changelog section, the main notes, the arm block, and the replace mode (markers in place,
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

# changelog: the section of the version and what was folded into it, nothing of its neighbours.
cat > "$tmp/log.md" <<'EOF'
# Changelog

## [Unreleased]

- not yet

## 1.2.3 - 2026-01-02

**First line.** See [options](docs/options.md#tags), [above](#121---2026-01-01) and [out](https://example.org/x).

### Fixed

- A repair.

## 1.2.2 - 2026-01-01

Not published; released as part of 1.2.3.

- Folded.

## 1.2.1 - 2026-01-01

Not published; released as part of 1.2.30.

- Another version.
EOF
"$script" changelog "$tmp/log.md" > "$tmp/section"
cat > "$tmp/want" <<'EOF'
**First line.** See [options](https://github.com/owner/repo/blob/v1.2.3/docs/options.md#tags), [above](https://github.com/owner/repo/blob/v1.2.3/CHANGELOG.md#121---2026-01-01) and [out](https://example.org/x).

### Fixed

- A repair.

## 1.2.2 - 2026-01-01

Not published; released as part of 1.2.3.

- Folded.
EOF
diff "$tmp/want" "$tmp/section" || fail "changelog: the section"

# page (what release.yml publishes): the section, then the main notes unchanged; the macOS and the
# aarch64 step still replace their blocks, and only those.
"$script" page "$tmp/log.md" > "$tmp/page"
{ cat "$tmp/want"; echo; cat "$tmp/main"; } | diff - "$tmp/page" || fail "page: not the section and then the main notes"
"$script" macos > "$tmp/macos"
"$script" replace "$tmp/macos" macos < "$tmp/main" > "$tmp/main-macos"
"$script" replace "$tmp/macos" macos < "$tmp/page" > "$tmp/page-macos"
{ cat "$tmp/want"; echo; cat "$tmp/main-macos"; } | diff - "$tmp/page-macos" || fail "page: the macOS step changed more than its block"
"$script" replace "$tmp/arm" < "$tmp/page" > "$tmp/page-arm"
{ cat "$tmp/want"; echo; cat "$tmp/replaced"; } | diff - "$tmp/page-arm" || fail "page: the aarch64 step changed more than its block"

# No section, an empty one, or a marker in it: an error, and no page.
refused() { # NAME VERSION FILE
    if out=$(VERSION=$2 "$script" page "$3" 2>/dev/null) || [ -n "$out" ]; then fail "page: $1 must fail"; fi
}
refused "no section" 9.9.9 "$tmp/log.md"
refused "the start of a version" 1.2 "$tmp/log.md"
printf '## 1.2.3 - 2026-01-02\n\n## 1.2.2\n\ntext\n' > "$tmp/empty.md"
refused "an empty section" 1.2.3 "$tmp/empty.md"
printf '## 1.2.3\n\nThe line <!-- macos-pending --> is ours.\n' > "$tmp/marker.md"
refused "a marker in the section" 1.2.3 "$tmp/marker.md"
for word in macos-pending aarch64-pending; do
    printf '## 1.2.3\n\nThe block `%s` is mentioned.\n' "$word" > "$tmp/word.md"
    refused "the bare word $word in the section" 1.2.3 "$tmp/word.md"
done
refused "no changelog" 1.2.3 "$tmp/none.md"

# The changelog of this tree has the section of the workspace version.
now=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
VERSION=$now "$script" page > "$tmp/now" || fail "page: CHANGELOG.md has no usable section for ${now:-the workspace version}"
if grep -q '](docs/' "$tmp/now"; then fail "page: a relative link is left"; fi

# errors: missing variables, unknown mode, missing file argument.
if (unset VERSION; "$script" main >/dev/null 2>&1); then fail "main without VERSION"; fi
if (unset GITHUB_SHA; "$script" main >/dev/null 2>&1); then fail "main without GITHUB_SHA"; fi
if (unset VERSION; "$script" arm >/dev/null 2>&1); then fail "arm without VERSION"; fi
"$script" bogus >/dev/null 2>&1 && fail "unknown mode" || [ $? = 2 ] || fail "unknown mode: exit 2"
"$script" replace </dev/null >/dev/null 2>&1 && fail "replace without file" || true

[ "$fails" = 0 ] && echo "release-notes-test: ok"
exit "$fails"
