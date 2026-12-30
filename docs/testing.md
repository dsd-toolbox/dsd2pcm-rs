[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Testing for long-lived processes

# Testing for long-lived processes

A program that keeps converters for days (a file system, a player, a server) needs more than
correct output: memory that levels off, threads that end, no leaks through the C interface
and no undefined behaviour or data races. These checks cover that, on Linux.

| Check | Where | When |
|---|---|---|
| Soak test, short (1000 iterations), and its leak self-test | `crates/dsd2pcm/tests/soak.rs`, `ci.yml` (x86_64, aarch64) | every pull request and push |
| C leak loop under AddressSanitizer, LeakSanitizer and UBSan | `crates/dsd2pcm-capi/tests/leakloop.c`, `ci.yml` (C library) | every pull request and push |
| Miri: the C interface's tests and the core crate's feasible tests | `sanitizers.yml`, 19 shards, `max-parallel: 4` ([CI](ci.md)) | GitHub nightly, `workflow_dispatch`, and `v*` tags. The lab runs the short form before a merge ([Lab CI](lab-ci.md)) and 28 shards in the candidate gate |
| ThreadSanitizer: threaded whole-file path, frame runs, soak, C interface | `sanitizers.yml` (tsan), one job | GitHub nightly, `workflow_dispatch`, and `v*` tags; candidate gate `capi` |
| Heap-flat, exact, with its positive control (a leak must fail it) | `crates/dsd2pcm/tests/heap_flat.rs`, `cargo test` | every pull request and push; by hand with `HEAP_FLAT_CONVERSIONS=100` before a release |
| Soak test, one hour | by hand, before a release | results below |
| Valgrind memcheck of the command-line tool | by hand, before a release | results below |

## Heap-flat test

`crates/dsd2pcm/tests/heap_flat.rs` counts the live heap (bytes allocated and not freed) with a
global allocator. After one warm-up conversion, the heap read between conversions, when no
worker thread is running, must be the same number of bytes after every conversion: equality
is the condition, with no margin, so a leak of one byte per conversion fails it. It covers:

- success, for every valid combination of filter (precise, fast, pysacd), rate, cutoff and
  channel count (1, 2, 6), threaded and on one thread, 10 conversions each (a valid
  combination is one the library accepts: no `wide` at 88.2 kHz, 44.1 kHz with `precise` and the standard cutoff only, pysacd at 88.2 and
  176.4 kHz with the standard cutoff only);
- the failure paths, each on its own, at 176.4 kHz only, with 2 and 6 channels, for each
  filter, threaded and on one thread, from a DSF and from a DFF file: cancelled from the
  progress hook, truncated input, a corrupt header, and an output that fails.

A control runs first: the same code with a deliberate leak (1 byte and 4 KiB per
conversion) must fail the gate, so the gate is known to be able to fail.
The counter sees what Rust code allocates through the global allocator: it does not see thread
stacks, memory mapped or allocated by the system or a C library outside it, or leaked
handles and threads (the soak below counts threads and the resident set).
`HEAP_FLAT_CONVERSIONS` sets the conversions per failure-path case (30 by default). Run it by
hand with 100 before a release: it is not yet a step of the release test plan. It does not
replace the one-hour soak below, which judges the resident set and the thread count as well.

## Soak test

`tests/soak.rs` runs thousands of conversions in one process. Each iteration takes the next
setting of a cycle over every rate, cutoff, filter and channel count (1, 2, 5, 6), invalid
combinations included as error paths, and a pseudo-random area of 3 to 14 frames (every
16th iteration 230 frames, over 1 MiB per channel, so the threaded file path reads several
blocks). It converts the area with a `frames::Converter` kept for the whole run and with a
fresh one, in one buffer and frame by frame; as an in-memory DSF or DFF file through
`dsd_to_pcm`, threaded (on at least two threads, also where the process has one CPU) and on
one thread; cancels a conversion from the progress hook;
reads the WAV output and a FLAC file back; feeds the readers truncated files; and every
tenth iteration converts a file on disk with `convert_file_with`. The paths' outputs are
compared with each other.

It judges the memory of a run of 1000 iterations or more. A shorter run, the default of
300 included, prints the figures and says it did not judge them. After a warm-up of two
rounds of the cycle (216 iterations: every kept converter exists and has run twice), the
rest of the run is cut in two windows, the plateau and the late one. It asserts:

- the live heap (bytes allocated and not freed, counted by a global allocator), less what
  the kept converters grew by, rises at most 64 KiB from the plateau's highest value to
  the late window's: the leak measure, whatever the allocator does with freed memory;
- the kept converters (one per valid setting and gain) grow on none of their calls, in
  the whole run: `Converter::new` allocates every buffer a converter uses, so a call that
  succeeds allocates nothing; a leak in a call grows on every call;
- on Linux, the median resident set size (`VmRSS`) of the late window is within 25 % or
  64 MiB plus 2 MiB per worker thread, whichever is larger, of the plateau's median. The
  resident set also holds what the allocator keeps of freed memory in the worker threads'
  arenas, so single readings jump by tens of MiB without a leak, which the median does not
  follow, and the medians themselves drift while the arenas fill (by up to 46 MiB with 4
  workers and 49 MiB with 16 in 1000 iterations, below). On glibc the test calls
  `malloc_trim(0)` before each reading, so the arenas' free memory is returned first; the
  reading before the trim is printed, not judged. This is the coarse check, for memory the
  live heap does not count; the live heap is the precise one. A long-lived process that
  embeds the library on many cores can see the same growth in its resident set, from glibc
  and not from the library; `MALLOC_ARENA_MAX=2` or an occasional `malloc_trim(0)` bounds it;
- on Linux, after every threaded conversion the thread count (`/proc/self/task`) is back
  at its value before the run.

A second test, `soak_catches_a_leak`, shows that the checks catch a leak: a run of 1000
iterations that keeps 1 MiB per iteration must fail the live-heap and resident-set checks,
and one that keeps 1 KiB per iteration and 64 bytes per call of a kept converter must fail
the live-heap and kept-converter checks. `--ignored` runs both; `--test-threads=1` runs
the soak test first, as CI does (they never overlap, but the second starts with what the
allocator kept from the first). The one-hour run is the soak test alone (`--exact soak`).

<!-- docs-run: skip="the second command soaks for 3600 seconds by design (DSD2PCM_SOAK_SECONDS=3600)" -->
```sh
DSD2PCM_SOAK_ITERATIONS=1000 cargo test --release -p dsd2pcm --test soak -- --ignored --nocapture --test-threads=1
DSD2PCM_SOAK_SECONDS=3600 cargo test --release -p dsd2pcm --test soak -- --ignored --nocapture --exact soak
```

`DSD2PCM_SOAK_RSS_REPORT_ONLY=1` prints the resident set without the check, for sanitizer
builds, whose shadow memory grows with the run; `DSD2PCM_SOAK_HEAP_REPORT_ONLY=1` does the
same for the live heap and the kept converters.

At 0.2.0 the checks before this one (the live heap's highest value of 20 to 50 % of the
run as the plateau, no separate account of the kept converters) failed every run of 1000
iterations without a leak: the live heap rose 1.1 MiB to the second half, all of it the
kept converters' buffers, which then still grew now and then after their first call (about
70 KiB at a time, 10 times in the late window of a run of 1000 iterations). The live heap
less that growth was the same to the byte at every tenth of the run after the first.
Since `Converter::new` sizes every buffer a converter uses
([design](design.md#frame-runs-threading-and-sharing)), the kept converters grow on none
of their calls, and the soak requires that over the whole run.

At 0.2.0, the CI build (optimisation level 2, debug assertions), 1000 iterations, on a
Ryzen AI Max+ 395 with the process held to 2.5 cores of CPU time on average (its cgroup
frozen whenever it ran ahead), so that the worker count follows the CPUs it may run on
(`taskset`) and not the limit:

| Worker threads | Runs passed | Live heap, late against plateau | Kept converters, late window | Resident set medians, plateau and late (MiB) | Margin to the RSS bound (MiB) |
|---|---|---|---|---|---|
| 4 (`taskset -c 0-3`) | 10 of 10 | +0 bytes in every run (bound 64 KiB) | grew on 10 of 2354 calls, by 633 KiB (bounds 23 calls, 4 MiB) | 177 to 234; 199 to 241 | 26 to 85 |
| 16 (`taskset -c 0-15`) | 2 of 2 (one with an earlier bound of 25 % or 64 MiB) | the same | the same | 222, 271; 270, 294 | 47 and 72 against this bound |
| 32 (all) | 1 of 1, and 1 of 1 in the release build | the same | the same | 273, 317; release 258, 307 | 84; release 79 |

The kept-converter figures in the table are from before `Converter::new` sized every
buffer, against the bounds of then (23 calls, 4 MiB); the bound is now 0 calls, and a run
of one hour (the release build, 3 worker threads under a 4-CPU quota, Ryzen AI Max+ 395)
grew on 0 of 1 637 704 calls.

The leak self-test caught every leak in all these runs: with 1 MiB per iteration the live
heap rose 392 MiB and the late median of the resident set was 157 to 247 MiB over its
bound (4 workers); with 1 KiB per iteration and 64 bytes per kept call the live heap rose
392 KiB and the kept converters grew on all 2354 of their late calls.

One hour (the release build, 32 worker threads, the same CPU-time hold): 410 916
iterations, 3 425 255 conversions (301 339 threaded); the live heap less the kept
converters' growth 156 750 KiB at every tenth of the run, to the byte (the test's arrays
of figures are most of it); the kept converters grew on none of their 1 287 080 calls in
the late window; resident set 869 to 948 MiB at the tenths, medians 875 and 914 MiB
(bound 1094); threads 2 before and after.

Before 0.1.2, with the live-heap check, one hour each:

| CPU, worker threads | Iterations | Conversions (threaded) | Live heap | Resident set (MiB, each tenth of the run) | Threads |
|---|---|---|---|---|---|
| AMD Ryzen AI Max+ 395, 16 (`taskset -c 0-15`) | 511 238 | 3 551 370 (312 425) | 119 277 KiB at every tenth of the run, to the byte | 324 316 361 366 380 376 380 380 393 393; second half 353 to 407, median 384 | 2 before, 2 after, and after every threaded run |

Shorter runs on an Intel Core i9-13900H with 4 worker threads agree: 20 minutes (129 548
iterations), the same live heap to the byte, resident set 150 to 190 MiB; and one hour
before the live-heap check (387 206 iterations), resident set 147 to 193 MiB.

The live heap is the converters the test keeps (one per valid setting and gain, every
buffer allocated when each is made) and the test's own arrays of samples (64 MiB,
allocated before the run): it is the same to the byte at every tenth of the run after
the first. The resident set grows with the number of worker threads (each has its own
allocator arena) and wanders within them; the peak (`time -v`) was 497 MiB with 16
workers and 282 to 286 MiB with 4, during the 230-frame six-channel iterations.

