# Contributing

Bug reports, fixes and improvements are welcome. This page says how to build and test
dsd2pcm, what a change must pass, and how to measure the quality. The rules that every change
follows are in [AGENTS.md](AGENTS.md).

## Reporting

- Bugs and requests: open an [issue](https://github.com/dsd-toolbox/dsd2pcm-rs/issues) with
  the two lines of `dsd2pcm --version`, the system, the command or call, and a small input
  file if one is needed to show the problem.
- Security problems: privately, as [SECURITY.md](SECURITY.md) describes. Never in a public
  issue.

## Build and test

You need Rust 1.85 or later, a C compiler, `make` and a POSIX shell. The library alone builds
with Rust 1.83; the tool and the C library need 1.85. The scripts are shell scripts: on Windows use WSL or Git Bash, which we have
not tried.

<!-- docs-run: skip="builds the whole workspace; the checks of every pull request run the same command" -->
```sh
cargo build --release -p dsd2pcm-cli
make check
```

`make check` runs the formatter, clippy, the documentation build with warnings as errors, a
syntax check of the shell scripts and the fast unit tests. It prints one `ok` line for each
step. Run it before every push.

The full tests, at every SIMD level:

<!-- docs-run: checkout=1 image=fedora-net timeout=7200 setup="dnf -y -q --setopt=install_weak_deps=False install gcc gcc-c++ git-core && .github/scripts/rust-setup.sh 1.100.0 clippy,rustfmt && mkdir -p ~/.local && ln -s ~/.cargo/bin ~/.local/bin" -->
```sh
CARGO_PROFILE_DEV_OPT_LEVEL=2 .github/scripts/test-simd-levels.sh
```

The C interface has its own script, `crates/dsd2pcm-capi/check.sh`
([C interface](docs/c-api.md#checks)).

## Fuzzing

The fuzz targets are in `fuzz/`. They need a nightly Rust and `cargo install cargo-fuzz`.
From the `fuzz` folder, one target for ten minutes:

<!-- docs-run: skip="fuzzes for 600 seconds by design; the fuzz workflows run every target" -->
```sh
cargo +nightly fuzz run -O dsf_read -- -max_total_time=600 -max_len=32768 -timeout=10
```

`cargo +nightly fuzz list` shows the targets. A crash is saved under `fuzz/artifacts/`. Every
finding that is fixed gets a regression test in `crates/dsd2pcm/tests/`.

## Before a merge

Every change is a pull request against `main`. These checks must pass on a branch that
holds the latest `main`:

- formatting, clippy and the documentation build (`make check`);
- the tests at every SIMD level, and on 32-bit x86;
- the filter tables equal the output of their generator;
- the C interface checks, and the C source archive builds;
- the oldest supported Rust;
- `cargo deny`: licences and advisories of the dependencies;
- the documentation checks: versions, links, and the README quick start run as written;
- the Windows and macOS targets still compile;
- the DSF and DFF readers give the same samples as ffmpeg on the same files;
- no private host name or address is in the files or the commits.

A short Miri run, ten seconds of fuzzing for each target and `cargo semver-checks` also run.
The last compares the public Rust interface of the `dsd2pcm` crate with its newest version on
crates.io and names a break that the version in `Cargo.toml` does not allow. Their result is
reported and does not block the merge.

Rules for the change itself:

- **Output bytes.** Within a release the same input and options give the same bytes on every
  processor. The tests hold checksums at every SIMD level. If your change alters the output,
  say so in the changelog with the measured effect.
- `unsafe` code, parsers and the handling of untrusted input get a security review first.
- Change the README and the pages under `docs/` in the same pull request when the behaviour
  changes. [docs/options.md](docs/options.md) is compared with the help text by a test.
- Add an entry to [CHANGELOG.md](CHANGELOG.md) for anything a user can notice.

## Before a release

Each release candidate runs the checks listed in
[quality](docs/quality.md#checked-for-every-release): the tests, fuzzing, a one-hour memory
test, Miri, the quality and speed comparisons with the previous release, and the README
quick start in a fresh container. The release workflow then builds every file on its own
system, runs the tests there, and publishes.

## Measure the quality

The comparison of two builds uses [audioproof](https://github.com/dsd-toolbox/audioproof) and
the suite file `suites/dsd2pcm.toml`. Build audioproof from its tag `v0.2.1`. Install the two
builds of dsd2pcm where the suite expects them: your build in `target/quality/new` and the
previous release in `target/quality/old`. Then run the suite:

<!-- docs-run: skip="builds audioproof and two builds of dsd2pcm and measures them; the release candidate job runs the same commands" -->
```sh
cargo install --locked --git https://github.com/dsd-toolbox/audioproof --tag v0.2.1 audioproof
cargo install --locked --path crates/dsd2pcm-cli --root target/quality/new
cargo install --locked --git https://github.com/dsd-toolbox/dsd2pcm-rs --tag v0.3.5 --root target/quality/old dsd2pcm-cli
audioproof run suites/dsd2pcm.toml --only reference_floor,levels,noise,alias_tones -o target/quality/report
```

The report folder holds one `results.json` for each filter and rate of each build. The
scripts that made the figures of the [quality](docs/quality.md#measured-quality) page are in
[tools/quality](tools/quality/README.md).

## Licence

Unless you state otherwise, any code contribution you intentionally submit for inclusion in
this work, as defined in the Apache-2.0 licence, is dual-licensed under the MIT licence and the
Apache License, Version 2.0, without any additional terms or conditions. Contributions to the
documentation (READMEs included), measurement data and creative assets such as icons (the parts the README's
[Licence and credits](README.md#licence-and-credits) lists) are licensed under CC BY 4.0
([LICENSES/CC-BY-4.0.txt](LICENSES/CC-BY-4.0.txt)). Material taken from elsewhere keeps its
own terms: name its source and licence in the change and in [PROVENANCE.md](PROVENANCE.md).

<!-- docs-audit:begin -->
## After the release: run the docs audit

After the release: run the docs audit. Do it once the tag, the packages and the release notes are public, and before the release is announced.

1. Run the `docs-audit` workflow from the Actions tab of the repository (Run workflow). It runs the docs lint, the link check with external URLs and the docs facts check, and fails if any of them does.
2. Open the checklist it prints: every page that mentions a version, a command-line option or a platform, to compare with the release just published. Fix each mismatch in a docs-only change, or write down why it is right.
3. Record the result in the release notes or the release checklist: the workflow run, and how many checklist items were fixed.

Every project also runs this audit each month (the `docs-monthly` workflow in the DSD Toolbox repository), so a missed audit shows up within a month.
<!-- docs-audit:end -->

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
