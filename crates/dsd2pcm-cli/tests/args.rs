//! Command-line arguments: file names in any encoding the system allows, `--` before file
//! names that start with '-', and clear errors (never a panic) for bad option values.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A stereo DSD64 DSF of one 4096-byte block per channel of idle pattern.
fn small_dsf(path: &Path) {
    let (ch, block) = (2u64, 4096u64);
    let data = block * ch;
    let mut h = Vec::new();
    h.extend(b"DSD ");
    for v in [28u64, 92 + data, 0] {
        h.extend(v.to_le_bytes());
    }
    h.extend(b"fmt ");
    h.extend(52u64.to_le_bytes());
    for v in [1u32, 0, 2, ch as u32, 2_822_400, 1] {
        h.extend(v.to_le_bytes());
    }
    h.extend((block * 8).to_le_bytes());
    h.extend((block as u32).to_le_bytes());
    h.extend(0u32.to_le_bytes());
    h.extend(b"data");
    h.extend((12 + data).to_le_bytes());
    h.resize(h.len() + data as usize, 0x69);
    std::fs::write(path, h).unwrap();
}

/// A new empty directory for one test.
fn dir(name: &str) -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::Builder::new()
        .prefix("cli-args-")
        .suffix(name)
        .tempdir()
        .unwrap();
    let d = t.path().to_path_buf();
    (t, d)
}

fn run(dir: &Path, args: &[OsString]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dsd2pcm"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn os(v: &[&str]) -> Vec<OsString> {
    v.iter().map(OsString::from).collect()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn double_dash_ends_options() {
    let (_t, d) = dir("double-dash");
    small_dsf(&d.join("-x.dsf"));
    let o = run(&d, &os(&["--single-thread", "--", "-x.dsf", "-y.wav"]));
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(d.join("-y.wav").is_file());
    // After `--`, even `--help` is a file name (here a missing one).
    let o = run(&d, &os(&["--", "--help", "out.wav"]));
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(o.stdout.is_empty());
}

#[test]
fn dash_names_without_double_dash_are_options() {
    let (_t, d) = dir("dash-name");
    small_dsf(&d.join("-x.dsf"));
    let o = run(&d, &os(&["-x.dsf", "out.wav"]));
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    let e = stderr(&o);
    assert!(e.contains("unknown option \"-x.dsf\""), "{e}");
    assert!(e.contains("put -- before"), "{e}");
    assert!(!d.join("out.wav").exists());
}

#[test]
fn usage_errors_exit_2() {
    let (_t, d) = dir("usage");
    for (args, want) in [
        (&["in.dsf"][..], "need IN and OUT"),
        (&["in.dsf", "out.wav", "--rate"][..], "--rate needs a value"),
        (&["in.dsf", "out.wav", "--rate", "x"][..], "bad rate \"x\""),
        (
            &["in.dsf", "out.wav", "--gain", "loud"][..],
            "bad gain \"loud\"",
        ),
        (&["in.dsf", "out.wav", "--frobnicate"][..], "unknown option"),
        // Control characters are escaped, not sent to the terminal.
        (
            &["in.dsf", "out.wav", "--cutoff", "\x1b[2J"][..],
            "cutoff \"\\u{1b}[2J\"",
        ),
    ] {
        let o = run(&d, &os(args));
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains(want), "{args:?}: {}", stderr(&o));
    }
}

/// A usage error is the reason and where the help is, not the whole help.
#[test]
fn a_usage_error_is_short() {
    let (_t, d) = dir("short");
    for args in [&[][..], &["in.dsf"], &["in.dsf", "out.wav", "--rate", "x"]] {
        let o = run(&d, &os(args));
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        let e = stderr(&o);
        assert_eq!(e.lines().count(), 2, "{args:?}: {e}");
        assert!(e.ends_with("See dsd2pcm --help for all options.\n"), "{e}");
    }
}

