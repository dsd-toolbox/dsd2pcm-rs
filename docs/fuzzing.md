[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Fuzzing

# Fuzzing

The `fuzz/` directory holds [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) targets.
It is a separate crate, outside the main workspace, and needs a nightly toolchain.

| Target | Input | Checks |
|---|---|---|
| `dsf_read` | arbitrary bytes as DSF | no panic; reads to the end with small, odd, zero and oversized request sizes; delivers exactly `ceil(samples / 8)` bytes per channel; reading never fails once the headers are accepted; heap growth stays proportional to the input |
| `dff_read` | arbitrary bytes as DSDIFF | as `dsf_read` |
| `salvage_dsf` | arbitrary bytes as DSF, salvage mode | no panic; whatever opens reads to the end without an error and delivers exactly `ceil(samples / 8)` bytes per channel; the gap list is at most `MAX_GAPS` long, sorted, non-overlapping and inside the audio; heap growth stays proportional to the input |
| `salvage_dff` | arbitrary bytes as DSDIFF, salvage mode | as `salvage_dsf` |
| `wav_read` | arbitrary bytes as WAV | as `dsf_read`, in frames; every sample is finite |
| `aiff_read` | arbitrary bytes as AIFF or AIFF-C | as `wav_read` |
| `id3_read` | arbitrary bytes as an ID3v2 tag | no panic; at most `MAX_FRAMES` frames; text the writer accepts is read back |
| `range_read` | arbitrary bytes opened for ranged reading (DSF or DSDIFF) | no panic; ranges inside the audio read; the first bytes equal the sequential reader's |
| `flac` | arbitrary bytes as FLAC | no panic; reads to the end with the same request sizes; delivers exactly the declared frame count unless a read fails (frames are decoded as they are read, so damaged audio is an error there); samples within full scale; memory bounded by one decoded block and one read's output |
| `flac_write` | arbitrary depth (16 or 24 bits), channel count (0 to 255), rate, compression level, verify mode, one Vorbis comment, write sizes (empty writes included), written as samples or as `S24le` bytes | settings the writer cannot take are errors, never panics; whatever it takes is written, and `FlacReader` reads back the same channels, rate, frame count and samples. Needs the `flac-encode` feature (libFLAC, built with cmake), which the fuzz crate turns on |
| `open_buffered` | arbitrary bytes, opened by every reader through a 1 MiB `BufReader` | opening reads the input a bounded number of times over (a reader that seeks once per chunk would refill the buffer for every chunk) |
| `round_trip` | arbitrary audio, channel counts, rates, write sizes and DSF metadata | the DSF, DFF and WAV writers' output reads back unchanged |
| `frames_convert` | arbitrary configuration (rate, cutoff, filter, channels, gain), frame bytes and run shape (one buffer or one per frame, with or without neighbours, any `first_frame`) | no panic; a bad shape is an error and writes nothing; output and clip counts are identical at every `SimdLevel::available()`, in either frame layout and either sample format |
| `convert_stream` | arbitrary DSD64, DSD128 or DSD256 bits, 1 to 3 channels, any options | the WAV bytes and clip counts are identical at every SIMD level with one thread and with three |
| `capi_frames` | `dsd2pcm_frames_new` and `dsd2pcm_frames_convert` with structs and buffers built from the input: NULL, short, long, misaligned and overlapping buffers, bad `struct_size` and lengths | every call returns a status and never `DSD2PCM_E_INTERNAL`; a refused call writes nothing; a valid run is accepted; frames given by pointer convert like the same frames in one buffer. The C interface's source is built into the fuzz crate as a module (`fuzz/src/lib.rs`), so the target runs it under the same sanitizers |

Its dependencies are checked with their own cargo-deny config, `fuzz/deny.toml`, which
also allows libFuzzer's NCSA licence; from the repository root:

<!-- docs-run: checkout=1 image=fedora-net timeout=7200 setup="dnf -y -q --setopt=install_weak_deps=False install gcc gcc-c++ make cmake git-core && .github/scripts/rust-setup.sh 1.100.0 && mkdir -p ~/.local && ln -s ~/.cargo/bin ~/.local/bin && curl -sSfL -o /tmp/deny.tar.gz https://github.com/EmbarkStudios/cargo-deny/releases/download/0.20.2/cargo-deny-0.20.2-x86_64-unknown-linux-musl.tar.gz && echo '9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f  /tmp/deny.tar.gz' | sha256sum -c && tar -C /tmp -xzf /tmp/deny.tar.gz && cp /tmp/cargo-deny-0.20.2-x86_64-unknown-linux-musl/cargo-deny ~/.cargo/bin/" -->
```sh
cargo deny --manifest-path fuzz/Cargo.toml check
```

## Setup

The fuzz crate builds libFLAC, so `cmake` and a C and C++ compiler must be installed.

<!-- docs-run: checkout=1 -->
```sh
rustup toolchain install nightly
cargo install cargo-fuzz
```

## Seed corpora

Small valid files made by the crate's own writers, and the FLAC test files of
`crates/dsd2pcm/tests/data/flac` with unknown-length and ID3 variants. From the repository
root:

<!-- docs-run: checkout=1 -->
```sh
cd fuzz
cargo run --release --bin make_seeds
```

This writes `fuzz/corpus/dsf_read`, `fuzz/corpus/dff_read`, `fuzz/corpus/wav_read` and
`fuzz/corpus/flac`.
The corpora and any `fuzz/artifacts` are not committed.

## Running

From the `fuzz` directory, one target for ten minutes on four processes:

<!-- docs-run: skip="fuzzes for 600 seconds on four processes by design (-max_total_time=600); the fuzz workflow runs every target for 60 seconds on a pull request and on main, for 10 minutes weekly, and ClusterFuzzLite runs 300 seconds on main and 3600 seconds nightly (docs/ci.md)" -->
```sh
cargo +nightly fuzz run -O dsf_read -- -fork=4 -max_total_time=600 -max_len=32768 -rss_limit_mb=2048 -malloc_limit_mb=2048 -timeout=10
```

Replace `dsf_read` with any target from the table above (all 14 targets).
A crash is saved under `fuzz/artifacts/`, and cargo-fuzz prints the exact command that
replays it. Every fixed finding also gets a regression test in `crates/dsd2pcm/tests/`, so
`cargo test` covers it without the fuzzer.

## Coverage

From the repository root. The command needs the settings in `fuzz/.cargo/config.toml`, which cargo
reads only inside the `fuzz` directory:

<!-- docs-run: checkout=1 -->
```sh
cd fuzz
rustup component add llvm-tools-preview --toolchain nightly
cargo +nightly fuzz coverage dsf_read
```

This replays the corpus and writes `fuzz/coverage/dsf_read/coverage.profdata` for
`llvm-cov`.

## See also

- [Development](development.md): the other checks
- [Design](design.md#robustness): how the parsers guard against bad input
- [Security policy](../SECURITY.md): reporting a vulnerability

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
