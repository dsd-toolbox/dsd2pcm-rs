#!/bin/bash
# The x86_64 tests of a pull request in one job: three lanes at the same time, each its own build directory or profile, so the job costs the
# slowest lane and not the sum (the lanes were three jobs, which cost more runner minutes in all than the one job before them):
#   levels  every SIMD level, test binaries built once, levels run side by side (test-simd-levels.sh with DSD2PCM_PARALLEL=1);
#   release the workspace tests in a consumer's release profile;
#   flac    short soak, then the FLAC output tests (features flac-encode, a build directory of their own).
# Every command of the job before the split is in exactly one lane. Each lane's output is printed whole afterwards; one failed lane fails the job.
set -uo pipefail
logdir=$(mktemp -d)

levels() { DSD2PCM_PARALLEL=1 .github/scripts/test-simd-levels.sh; }
release() {
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true \
        cargo test --workspace --locked --release
}
flac() {
    export CARGO_TARGET_DIR=target-flac
    DSD2PCM_SOAK_ITERATIONS=1000 cargo test --locked -p dsd2pcm --features flac-encode --test soak -- --ignored --nocapture --test-threads=1 || return 1
    cargo test --locked -p dsd2pcm --features flac-encode --lib flac_write || return 1
    cargo test --locked -p dsd2pcm-capi --features flac-encode --lib output_format || return 1
    cargo test --locked -p dsd2pcm-cli --features flac-encode --test args
}

lanes=(levels release flac)
pids=()
for lane in "${lanes[@]}"; do
    "$lane" >"$logdir/$lane.log" 2>&1 &
    pids+=($!)
done
rc=0
for i in "${!lanes[@]}"; do
    code=0
    wait "${pids[$i]}" || code=$?
    echo "::group::lane ${lanes[$i]}: exit $code"
    cat "$logdir/${lanes[$i]}.log"
    echo "::endgroup::"
    [[ $code == 0 ]] || rc=1
done
rm -rf "$logdir"
exit $rc