/// `dsd2pcm *.dsf`: the message says that one input goes to one output and shows a loop.
#[test]
fn several_inputs_are_explained() {
    let (_t, d) = dir("several");
    let o = run(&d, &os(&["a.dsf", "b.dsf", "c.dsf"]));
    assert_eq!(o.status.code(), Some(2));
    let e = stderr(&o);
    assert!(e.contains("3 file names given"), "{e}");
    assert!(e.contains("one input and one output"), "{e}");
    assert!(
        e.contains(if cfg!(windows) {
            "ForEach-Object"
        } else {
            "for f in *.dsf"
        }),
        "{e}"
    );
}

/// The loop that the message shows converts every file of a folder, also names with spaces
/// and names that start with '-'.
#[test]
fn the_loop_in_the_message_works() {
    let (_t, d) = dir("loop");
    for n in ["a b.dsf", "-c.dsf", "e.dsf"] {
        small_dsf(&d.join(n));
    }
    let e = stderr(&run(&d, &os(&["1", "2", "3"])));
    let line = e.lines().find(|l| l.contains("dsd2pcm --")).unwrap().trim();
    let bin = Path::new(env!("CARGO_BIN_EXE_dsd2pcm")).parent().unwrap();
    let path = std::env::join_paths(
        std::iter::once(bin.to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    );
    // On Windows the line is for PowerShell; the hint that says so is not part of it.
    let line = line.split("   (in").next().unwrap();
    let mut shell = if cfg!(windows) {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-Command", line]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", line]);
        c
    };
    let o = shell.current_dir(&d).env("PATH", path.unwrap()).output();
    let o = o.unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    for n in ["a b.wav", "-c.wav", "e.wav"] {
        assert!(d.join(n).is_file(), "{n}");
    }
}

/// The ending of the output's name picks the format. That of another audio format is refused
/// unless --format says what to write; any other ending gets a WAV file, with a note.
#[test]
fn the_ending_picks_the_format() {
    let (_t, d) = dir("endings");
    small_dsf(&d.join("a.dsf"));
    for name in ["a.mp3", "b.Ogg", "a.wav.aiff", "c.DSF"] {
        let o = run(&d, &os(&["a.dsf", name]));
        assert_eq!(o.status.code(), Some(2), "{name}: {}", stderr(&o));
        let e = stderr(&o);
        assert!(
            e.contains(&format!("{name:?}")) && e.contains(".wav"),
            "{e}"
        );
        assert!(!d.join(name).exists(), "{name}");
    }
    for (args, name) in [
        (&["a.dsf", "a.wav"][..], "a.wav"),
        (&["a.dsf", "b.WAVE"], "b.WAVE"),
        (&["a.dsf", "plain"], "plain"),
        (&["--format", "wav", "a.dsf", "a.mp3"], "a.mp3"),
        (&["a.dsf", "a.wav.part"], "a.wav.part"),
        (&["a.dsf", "a.falc"], "a.falc"),
    ] {
        let o = run(&d, &os(args));
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
        assert_eq!(&std::fs::read(d.join(name)).unwrap()[..4], b"RIFF");
        let odd = matches!(name, "a.wav.part" | "a.falc");
        assert_eq!(stderr(&o).contains("gets a WAV file"), odd, "{args:?}");
    }
}

/// `dsd2pcm --format wav *.dsf` in a folder with two files: the second recording is never the
/// output, with and without `--format`, in any case of the ending. Up to 0.3.4 `--format`
/// replaced it and reported success.
#[test]
fn a_source_file_name_is_never_the_output() {
    let (_t, d) = dir("two-sources");
    for name in ["01.dsf", "02.dsf", "03.DSF", "04.dff", "05.Dff"] {
        small_dsf(&d.join(name));
    }
    let original = std::fs::read(d.join("01.dsf")).unwrap();
    let options = [
        &["--format", "wav"][..],
        &["--format", "flac"],
        &[],
        &["-n", "--format", "wav"],
    ];
    for opts in options {
        for name in ["02.dsf", "03.DSF", "04.dff", "05.Dff", "new.dsf"] {
            let o = run(&d, &os(&[opts, &["01.dsf", name]].concat()));
            let e = stderr(&o);
            assert_eq!(o.status.code(), Some(2), "{opts:?} {name}: {e}");
            assert!(e.contains(&format!("{name:?}")), "{e}");
            assert!(e.contains("source file"), "{e}");
        }
    }
    for name in ["01.dsf", "02.dsf", "03.DSF", "04.dff", "05.Dff"] {
        assert_eq!(std::fs::read(d.join(name)).unwrap(), original, "{name}");
    }
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 5);
}

