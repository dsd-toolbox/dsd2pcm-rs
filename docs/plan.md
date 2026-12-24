[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Plan

# Plan

What each release delivered, and what is not planned.

Done in 0.1.0: DSD64 to PCM byte-identical to scarletbook-pcm 0.7.0 at every SIMD level
(AVX2, AVX2 with FMA where exactness is proven, generic), faster than it on one thread on the
CPUs in [performance.md](performance.md) with the gaps listed there; DSF/DFF/WAV/FLAC input,
DSF/DFF/WAV output; the frame-run interface; the opt-in pysacd filter; the C interface;
fuzzed readers; golden hashes on x86_64, i686 and aarch64.

Done in 0.1.1: one-frame calls ahead of scarletbook-pcm 0.7.0 on Zen 2 and on the measured
Intel cores; an `sse2` level for 32-bit x86.

Done in 0.1.2: the `sse2` level on x86-64 CPUs without AVX2; testing for long-lived
processes (soak, leak loop, Miri, ThreadSanitizer, valgrind). SSSE3 and SSE4.2 builds measured within noise of SSE2, so there
is no separate level for them ([design.md](design.md#speed)).

In 0.2.0: the `precise` filter as the default, for its measured quality (SINAD 142 to
145 dB with a very quiet DSD64 source, against 122 dB), at 1.3 to 1.9 times
scarletbook-pcm 0.7.0's CPU time; `fast` keeps scarletbook-pcm's filter and bytes. Output is
deterministic within a release and may change between releases when measured quality
improves, with every change in the changelog ([design.md](design.md#the-contract-deterministic-output-the-deepest-stopband-filter-by-default)).

Done in 0.3.0 (not published, released as part of 0.3.1): PCM output from DSD128 and DSD256 (precise filter, standard and 30 kHz
cutoffs, and `wide` at 176.4 and 352.8 kHz; [design](design.md#dsd128-and-dsd256-input)); the
`neon` level on aarch64; salvage mode for damaged files; RF64 in the library's WAV writer and
reader (`WavOptions::with_rf64`), AIFF, ID3 and channel-layout code shared with the rest of
the toolbox ([changelog](../CHANGELOG.md)).

Done in 0.3.1, the first public release of the 0.3 line: `convert_file`, the CLI and the C interface
write RF64 when a WAV output passes 4 GiB; FLAC output behind the feature `flac-encode`; on Windows,
the C interface adds `dsd2pcm_convert_file_w` for UTF-16 paths ([changelog](../CHANGELOG.md)).

Done in 0.3.2: faster conversion on 32-bit x86, and a warning from the tool when samples clipped
([changelog](../CHANGELOG.md)).

Done in 0.3.3: FLAC output in the released tool and C library, encoded in Rust alone ([changelog](../CHANGELOG.md)).

Done in 0.3.4: tags and pictures of DSF files in FLAC files ([changelog](../CHANGELOG.md)).

Not planned: PCM from DSD512 and DSD1024, and from DSD of the 48 kHz family. The converter refuses
these inputs ([user guide](user-guide.md#limits)).

## See also

- [Changelog](../CHANGELOG.md): the changes in each release
- [Performance](performance.md): the speed and its gaps
- [User guide](user-guide.md#limits): the current limits

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
