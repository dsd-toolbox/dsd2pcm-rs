# Rules for contributors and agents

- **Before every push run `make check`** (format, clippy, docs, script syntax, fast unit tests;
  `.github/scripts/check.sh`; CI's lint job runs the same). CI also runs the heavier checks: the
  tests at every SIMD level and on every platform, soak, sanitizers, Miri, fuzzing, the C
  library, MSRV, cargo-deny and the speed check.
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
  `unsafe` lives only in `decimator/dispatch.rs` (calls into `#[target_feature]` builds) and
  in the C interface's `crates/dsd2pcm-capi/src/ffi.rs` (and its tests), each block with a
  `// SAFETY:` note.
- **C interface.** Regenerate `crates/dsd2pcm-capi/include/dsd2pcm.h` with cbindgen after
  any change to the exported items; `crates/dsd2pcm-capi/check.sh` checks it and runs the C
  tests (gcc, clang, ASan). The C ABI is a contract: only append struct fields and add
  items; anything incompatible bumps `DSD2PCM_ABI_VERSION` and the SONAME (docs/c-api.md).
- Every change goes through a pull request: the `main` ruleset requires the CI checks and a
  branch up to date with `main`. `unsafe`, parsers and untrusted-input handling get a
  security review first. Every change updates README and docs where needed.

## Where the truth lives (pipeline, 1 Dec 2026)
- Internal main of this repository is public main plus the merged, not yet released work. GitHub receives it by the mirror; nothing is merged on GitHub. Issues are worked on the internal twin here, never on GitHub.
- The old `-dev` and `-work` repositories of this product are reference only. Do not push to them.
- Never delete history (branch, tag, commit): decide, then move the branch under `archive/`.
- The first job of a Developer here is the issue "Reconcile the local repositories with the public one" (it carries `RECONCILE-SURVEY.md`).

## Developer environment
The developer environment holds gcc, make, cargo, rustfmt, clippy, pkg-config and sox. These commands pass there on a fresh clone of main:
- `cargo build --workspace`
- `cargo test --workspace --lib`
- `cargo clippy --workspace -- -D warnings`
- `cargo fmt --all -- --check`

Heavier checks (sanitizers, Miri, fuzzing, the gates) run on the lab CI runners, not in the developer environment.
