#!/bin/sh
# SPDX-License-Identifier: MIT OR Apache-2.0
# Checks of the C interface, run from the repository root:
#   crates/dsd2pcm-capi/check.sh
# 1. include/dsd2pcm.h is what cbindgen generates from the sources (CBINDGEN names the
#    cbindgen binary; default: cbindgen on PATH).
# 2. Every tests/*.c (smoke.c, minimal.c, leakloop.c, struct_size.c) and
#    examples/convert.c builds against the header and the static library with -Wall
#    -Wextra -Werror under gcc and clang (CCS lists the compilers), and passes; the C++
#    compiler accepts the header and its init macros.
# 3. smoke.c, struct_size.c and leakloop.c (LEAKLOOP_ITERATIONS times, default 100) under
#    clang with AddressSanitizer, LeakSanitizer and UndefinedBehaviorSanitizer, unless
#    ASAN=0. The
#    sanitizer runtime is clang's shared one (-shared-libasan), preloaded.
# 4. FLAC output (examples/convert_flac.c): the default library answers DSD2PCM_E_NOT_BUILT
#    (the example exits 3); with `flac` and `cmake` installed (or CHECK_FLAC=1, which makes
#    them required) a second library built with feature flac-encode converts the smoke
#    file to FLAC, which `flac -t` accepts and `flac -d` turns into the WAV's samples.
# Also: the static library holds no claxon symbols (.github/scripts/check-capi-no-claxon.sh).
set -eu

crate=crates/dsd2pcm-capi
cbindgen=${CBINDGEN:-cbindgen}
ccs=${CCS:-gcc clang}
target=${CARGO_TARGET_DIR:-target}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "== header"
"$cbindgen" --quiet --config "$crate/cbindgen.toml" --crate dsd2pcm-capi \
    --output "$work/dsd2pcm.h"
if ! cmp -s "$work/dsd2pcm.h" "$crate/include/dsd2pcm.h"; then
    diff -u "$crate/include/dsd2pcm.h" "$work/dsd2pcm.h" || true
    echo "include/dsd2pcm.h is out of date: regenerate it with cbindgen (see cbindgen.toml)" >&2
    exit 1
fi

echo "== static library"
libs=$(cargo rustc --release -q -p dsd2pcm-capi --lib --crate-type staticlib \
    -- --print native-static-libs 2>&1 | sed -n 's/.*native-static-libs: //p' | tail -n 1)
lib="$target/release/libdsd2pcm.a"
test -f "$lib"
# Built for this package alone, without the `flac` feature: no claxon code in it. (A
# workspace build turns the feature on through the command-line tool.)
.github/scripts/check-capi-no-claxon.sh "$lib"

