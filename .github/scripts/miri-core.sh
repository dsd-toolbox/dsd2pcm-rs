#!/bin/bash
# The core crate's tests under Miri (docs/testing.md), at the generic kernel level: the
# library's unit tests and the integration tests that convert little audio. Run from the
# repository root with a nightly that has Miri:
#
#     RUSTUP_TOOLCHAIN=nightly-2026-11-01 .github/scripts/miri-core.sh
#
# Tests too slow under Miri (it interprets every operation, about a thousand times slower
# than native code) are left out: in the integration tests with
# #[cfg_attr(miri, ignore = "...")] beside the test, and the library's kernel proofs and
# one integration test below with --skip. All of them run natively on every pull request,
# at every SIMD level.
#
# With an argument, only that part runs, so CI can run the parts as separate jobs:
#
#     .github/scripts/miri-core.sh [all | short | lib | lib:K/N | containers | containers:K/N
#         | flac | flac:K/N | frames | frames:K/N | flac-frames | capi | capi:K/N]
#
# PART:K/N runs shard K of N (1 <= K <= N): the sorted list of the tests that part would
# run, every Nth one from the Kth. The N shards together run exactly that part, each test
# once (`lib:list` prints the library list and runs nothing). `short` is the pre-merge
# subset: the ID3 parser, the decimator dispatch and the FLAC writer's argument checks, in one library build. `flac-frames`
# is flac and frames together, which the release candidate gate still runs as one part.
# `all` does not include `capi`: the gate
# runs the C interface itself and then this script.
#
# MIRI_CORE_PARSE=1 prints the parsed part and exits before any build. `--self-test`
# checks the parser and the shard split, and does not build.
#
# `--check-shards` lists each sharded part once (no test runs) and checks that its shards
# together hold exactly the unsharded list, each test once, and that the shard counts equal
# the ones in the candidate gate's matrix (.forgejo/workflows/candidate-gate.yml).
#
# Each part prints how long it took ("miri-core: PART took N s"), for sizing the jobs.
set -euo pipefail

if [[ ${1:-} == --self-test ]]; then
    fail=0
    check() { # WANT ARGS...
        local want=$1 got
        shift
        got=$(MIRI_CORE_PARSE=1 "$0" "$@" 2>&1) || { echo "FAIL $* (exit $?)"; fail=1; return; }
        if [[ $got == "$want" ]]; then echo "ok   $*"; else echo "FAIL $*: got [$got] want [$want]"; fail=1; fi
    }
    check 'part=all shard='
    check 'part=lib shard=' lib
    check 'part=lib shard=2/5' 'lib:2/5'
    check 'part=containers shard=4/4' 'containers:4/4'
    check 'part=flac shard=1/2' 'flac:1/2'
    check 'part=frames shard=' frames
    check 'part=flac-frames shard=' flac-frames
    check 'part=capi shard=3/3' 'capi:3/3'
    check 'part=short shard=' short
    check 'part=lib:list shard=' 'lib:list'
    for bad in 'lib:0/5' 'lib:6/5' 'no-such' 'flac-frames:1/2'; do
        if MIRI_CORE_PARSE=1 "$0" "$bad" >/dev/null 2>&1; then echo "FAIL $bad was accepted"; fail=1; else echo "ok   reject $bad"; fi
    done
    s1=$(printf '%s\n' a b c d e | awk '(NR - 1) % 2 == 0')
    s2=$(printf '%s\n' a b c d e | awk '(NR - 1) % 2 == 1')
    [[ $s1 == $'a\nc\ne' && $s2 == $'b\nd' ]] && echo "ok   shard split" || { echo "FAIL shard split [$s1] [$s2]"; fail=1; }
    exit "$fail"
fi

# Unit tests of the library. Skipped, each 5 minutes or more under Miri, all arithmetic on
# long inputs or every table with no unsafe code or I/O (skipped here rather than marked
# in the sources, so the kernels' files stay as they are):
# - decimator::tests::lanes_match_ordered: every lane layout against the ordered kernels;
# - decimator::tests::s1_chunks_match_bytes: every stage-1 chunking of long inputs;
# - decimator::tests::sums_are_exact: the exactness proofs over every table;
# - decimator::tests::plans_match_reference and precise_plans_match_the_design: every
#   plan against the integer reference, over an hour each;
# - filters::pysacd::tests::floats_match_the_reference_at_every_simd_level and
#   render_matches_the_stream: seconds of audio through pysacd's filter.
lib_skips=(
    decimator::tests::lanes_match_ordered
    decimator::tests::s1_chunks_match_bytes
    decimator::tests::sums_are_exact
    decimator::tests::plans_match_reference
    decimator::tests::precise_plans_match_the_design
    filters::pysacd::tests::floats_match_the_reference_at_every_simd_level
    filters::pysacd::tests::render_matches_the_stream
)