On aarch64 (a six-core Cortex-A78AE board, two worker threads, 2026-12-23) the live heap does not grow
either. The resident set after `malloc_trim(0)`:

| glibc arenas | Iterations | Resident set, MiB, each tenth of the run | Medians, plateau and late (MiB) | Bound (MiB) |
|---|---|---|---|---|
| default | 3000 | 128 128 134 136 139 141 153 153 153 153 | 134, 153 | 202 |
| default | 1000 | 140 136 125 121 149 173 173 169 145 125 | 139, 157 | 207 |
| `MALLOC_ARENA_MAX=2` | 1000 | 97 100 101 101 100 100 100 100 100 100 | 101, 100 | 169 |
| `MALLOC_ARENA_MAX=1` | 1000 | 94 97 98 98 98 98 98 98 98 98 | 98, 98 | 166 |

So what moves is free memory in glibc's per-thread arenas. It stays bounded without any setting. A
long-lived program that wants the lowest and steadiest figure can set `MALLOC_ARENA_MAX=2`.

## C leak loop

`crates/dsd2pcm-capi/tests/leakloop.c` repeats, in one process, everything a long-lived C
program does: for every rate, cutoff and filter (invalid combinations included) a
converter is created, converts in one buffer as packed 24-bit and one buffer per frame as
`int32_t` with neighbours, goes through the error paths (NULL pointers, bad lengths and
formats, overlapping buffers, a too-small `struct_size`) and is freed; then whole-file
conversions, threaded and on one thread, with a progress callback, cancelled before and
after the first block, and refused (missing input, a file that is not DSD, bad options,
output equal to input); and a thread that ends after setting its last error. CI builds it
with clang's AddressSanitizer, LeakSanitizer and UndefinedBehaviorSanitizer and runs 100
iterations with `detect_leaks=1`: one block left allocated fails it. Without a sanitizer it
also checks the resident set levels off. Locally:

