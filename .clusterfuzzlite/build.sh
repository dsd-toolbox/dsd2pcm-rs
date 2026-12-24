#!/bin/bash -eu
# Build the cargo-fuzz targets for ClusterFuzzLite. make_seeds writes the
# smoke-test inputs and is not a fuzz target.
cd "$SRC/dsd2pcm"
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