/// A recording under another name is not replaced either: the first bytes decide.
#[test]
fn a_dsd_file_under_another_name_is_not_replaced() {
    let (_t, d) = dir("renamed-source");
    small_dsf(&d.join("a.dsf"));
    small_dsf(&d.join("b.wav"));
    let original = std::fs::read(d.join("b.wav")).unwrap();
    for opts in [&[][..], &["--format", "wav"]] {
        let o = run(&d, &os(&[opts, &["a.dsf", "b.wav"]].concat()));
        let e = stderr(&o);
        assert_eq!(o.status.code(), Some(2), "{opts:?}: {e}");
        assert!(e.contains("\"b.wav\"") && e.contains("DSD file"), "{e}");
        assert_eq!(std::fs::read(d.join("b.wav")).unwrap(), original);
    }
}

/// Every message about a file names it.
#[test]
fn file_errors_name_the_file() {
    let (_t, d) = dir("names");
    small_dsf(&d.join("a.dsf"));
    std::fs::write(d.join("bad.dsf"), b"not DSD at all").unwrap();
    for (args, want) in [
        (
            &["missing.dsf", "o.wav"][..],
            &["cannot open", "missing.dsf"][..],
        ),
        (&["bad.dsf", "o.wav"], &["bad.dsf"]),
        (
            &["a.dsf", "no-such-folder/o.wav"],
            &["a.dsf", "no-such-folder"],
        ),
        (&["-n", "a.dsf", "a.dsf.wav"], &["a.dsf.wav", "exists"]),
    ] {
        std::fs::write(d.join("a.dsf.wav"), b"x").unwrap();
        let o = run(&d, &os(args));
        assert_eq!(o.status.code(), Some(1), "{args:?}: {}", stderr(&o));
        for w in want {
            assert!(stderr(&o).contains(w), "{args:?}: {}", stderr(&o));
        }
    }
}

/// Control characters in a file name reach the terminal escaped in every message that names it.
#[cfg(unix)]
#[test]
fn control_characters_in_names_are_escaped() {
    let (_t, d) = dir("control");
    let evil = "x\u{1b}[2J\u{7}\r";
    small_dsf(&d.join("a.dsf"));
    std::fs::write(d.join(format!("{evil}bad.dsf")), b"not DSD").unwrap();
    std::fs::write(d.join(format!("{evil}old.wav")), b"x").unwrap();
    for (inp, out, extra) in [
        (format!("{evil}missing.dsf"), "o.wav".into(), None),
        (format!("{evil}bad.dsf"), "o.wav".into(), None),
        ("a.dsf".into(), format!("{evil}/o.wav"), None),
        ("a.dsf".into(), format!("{evil}old.wav"), Some("-n")),
        ("a.dsf".into(), format!("{evil}.mp3"), None),
        ("a.dsf".into(), format!("{evil}/a.x"), None),
    ] {
        let mut a = os(&[inp.as_str(), out.as_str()]);
        a.extend(extra.map(OsString::from));
        let o = run(&d, &a);
        assert!(matches!(o.status.code(), Some(1 | 2)), "{a:?}");
        let e = stderr(&o);
        assert!(e.contains("\\u{1b}[2J"), "the name is missing: {e:?}");
        assert!(e.chars().all(|c| c == '\n' || !c.is_control()), "{e:?}");
    }
}