<!-- docs-run: checkout=1 image=fedora-net timeout=7200 setup="dnf -y -q --setopt=install_weak_deps=False install gcc gcc-c++ git-core clang compiler-rt diffutils python3 binutils && .github/scripts/rust-setup.sh 1.100.0 && mkdir -p ~/.local && ln -s ~/.cargo/bin ~/.local/bin && cargo install --locked cbindgen --version 0.29.4" -->
```sh
CBINDGEN=cbindgen crates/dsd2pcm-capi/check.sh          # LEAKLOOP_ITERATIONS=100 by default
ASAN_CC=clang .github/scripts/capi-check.sh crates/dsd2pcm-capi
```

## Miri

<!-- docs-run: skip="Miri ran over 11 minutes at 1.5 CPUs without finishing; the sanitizers workflow runs Miri on a push and nightly" -->
```sh
rustup toolchain install nightly-2026-11-01 --component miri,rust-src
DSD2PCM_SIMD=generic MIRIFLAGS=-Zmiri-env-forward=DSD2PCM_SIMD cargo +nightly-2026-11-01 miri test -p dsd2pcm-capi
RUSTUP_TOOLCHAIN=nightly-2026-11-01 .github/scripts/miri-core.sh
```

Miri interprets the program and checks every memory access, so it finds undefined
behaviour, use after free, data races between its threads and memory leaked at exit. The
kernels run at the generic level (`DSD2PCM_SIMD=generic`, passed in with
`-Zmiri-env-forward`; Miri runs no SIMD). Tests that use files or convert seconds of audio
are left out, each with its reason: `#[cfg_attr(miri, ignore = "...")]` in the tests,
`--skip` in `.github/scripts/miri-core.sh` for the library's kernel proofs and one
integration test.

