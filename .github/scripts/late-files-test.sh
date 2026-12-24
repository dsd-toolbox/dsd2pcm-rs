#!/bin/bash
# Test of late-files.sh and of the notes it changes, with small stand-ins for the files and for
# `gh`: a release that has the first step's files gets the macOS ones. No network.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
export VERSION=1.2.3 TAG=v1.2.3 GITHUB_REPOSITORY=owner/repo GITHUB_SHA=abc123 RUN_URL=https://run GH_TOKEN=x
fail() { echo "late-files-test: $1" >&2; exit 1; }

# The stand-in: the release is the folder $t/rel, its notes $t/body, open issues the file $t/issue.
mkdir "$t/bin" "$t/rel"; export T=$t PATH=$t/bin:$PATH
cat > "$t/bin/gh" <<'G'
#!/bin/bash
echo "gh $*" >> "$T/calls"
case "$1 $2" in
"release upload") for a in "$@"; do [[ -f "$a" ]] && cp "$a" "$T/rel/"; done ;;
"release download") while [[ $# -gt 0 ]]; do [[ "$1" == -D ]] && cp "$T/rel/SHA256SUMS" "$2/"; shift; done ;;
"release view") cat "$T/body" ;;
"release edit") while [[ $# -gt 0 ]]; do [[ "$1" == --notes-file ]] && cp "$2" "$T/body"; shift; done ;;
"issue list") [[ ! -f "$T/issue" ]] || echo 7 ;;
"issue create") touch "$T/issue" ;;
"issue close") rm "$T/issue" ;;
*) echo "unexpected: gh $*" >&2; exit 9 ;;
esac
exit 0
G
chmod +x "$t/bin/gh"

pack() { # DIR NAME: an archive with its sum
    mkdir -p "$t/$2"; echo "$2" > "$t/$2/file"
    tar -C "$t" -czf "$1/$2.tar.gz" "$2"; (cd "$1" && sha256sum "$2.tar.gz" > "$2.tar.gz.sha256")
}
fresh() { # a new $t/dist as the macOS jobs hand it over
    rm -rf "$t/dist"; mkdir "$t/dist"
    for f in {dsd2pcm,libdsd2pcm}-1.2.3-{aarch64,x86_64}-macos; do pack "$t/dist" "$f"; done
    for a in aarch64 x86_64; do echo "$want  test.wav" > "$t/dist/smoke-$a-macos.sha256"; done
}
# The Linux tool of the first step: a script that writes fixed bytes.
mkdir -p "$t/ref/dsd2pcm-1.2.3-x86_64-linux"
# shellcheck disable=SC2016  # the text of the script
printf '#!/bin/sh\nprintf audio > "$2"\n' > "$t/ref/dsd2pcm-1.2.3-x86_64-linux/dsd2pcm"
chmod +x "$t/ref/dsd2pcm-1.2.3-x86_64-linux/dsd2pcm"
(cd "$t/ref" && tar -czf dsd2pcm-1.2.3-x86_64-linux.tar.gz dsd2pcm-1.2.3-x86_64-linux && sha256sum ./*.tar.gz | sed 's|\./||' > dsd2pcm-1.2.3-x86_64-linux.tar.gz.sha256)
want=$(printf audio | sha256sum | cut -d' ' -f1)
check() { "$here/late-files.sh" check macos "$t/dist" "$1" > "$t/log" 2>&1; }

fresh; check "$t/ref" || { cat "$t/log"; fail "good files are refused"; }
fresh; check "$t/none" || fail "good files without a reference are refused"
fresh; sed -i "s/^$want/${want/[0-9a-f]/z}/" "$t"/dist/smoke-*; check "$t/ref" && fail "both Macs wrote other bytes than Linux: not seen"
fresh; sed -i 's/^./z/' "$t/dist/smoke-x86_64-macos.sha256"; check "$t/none" && fail "two different outputs: not seen"
fresh; rm "$t/dist/libdsd2pcm-1.2.3-x86_64-macos.tar.gz"*; check "$t/ref" && fail "a missing archive: not seen"
fresh; pack "$t/dist" dsd2pcm-1.2.3-x86_64-linux; check "$t/ref" && fail "a file too many: not seen"
fresh; echo x >> "$t/dist/dsd2pcm-1.2.3-aarch64-macos.tar.gz"; check "$t/ref" && fail "a wrong checksum: not seen"
fresh; rm "$t/dist/smoke-aarch64-macos.sha256"; check "$t/ref" && fail "a missing smoke hash: not seen"

# The release as the first step leaves it, then the issue, then the files.
"$here/release-notes.sh" main > "$t/body"
grep -q 'The macOS files .* follow in this release' "$t/body" || fail "the notes do not say that the macOS files follow"
grep -q 'macos\.tar\.gz' "$t/body" && fail "the notes name a macOS file too early"
printf 'aa  dsd2pcm-1.2.3-x86_64-linux.tar.gz\nbb  dsd2pcm-1.2.3-aarch64-linux.tar.gz\ncc  dsd2pcm-1.2.3-x86_64-macos.tar.gz\n' > "$t/rel/SHA256SUMS"
"$here/late-files.sh" issue macos > /dev/null; "$here/late-files.sh" issue macos > /dev/null
[[ "$(grep -c '^gh issue create' "$t/calls")" == 1 ]] || fail "not exactly one issue"
for round in first again; do # a second run replaces the same files and changes nothing else
    fresh; rm "$t"/dist/smoke-*
    for f in "$t"/dist/*.tar.gz; do echo bundle > "$f.intoto.jsonl"; done
    "$here/late-files.sh" publish macos "$t/dist" > "$t/log"
    [[ "$(find "$t/rel" -name '*-macos.tar.gz*' | wc -l)" == 12 ]] || fail "$round: not twelve files"
    [[ "$(wc -l < "$t/rel/SHA256SUMS")" == 6 && "$(grep -c -- '-macos\.' "$t/rel/SHA256SUMS")" == 4 ]] || fail "$round: SHA256SUMS: $(cat "$t/rel/SHA256SUMS")"
    grep -q '^cc ' "$t/rel/SHA256SUMS" && fail "$round: an old macOS line is left"
    grep -q '^bb ' "$t/rel/SHA256SUMS" || fail "$round: the aarch64 line is lost"
    grep -q 'macos-pending' "$t/body" && fail "$round: the marker is left"
    [[ "$(grep -c 'dsd2pcm-1.2.3-aarch64-macos.tar.gz' "$t/body")" == 2 ]] || fail "$round: the notes do not name the files"
    grep -q 'aarch64-pending' "$t/body" || fail "$round: the aarch64 block is gone"
done
[[ ! -f "$t/issue" ]] || fail "the issue is still open"
# The other order: the aarch64 block is replaced after the macOS one.
"$here/release-notes.sh" arm > "$t/arm"; "$here/release-notes.sh" replace "$t/arm" < "$t/body" > "$t/both"
grep -q pending "$t/both" && fail "both: a marker is left"
for f in aarch64-linux-musl x86_64-macos; do grep -q "$f" "$t/both" || fail "both: the block with $f is missing"; done
echo "late-files-test: ok"