if [[ ${1:-} == --check-shards ]]; then
    export DSD2PCM_SIMD=generic
    export MIRIFLAGS="${MIRIFLAGS:--Zmiri-env-forward=DSD2PCM_SIMD}"
    fail=0
    # PART SHARDS SKIP-NAMES-OR-- CARGO-ARGS...
    check_part() {
        local name=$1 n=$2 skips=$3 all k got want gate
        shift 3
        if [[ $skips == -- ]]; then skips=""; fi
        all=$(cargo miri test --locked "$@" -- --list --format terse 2>/dev/null | sed -n 's/: test$//p' | LC_ALL=C sort) \
            || { echo "FAIL listing $name failed"; fail=1; return; }
        if [[ -n $skips ]]; then
            local sk
            while IFS= read -r sk; do
                if ! printf '%s\n' "$all" | grep -qxF "$sk"; then echo "FAIL $name: the skip name $sk is not in the listing"; fail=1; return; fi
            done <<<"$skips"
            all=$(printf '%s\n' "$all" | grep -vxF "$skips" || true)
        fi
        all=$(printf '%s\n' "$all" | sed '/^$/d')
        if [[ -z $all ]]; then echo "FAIL $name: the listing has no tests"; fail=1; return; fi
        if (($(printf '%s\n' "$all" | wc -l) < n)); then echo "FAIL $name: $(printf '%s\n' "$all" | wc -l) tests for $n shards, a shard would be empty"; fail=1; return; fi
        got=$(for ((k = 1; k <= n; k++)); do printf '%s\n' "$all" | awk -v k="$k" -v n="$n" '(NR - 1) % n == k - 1'; done | LC_ALL=C sort)
        want=$(printf '%s\n' "$all" | LC_ALL=C sort)
        if [[ $got != "$want" ]]; then echo "FAIL $name: the $n shards are not the unsharded list"; fail=1; return; fi
        if [[ -n $(printf '%s\n' "$got" | uniq -d) ]]; then echo "FAIL $name: a test is listed twice"; fail=1; return; fi
        # The K of each "name:K/N" entry of the matrix must be exactly 1..N, each once.
        gate=$(grep -o "part: \"$name:[0-9]*/[0-9]*\"" "$(dirname "$0")/../../.forgejo/workflows/candidate-gate.yml" | sed 's/.*:\([0-9]*\)\/\([0-9]*\)"/\1 \2/' | LC_ALL=C sort -k1,1n | tr '\n' ',' || true)
        want=$(for ((k = 1; k <= n; k++)); do printf '%s %s,' "$k" "$n"; done)
        if [[ $gate != "$want" ]]; then echo "FAIL $name: the gate matrix entries are [$gate], want 1..$n of $n each once"; fail=1; return; fi
        echo "ok   $name: $n shards, $(printf '%s\n' "$all" | wc -l) tests, each once"
    }
    skips=$(printf '%s\n' "${lib_skips[@]}")
    check_part lib 12 "$skips" -p dsd2pcm --lib
    check_part containers 4 output_counts_past_32_bits_do_not_panic -p dsd2pcm --test containers
    check_part capi 3 -- -p dsd2pcm-capi
    exit "$fail"
fi

part=${1:-all}
shard=""
case "$part" in
    all | short | lib | lib:list | containers | flac | frames | flac-frames | capi) ;;
    lib:[1-9]*/[1-9]* | containers:[1-9]*/[1-9]* | flac:[1-9]*/[1-9]* | frames:[1-9]*/[1-9]* | capi:[1-9]*/[1-9]*)
        shard=${part#*:}
        part=${part%%:*}
        ;;
    *) echo "usage: $0 [all | short | lib | lib:K/N | containers | containers:K/N | flac | flac:K/N | frames | frames:K/N | flac-frames | capi | capi:K/N]" >&2; exit 2 ;;
