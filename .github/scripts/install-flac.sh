#!/bin/bash
# Installs the reference tools `flac` and `metaflac` (libFLAC), the judges of our FLAC output in
# crates/dsd2pcm/tests/flac_output.rs and flac_tags.rs, on a GitHub runner, and prints the version.
# The same release on every system, from its publisher, pinned by SHA-256: on Linux and macOS
# built from the source archive into /usr/local/bin, on Windows the published programs. On
# Windows the last line it prints is the folder to put on the PATH.
set -euo pipefail
v=1.5.0
from=https://ftp.osuosl.org/pub/xiph/releases/flac
get() { # FILE SHA256: downloads it into the current folder and checks it
    curl -sSfL --proto =https --tlsv1.2 --retry 3 -o "$1" "$from/$1"
    # By system, not by which tool is there: macOS 26 has a sha256sum of its own, whose -c does
    # not read the list from standard input.
    if [[ "$(uname -s)" == Darwin ]]; then
        echo "$2  $1" | shasum -a 256 -c >&2
    else
        echo "$2  $1" | sha256sum -c >&2
    fi
}
case "$(uname -s)" in
Linux | Darwin)
    d=$(mktemp -d)
    cd "$d"
    get "flac-$v.tar.xz" f2c1c76592a82ffff8413ba3c4a1299b6c7ab06c734dee03fd88630485c2b920
    tar -xJf "flac-$v.tar.xz"
    cd "flac-$v"
    if ! { ./configure --disable-shared --disable-ogg --disable-cpplibs --disable-programs-manpages \
        --disable-doxygen-docs --disable-examples && make -j 4; } > "$d/log" 2>&1; then
        tail -n 40 "$d/log" >&2
        exit 1
    fi
    sudo mkdir -p /usr/local/bin
    sudo install -m 0755 src/flac/flac src/metaflac/metaflac /usr/local/bin/
    cd /
    rm -rf "$d"
    [[ "$(command -v flac)" == /usr/local/bin/flac ]] || { echo "another flac comes first on the PATH: $(command -v flac)" >&2; exit 1; }
    flac --version
    [[ "$(flac --version)" == "flac $v" && "$(metaflac --version)" == "metaflac $v" ]]
    ;;
MINGW* | MSYS*)
    cd "$(cygpath -u "$RUNNER_TEMP")"
    get "flac-$v-win.zip" 53f1500f0d6e7c61379d7fee50d4a9f7f504c650009506d9ba015530d76c0dde
    python -I -m zipfile -e "flac-$v-win.zip" .
    "flac-$v-win/Win64/flac.exe" --version >&2
    "flac-$v-win/Win64/metaflac.exe" --version >&2
    cygpath -w "$PWD/flac-$v-win/Win64"
    ;;
*)
    echo "install-flac.sh: unknown system $(uname -s)" >&2
    exit 1
    ;;
esac