/// File names that are not UTF-8 (Linux file names are bytes) convert; option values that
/// are not UTF-8 give a usage error, never a panic (exit status 101).
#[cfg(unix)]
#[test]
fn non_utf8_arguments() {
    use std::os::unix::ffi::OsStringExt;
    let (_t, d) = dir("non-utf8");
    let inp = OsString::from_vec(b"in-\xff\xfe.dsf".to_vec());
    let out = OsString::from_vec(b"out-\xe9t\xe9.wav".to_vec());
    if std::fs::write(d.join(&inp), b"").is_err() {
        // A file system that only takes UTF-8 names (as some macOS ones do): nothing to test.
        eprintln!("skipped: the file system refuses non-UTF-8 names");
        return;
    }
    small_dsf(&d.join(&inp));
    let o = run(
        &d,
        &[inp.clone(), out.clone(), OsString::from("--single-thread")],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let wav = std::fs::read(d.join(&out)).unwrap();
    assert_eq!(&wav[..4], b"RIFF");

    for opt in ["--rate", "--cutoff", "--gain", "--filter", "--threads"] {
        let bad = OsString::from_vec(b"17\xff".to_vec());
        let o = run(&d, &[inp.clone(), out.clone(), OsString::from(opt), bad]);
        assert_eq!(o.status.code(), Some(2), "{opt}: {}", stderr(&o));
        let e = stderr(&o);
        assert!(e.contains(&format!("{opt}: the value")), "{opt}: {e}");
        assert!(e.contains("not valid UTF-8"), "{opt}: {e}");
    }
    // A missing input with a non-UTF-8 name: a conversion error, not a panic.
    let missing = OsString::from_vec(b"missing-\xff.dsf".to_vec());
    let o = run(&d, &[missing, out]);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
}

/// `--filter`: no option, `precise` and `default` give the precise filter's bytes, `fast` the
/// library's `Filter::Fast` (scarletbook-pcm's) and other bytes; each is what the library
/// writes with that filter. An unknown name lists the accepted ones.
#[test]
fn filter_names() {
    use dsd2pcm::{convert_file, Filter, PcmOptions, PcmRate};
    let (_t, d) = dir("filter");
    // Material the filters tell apart: a pseudo-random bitstream, not the idle pattern.
    let inp = d.join("in.dsf");
    small_dsf(&inp);
    let mut f = std::fs::read(&inp).unwrap();
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    for b in &mut f[92..] {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        *b = s as u8;
    }
    std::fs::write(&inp, f).unwrap();
    let cli = |name: &str, extra: &[&str]| {
        let mut a = os(&["in.dsf", name, "--rate", "88200", "--single-thread"]);
        a.extend(os(extra));
        let o = run(&d, &a);
        assert_eq!(o.status.code(), Some(0), "{extra:?}: {}", stderr(&o));
        std::fs::read(d.join(name)).unwrap()
    };
    let lib = |filter: Filter| {
        let mut o = PcmOptions::new(PcmRate::Hz88200);
        o.filter = filter;
        let out = d.join(format!("lib-{filter:?}.wav"));
        convert_file(&inp, &out, &o).unwrap();
        std::fs::read(out).unwrap()
    };
    let none = cli("none.wav", &[]);
    let precise = lib(Filter::Precise);
    let fast = lib(Filter::Fast);
    assert!(
        precise != fast,
        "the test input does not tell the filters apart"
    );
    assert!(none == precise, "no --filter: not the precise filter");
    assert!(cli("p.wav", &["--filter", "precise"]) == precise);
    assert!(cli("d.wav", &["--filter", "default"]) == precise);
    assert!(cli("f.wav", &["--filter", "fast"]) == fast);
    assert!(cli("y.wav", &["--filter", "pysacd"]) == lib(Filter::Pysacd));
    let o = run(&d, &os(&["in.dsf", "x.wav", "--filter", "scarletbook"]));
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("filter \"scarletbook\": precise, fast or pysacd"),
        "{}",
        stderr(&o)
    );
    // The help names the trade-off of `fast`.
    let o = run(&d, &os(&["--help"]));
    let help = String::from_utf8_lossy(&o.stdout);
    assert!(help.contains("--filter precise|fast|pysacd"), "{help}");
    assert!(help.contains("lower CPU, lower quality"), "{help}");
}

