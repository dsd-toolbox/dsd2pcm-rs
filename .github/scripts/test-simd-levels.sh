#!/bin/bash
# The workspace's tests once per SIMD level this CPU has, each forced with DSD2PCM_SIMD, so
# the golden hashes and the identity tests run on every kernel. Output must be the same at
# every level (AGENTS.md, "Output stability").
#
#     .github/scripts/test-simd-levels.sh [CARGO TEST ARGS...]
#
# On x86 and x86_64 (from `rustc -vV`, or the --target in the arguments) the levels are
# generic, sse2, avx2 and avx2fma. On Linux a level the CPU lacks fails the job instead of being
# skipped: DSD2PCM_SIMD only lowers the level, so a missing feature would run a lower one and
# pass without testing it. On aarch64 the levels are generic and neon (every aarch64 CPU has
# NEON and FMA); elsewhere there is one level, generic.
set -euo pipefail

target=$(rustc -vV | sed -n 's/^host: //p')
prev=
for a in "$@"; do
    [[ "$prev" == --target ]] && target=$a
    [[ "$a" == --target=* ]] && target=${a#--target=}
    prev=$a
done

case "$target" in
    x86_64-* | i686-* | i586-*) levels=(generic sse2 avx2 avx2fma) ;;
    aarch64-*) levels=(generic neon) ;;
    *) levels=(generic) ;;
esac

# DSD2PCM_LEVELS="generic sse2" runs only those levels (a CI shard); a name this target does not have is an error, so a shard cannot silently test nothing.
if [[ -n "${DSD2PCM_LEVELS:-}" ]]; then
    read -ra want <<< "$DSD2PCM_LEVELS"
    for w in "${want[@]}"; do
        [[ " ${levels[*]} " == *" $w "* ]] || { echo "::error::level $w is not a level of $target (${levels[*]})"; exit 1; }
    done
    levels=("${want[@]}")
fi

# CPUINFO overrides the file read (the selftest points it at a fake one). Each x86 level needs
# its own features, so a shard that runs only avx2 or avx2fma is checked too.
cpuinfo=${CPUINFO:-/proc/cpuinfo}
case "$target" in
    x86_64-* | i686-* | i586-*)
        if [[ -r "$cpuinfo" ]]; then
            for level in "${levels[@]}"; do
                case "$level" in
                    sse2) need=(sse2) ;;
                    avx2) need=(avx2) ;;
                    avx2fma) need=(avx2 fma) ;;
                    *) need=() ;;
                esac
                for f in "${need[@]}"; do
                    grep -qw "$f" "$cpuinfo" || { echo "::error::this CPU has no $f: cannot test SIMD level $level"; exit 1; }
                done
            done
        fi
        ;;
esac

# DSD2PCM_SELFTEST=1 stops after the CPU check (no cargo test).
[[ -n "${DSD2PCM_SELFTEST:-}" ]] && exit 0

# DSD2PCM_PARALLEL=1 (CI): build the test binaries once, then run every level at the same time as separate processes (the level is an
# environment variable of the process), so the job costs one build plus the slowest level instead of the levels one after the other.
# Each level's output is printed whole, in order, afterwards; one failed level fails the script.
if [[ "${DSD2PCM_PARALLEL:-}" == 1 ]]; then
    cargo test --workspace --locked --no-run "$@"
    logdir=$(mktemp -d)
    pids=()
    for level in "${levels[@]}"; do
        DSD2PCM_SIMD=$level cargo test --workspace --locked "$@" >"$logdir/$level.log" 2>&1 &
        pids+=($!)
    done
    rc=0
    for i in "${!levels[@]}"; do
        code=0
        wait "${pids[$i]}" || code=$?
        echo "::group::cargo test, DSD2PCM_SIMD=${levels[$i]} ($target): exit $code"
        cat "$logdir/${levels[$i]}.log"
        echo "::endgroup::"
        [[ $code == 0 ]] || rc=1
    done
    rm -rf "$logdir"
    exit $rc
fi

for level in "${levels[@]}"; do
    echo "::group::cargo test, DSD2PCM_SIMD=$level ($target)"
    DSD2PCM_SIMD=$level cargo test --workspace --locked "$@"
    echo "::endgroup::"
done
