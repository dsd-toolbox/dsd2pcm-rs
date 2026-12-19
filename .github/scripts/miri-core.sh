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
# With an argument, only that part runs, so CI can run the parts as separate jobs (a whole
# run took 47 minutes on one core at 0.2.0; the CI limit for a job is 45):
#
#     .github/scripts/miri-core.sh [all | lib | lib:K/N | containers | flac-frames]
#
# lib:K/N runs shard K of N (1 <= K <= N) of the library's unit tests: the sorted list of the
# tests that are not skipped, every Nth one from the Kth. The N shards together run exactly
# the tests of `lib`, each once (`lib:list` prints the list, for checking that).
#
# Each part prints how long it took ("miri-core: PART took N s"), for sizing the jobs.
set -euo pipefail

part=${1:-all}
shard=""
case "$part" in
    all | lib | lib:list | containers | flac-frames) ;;
    lib:[1-9]*/[1-9]*) shard=${part#lib:}; part=lib ;;
    *) echo "usage: $0 [all | lib | lib:K/N | containers | flac-frames]" >&2; exit 2 ;;
esac
if [[ -n $shard ]] && (( ${shard%/*} > ${shard#*/} )); then echo "$0: shard $shard: K is above N" >&2; exit 2; fi
want() { [[ $part == all || $part == "$1" ]]; }
timed() {
    local name=$1 t0=$SECONDS
    shift
    "$@"
    echo "miri-core: $name took $((SECONDS - t0)) s"
}

export DSD2PCM_SIMD=generic
# Miri isolates the program from the host environment; let the level through.
export MIRIFLAGS="${MIRIFLAGS:--Zmiri-env-forward=DSD2PCM_SIMD}"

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
# The library's tests that are not skipped, one name per line, sorted (listing runs no test).
lib_list() {
    cargo miri test --locked -p dsd2pcm --lib -- --list --format terse 2> /dev/null |
        sed -n 's/: test$//p' | grep -vF -f <(printf '%s\n' "${lib_skips[@]}") | LC_ALL=C sort
}
if [[ $part == lib:list ]]; then
    lib_list
    exit 0
fi
if want lib; then
    if [[ -z $shard ]]; then
        skips=()
        for s in "${lib_skips[@]}"; do skips+=(--skip "$s"); done
        timed lib cargo miri test --locked -p dsd2pcm --lib -- "${skips[@]}"
    else
        k=${shard%/*} n=${shard#*/}
        mapfile -t names < <(lib_list | awk -v k="$k" -v n="$n" '(NR - 1) % n == k - 1')
        [[ ${#names[@]} -gt 0 ]] || { echo "$0: shard $shard has no tests" >&2; exit 1; }
        echo "miri-core: lib shard $shard: ${#names[@]} tests"
        timed "lib $shard" cargo miri test --locked -p dsd2pcm --lib -- --exact "${names[@]}"
    fi
fi

# Integration tests: the containers' parsers and writers, FLAC, the frames API's argument
# checks. Not run: identity, pysacd, progress and frames_alloc, which convert seconds of
# audio in every test, and soak. Skipped: output_counts_past_32_bits_do_not_panic, which
# converts a whole 1 MiB block (3 seconds of DSD64) with two filters before the error it
# checks for, over 50 minutes.
if want containers; then
    timed containers cargo miri test --locked -p dsd2pcm --test containers -- \
        --skip output_counts_past_32_bits_do_not_panic
fi
if want flac-frames; then
    for t in flac frames; do
        timed "$t" cargo miri test --locked -p dsd2pcm --test "$t"
    done
fi