/// `--threads N`: the same bytes as all cores and `--single-thread` for every N from 1 to the
/// cap; 0, a count above 256 and a non-number are usage errors.
#[test]
fn threads_count() {
    let (_t, d) = dir("threads");
    // Six channels of eight blocks of a pseudo-random bitstream, so the conversion splits
    // into many pieces.
    let (ch, blocks, block) = (6u64, 8u64, 4096u64);
    let data = blocks * block * ch;
    let mut h = Vec::new();
    h.extend(b"DSD ");
    for v in [28u64, 92 + data, 0] {
        h.extend(v.to_le_bytes());
    }
    h.extend(b"fmt ");
    h.extend(52u64.to_le_bytes());
    for v in [1u32, 0, 7, ch as u32, 2_822_400, 1] {
        h.extend(v.to_le_bytes());
    }
    h.extend((blocks * block * 8).to_le_bytes());
    h.extend((block as u32).to_le_bytes());
    h.extend(0u32.to_le_bytes());
    h.extend(b"data");
    h.extend((12 + data).to_le_bytes());
    let mut s = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..data {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        h.push(s as u8);
    }
    std::fs::write(d.join("in.dsf"), h).unwrap();
    let conv = |name: &str, extra: &[&str]| {
        let mut a = os(&["in.dsf", name]);
        a.extend(os(extra));
        let o = run(&d, &a);
        assert_eq!(o.status.code(), Some(0), "{extra:?}: {}", stderr(&o));
        std::fs::read(d.join(name)).unwrap()
    };
    let all = conv("all.wav", &[]);
    assert!(all == conv("single.wav", &["--single-thread"]));
    for n in ["1", "2", "3", "5", "7", "64", "256"] {
        assert!(all == conv("n.wav", &["--threads", n]), "--threads {n}");
    }
    for bad in ["0", "257", "-1", "two", ""] {
        let o = run(&d, &os(&["in.dsf", "x.wav", "--threads", bad]));
        assert_eq!(o.status.code(), Some(2), "{bad:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("a whole number from 1 to 256"),
            "{bad:?}: {}",
            stderr(&o)
        );
    }
    // The two are alternatives, in either order: a usage error, nothing written.
    for args in [
        ["--single-thread", "--threads", "2"],
        ["--threads", "2", "--single-thread"],
        ["--single-thread", "--threads", "1"],
    ] {
        let mut a = os(&["in.dsf", "both.wav"]);
        a.extend(os(&args));
        let o = run(&d, &a);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("cannot be used together"), "{args:?}");
        assert!(!d.join("both.wav").exists(), "{args:?}");
    }
    let o = run(&d, &os(&["--help"]));
    assert!(String::from_utf8_lossy(&o.stdout).contains("--threads N"));
}