`sanitizers.yml` runs the full set on GitHub nightly, on `workflow_dispatch`, and on `v*` tags, in
19 shards (`max-parallel: 4`) of 5 to 25 minutes, by estimate ([CI](ci.md)). Never on pull requests or on a
push to `main`. The lab's pre-merge run is `miri-core.sh short` (the ID3 parser and the decimator
dispatch). The release
candidate gate runs the full set too, in 28 shards that aim at 25 minutes or less. `.github/scripts/miri-core.sh PART` (`lib`, `lib:K/N`,
`containers`, `containers:K/N`, `flac`, `frames`, `flac-frames`, `capi`, `capi:K/N`, or no
argument for the core parts) runs one part and prints how long each step took. `miri-core.sh units`
lists every test of these parts and `miri-core.sh unit PART TEST` runs one. The whole core
run is too long for one job (66 minutes on one core of an Intel Core i9-13900H at 0.2.1, over
the 45-minute limit), so it is split: `lib` took 35 minutes (its job has a 60-minute limit,
for a slower runner), `containers` 18, `flac` 10 and `frames` 4 (the last two in one job).

`K/N` shares a part's tests out by their measured minutes, the list `weights` in the script: the
longest first, each to the shard with the least so far. The list decides only where a test runs,
never whether it runs (`miri-core.sh --check-shards` proves that every test is in exactly one
shard). When a shard of the gate gets too long, read each test's time from the time stamps in the
shard's log and correct the list; a test that is too long alone is split into tests with the same
cases, as more shards do not shorten it. Split it so that each part builds other S1 tables: they
are built once in each process, and under Miri that can be most of a test's time. The longest
shards are those with the wide filter's DSD256 table, about 27 minutes.

Until 0.2.0 Miri ran on pull requests only when they touched the C interface, and with
0.2.0's tests the core job hit its 150-minute limit.

At 0.2.0 on nightly-2026-11-01, no findings in the tests run; wall time with the build, on
one core of a Ryzen AI Max+ 395:

