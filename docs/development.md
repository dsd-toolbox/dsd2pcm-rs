[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Development

# Development

Before every push run `make check`: format, clippy, the docs build (warnings are errors), a
syntax check of the shell scripts and the fast unit tests, quiet when green
(`.github/scripts/check.sh`). CI's `fmt + clippy + docs` job runs the same command.

Which check runs on the lab before a merge, which runs on GitHub after the commit is on the
default branch and nightly, and the rule for adding a job, are in [CI](ci.md). In short: the lab
runs format, clippy, the tests, the C library, the minimum Rust version, cargo-deny, the docs, a
short Miri run and a 10-second fuzz smoke. GitHub runs the same portable checks on Linux
(x86_64, aarch64 and i686), macOS and Windows, the full Miri shards, ThreadSanitizer, the feature
matrix, CodeQL, zizmor and ClusterFuzzLite ([testing.md](testing.md), [fuzzing.md](fuzzing.md)).
The speed workflow (`bench.yml`, by hand only) is described in [docs/performance.md](performance.md).

Rust versions: the library `dsd2pcm` builds with Rust <!-- facts:msrv -->1.83<!-- /facts -->
(`rust-version` in `Cargo.toml`). The command-line tool and the C library need Rust 1.85 (their own `rust-version`,
because of clap 4.6 and rusty_flac). The test suite needs Rust 1.85 or later, because its
dev-dependency scarletbook-pcm 0.7.0 uses edition 2024 (rust-version 1.85).
`.github/workflows/msrv.yml` checks and builds the library with <!-- facts:msrv -->1.83<!-- /facts --> and builds the whole workspace, tests,
command-line tool and C library included, with 1.85.
Locally:

<!-- docs-run: checkout=1 image=fedora-net timeout=7200 setup="dnf -y -q --setopt=install_weak_deps=False install gcc gcc-c++ git-core && .github/scripts/rust-setup.sh 1.100.0 clippy,rustfmt && mkdir -p ~/.local && ln -s ~/.cargo/bin ~/.local/bin" -->
```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
CARGO_PROFILE_DEV_OPT_LEVEL=2 .github/scripts/test-simd-levels.sh
```

Releases are built, tested and published by `.github/workflows/release.yml` from an
annotated `v*` tag; [docs/release.md](release.md) lists what is published and the
manual steps.

`.github/workflows/docs.yml` keeps the docs true: it checks every link in the README,
CHANGELOG, SECURITY.md and `docs/` (lychee, `.github/lychee.toml`), runs the README's
Quick start block literally on the release it names, and fails when the workspace version,
the lock files, the newest CHANGELOG section and the release references in the docs
disagree (`python3 -I .github/scripts/check-doc-versions.py`). It also runs the shared
[DSD Toolbox docs tools](https://github.com/dsd-toolbox/dsd-toolbox/blob/main/docs/docs-tooling.md),
pinned to one commit, with the settings in `.docs.toml`: the docs lint, the link check of
every Markdown file, the facts regions, on pull requests a docs change with every code
change, and weekly the marked command blocks (against the published release, or in a copy
of the commit for build and test commands) and a refresh of the facts regions, pushed to the
branch `docs/facts-update` for a pull request. Every command block is marked to run or
skipped with a reason. The
`docs-audit` workflow runs after each release ([releasing](release.md#after-the-release-run-the-docs-audit)).

## See also

- [Contributing](../CONTRIBUTING.md): how changes get in
- [Testing](testing.md): checks for long-lived processes
- [Fuzzing](fuzzing.md): the fuzz targets
- [Releases](release.md): publishing a version

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