esac
if [[ -n $shard && ${shard%/*} -gt ${shard#*/} ]]; then echo "$0: shard $shard: K is above N" >&2; exit 2; fi
if [[ ${MIRI_CORE_PARSE:-} == 1 ]]; then printf 'part=%s shard=%s\n' "$part" "$shard"; exit 0; fi

want() { [[ $part == all || $part == "$1" ]]; }
timed() {
    local name=$1 t0=$SECONDS
    shift
    "$@"
    echo "miri-core: $name took $((SECONDS - t0)) s"
}
pick() { awk -v k="${1%/*}" -v n="${1#*/}" '(NR - 1) % n == k - 1'; }

export DSD2PCM_SIMD=generic
# Miri isolates the program from the host environment; let the level through.
export MIRIFLAGS="${MIRIFLAGS:--Zmiri-env-forward=DSD2PCM_SIMD}"

# $1 label; the rest is `cargo miri test` arguments before the filter. skip_names lists
# tests to leave out (they are not #[ignore], so --list would still offer them).
run_tests() {
    local name=$1
    shift
    if [[ -z $shard ]]; then
        local args=() s
        for s in "${skip_names[@]+"${skip_names[@]}"}"; do args+=(--skip "$s"); done
        timed "$name" cargo miri test --locked "$@" -- "${args[@]}"
        return
    fi
    local listed
    listed=$(cargo miri test --locked "$@" -- --list --format terse 2>/dev/null | sed -n 's/: test$//p' | LC_ALL=C sort) \
        || { echo "$0: listing $name failed" >&2; exit 1; }
    if [[ ${#skip_names[@]} -gt 0 ]]; then
        listed=$(printf '%s\n' "$listed" | grep -vxF -f <(printf '%s\n' "${skip_names[@]}") || true)
    fi
    local names=()
    mapfile -t names < <(printf '%s\n' "$listed" | sed '/^$/d' | pick "$shard")
    [[ ${#names[@]} -gt 0 ]] || { echo "$0: shard $shard of $name has no tests" >&2; exit 1; }
    echo "miri-core: $name shard $shard: ${#names[@]} tests"
    timed "$name $shard" cargo miri test --locked "$@" -- --exact "${names[@]}"
}

# The pre-merge subset. One library build: the ID3 parser, the decimator dispatch and the FLAC writer's
# argument checks (the wrapper only; libFLAC is C and Miri cannot run it).
# The full parts, including the C interface, run on GitHub and in the release candidate gate.
if [[ $part == short ]]; then
    # One filter belongs to cargo. Further filters go to the test harness, after `--`.
    # The FLAC writer's Rust wrapper too (feature flac-encode): only the test that stops
    # before libFLAC, which Miri cannot run (it is C code). The other writer tests, and the
    # fuzz target and the soak, call libFLAC and run outside Miri.
    timed short cargo miri test --locked -p dsd2pcm --lib --features flac-encode -- id3:: decimator::dispatch:: flac_write::tests::wrapper_refuses_bad_settings_before_libflac
    exit 0
fi

# The library's tests that are not skipped, one name per line, sorted (listing runs no test).
if [[ $part == lib:list ]]; then
    cargo miri test --locked -p dsd2pcm --lib -- --list --format terse 2>/dev/null |
        sed -n 's/: test$//p' | grep -vxF -f <(printf '%s\n' "${lib_skips[@]}") | LC_ALL=C sort
    exit 0
fi

skip_names=()
if want lib || [[ -n $shard && $part == lib ]]; then
    skip_names=("${lib_skips[@]}")
    run_tests lib -p dsd2pcm --lib
fi
if want containers; then
    # Converts a whole 1 MiB block (3 seconds of DSD64) with two filters, over 50 minutes.
    skip_names=(output_counts_past_32_bits_do_not_panic)
    run_tests containers -p dsd2pcm --test containers
fi
# Not run with these: identity, pysacd, progress and frames_alloc, which convert seconds of
# audio in every test, and soak. flac-frames is the two integration tests as one gate part.
if [[ $part == all || $part == flac || $part == flac-frames ]]; then
    skip_names=()
    run_tests flac -p dsd2pcm --test flac
fi
if [[ $part == all || $part == frames || $part == flac-frames ]]; then
    skip_names=()
    run_tests frames -p dsd2pcm --test frames
fi
# Not part of `all`: the release candidate gate runs the C interface on its own, then `all`.
if [[ $part == capi ]]; then
    skip_names=()
    run_tests capi -p dsd2pcm-capi
fi