for cc in $ccs; do
    echo "== $cc"
    for src in "$crate"/tests/*.c "$crate/examples/convert.c"; do
        name=$(basename "$src" .c)
        # shellcheck disable=SC2086
        "$cc" -std=c11 -O2 -Wall -Wextra -Werror -I "$crate/include" \
            "$src" "$lib" $libs -o "$work/$name-$cc"
    done
    for t in "$crate"/tests/*.c; do
        "$work/$(basename "$t" .c)-$cc"
    done
    # The smoke test with a directory keeps its DSF file for the example to convert.
    "$work/smoke-$cc" "$work"
    "$work/convert-$cc" "$work/dsd2pcm-smoke.dsf" "$work/convert.wav"
    "$cc" -std=c11 -O2 -Wall -Wextra -Werror -I "$crate/include" \
        "$crate/examples/convert_flac.c" "$lib" $libs -o "$work/convert_flac-$cc"
    rc=0
    "$work/convert_flac-$cc" "$work/dsd2pcm-smoke.dsf" "$work/nolib.flac" || rc=$?
    if [ "$rc" != 3 ] || [ -e "$work/nolib.flac" ]; then
        echo "convert_flac on a library without FLAC output: exit $rc, expected 3 and no file" >&2
        exit 1
    fi
done

if { command -v flac >/dev/null && command -v cmake >/dev/null; } || [ "${CHECK_FLAC:-0}" = 1 ]; then
    echo "== FLAC output (feature flac-encode)"
    # A separate target directory: the default library above stays as it is.
    ftarget="$work/flac-target"
    flibs=$(CARGO_TARGET_DIR="$ftarget" cargo rustc --release -q -p dsd2pcm-capi --lib \
        --crate-type staticlib --features flac-encode -- --print native-static-libs 2>&1 \
        | sed -n 's/.*native-static-libs: //p' | tail -n 1)
    flib="$ftarget/release/libdsd2pcm.a"
    test -f "$flib"
    cc=${ccs%% *}
    # shellcheck disable=SC2086
    "$cc" -std=c11 -O2 -Wall -Wextra -Werror -I "$crate/include" \
        "$crate/examples/convert_flac.c" "$flib" $flibs -o "$work/convert_flac-flac"
    "$work/convert_flac-flac" "$work/dsd2pcm-smoke.dsf" "$work/out.flac"
    flac -s -t "$work/out.flac"
    flac -s -d --force-raw-format --endian=little --sign=signed -o "$work/out.raw" "$work/out.flac"
    # The WAV of the same settings (the example's 176.4 kHz) ends in the same samples.
    "$work/convert-$cc" "$work/dsd2pcm-smoke.dsf" "$work/same.wav" >/dev/null 2>&1
    tail -c "$(wc -c < "$work/out.raw")" "$work/same.wav" | cmp - "$work/out.raw" || {
        echo "flac -d of the FLAC output differs from the WAV samples" >&2
        exit 1
    }
fi

echo "== C++ (header and init macros)"
printf '#include "dsd2pcm.h"\nint main() { dsd2pcm_run r = DSD2PCM_RUN_INIT;\n  return dsd2pcm_abi_version() == DSD2PCM_ABI_VERSION && r.struct_size == sizeof r ? 0 : 1; }\n' \
    > "$work/hdr.cpp"
"${CXX:-g++}" -std=c++11 -Wall -Wextra -Werror -I "$crate/include" "$work/hdr.cpp" "$lib" $libs \
    -o "$work/hdr-cpp"
"$work/hdr-cpp"

if [ "${ASAN:-1}" != 0 ]; then
    echo "== clang AddressSanitizer + UndefinedBehaviorSanitizer"
    rt=$(clang -print-file-name=libclang_rt.asan.so)
    if [ ! -f "$rt" ]; then
        rt=$(find "$(clang -print-resource-dir)/lib" -name 'libclang_rt.asan*.so' | head -n 1)
    fi
    for t in smoke struct_size; do
        # shellcheck disable=SC2086
        clang -std=c11 -O1 -g -fno-omit-frame-pointer -Wall -Wextra -Werror \
            -fsanitize=address,undefined -fno-sanitize-recover=all -shared-libasan \
            -I "$crate/include" "$crate/tests/$t.c" "$lib" $libs -o "$work/$t-asan"
        env LD_PRELOAD="$rt" ASAN_OPTIONS=detect_leaks=1:abort_on_error=1 \
            "$work/$t-asan" "$work"
    done
    # shellcheck disable=SC2086
    clang -std=c11 -O1 -g -fno-omit-frame-pointer -Wall -Wextra -Werror \
        -fsanitize=address,undefined -fno-sanitize-recover=all -shared-libasan \
        -I "$crate/include" "$crate/tests/leakloop.c" "$lib" $libs -o "$work/leakloop-asan"
    env LD_PRELOAD="$rt" ASAN_OPTIONS=detect_leaks=1:abort_on_error=1 \
        "$work/leakloop-asan" "${LEAKLOOP_ITERATIONS:-100}" "$work"
fi
echo "C interface checks passed"