/// `--salvage`: a damaged (truncated) file is refused by default; with the option it is
/// converted, the gaps are listed on standard error and the exit status is 3. An intact file
/// still exits 0.
#[test]
fn salvage() {
    let (_t, d) = dir("salvage");
    small_dsf(&d.join("ok.dsf"));
    let whole = std::fs::read(d.join("ok.dsf")).unwrap();
    std::fs::write(d.join("cut.dsf"), &whole[..whole.len() - 100]).unwrap();

    let o = run(&d, &os(&["cut.dsf", "refused.wav"]));
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(!d.join("refused.wav").exists());

    // The only block group is incomplete: nothing to salvage.
    let o = run(&d, &os(&["--salvage", "cut.dsf", "none.wav"]));
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(!d.join("none.wav").exists());

    let o = run(&d, &os(&["--salvage", "ok.dsf", "ok.wav"]));
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(!stderr(&o).contains("gap"));

    // Two block groups, the second cut: the first is converted.
    let mut two = whole.clone();
    two.extend(whole[92..].iter());
    // Header sizes: data chunk size and sample count cover both groups.
    let data = 2 * 8192u64;
    two[12..20].copy_from_slice(&(92 + data).to_le_bytes());
    two[28 + 12 + 24..28 + 12 + 32].copy_from_slice(&(2 * 4096u64 * 8).to_le_bytes());
    two[28 + 52 + 4..28 + 52 + 12].copy_from_slice(&(12 + data).to_le_bytes());
    std::fs::write(d.join("two.dsf"), &two[..two.len() - 100]).unwrap();
    let o = run(&d, &os(&["--salvage", "two.dsf", "two.wav"]));
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    let e = stderr(&o);
    assert!(e.contains("warning: the input is damaged"), "{e}");
    assert!(
        e.contains("gap: position 32768 samples") && e.contains("reason: truncated"),
        "{e}"
    );
    assert!(d.join("two.wav").is_file());
}

/// The help offers FLAC output only in a build that can write it.
#[test]
fn the_help_offers_what_the_build_can_do() {
    let (_t, d) = dir("help");
    let o = run(&d, &os(&["--help"]));
    assert_eq!(o.status.code(), Some(0));
    let help = String::from_utf8(o.stdout).unwrap();
    assert!(help.starts_with("usage: dsd2pcm [OPTIONS] [--] IN.dsf|IN.dff OUT.wav"));
    let flac = cfg!(feature = "flac-encode");
    assert_eq!(help.contains("OUT.flac"), flac, "{help}");
    assert_eq!(help.contains("--format wav|flac"), flac, "{help}");
    assert_eq!(help.contains("--compression"), flac, "{help}");
    assert_eq!(help.contains("PCM WAV or FLAC"), flac, "{help}");
    assert_eq!(
        help.contains("the only one this build writes. A"),
        !flac,
        "{help}"
    );
}

#[cfg(not(feature = "flac-encode"))]
#[test]
fn flac_is_refused_without_the_feature() {
    let (_t, d) = dir("flac-off");
    small_dsf(&d.join("a.dsf"));
    for args in [
        &["a.dsf", "a.flac"][..],
        &["a.dsf", "a.FLAC"],
        &["--format", "flac", "a.dsf", "a.out"],
    ] {
        let o = run(&d, &os(args));
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("flac-encode"), "{}", stderr(&o));
    }
    assert!(!d.join("a.flac").exists() && !d.join("a.out").exists());
}

#[test]
fn format_bits_and_compression_values_are_checked() {
    let (_t, d) = dir("flac-values");
    small_dsf(&d.join("a.dsf"));
    for (args, word) in [
        (&["--format", "ogg"][..], "wav or flac"),
        (&["--bits", "16"], "not supported"),
        (&["--bits", "32"], "24 or 32f"),
        (&["--bits", "32F"], "24 or 32f"),
        (&["--compression", "5"], "FLAC output only"),
        (
            &["--format", "wav", "--compression", "5"],
            "FLAC output only",
        ),
    ] {
        let mut a = os(args);
        a.extend(os(&["a.dsf", "a.wav"]));
        let o = run(&d, &a);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains(word), "{args:?}: {}", stderr(&o));
    }
    assert!(!d.join("a.wav").exists());
    // 24 is accepted, and --format wav keeps a .flac name a WAV.
    let o = run(
        &d,
        &os(&["--bits", "24", "--format", "wav", "a.dsf", "a.flac"]),
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(&std::fs::read(d.join("a.flac")).unwrap()[..4], b"RIFF");
}