| Part | Run | Left out |
|---|---|---|
| C interface (`dsd2pcm-capi`), 11 minutes | 15 tests | 9: 7 use files, 2 convert 40 or 70 frames |
| Library unit tests | 10 tests | 9: 2 use files; the kernel proofs, every plan against the integer reference and pysacd's long renders |
| `containers` (DSF, DFF, WAV readers and writers) | 19 tests | 3: thousands of corrupted files (fuzzed instead); a whole 1 MiB block converted with two filters; two DSF files with 16 MiB tags (over 8 GB of Miri state) |
| `flac` | 10 tests, the FLAC files embedded | 2: temporary files; thousands of corrupted files |
| `frames` | 1 test (argument errors) | 6: tens of frames at every setting |
| `identity`, `pysacd`, `progress`, `frames_alloc`, `soak` | not run | seconds of audio in every test |

Measured on the hosted runners (`ubuntu-24.04`, one job each, from the weekly and pull request runs of 2026-12-03, 2026-12-07, 2026-12-09 and 2026-12-16):

| Job | Time | Limit |
|---|---|---|
| `miri (capi)` | 22 to 27 minutes | 45 |
| `miri (core-lib)` | 39 to 40 minutes (one run of 9 December was cancelled at its 60-minute limit) | 60 |
| `miri (core-containers)` | 26 to 42 minutes | 60 |
| `miri (core-flac-frames)` | 14 to 17 minutes | 45 |

`core-containers` was 45 minutes and 42 was measured, so it is 60 now, as `core-lib`; the other two keep 45 (more than 1.6 times their longest run).

As 14 shards with a 45-minute limit, on the same runners (minutes with the build, shard 1 first):

| Part | 21 December | 22 December | 23 December, nightly | 23 December, by hand |
|---|---|---|---|---|
| `capi`, 3 shards | 7, 10, 20 | 14, 6, 13 | 15, 10, 19 | 10, 10, 13 |
| `core-lib`, 5 shards | 2, 29, 19, 1, 30 | 2, over 45, 26, 1, 33 | 2, 38, 20, 1, 33 | 20, 9, 25, 32, 23 |
| `core-containers`, 4 shards | 1, 5, 1, 41 | 1, 3, 1, over 45 | 1, 3, 1, over 45 | 27, 14, 15, 32 |
| `core-flac` | 10 | 13 | 16 | 13 |
| `core-frames` | 4 | 5 | 5 | 4 |

The first three runs are of one commit; a shard's time differed by more than 1.5 times between
them. The run by hand is of a later commit, whose long tests are split. Its `core-lib` shards add
up to 109 minutes and its `core-containers` shards to 87, so 8 and 6 shards should take about 14
and 15 minutes on average, and stay under the limit on a slow runner. Not measured yet.

