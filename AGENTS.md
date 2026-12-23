# Rules for contributors and agents

- **Before every push run `make check`** (format, clippy, docs, script syntax, fast unit tests;
  `.github/scripts/check.sh`; CI's lint job runs the same). The lab's pre-merge CI also runs the
  tests at every SIMD level, the C library, MSRV, cargo-deny, a short Miri run and a short fuzz
  smoke. The full Miri shards, ThreadSanitizer, the other operating systems and the long fuzz
  run on GitHub after merge, and nightly. [docs/ci.md](docs/ci.md) is the map and the rule for a new job.
- **Licence boundary.** No GPL or LGPL code, tables or coefficients. Code ported from permissively
  licensed projects (for example scarletbook-pcm, MIT OR Apache-2.0) keeps its notice; record every
  source in `PROVENANCE.md`.
- **Output stability.**
  - Output is deterministic within a release: the same version, input and settings give the
    same bytes on every CPU and SIMD level (x86_64, i686 and aarch64, every build profile);
    golden hashes in the tests hold it.
  - Between releases output may change when measured quality improves.
  - Every such change is listed in the CHANGELOG with its measured effect
    (`docs/quality/<version>.md`).
  - Releases up to 0.1.2 keep their behaviour as released.
- **FMA only where exactness is proven.** Fused multiply-adds only in stages whose sums the
  tests prove exact from the tables (`decimator/exact.rs`); no `mul_add` in the generic kernels.
- **Untrusted input.** Parsers are bounds-checked, never panic on bad files, no `unsafe` without review.
  `unsafe` lives only in modules or files marked `#[allow(unsafe_code)]` (the workspace
  `[lints]` deny `unsafe_code`, `unsafe_op_in_unsafe_fn` and `clippy::undocumented_unsafe_blocks`,
  and the CI lint job enforces them; `fuzz/` has the same table). Today: `decimator/dispatch.rs`
  (calls into `#[target_feature]` builds), the C interface's `crates/dsd2pcm-capi/src/ffi.rs`
  and its tests, `crates/dsd2pcm/src/flac_write/ffi.rs` (libFLAC calls, feature `flac-encode`), the CLI's `windows.rs` (one console call), and the test allocators in
  `crates/dsd2pcm/tests` and `fuzz/`. Each block has a `// SAFETY:` note. A new `allow` needs review.
- **C interface.** Regenerate `crates/dsd2pcm-capi/include/dsd2pcm.h` with cbindgen after
  any change to the exported items; `crates/dsd2pcm-capi/check.sh` checks it and runs the C
  tests (gcc, clang, ASan). The C ABI is a contract: only append struct fields and add
  items; anything incompatible bumps `DSD2PCM_ABI_VERSION` and the SONAME (docs/c-api.md).
- Every change goes through a pull request: the `main` ruleset requires the CI checks and a
  branch up to date with `main`. `unsafe`, parsers and untrusted-input handling get a
  security review first. Every change updates README and docs where needed.

## Contributing
- Never delete history (branch, tag, commit).

## Probing the candidate gate
Full candidate gates (about 450 runner-minutes each) are for release candidates and nightlies. A probe of the gate's own logic (stop-early, verdict, result reuse) runs only the jobs under test, with the gate's `only` input (job ids, as `candidate-gate.yml` of sacdfs-work has it); a probe branch never starts the heavy full set. Until this gate has the input, use the quick path. Measured 21 to 23 Dec 2026: four heavy probes cost 862 runner-minutes, two quick probes cost 58.

## Developer environment
The build environment holds gcc, make, cargo, rustfmt, clippy, pkg-config and sox. These commands pass on a fresh clone of main:
- `cargo build --workspace`
- `cargo test --workspace --lib`
- `cargo clippy --workspace -- -D warnings`
- `cargo fmt --all -- --check`

Heavier checks (sanitizers, Miri, fuzzing, the gates) run in CI.