/// `--bits 32f` writes a float WAV; the default and `--bits 24` stay 24-bit.
#[test]
fn bits_choose_the_samples_of_a_wav() {
    let (_t, d) = dir("bits");
    small_dsf(&d.join("a.dsf"));
    let mut len = Vec::new();
    for (args, bits, code) in [
        (&[][..], 24u16, 1u16),
        (&["--bits", "24"], 24, 1),
        (&["--bits", "32f"], 32, 3),
    ] {
        let mut a = os(args);
        a.extend(os(&["a.dsf", "a.wav"]));
        let o = run(&d, &a);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
        let b = std::fs::read(d.join("a.wav")).unwrap();
        let at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        // The bits per sample and the sub-format of `WAVE_FORMAT_EXTENSIBLE`.
        assert_eq!((at(34), at(44)), (bits, code), "{args:?}");
        len.push(b.len() - 68);
    }
    assert_eq!(len[0], len[1]);
    assert_eq!(len[0] / 3, len[2] / 4);
}

#[cfg(feature = "flac-encode")]
#[test]
fn float_flac_is_refused() {
    let (_t, d) = dir("float-flac");
    small_dsf(&d.join("a.dsf"));
    for args in [
        &["--bits", "32f", "a.dsf", "a.flac"][..],
        &["--bits", "32f", "--format", "flac", "a.dsf", "a.out"],
    ] {
        let o = run(&d, &os(args));
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("WAV output only"), "{}", stderr(&o));
    }
    assert!(!d.join("a.flac").exists() && !d.join("a.out").exists());
}

#[cfg(feature = "flac-encode")]
#[test]
fn flac_level_is_checked() {
    let (_t, d) = dir("flac-level");
    small_dsf(&d.join("a.dsf"));
    for v in ["9", "-1", "x", ""] {
        let o = run(&d, &os(&["--compression", v, "a.dsf", "a.flac"]));
        assert_eq!(o.status.code(), Some(2), "{v:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("0 to 8"), "{}", stderr(&o));
    }
}

/// Converts to FLAC and to WAV; `flac -d` of the FLAC must equal the WAV (skipped when the
/// reference `flac` tool is not installed).
#[cfg(feature = "flac-encode")]
#[test]
fn flac_decodes_to_the_wav_with_flac_d() {
    let have = Command::new("flac").arg("--version").output().is_ok();
    let (_t, d) = dir("flac-e2e");
    small_dsf(&d.join("a.dsf"));
    let wav = run(&d, &os(&["--single-thread", "a.dsf", "a.wav"]));
    assert_eq!(wav.status.code(), Some(0), "{}", stderr(&wav));
    for (name, extra) in [
        ("a5.flac", &[][..]),
        ("a0.flac", &["--compression", "0"]),
        ("a8.flac", &["--compression", "8"]),
    ] {
        let mut a = os(extra);
        a.extend(os(&["--single-thread", "a.dsf", name]));
        let o = run(&d, &a);
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        assert_eq!(&std::fs::read(d.join(name)).unwrap()[..4], b"fLaC");
        if !have {
            continue;
        }
        let t = Command::new("flac")
            .current_dir(&d)
            .args(["-t", "-s", name])
            .status()
            .unwrap();
        assert!(t.success(), "flac -t {name}");
        let dec = Command::new("flac")
            .current_dir(&d)
            .args(["-d", "-s", "-f", "-o", "dec.wav", name])
            .status()
            .unwrap();
        assert!(dec.success(), "flac -d {name}");
        // Same audio: the data of both files after their headers.
        let tail = |p: &str, n: usize| {
            let b = std::fs::read(d.join(p)).unwrap();
            b[b.len() - n..].to_vec()
        };
        let n = 4096;
        assert_eq!(tail("dec.wav", n), tail("a.wav", n), "{name}");
    }
    // No-clobber refuses an existing FLAC.
    let o = run(&d, &os(&["-n", "a.dsf", "a5.flac"]));
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
}