The core crate's part (`miri-core.sh`) took 14 minutes. Three of the tests left
out ran in CI until 0.2.0 but take over 50 minutes each under Miri:
`decimator::tests::plans_match_reference`, `decimator::tests::precise_plans_match_the_design`
and `output_counts_past_32_bits_do_not_panic`. All three run natively on every pull
request, at every SIMD level. The two plan tests also used to fail under Miri's default
floating-point model: their integer reference took a stage's shift as `-log2(scale)`
truncated to an integer, and Miri perturbs `log2` (Rust leaves its precision
unspecified), so `log2(2^-52)` could give -51.99999999999998 and a shift of 51. The
reference now reads the shift from the scale's exponent bits. The library's output path
has no such operation ([design](design.md#arithmetic-rounding-and-dither)).

## ThreadSanitizer

<!-- docs-run: skip="ThreadSanitizer ran over 9 minutes at 1.5 CPUs without finishing; the sanitizers workflow runs it on a push and nightly" -->
```sh
export CARGO_PROFILE_DEV_OPT_LEVEL=2
RUSTFLAGS=-Zsanitizer=thread DSD2PCM_SOAK_ITERATIONS=100 \
  cargo +nightly-2026-11-01 test -Zbuild-std --target x86_64-unknown-linux-gnu \
  -p dsd2pcm --test progress --test frames --test soak -- --include-ignored --skip soak_catches_a_leak
RUSTFLAGS=-Zsanitizer=thread \
  cargo +nightly-2026-11-01 test -Zbuild-std --target x86_64-unknown-linux-gnu -p dsd2pcm-capi --lib
```

With 100 iterations the soak test prints its memory figures without judging them (it
judges 1000 or more), so this run looks for races, not leaks; its leak self-test, 1000
iterations each, is left to the plain build.

Standard library and crates are rebuilt instrumented, so the scoped worker threads of the
whole-file path, their atomics and mutexes, and the C interface's busy-handle checks are all
seen. Before 0.1.2 on nightly-2026-11-01: no reports; frames 6 tests, progress 3, the soak
test 100 iterations (728 conversions, 65 threaded), the C interface's 19 tests. At 0.2.0, with the
commands above: no reports; frames 7 tests, progress 4, the soak test 100 iterations, the
C interface's 24 tests.

## Valgrind

The command-line tool, threaded (8 worker threads), on a 20-second excerpt of a stereo
DSD64 DSF file, under `valgrind --tool=memcheck --leak-check=full --show-leak-kinds=all
--errors-for-leak-kinds=definite,indirect --track-origins=yes`. Measured for 0.2.0 (release
test plan, the 0.2.0 candidate's CLI), valgrind 3.28.0, AMD Ryzen AI Max+ 395:

| Run | Heap | Definitely lost | Indirectly lost | Possibly lost | Errors |
|---|---|---|---|---|---|
| 176.4 kHz, default filter (precise) | 663 allocations, 35.4 MB | 0 | 0 | 48 bytes in 1 block | 0 |
| 88.2 kHz, pysacd filter | 687 allocations, 17.2 MB | 0 | 0 | 48 bytes in 1 block | 0 |
| 352.8 kHz, default filter (precise) | 711 allocations, 61.7 MB | 0 | 0 | 48 bytes in 1 block | 0 |

The 48 bytes are the standard library's handle of the main thread (`Thread::new_current`,
created once when the first scoped thread starts), which lives until exit by design; the
rest still reachable at exit (under 200 KB) are the standard library's own buffers.

## Private names

`ci.yml` (job `no private names`, every pull request and push) runs
`.github/scripts/check-private-names.sh`: tracked files and the author and committer of
each new commit must hold no `home.arpa` name, no private (RFC 1918) IPv4 address and no
match of the repository secret `PRIVATE_NAMES`, a regular expression kept outside the
repository; without the secret the built-in patterns still run (the lab CI job fails when
the `PRIVATE_NAMES` secret is not set). The lab's own commit e-mail domain
(the agents' noreply domain, and the operator and pipeline accounts; the exact patterns are `lab_identities` in the script) is exempt in commit
identities only: the local part of a noreply address is still checked. On GitHub the `PRIVATE_NAMES` list is not applied to the folder `.forgejo/` (`PRIVATE_NAMES_SKIP_DIRS`: the pipeline's own files name container paths and the other products; the lab's own CI applies the list to them, so a line the publish mirror would refuse fails before the merge); the built-in patterns are applied there too. CI scans the commits a change adds. It exits 0 when clean, 1
on a hit and 2 when the check itself fails (an invalid or match-everything regex, a git
error, or a `BASE_SHA` that is set, not zero, and not a commit in the clone, as after a
force push to main: that run fails red on purpose, so keep main fast-forward only), so an error never passes; `.github/scripts/check-private-names-test.sh` (run first
in the same job) checks each of those cases in throwaway repositories. Locally:
`PRIVATE_NAMES='pattern' .github/scripts/check-private-names.sh`.

With `REQUIRE_NOREPLY=1` (set by the lab's CI on pull requests, not on GitHub) the author and
committer address of each new commit must also be a no-reply address, because the publish
mirror refuses any other and a later commit cannot take it back. The check names the commit
and not the address.

Stopgap of 3 Dec 2026: the identity check lets the agents' commit address (`<product>-agent@noreply` plus the lab's private domain, matched as a whole e-mail) pass; it is removed when the agents get a publishable bot identity, and commits carrying it must not be published to the public mirror as they are.

## See also

- [Development](development.md): the checks CI runs
- [C interface](c-api.md#checks): the C library checks
- [Fuzzing](fuzzing.md): the readers against bad input

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
