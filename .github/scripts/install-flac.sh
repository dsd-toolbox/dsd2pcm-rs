#!/bin/bash
# Installs the reference `flac` tool (libFLAC), the judge of our FLAC output in
# crates/dsd2pcm/tests/flac_output.rs, on a GitHub runner, and prints its version:
# Linux with apt, macOS with Homebrew, Windows from the official archive, pinned by its SHA-256.
# On Windows it prints the folder to put on the PATH as the last line.
set -euo pipefail
case "$(uname -s)" in
Linux)
    sudo apt-get update -q >&2
    sudo apt-get install -y -q --no-install-recommends flac >&2
    flac --version
    ;;
Darwin)
    HOMEBREW_NO_AUTO_UPDATE=1 brew install -q flac >&2
    flac --version
    ;;
MINGW* | MSYS*)
    v=1.5.0
    d=$(cygpath -u "$RUNNER_TEMP")
    curl -sSfL --proto =https --tlsv1.2 --retry 3 -o "$d/flac.zip" "https://ftp.osuosl.org/pub/xiph/releases/flac/flac-$v-win.zip"
    echo "53f1500f0d6e7c61379d7fee50d4a9f7f504c650009506d9ba015530d76c0dde  $d/flac.zip" | sha256sum -c >&2
    (cd "$d" && python -I -m zipfile -e flac.zip .)
    "$d/flac-$v-win/Win64/flac.exe" --version >&2
    cygpath -w "$d/flac-$v-win/Win64"
    ;;
*)
    echo "install-flac.sh: unknown system $(uname -s)" >&2
    exit 1
    ;;
esac
