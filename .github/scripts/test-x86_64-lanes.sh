#!/bin/bash
# The x86_64 tests of a pull request in one job: three lanes at the same time, each its own build directory or profile, so the job costs the
# slowest lane and not the sum (the lanes were three jobs, which cost more runner minutes in all than the one job before them):
#   levels  every SIMD level one after the other (test-simd-levels.sh), in the default build directory;
#   release the workspace tests in a consumer's release profile, in a build directory of its own;
#   flac    short soak, then the FLAC output tests with the reference `flac` tool required, in a build directory of its own.
# Each lane has its own build directory because the tests write fixed paths under CARGO_TARGET_TMPDIR (target/tmp/...): two lanes or two levels
# in one build directory at the same time overwrite each other's files (cli no_clobber failed that way when the levels ran side by side).
# Every command of the job before the split is in exactly one lane. Each lane's output is printed whole afterwards; one failed lane fails the job.
set -uo pipefail
logdir=$(mktemp -d)

levels() { .github/scripts/test-simd-levels.sh; }
release() {
    export CARGO_TARGET_DIR=target-release
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true \
        cargo test --workspace --locked --release
}
flac() {
    export CARGO_TARGET_DIR=target-flac
    DSD2PCM_SOAK_ITERATIONS=1000 cargo test --locked -p dsd2pcm --features flac-encode --test soak -- --ignored --nocapture --test-threads=1 || return 1
    cargo test --locked -p dsd2pcm --features flac-encode --lib flac_write || return 1
    DSD2PCM_NEED_FLAC=1 cargo test --locked -p dsd2pcm --features flac-encode --test flac_output --test flac_tags || return 1
    cargo test --locked -p dsd2pcm-capi --no-default-features --lib output_format || return 1
    cargo test --locked -p dsd2pcm-cli --no-default-features --features flac --test args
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
