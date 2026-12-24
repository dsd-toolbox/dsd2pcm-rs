[dsd2pcm-rs](../README.md) › [Documentation](README.md) › FLAC output: design note

# FLAC output: design note

Written before the code and kept for its reasons; the choice in section 1 is history: from 0.3.3 on the encoder
is `rusty_flac`, not libFLAC ([below](#the-encoder-since-033)). FLAC output is in the library, the C interface and the
tool ([user guide](user-guide.md#flac-output)); tags taken from the DSD file and Ogg FLAC are not done.

FLAC input exists (`flac` feature, `claxon`, [design.md](design.md#flac-input-flacrs-feature-flac)).
This note is about writing FLAC: from the library, from `convert_file` and from the tool.

## The encoder since 0.3.3

**Decision of 2026-12-24: `rusty_flac` 0.7.1 (Apache-2.0), pinned exactly, in place of libFLAC.** It is Rust
alone, so FLAC output needs no `cmake`, no C compiler and no `unsafe` of ours, and it is on in the release
archives of every platform. libFLAC, as the tool `flac`, stays the judge in the tests.

- **Correct:** `tests/flac_output.rs` compares the FLAC file with the WAV of the same conversion, bit for bit, for
  every filter, cutoff, rate, channel count and level, down to one sample and none, and with clipping. claxon and
  libFLAC decode it, and the MD5 in the header is computed again. The release builds run it on every platform, with `flac` required.
- **The same bytes everywhere:** the encoder takes its mathematical functions from the crate `libm`; a test holds the hash.
- **What it does not do, and we do:** it writes STREAMINFO only; the Vorbis comments and the block headers are ours.
- **Size and speed against libFLAC** (six recordings, whole conversion): at level 5 the same size at 88.2 and
  176.4 kHz and 5 % larger at 352.8 kHz; at level 8, 4 % larger at 176.4 kHz and 13 % at 352.8 kHz, in a third to a half of
  the CPU time. Its level 8 costs hardly more than its level 5, so 8 is the default. Against libFLAC's
  default, 5, that gives files 10 % smaller at 176.4 kHz and of the same size (within 0.5 %) at 88.2 and 352.8 kHz.
- **Library:** the feature stays off by default there, because `rusty_flac` needs Rust 1.85 and the library supports 1.83.

### Vetting: `rusty_flac` 0.7.1 (STANDARDS rule 11)

Read on 24 Dec 2026: crates.io through `crate-vet`; its tracker read was refused (rate limit), so the trackers were read with `gh api` by hand.

| | `rusty_flac` 0.7.1 | `libflac-sys` 0.3.4 (until now) | `flacenc` 0.5.1 |
|---|---|---|---|
| Licence | Apache-2.0 | BSD-3-Clause | Apache-2.0 |
| Downloads, all / 90 days | 21,163 / 20,842 | 133,064 / 75,975 | 1,225,163 / 543,143 |
| Reverse dependencies | 5 | 9 | 73 |
| Releases, all / 12 months; newest | 17 / 17; 1 day old | 9 / 0; 445 days old | 8 / 0; 371 days old |
| Issues: all / closed / open | 5 / 4 / 1 | 6 / 6 / 0 | 28 / 19 / 9 |
| Needs at build time | Rust 1.85 | `cmake` and a C compiler for each target | Rust |

- **Tracker health:** a small sample, and three of the five issues are ours or the maintainer's own. All four closed ones were fixed, in 12 days at most. The oldest open one is two days old (46, the smaller findings of our audit), answered by the maintainer with a state for every point. No open bug that makes the encoder write wrong audio is known to us. Open there: more tests with files of other encoders, and conditions of some `unsafe` kernels that only debug builds check.
- **Activity:** first published on 13 Aug 2026; last real fix 0.7.1 on 23 Dec 2026. One owner on crates.io; nearly all commits come from two accounts.
- **Fit:** it streams block by block, so memory stays flat; it takes 24-bit samples and every rate we write; it writes no tags, which we do.
- **Why not `flacenc`:** no streaming interface (issue 91, open since 2023), and open bugs that concern us: output of several GB for some blocks (256) and an unseekable file (242).
- **Why not stay with `libflac-sys`:** it is the more proven encoder, and at level 8 the files of `rusty_flac` are up to 13 % larger than its files. But it needs `cmake` and a C compiler for each target and brings C code and `unsafe` calls of ours; that is why no released build wrote FLAC so far.
- **Why a release one day old:** the 14 days in `dependabot.yml` guard against a bad update nobody has looked at. Here the whole difference to the audited 0.6.0 was read, the version is pinned exactly with its checksum in the lock file, and 0.7.1 holds repairs we want (a range check on every sample, the sample rate in every frame header). Waiting would mean shipping an older version without them.
- **If the maintainer stops:** the pin keeps working, and copies of the repository and of the crate file are kept. The encoder sits behind `FlacWriter` in one file (`enc.rs`), so `libflac-sys` can come back without a change for users.
- **`libm` 0.2.16** (MIT): the mathematics of the Rust project itself (`rust-lang/compiler-builtins`), used for the same bytes on every platform.

## 1. Encoder

**Decision: libFLAC, through the `libflac-sys` crate, with Ogg support left at the crate's
default (built in, not used by the first release).** `flacenc` (pure Rust) is the fallback.

| | `libflac-sys` 0.3.4 | `flacenc` 0.5.1 |
|---|---|---|
| What | libFLAC 1.5.0 (from 11 Feb 2025) and libogg built from source by `cmake`, static, raw FFI | pure Rust encoder |
| Licence field | BSD-3-Clause (libFLAC: Xiph BSD, `COPYING.Xiph`) | Apache-2.0 |
| Fit with `deny.toml` | allowed (`BSD-3-Clause`) | allowed (`Apache-2.0`) |
| Use in the toolbox | the standard encoder | none |
| Build needs | `cmake` and a C compiler for each target | Rust only |
| MSRV | 1.65 | not stated by the crate; to be checked against 1.83 |
| Downloads | ~126k, release 2025-10 | ~1.2M, release 2025-12 |
| Reference output | the encoder the `flac` tool uses | its own; bytes differ from `flac` |

Why libFLAC: it is the reference encoder, its output is what `flac -d`, every player and the
other tools of the toolbox are tested against, and "same bytes as `flac` at the same settings"
is a check we can write (section 5). A pure-Rust encoder would give valid files, but
byte comparison with the reference would be lost and its compression ratio at `-8` would have
to be measured; that is the measured cost to state if libFLAC fails on a target, and it is
not measured yet (nothing fails yet).

### Vetting: `libflac-sys` issue tracker and activity (STANDARDS rule 11)

Read on 20 Dec 2026 from the crate's public pages (`crate-vet` was not on the agent's
host, so the numbers come from crates.io and the repository's issue and pull request lists).

- **Tracker health:** no open issue and no open pull request that concern build or memory
  safety. The older threads (issues 1, 12, 18, 25 and threads 38 and 42) are all closed or
  merged; the newest of them, "Doesn't build with CMake 4.0" (April 2025) and
  "Wait for new OGG release" (June 2025), were fixed in the crate within weeks
  (`CMAKE_POLICY_VERSION_MINIMUM=3.5` for libogg, then libogg 1.3.6). No security
  advisory is listed for the crate.
- **Activity:** releases 0.3.2 and 0.3.3 (April 2025) and 0.3.4 (October 2025), so three in
  12 months; the last real fix is the libFLAC 1.5.0 update (pull request 39). Later pull
  requests are dependabot bumps of CI actions.
- **Size and fit:** ~127k downloads (~70k recent), 8 reverse dependencies, BSD-3-Clause.
  One maintainer: the main risk is a slow reaction to a libFLAC security fix. Mitigation: the
  `=0.3.4` pin, `cargo deny` advisories on the lock file, and `flacenc` as the fallback
  (table above).
- **New build-time crates** (`cmake`, `cc`, `shlex`, `find-msvc-tools`) are only built with
  the `flac-encode` feature; the default build gets none of them.

### Licence

- Compiled code: libFLAC and libogg are BSD-3-Clause. Both are permissive; the licence
  boundary in [AGENTS.md](../AGENTS.md) (no GPL or LGPL code) holds for what is linked.
- **The published `libflac-sys` source tree also holds the GPL tools (`flac/src/flac`,
  `metaflac`, the `COPYING.GPL` and `COPYING.LGPL` files) and doc files under the FDL.** They
  are not built (the crate sets `BUILD_PROGRAMS=OFF`, `BUILD_CXXLIBS=OFF`) and nothing from
  them reaches our binaries or libraries, but they are in the crate's package and in a
  `cargo vendor` tree. Step 2 must record this in `PROVENANCE.md` and `NOTICE`, say so
  to cargo-deny's reviewer (the crate-level licence is BSD-3-Clause, so `deny.toml` passes), and
  keep the BSD notice in the release archives that link libFLAC (condition of the licence: binary
  redistribution reproduces the copyright notice). If the owner wants no GPL file in the
  vendored tree at all, the alternative is `flacenc`; that is a policy decision for step 2's
  review, and the narrow default taken here is to accept libFLAC.
- `flac` the command-line tool (GPL) is used only as a test oracle (section 5): run, never
  linked or shipped.

### Build on the release targets

`libflac-sys` builds with `cmake` (crate `cmake` 0.1, which drives the target's compiler).
This is the part the code of the base crate does not have today: **`cmake` becomes a build
requirement on every host that builds with the feature on.**

| Target | Where built ([release.md](release.md)) | State |
|---|---|---|
| x86_64 glibc | `ubuntu-24.04` runner | probe in step 2 |
| i686 glibc | `gcc -m32` on the x86_64 runner | probe in step 2: cmake must be given `-m32`/the cross toolchain; the `cmake` crate passes `CFLAGS` from `cc`, which does so for `i686-unknown-linux-gnu` |
| aarch64 glibc 2.17 | `cargo-zigbuild` | probe in step 2: the largest risk, cmake with `zig cc` as the compiler |
| x86_64, aarch64 musl | zig's musl, static | probe in step 2: same risk; libFLAC needs no libc beyond the basics |
| aarch64 macOS (x86_64 macOS too) | `macos-15` | blocked on the macOS runner (aclater/devsys#550); `cmake` is on the GitHub-hosted image |
| x86_64 Windows MSVC | `windows-2025` | probe in step 2 (the crate's `build.rs` has a branch for msvc); also GNU (MSYS2 MINGW64) |

Step 2 starts with a throwaway job (a `probe` crate that depends on `libflac-sys` and encodes
one block) on each of the rows, so a failing target is known before the writer exists. That
job is not the feature's test. Where a target fails, this note is updated with the failing
target and the alternative's measured cost before more is built; the alternative is
`flacenc` for that target only if (and only if) the output contract (section 5) is changed
to "valid FLAC, not bytes identical to `flac`" for it, which is not wanted; the narrower
option is to build the feature on the targets that pass and say in the release table which
files have FLAC output.

**No target was built for this note.** A probe on the Linux x86_64 runner was queued
while this was written and had not run; every row above is therefore a plan, not a result.
Step 2 runs the probes first.

### Other costs of libFLAC

- The C interface (`dsd2pcm-capi`) stays free of third-party code (up to 0.3.2; since 0.3.3
  it holds `rusty_flac` and `libm`): its default features stay empty and it never turns FLAC
  output on. `check-capi-no-claxon.sh` gets a sibling
  that lists libFLAC symbols (`FLAC__`) in the same way, in step 2.
- cargo-deny: `all-features = true`, so the BSD licence and the crate's tree (`libc`,
  `cmake`, `cc`) are checked at once; `bans.multiple-versions` must be re-checked for `cc`
  and `libc` duplicates.
- MSRV 1.83 job: `libflac-sys`' `cmake` build dependency must resolve at 1.83; the lock file
  pins whatever does.
- Miri and the sanitizers: C code is not run under Miri; the writer's tests behind the
  feature are `cfg(not(miri))`. ASan and fuzzing cover the FFI boundary in step 3.
- `unsafe`: libFLAC's FFI is `unsafe`. `AGENTS.md` allows `unsafe` only in
  `decimator/dispatch.rs` and in the C interface's `ffi.rs`; FLAC output adds a third place
  (`flac_write/ffi.rs`, one file, each block with a `// SAFETY:` note, security review
  first). That is a change of an `AGENTS.md` rule and goes in the step-2 pull request.

## 2. Cargo feature

- The existing `flac` feature means FLAC **input** (claxon) and is on by default; the C
  library is built without it. It must not change meaning (0.3.0 has it).
- New feature: **`flac-encode`**, off by default, in `dsd2pcm` (`dep:libflac-sys`). In
  `dsd2pcm-cli` it is forwarded (`flac-encode = ["dsd2pcm/flac-encode"]`), also off by default:
  `cargo install dsd2pcm-cli` must not start needing `cmake`. The release archives are built
  with it on where section 1's probes pass.
- `dsd2pcm-capi` has no such feature at first. FLAC output through the C interface is a later
  item (an appended `dsd2pcm_file_options` field and an extension of the format enum;
  see the ABI rule in [c-api.md](c-api.md)).
- Workspace dependency in the root `Cargo.toml`: `libflac-sys = { version = "=0.3.4",
  default-features = false, features = ["build-flac", "build-ogg"] }`, pinned exactly like
  `claxon`. (The crate's `build-ogg` default is kept so Ogg FLAC stays possible; the first
  release writes native FLAC only.) The `docs.rs` build (`all-features`) needs `cmake` in its
  image; if that fails, `package.metadata.docs.rs` lists the features to build explicitly.
- The default build, `cargo test --workspace --lib` and the MSRV job of the base crate keep
  building without `libflac-sys`.

## 3. API shape

There is **no `PcmWrite` trait today**: `WavWriter` is a concrete type that takes interleaved
sample bytes in the target encoding. Adding a trait for one more writer is not needed; a
trait would have to take `finish`, `write_raw` and error rules that differ (FLAC cannot
`write_raw` arbitrary bytes). So `FlacWriter` is a sibling of `WavWriter` with the same
call pattern, and a common trait is left until a third writer exists.

```rust
// feature "flac-encode"
pub struct FlacWriter<W: Write + Seek> { /* ... */ }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FlacOptions {
    pub compression: u8,            // 0..=8; default 5, as `flac`
    pub mask: Option<u32>,          // channel mask; None = channel_mask(channels)
    pub tags: Vec<(String, String)>,// Vorbis comments, in order
    pub verify: bool,               // libFLAC's verify mode; default false
}

impl FlacWriter<W> {
    pub fn new(w: W, bits: FlacBits, channels: u16, rate: u32) -> Result<Self>;
    pub fn with_options(w: W, bits: FlacBits, channels: u16, rate: u32, o: FlacOptions) -> Result<Self>;
    pub fn write_s24le(&mut self, bytes: &[u8]) -> Result<()>;   // from PcmOut::S24le
    pub fn write_i32(&mut self, frames: &[i32]) -> Result<()>;   // from PcmOut::I32
    pub fn finish(&mut self) -> Result<()>;
    pub fn into_inner(self) -> W;
}
pub enum FlacBits { B16, B24 }   // non_exhaustive
```

- `Seek` is required because libFLAC rewrites STREAMINFO (total samples, MD5) at the end,
  as `WavWriter` rewrites its sizes; the same bound keeps `convert_file` code the same.
  A non-seekable writer is not supported in step 2.
- **Bit depths 16 and 24.** 24 is the converter's own depth ([design.md](design.md#output-formats)).
  16 is for library callers who requantise themselves with `Quantizer::new(16)` (TPDF
  dither, [design.md](design.md#arithmetic-rounding-and-dither)) and pass `i32` samples: the
  writer packs what it is given and does no requantising, so a 16-bit FLAC equals a 16-bit
  WAV of the same samples. `convert_file` and the tool convert to 24 bits only, today and
  for FLAC (no `--bits` option exists; adding one is out of this series).
  No 32-bit and no float: FLAC has none, and `flac` refuses them in the same way (an
  unsupported depth is `UnsupportedKind`, as in `WavFormat`).
- **Channels** 1 to 6 as the readers, and the layouts the `channels.rs` module already
  knows. FLAC's native limit is 8.
- **Channel mask.** Written as the Vorbis comment `WAVEFORMATEXTENSIBLE_CHANNEL_MASK=0x…`
  (what `flac` itself writes with `--channel-mask` and what `FlacReader` reads back,
  [flac.rs](../crates/dsd2pcm/src/flac.rs)), except the cases FLAC defines by order
  (mono, stereo), where it is left out as the WAV writer's mask is. The channel order is
  FLAC's (the WAVE order for up to 6 channels), which is the one `PcmOut` has.
- **Tags.** The writer takes Vorbis comments as `FlacOptions::tags`; keys are checked
  (printable ASCII 0x20 to 0x7D without `=`) and values are UTF-8 (by the type). The
  vendor string is libFLAC's own (the stream encoder always writes it, whatever the comment
  block holds; step 2 found this), so it names the linked libFLAC version; the exact
  `libflac-sys` pin keeps it fixed within a release (section 5).
  Tag input from DSD files (ID3 in DSF, the DIIN chunk in DFF) is a separate step after
  the writer; the tool does not copy tags in step 2.
- **`convert_file`.** `OutputOptions` (already `#[non_exhaustive]`) gets a `format` field
  of a `#[non_exhaustive]` enum `OutputFormat` with `Wav` (default) and `Flac` (the variant
  exists only with the feature), using the temporary-file-and-rename path of
  [design.md](design.md#output-files) as it is. The 4 GiB estimate does not apply to FLAC
  (STREAMINFO holds 2^36 samples at most); the check is replaced by that one.
  Tool: the format follows the extension of `OUT` (`.flac`, any case); no new option, so
  `OUT` named `x.flac` by a build without the feature is a usage error naming the feature,
  not a WAV with a wrong name. This is the narrow choice: a `--format` option can be added
  later without changing it.
- Memory and threads: libFLAC is run single-threaded in its own calls, one frame run in,
  its blocks out; no extra thread. Nothing is buffered beyond one block per channel.

## 4. Error and safety rules

- No panic on bad arguments; every libFLAC status is mapped to `Error` (init failure,
  write failure, seek failure, verify mismatch, memory) with no libFLAC string leaking
  into a public message.
- The write callbacks are called from C: a panic must not unwind through them. Every
  callback is wrapped in `catch_unwind`, an `io::Error` is stored in the writer and returned
  by the next call, as the status.
- A writer dropped without `finish` leaves a file that `convert_file` removes (its drop
  guard); a direct user's partial file is not a valid FLAC and is documented so, as for WAV.

## 5. Output contract

1. **Determinism within a release.** The same version of the crate, the same input and the same
   settings (compression level, bit depth, mask, tags, `verify`) give the same bytes on every
   CPU and SIMD level of this crate and on every target of the release table. That holds because:
   - the sample stream is already deterministic ([AGENTS.md](../AGENTS.md));
   - libFLAC is vendored at one version (`=0.3.4` of the crate fixes libFLAC's source), and
     libFLAC's own SIMD paths (SSE2, SSSE3, SSE4.1, AVX2, FMA, NEON) are required by its tests
     to produce the same results as its C code. The LPC stage uses floating-point and `-8`
     uses apodization windows: **step 2 must prove it** by golden hashes in the
     same targets as the existing ones (x86_64, i686, aarch64) and by building libFLAC once
     with its SIMD off (`-DWITH_...`/`--disable-...` through `cmake` defines) and comparing,
     not assume it. If a target differs, the fallback is to pin `-DFLAC_...` options for
     that build, and failing that the contract says "within a release and a target
     family", and the difference is listed here.
   - libFLAC's multi-threading is not used, the vendor string is libFLAC's and fixed by the pin,
     no timestamp and no padding block is written unless asked (`FlacOptions` has no
     padding field; `flac` adds 8 KiB of padding by default, we write none, so bytes differ
     from `flac`'s own output by that block and we do not claim they are equal).
2. **Not claimed:** bytes equal to the `flac` tool's own output (padding differs); equal bytes across releases (the sample stream may change between releases, AGENTS.md).
3. **Decoded equality.** `flac -d` of our file gives the same PCM as the WAV output of the same
   run, sample for sample, at 16 and 24 bits, for 1, 2, 3, 4, 5 and 6 channels, at the rates
   the converter writes. The embedded MD5 must match too.

Commands for step 2's tests and its docs (the tool names are the reference decoder `flac`
and `sox`, both in the build environment):

<!-- docs-run: skip="a template: input.dsf is your own file, and the byte count 1048576 stands for the size of its decoded audio; the FLAC tests in crates/dsd2pcm/tests do the same comparison" -->
```sh
# the same run, both formats
dsd2pcm input.dsf out.wav
dsd2pcm input.dsf out.flac

# 1. the reference decoder accepts the file and the stream MD5 matches
flac -t out.flac

# 2. decoded samples equal the WAV's, sample for sample
flac -d -f --force-raw-format --endian=little --sign=signed -o out.flac.raw out.flac
# (the WAV's data chunk, from `WavWriter::data_offset`, cut to the data length)
# (1048576 stands for the byte size of out.flac.raw; 45 is the data offset of a plain WAV header)
tail -c +45 out.wav | head -c 1048576 | cmp - out.flac.raw
#    or, without offsets, through the WAV decoder of the same tool:
#    (do not compare whole files: the header of `flac -d`'s WAV may differ from ours)

# 3. a second decoder agrees
sox out.flac -t raw -e signed -b 24 -L - | cmp - out.flac.raw

# 4. determinism within the release: twice, and at each SIMD level
sha256sum out.flac; DSD2PCM_SIMD=generic dsd2pcm input.dsf out-generic.flac; sha256sum out-generic.flac
```

In the repository the same checks run as a Rust test that does not need the `flac` tool
(`FlacReader` reads our file back and compares to the converter's samples: that checks
the decoder `claxon` against the encoder), plus a script test, `tools/`-side, that runs
`flac -t`, `flac -d`, `sox` and the hashes where `flac` is installed (the lab's CI image;
skipped, with a message, where it is not).

## 6. Steps after this note

Not decided here; the order the note's text implies:

1. **Second opinion on the encoder choice** (this note's pull request review, by a
   Reviewer who did not write it). Step 2 does not start before it: the three points to
   read are the GPL files in the vendored tree (section 1), `cmake` as a build requirement
   for the release builds (section 1) and the determinism claim (section 5).
2. Probe jobs for the targets (section 1), then `FlacWriter`, the feature and the golden hashes.
3. `convert_file` and the tool (`-f flac`), user guide and `docs/options.md`, changelog.
4. Fuzzing the writer's arguments (tags, mask, sizes), ASan job for the FFI boundary.
5. Tags from the DSD file; the C interface; Ogg FLAC if asked for.

## Where it is tested

On x86-64 Linux with every pull request; on macOS (Apple silicon) and Windows with every push of `main`; and natively
on every platform of the release archives in the release build: Linux x86-64, 64-bit ARM and 32-bit x86 with
glibc, x86-64 and 64-bit ARM with musl, macOS on Apple silicon and Intel, Windows with MSVC and with MinGW-w64.

## See also

- [Design](design.md): the decisions this note extends
- [C interface](c-api.md): the FLAC fields of the C API
- [Testing](testing.md): how the output is checked

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
