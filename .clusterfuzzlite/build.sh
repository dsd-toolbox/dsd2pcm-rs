#!/bin/bash -eu
# Build the cargo-fuzz targets for ClusterFuzzLite. make_seeds writes the
# smoke-test inputs and is not a fuzz target.
cd "$SRC/dsd2pcm"
# The base image sets -DFUZZING_BUILD_MODE_UNSAFE_FOR_PRODUCTION for C code. libFLAC
# then expects the fuzz harness of its own oss-fuzz tree to define alloc_check_*,
# which this project does not have: the link of flac_write and round_trip fails.
# Build the bundled libFLAC without that macro.
CFLAGS="${CFLAGS//-DFUZZING_BUILD_MODE_UNSAFE_FOR_PRODUCTION/}"
CXXFLAGS="${CXXFLAGS//-DFUZZING_BUILD_MODE_UNSAFE_FOR_PRODUCTION/}"
export CFLAGS CXXFLAGS
cargo fuzz build -O
mapfile -t targets < <(cargo fuzz list)
for t in "${targets[@]}"; do
    if [[ "$t" == make_seeds ]]; then
        continue
    fi
    src="fuzz/target/x86_64-unknown-linux-gnu/release/$t"
    if [[ ! -f "$src" ]]; then
        src="fuzz/target/release/$t"
    fi
    cp "$src" "$OUT/$t"
done
