# flac-compare

Measurement harness for the decision to move the `flac` feature from `claxon` to `flac-codec`
(issue 249). Not part of the workspace, not published, not built by the product's checks.

    cd tools/flac-compare
    cargo build --release
    target/release/flac-compare exact              # bit-exactness, three decoders
    target/release/flac-compare hostile flac-codec # truncated and bit-flipped inputs
    target/release/flac-compare speed symphonia    # throughput, 60 s of 24-bit stereo at 96 kHz

Decoders: `claxon` 0.4.3, `flac-codec` 1.3.3, `symphonia` 0.5 (FLAC only, measurement only: MPL-2.0).

## Result of the first run (flac-codec 1.3.3, rustc 1.100, one lab runner)

- **Exact:** 45 files (6 depths 8 to 32 bit, 1 to 8 channels, 8 to 384 kHz, block sizes 16, 17,
  1000, 4608 and the encoder's default, STREAMINFO with total 0, the repository's fixtures). `flac-codec` decodes
  all of them bit-exactly. claxon cannot read 32-bit (6 files) and rejects one 16-bit 6-channel
  file with block size 16. symphonia cannot read 32-bit either. No decoder gave wrong samples.
- **Hostile:** 7200 mutated inputs per decoder. claxon 0 panics, symphonia 0, **flac-codec 18**:
  `decode.rs:1816` (`rchunks_mut` with a chunk size of 0 when a residual partition count exceeds
  the block size). A corrupt file must never panic, so this blocks the switch until fixed upstream
  (or the reader catches it, which this crate's rules do not accept). Peak memory was alike (about 46 MB).
- **Speed** (best of 5, 11.5 M samples): claxon 85 Msamples/s, flac-codec 68 (20 % slower),
  symphonia 142. The test signal is a noisy sine, so the figures are relative.
- **Build:** `flac-codec` needs Rust 1.88 and edition 2024; this workspace's MSRV is 1.83
  (required check `msrv`).
- Not yet measured: `lying_reader_is_safe` under Miri with the new crate, a fuzz-corpus run.
