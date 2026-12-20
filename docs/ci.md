[dsd2pcm-rs](../README.md) › [Documentation](README.md) › CI

# CI

Two places run the checks: the lab runs the fast checks before a merge, and GitHub Actions runs the full portable checks after a commit is on the public default branch, and again nightly. A pull request branch is not pushed to GitHub. The release candidate gate on the lab still runs the full set before a tag, including the performance timing and the FUSE mounts, which stay on the lab.

## Where a check runs

| Check | Lab, before merge | GitHub, default branch and nightly | Release candidate gate |
|---|---|---|---|
| Format, clippy, docs build, script syntax | yes | yes (`ci.yml`) | yes |
| Tests, including every SIMD level, 32-bit, soak, a consumer's release profile | yes | yes, and also Windows, macOS and Linux ARM | yes, and ARM on the lab's own board |
| C library, header, sanitizers, offline source archive | yes | yes | yes |
| Minimum Rust version | yes | yes, plus the feature matrix below | the gate builds with the pinned stable |
| cargo-deny | yes | yes, and weekly for new advisories | |
| Docs links and versions | yes | yes | yes |
| Miri | short: the ID3 parser and the decimator dispatch, one job, 15 minute limit | full, 14 shards, about 15 minutes each (below) | full, the gate's own shards |
| Fuzz | 10 seconds per target | 60 seconds per target on a push; 10 minutes per target weekly; ClusterFuzzLite 300 seconds in total on a push and 3600 seconds nightly | the gate's own budget |
| ThreadSanitizer | no (it was about 19 minutes, and GitHub runs it on the default branch) | on the default branch and nightly, one job | yes |
| Speed comparison, FUSE, the candidate gate itself | the gate, not the pre-merge workflow | the speed comparison also runs on a push and a pull request; it is not part of the nightly repeat | yes |

A pull request whose every changed file is Markdown does not compile. The code jobs still report success, because those check names are required to merge. The docs jobs and the private-names scan still do their work. Anything that is not Markdown, an empty diff, or a diff the job cannot read, compiles and tests. `cancel-in-progress` is on for a pull request, so a new push replaces the run it made obsolete.

ClusterFuzzLite builds from `.clusterfuzzlite/` (a Dockerfile, `build.sh`, and `project.yaml`). It fuzzes the cargo-fuzz targets. The seed helper is not a target.

The feature matrix, beside the existing minimum-Rust job, is four jobs: check and release-build on the minimum Rust with default features off and with every feature on, and the library tests of those two sets on the pinned stable compiler. The only feature is `flac`.

## Why the split

On the lab, a completed code pull request that ran full Miri took 47 to 131 minutes of wall time (median 86 minutes, 7 runs). One that did not took 4 to 11 minutes (median 8 minutes, 13 runs). Full Miri was eight jobs with limits of 60 and 120 minutes. The other pre-merge jobs already finished inside that 4 to 11 minutes, so they stay, and the pre-merge Miri is the short form.

A code pull request started about 20 jobs. After this change it starts 13: the same fast jobs, one short Miri job and one short fuzz job, and not the eight full Miri jobs. The expected wall time is the old 4 to 11 minutes, or the short Miri job if its build is the longest, inside the 15 minute limit.

GitHub's hosted runners measured, as one job each: the C interface 22 to 27 minutes, the library tests 39 to 40, the container tests 26 to 42, and FLAC and frames together 14 to 17. Those four jobs already ran side by side, so the wall time was about 42 minutes. They are now 14 jobs: the C interface in 3, the library in 5, the containers in 4, and FLAC and frames as one job each. A shard repeats the build, so its time is the build plus its share of the tests, not the old time divided by the number of shards. The expected wall time is about 15 to 20 minutes. The timeout of each shard is 45 minutes. ThreadSanitizer stays one job: splitting it would rebuild the standard library once per piece, and it already fit in a 19 minute run.

## Rule for a new job

- It blocks a merge, and it finishes in about 10 minutes: it goes in the lab's pre-merge workflow. On a Markdown-only pull request it reports success without compiling. Say so in this table.
- It is portable and slower than that (full Miri, a sanitizer, the minimum Rust version, a feature set, another operating system, a long fuzz run): it goes in GitHub Actions, on a push to the default branch and nightly. Shard it so a job is about 15 minutes. Do not push the pull request branch to GitHub to make the job run earlier.
- It needs the lab (a FUSE mount, performance timing, a GPU, or the release candidate gate): it stays in the lab, and off the pre-merge workflow unless it is one of the fast checks.
- A GitHub workflow pins every action by commit, sets `permissions: contents: read`, sets a timeout under 6 hours, and caches what it rebuilds. It sets no repository secret. `security-events: write` is only for a SARIF upload, and the workflow says why. A script both sides run lives under `.github/scripts`, because the lab's workflow directory is not in the public tree. Nothing in a public file names a machine, an address, or a private repository.

## See also

- [Which checks a pull request runs](lab-ci.md)
- [Testing for long-lived processes](testing.md)
- [Fuzzing](fuzzing.md)
- [Development](development.md)

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
