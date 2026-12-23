[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Which checks a pull request runs

# Which checks a pull request runs

The map of every check, and the rule for adding one, is [CI](ci.md).

Before a merge the lab runs format, clippy, the tests, the C library, the minimum Rust version, cargo-deny, the docs, a short Miri run and a 10-second fuzz smoke. The short Miri run is the ID3 parser and the decimator dispatch (the core crate's unsafe), one job with a 15 minute limit. Full Miri is not a pre-merge job: the runs that included it took 47 to 131 minutes.

A pull request whose every file is Markdown runs the docs checks and the private-names scan. The code jobs report success without compiling, because those check names are required to merge. Any other change compiles and tests.

Full Miri, ThreadSanitizer, Windows, macOS, Linux ARM, CodeQL, zizmor and the long fuzz runs happen on GitHub on schedule, by hand and on `v*` tags (a push to `main` runs only `lint`, `private-names` and the Windows and macOS tests; pull requests never run on GitHub). The release candidate gate on the lab runs the full set before a tag, so a commit is not released on the short Miri run alone.

## See also

- [CI](ci.md): which check runs where, and the rule for a new job
- [Testing for long-lived processes](testing.md)
- [Development](development.md)

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
