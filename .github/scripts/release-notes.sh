#!/bin/bash
# The GitHub release's notes (.github/workflows/release.yml, jobs `release` and `release-arm`):
#
#     VERSION=0.3.0 GITHUB_REPOSITORY=owner/repo GITHUB_SHA=<sha> .github/scripts/release-notes.sh page
#     VERSION=0.3.0 .github/scripts/release-notes.sh arm
#
#   page   the whole notes of the first release step: `changelog`, then `main`.
#   changelog [FILE]
#          the version's section of CHANGELOG.md (or FILE) without its heading, and with its heading
#          every section that begins with "Not published; released as part of VERSION". Relative
#          links point at the tag's files. It fails when there is no such section or it is empty,
#          when it holds the word of a marker below, even outside a comment (`replace` would hit
#          the wrong place, or a repeated late step would take the block for pending), and
#          when it is too long for a release page. The job `preflight` runs it first, so that
#          this is found before anything is published.
#   main   the text that is the same for every release. The Linux aarch64 files are not named as
#          files: one block between the markers PENDING_BEGIN and PENDING_END says they follow.
#          A second block, MACOS_BEGIN to MACOS_END, says the same of the macOS files.
#   arm    what replaces that block when the aarch64 files are on the release: their names.
#   macos  the same for the macOS files.
#
# The markers are HTML comments, invisible on GitHub; `release-notes.sh replace NOTES` (the
# notes of the release on stdin, the arm block from `arm` in the file NOTES) puts the block in
# the place of the markers and prints the result. It fails when the markers are not there.
set -euo pipefail

begin='<!-- aarch64-pending -->'
end='<!-- /aarch64-pending -->'
macos_begin='<!-- macos-pending -->'
macos_end='<!-- /macos-pending -->'
mode=${1:-}
v=${VERSION:-}

case "$mode" in
  page)
    # Not in one group with `main`: a failure of either must end the script.
    section=$("$0" changelog "${2:-CHANGELOG.md}")
    main=$("$0" main)
    printf '%s\n\n%s\n' "$section" "$main"
    ;;
  changelog)
    : "${VERSION:?}" "${GITHUB_REPOSITORY:?}"
    python3 -I -c '
import re, sys
path, version, repo = sys.argv[1:4]
def stop(why):
    sys.exit(f"release-notes.sh: {path}: {why}")
with open(path, encoding="utf-8") as f:
    parts = re.split(r"(?m)^(?=## )", f.read())
own, folded = None, []
for part in parts[1:]:
    heading, _, body = part.partition("\n")
    body = body.strip()
    if heading.split()[1:2] in ([version], [f"[{version}]"]):
        own = body
    elif re.match(rf"Not published; released as part of {re.escape(version)}(?![\w-]|\.\w)", body):
        folded.append(f"{heading}\n\n{body}")
if not own:
    stop(f"no section for {version}, or an empty one")
text = "\n\n".join([own, *folded])
if re.search(r"(aarch64|macos)-pending", text):  # the later steps look for the bare word
    stop(f"the section of {version} holds a marker word of the release notes (aarch64-pending, macos-pending)")
if len(text) > 100000:  # GitHub takes 125000 characters for the whole page
    stop(f"the section of {version} is too long for the release page ({len(text)} characters)")
blob = f"https://github.com/{repo}/blob/v{version}/"
text = re.sub(r"\]\(#", f"]({blob}CHANGELOG.md#", text)
text = re.sub(r"\]\((?![a-zA-Z][a-zA-Z0-9+.-]*:)", f"]({blob}", text)
print(text)
' "${2:-CHANGELOG.md}" "$VERSION" "$GITHUB_REPOSITORY"
    ;;
  main)
    : "${VERSION:?}" "${GITHUB_REPOSITORY:?}" "${GITHUB_SHA:?}"
    repo=$GITHUB_REPOSITORY
    cat <<EOF
