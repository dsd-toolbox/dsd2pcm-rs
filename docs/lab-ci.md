[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Which checks a pull request runs

# Which checks a pull request runs

Every pull request runs format, lint, the docs build, the private-names scan, the tests (x86_64 and i686), the C
interface checks, the MSRV build, cargo-deny and the docs checks.

The long checks, Miri (four jobs of 60 to 90 minutes) and the 60-second fuzz smoke run, run on a pull request only
when it needs them. `.github/scripts/needs-long-checks.sh` decides from the pull request's diff. A pull request
needs them when it changes any of:

- `crates/dsd2pcm/src/` (parsers, decimator inner loops, dispatch) and `crates/dsd2pcm/tests/`,
- `crates/dsd2pcm-capi/` (the C interface: FFI, header, build script),
- `fuzz/`,
- `crates/dsd2pcm-cli/src/windows.rs`,
- manifests, lock files and toolchain pins,
- the scripts and workflows that run these checks,
- any other `.rs`, `.c` or `.h` file that contains `unsafe` (before or after the change).

When in doubt a path is in the list. The list lives in the script; its test (`needs-long-checks-test.sh`) runs in
`lint`. An error in the script runs the long checks.

Miri and the fuzz run also run nightly on `main` and in the release candidate gate, so nothing is released
without them.

## See also

- [Testing for long-lived processes](testing.md): the long checks and their measured times
- [Development](development.md): the checks CI runs

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