dsd2pcm $v: the crates [dsd2pcm](https://crates.io/crates/dsd2pcm/$v) and [dsd2pcm-cli](https://crates.io/crates/dsd2pcm-cli/$v) (\`cargo install dsd2pcm-cli\`), and the command-line tool \`dsd2pcm\` for:

- \`dsd2pcm-$v-x86_64-linux.tar.gz\`: Linux x86_64, glibc 2.17 or later.
- \`dsd2pcm-$v-i686-linux.tar.gz\`: Linux 32-bit x86 (Pentium 4 and later), glibc 2.17 or later.
- \`dsd2pcm-$v-x86_64-linux-musl.tar.gz\`: Linux x86_64, statically linked (musl): any Linux, Alpine included.
- \`dsd2pcm-$v-x86_64-windows.zip\`: Windows 10 or later, x86_64 (tested on Windows Server 2025). Not code-signed.

$macos_begin
The macOS files (Apple silicon and Intel; the tool and the C library) follow in this release, for the same version, built from the same commit and checked the same way. This notice goes away when they are out.
$macos_end

$begin
The Linux aarch64 files (64-bit ARM; the tool and the C library, glibc and musl) follow in this release, for the same version, built from the same commit and checked the same way. This notice goes away when they are out.
$end

The C library (\`include/dsd2pcm.h\`, shared and static libraries, a pkg-config file; ABI version 1), \`libdsd2pcm-$v-<platform>\` for the same platforms (on Linux with musl: musl 1.2.3 or later) and for Windows with MinGW-w64 (\`x86_64-windows-gnu\`, for gcc): \`.tar.gz\`, and \`.zip\` for Windows. On x86_64 Linux the static libraries are marked for the CET shadow stack. See [docs/c-api.md](https://github.com/$repo/blob/v$v/docs/c-api.md#binary-releases).

The source: \`dsd2pcm-$v-src.tar.gz\`, the tagged commit's whole tree (\`git archive --format=tar --prefix=dsd2pcm-$v/ v$v | gzip -n -9\` makes the same bytes).

The C library's source: \`libdsd2pcm-$v-src.tar.gz\`, the crates dsd2pcm and dsd2pcm-capi as a workspace of their own whose Cargo.lock lists only them, for \`cargo build --offline --locked --release -p dsd2pcm-capi\` with no network (\`.github/scripts/make-capi-src.sh\` on the tag makes the same bytes). See [docs/c-api.md](https://github.com/$repo/blob/v$v/docs/c-api.md#offline-source-build).

Verify a download: \`sha256sum -c <asset>.sha256\` and \`gh attestation verify <asset> -R $repo --signer-workflow $repo/.github/workflows/release.yml --source-ref refs/tags/v$v --deny-self-hosted-runners\`.

Built from $GITHUB_SHA.
EOF
    ;;
  arm)
    : "${VERSION:?}"
    cat <<EOF
Linux aarch64 (64-bit ARM), added after the other files, for the same version and from the same commit:

- \`dsd2pcm-$v-aarch64-linux.tar.gz\`: the tool, glibc 2.17 or later.
- \`dsd2pcm-$v-aarch64-linux-musl.tar.gz\`: the tool, statically linked (musl): any Linux, Alpine included.
- \`libdsd2pcm-$v-aarch64-linux.tar.gz\`, \`libdsd2pcm-$v-aarch64-linux-musl.tar.gz\`: the C library, glibc 2.17 or later, and musl 1.2.3 or later.
EOF
    ;;
  macos)
    : "${VERSION:?}"
    cat <<EOF
macOS, added after the other files, for the same version and from the same commit:

- \`dsd2pcm-$v-aarch64-macos.tar.gz\`: macOS 11 or later on Apple silicon. Signed with a Developer ID and notarised by Apple (the tool and the C library's \`libdsd2pcm.1.dylib\`).
- \`dsd2pcm-$v-x86_64-macos.tar.gz\`: macOS 11 or later on Intel. Signed and notarised the same way.
- \`libdsd2pcm-$v-aarch64-macos.tar.gz\`, \`libdsd2pcm-$v-x86_64-macos.tar.gz\`: the C library for both.
EOF
    ;;
  replace)
    notes=${2:?the file with the block}
    case "${3:-arm}" in
      arm) ;;
      macos) begin=$macos_begin end=$macos_end ;;
      *) echo "release-notes.sh: replace NOTES [arm|macos]" >&2; exit 2 ;;
    esac
    python3 -I -c '
import sys
begin, end, armfile = sys.argv[1:4]
text = sys.stdin.read()
i = text.find(begin)
j = text.find(end)
if i < 0 or j < i:
    sys.exit("release-notes.sh: the markers are not in the notes")
sys.stdout.write(text[:i] + open(armfile).read().rstrip("\n") + text[j + len(end):])
' "$begin" "$end" "$notes"
    ;;
  *)
    echo "usage: release-notes.sh page [CHANGELOG]|changelog [CHANGELOG]|main|arm|macos|replace FILE [arm|macos]" >&2
    exit 2
    ;;
esac
