//! `convert_file`: the output is written to a temporary file and renamed into place, so a
//! failed or cancelled conversion leaves an existing output as it was, and an output that
//! is the input (also through a hard link) is refused.

use dsd2pcm::dsf::DsfWriter;
use dsd2pcm::io::DsdWrite;
use dsd2pcm::{
    convert_file, convert_file_to, convert_file_with, Error, OutputOptions, PcmOptions, PcmRate,
};
use std::io::Cursor;
mod common;
use common::Probe;
use prodash::progress::Discard;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::sync::atomic::AtomicBool;

/// A stereo DSF of `bytes` bytes per channel at `rate`.
fn dsf(bytes: usize, rate: u32) -> Vec<u8> {
    let chans: Vec<Vec<u8>> = (0..2)
        .map(|c| (0..bytes).map(|i| (i * 7 + c * 3) as u8 ^ 0x69).collect())
        .collect();
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), 2, rate, None).unwrap();
    w.write_bytes(&chans).unwrap();
    w.finish(bytes as u64 * 8).unwrap();
    w.into_inner().into_inner()
}

/// A fresh directory for one test.
fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dsd2pcm-output-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The names in `d`, sorted.
fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

const PRECIOUS: &[u8] = b"an existing file that a failed conversion must not touch";

#[test]
fn failed_conversion_leaves_existing_output() {
    let d = dir("fail");
    // DSD512 is read but not converted; DSD128 with the fast filter is refused too.
    let (dsd512, dsd128, out) = (d.join("in512.dsf"), d.join("in128.dsf"), d.join("out.wav"));
    std::fs::write(&dsd512, dsf(10_000, 22_579_200)).unwrap();
    std::fs::write(&dsd128, dsf(10_000, 5_644_800)).unwrap();
    std::fs::write(&out, PRECIOUS).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400);
    let r = convert_file(&dsd512, &out, &opts);
    assert!(matches!(r, Err(Error::Unsupported(_))), "{r:?}");
    assert_eq!(std::fs::read(&out).unwrap(), PRECIOUS);
    let mut fast = opts;
    fast.filter = dsd2pcm::Filter::Fast;
    let r = convert_file(&dsd128, &out, &fast);
    assert!(matches!(r, Err(Error::Unsupported(_))), "{r:?}");
    assert_eq!(std::fs::read(&out).unwrap(), PRECIOUS);
    // Bad options and a missing input also fail before the output is touched.
    let inp = d.join("in.dsf");
    std::fs::write(&inp, dsf(10_000, 2_822_400)).unwrap();
    let mut bad = opts;
    bad.gain_db = 99.0;
    assert!(convert_file(&inp, &out, &bad).is_err());
    assert!(convert_file(&d.join("missing.dsf"), &out, &opts).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), PRECIOUS);
    assert_eq!(names(&d), ["in.dsf", "in128.dsf", "in512.dsf", "out.wav"]);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn cancelled_conversion_leaves_existing_output() {
    let d = dir("cancel");
    let (inp, out) = (d.join("in.dsf"), d.join("out.wav"));
    std::fs::write(&inp, dsf(200_000, 2_822_400)).unwrap();
    std::fs::write(&out, PRECIOUS).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400);
    // Cancel at once, and after some blocks have been written to the temporary file.
    for after in [0, 1] {
        let mut probe = Probe::cancelling(after);
        let flag = probe.flag();
        let r = convert_file_with(&inp, &out, &opts, &mut probe, &flag);
        assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
        assert_eq!(std::fs::read(&out).unwrap(), PRECIOUS);
        assert_eq!(names(&d), ["in.dsf", "out.wav"]);
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn success_replaces_existing_output() {
    let d = dir("ok");
    let (inp, out, fresh) = (d.join("in.dsf"), d.join("out.wav"), d.join("fresh.wav"));
    std::fs::write(&inp, dsf(50_000, 2_822_400)).unwrap();
    std::fs::write(&out, PRECIOUS).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz88200);
    convert_file(&inp, &out, &opts).unwrap();
    convert_file(&inp, &fresh, &opts).unwrap();
    let got = std::fs::read(&out).unwrap();
    assert_eq!(&got[..4], b"RIFF");
    assert_eq!(got, std::fs::read(&fresh).unwrap());
    assert_eq!(names(&d), ["fresh.wav", "in.dsf", "out.wav"]);
    // A relative output path with no directory part.
    let cwd = std::env::current_dir().unwrap();
    let rel = format!("dsd2pcm-output-rel-{}.wav", std::process::id());
    let rel_out = cwd.join(&rel);
    convert_file(&inp, Path::new(&rel), &opts).unwrap();
    assert_eq!(std::fs::read(&rel_out).unwrap(), got);
    std::fs::remove_file(&rel_out).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn output_that_is_the_input_is_refused() {
    let d = dir("same");
    let inp = d.join("in.dsf");
    let bytes = dsf(10_000, 2_822_400);
    std::fs::write(&inp, &bytes).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400);
    let mut outs = vec![inp.clone(), d.join(".").join("in.dsf")];
    #[cfg(unix)]
    {
        std::fs::hard_link(&inp, d.join("hard.wav")).unwrap();
        std::os::unix::fs::symlink(&inp, d.join("sym.wav")).unwrap();
        outs.push(d.join("hard.wav"));
        outs.push(d.join("sym.wav"));
    }
    for out in &outs {
        let r = convert_file(&inp, out, &opts);
        assert!(
            matches!(r, Err(Error::InvalidArgument(_))),
            "{out:?}: {r:?}"
        );
        assert_eq!(std::fs::read(&inp).unwrap(), bytes, "{out:?}");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// An existing DSF or DFF file is never replaced, whatever its name; the first four bytes
/// decide, so an empty or short file, or another one with a DSD name, still is.
#[test]
fn an_existing_dsd_file_is_never_replaced() {
    let d = dir("dsd-output");
    let inp = d.join("in.dsf");
    std::fs::write(&inp, dsf(10_000, 2_822_400)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400);
    let other = dsf(9_000, 2_822_400);
    for (name, bytes) in [
        ("other.dsf", &other[..]),
        ("other.wav", &other[..]),
        ("other.dff", b"FRM8 and the rest of a DFF file"),
        ("only-magic", b"DSD "),
    ] {
        let out = d.join(name);
        std::fs::write(&out, bytes).unwrap();
        let mut probe = Probe::new();
        let flag = probe.flag();
        let r = convert_file_with(&inp, &out, &opts, &mut probe, &flag);
        assert!(matches!(r, Err(Error::InvalidArgument(_))), "{name}: {r:?}");
        assert!(r.unwrap_err().to_string().contains("DSD file"), "{name}");
        assert!(probe.seen().is_empty(), "{name}: refused before converting");
        assert_eq!(std::fs::read(&out).unwrap(), bytes, "{name}");
        std::fs::remove_file(&out).unwrap();
    }
    for (name, bytes) in [
        ("empty.wav", &b""[..]),
        ("short", b"DSD"),
        ("x.dsf", PRECIOUS),
    ] {
        let out = d.join(name);
        std::fs::write(&out, bytes).unwrap();
        convert_file(&inp, &out, &opts).unwrap();
        assert_eq!(&std::fs::read(&out).unwrap()[..4], b"RIFF", "{name}");
        std::fs::remove_file(&out).unwrap();
    }
    assert_eq!(names(&d), ["in.dsf"]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// A conversion stopped part-way never leaves a partial WAV behind: no output, no temporary
/// file.
#[test]
fn cancelled_conversion_leaves_no_partial_output() {
    let d = dir("partial");
    let (inp, out) = (d.join("in.dsf"), d.join("out.wav"));
    std::fs::write(&inp, dsf(400_000, 2_822_400)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz352800);
    // Cancel at the third set: the initial 0 and two blocks have been reported.
    let mut probe = Probe::cancelling(2);
    let flag = probe.flag();
    let r = convert_file_with(&inp, &out, &opts, &mut probe, &flag);
    assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
    assert!(
        probe.seen().len() >= 3,
        "cancelled after some blocks were written"
    );
    assert!(!out.exists());
    assert_eq!(names(&d), ["in.dsf"]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// The temporary file is `.dsd2pcm-XXXXXX.tmp` in the output's directory, whatever the
/// output's name, so a 255-byte output name works.
#[test]
fn temporary_name_is_short_and_fixed() {
    let d = dir("names");
    let inp = d.join("in.dsf");
    std::fs::write(&inp, dsf(20_000, 2_822_400)).unwrap();
    // 255 bytes is the longest name on Unix; Windows also limits the whole path to 259
    // characters without the `\\?\` prefix, so there the name is as long as the path allows.
    let width = if cfg!(windows) {
        250usize.saturating_sub(d.as_os_str().len()).min(251)
    } else {
        251
    };
    let long = format!("{}.wav", "x".repeat(width));
    if !cfg!(windows) {
        assert_eq!(long.len(), 255);
    }
    let out = d.join(&long);
    let opts = PcmOptions::new(PcmRate::Hz176400);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (seen2, d2) = (seen.clone(), d.clone());
    let mut probe = Probe::hooked(move |_, step| {
        if step > 0 && seen2.lock().unwrap().is_empty() {
            *seen2.lock().unwrap() = names(&d2);
        }
        false
    });
    let flag = probe.flag();
    convert_file_with(&inp, &out, &opts, &mut probe, &flag).unwrap();
    let seen = seen.lock().unwrap().clone();
    let tmp: Vec<&String> = seen.iter().filter(|n| n.ends_with(".tmp")).collect();
    assert_eq!(tmp.len(), 1, "{seen:?}");
    assert!(tmp[0].starts_with(".dsd2pcm-"), "{}", tmp[0]);
    assert!(tmp[0].len() < 40, "{}", tmp[0]);
    assert_eq!(names(&d), ["in.dsf", long.as_str()]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// A directory, a path ending in a separator, and (on Unix) a FIFO and a device are refused
/// before anything is written.
#[test]
fn non_file_outputs_are_refused() {
    let d = dir("nonfile");
    let inp = d.join("in.dsf");
    std::fs::write(&inp, dsf(10_000, 2_822_400)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400);
    std::fs::create_dir(d.join("sub")).unwrap();
    let mut outs = vec![
        d.join("sub"),
        PathBuf::from(format!("{}/", d.join("sub").display())),
        PathBuf::from(format!("{}/", d.join("new.wav").display())),
    ];
    #[cfg(unix)]
    {
        let fifo = d.join("fifo.wav");
        assert!(Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());
        outs.push(fifo);
        outs.push(PathBuf::from("/dev/null"));
    }
    for out in &outs {
        let r = convert_file(&inp, out, &opts);
        assert!(
            matches!(r, Err(Error::InvalidArgument(_))),
            "{out:?}: {r:?}"
        );
    }
    assert!(d.join("sub").is_dir());
    assert_eq!(std::fs::read_dir(d.join("sub")).unwrap().count(), 0);
    let mut want = vec!["in.dsf", "sub"];
    if cfg!(unix) {
        want.insert(0, "fifo.wav");
    }
    assert_eq!(names(&d), want);
    std::fs::remove_dir_all(&d).unwrap();
}

/// A replaced file keeps its permissions; a file that is not writable is refused and kept.
#[cfg(unix)]
#[test]
fn permissions_of_a_replaced_file() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("perms");
    let (inp, out) = (d.join("in.dsf"), d.join("out.wav"));
    std::fs::write(&inp, dsf(10_000, 2_822_400)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400);
    for mode in [0o640, 0o600, 0o664] {
        std::fs::write(&out, PRECIOUS).unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode)).unwrap();
        convert_file(&inp, &out, &opts).unwrap();
        let got = std::fs::metadata(&out).unwrap().permissions().mode() & 0o7777;
        assert_eq!(got, mode);
        assert_eq!(&std::fs::read(&out).unwrap()[..4], b"RIFF");
    }
    std::fs::write(&out, PRECIOUS).unwrap();
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o444)).unwrap();
    // Root may write anyway; the refusal is only checked where the file is really read-only.
    if std::fs::OpenOptions::new().write(true).open(&out).is_err() {
        let r = convert_file(&inp, &out, &opts);
        assert!(matches!(r, Err(Error::Io(_))), "{r:?}");
        assert!(r.unwrap_err().to_string().contains("not writable"));
        assert_eq!(std::fs::read(&out).unwrap(), PRECIOUS);
        assert_eq!(names(&d), ["in.dsf", "out.wav"]);
    }
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
}

/// An output in a directory that cannot be written is refused before converting.
#[cfg(unix)]
#[test]
fn unwritable_directory_is_refused_before_converting() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("rodir");
    let inp = d.join("in.dsf");
    std::fs::write(&inp, dsf(10_000, 2_822_400)).unwrap();
    let ro = d.join("ro");
    std::fs::create_dir(&ro).unwrap();
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::File::create(ro.join("probe")).is_err() {
        let mut probe = Probe::new();
        let flag = probe.flag();
        let r = convert_file_with(
            &inp,
            &ro.join("out.wav"),
            &PcmOptions::new(PcmRate::Hz176400),
            &mut probe,
            &flag,
        );
        assert!(matches!(r, Err(Error::Io(_))), "{r:?}");
        assert!(
            probe.seen().is_empty(),
            "refused before the conversion started"
        );
    }
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
}

fn is_exists(r: &Result<dsd2pcm::Report, Error>) -> bool {
    matches!(r, Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists)
}

/// `no_clobber`: an existing output is refused before converting; a new one is written and
/// equals the output without the option.
#[test]
fn no_clobber_refuses_an_existing_output() {
    let d = dir("no-clobber");
    let (inp, out, plain) = (d.join("in.dsf"), d.join("out.wav"), d.join("plain.wav"));
    std::fs::write(&inp, dsf(50_000, 2_822_400)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz88200);
    let keep = OutputOptions::default().with_no_clobber(true);
    convert_file_to(
        &inp,
        &out,
        &opts,
        &keep,
        &mut Discard,
        &AtomicBool::new(false),
    )
    .unwrap();
    convert_file(&inp, &plain, &opts).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(&plain).unwrap());

    std::fs::write(&out, PRECIOUS).unwrap();
    let mut probe = Probe::new();
    let flag = probe.flag();
    let r = convert_file_to(&inp, &out, &opts, &keep, &mut probe, &flag);
    assert!(is_exists(&r), "{r:?}");
    assert!(probe.seen().is_empty(), "refused before converting");
    assert_eq!(std::fs::read(&out).unwrap(), PRECIOUS);
    // A symbolic link, even a dangling one, counts as existing.
    #[cfg(unix)]
    {
        let link = d.join("link.wav");
        std::os::unix::fs::symlink(d.join("nowhere.wav"), &link).unwrap();
        let r = convert_file_to(
            &inp,
            &link,
            &opts,
            &keep,
            &mut Discard,
            &AtomicBool::new(false),
        );
        assert!(is_exists(&r), "{r:?}");
        assert!(!d.join("nowhere.wav").exists());
        std::fs::remove_file(&link).unwrap();
    }
    assert_eq!(names(&d), ["in.dsf", "out.wav", "plain.wav"]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// `no_clobber` is race-free: a file that appears at the output path while converting (here
/// created from the progress hook, as another process might) is not replaced, and no
/// temporary file is left.
#[test]
fn no_clobber_never_replaces_a_file_that_appears_meanwhile() {
    let d = dir("no-clobber-race");
    let (inp, out) = (d.join("in.dsf"), d.join("out.wav"));
    std::fs::write(&inp, dsf(200_000, 2_822_400)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400);
    let keep = OutputOptions::default().with_no_clobber(true);
    let out2 = out.clone();
    let mut probe = Probe::hooked(move |n, _| {
        if n == 2 {
            std::fs::write(&out2, PRECIOUS).unwrap();
        }
        false
    });
    let flag = probe.flag();
    let r = convert_file_to(&inp, &out, &opts, &keep, &mut probe, &flag);
    assert!(probe.seen().len() > 2);
    assert!(is_exists(&r), "{r:?}");
    assert_eq!(std::fs::read(&out).unwrap(), PRECIOUS);
    assert_eq!(names(&d), ["in.dsf", "out.wav"]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// A recording that another program puts at the output during the conversion is not replaced
/// at the rename (without `no_clobber`): the check is made again just before it.
#[test]
fn a_dsd_file_appearing_during_the_conversion_is_not_replaced() {
    let d = dir("appears");
    let (inp, out) = (d.join("in.dsf"), d.join("out.wav"));
    std::fs::write(&inp, dsf(200_000, 2_822_400)).unwrap();
    std::fs::write(&out, PRECIOUS).unwrap();
    let recording = dsf(4096, 2_822_400);
    let (o, r) = (out.clone(), recording.clone());
    let mut probe = Probe::hooked(move |n, _| {
        if n == 1 {
            std::fs::write(&o, &r).unwrap();
        }
        false
    });
    let flag = probe.flag();
    let r = convert_file_with(
        &inp,
        &out,
        &PcmOptions::new(PcmRate::Hz176400),
        &mut probe,
        &flag,
    );
    assert!(matches!(r, Err(Error::InvalidArgument(_))), "{r:?}");
    assert_eq!(std::fs::read(&out).unwrap(), recording);
    assert_eq!(names(&d), ["in.dsf", "out.wav"]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// The early check never opens a FIFO: it would wait for a writer without end.
#[cfg(unix)]
#[test]
fn the_early_check_leaves_a_fifo_alone() {
    let d = dir("early-fifo");
    let (inp, fifo) = (d.join("in.dsf"), d.join("fifo.wav"));
    std::fs::write(&inp, dsf(10_000, 2_822_400)).unwrap();
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let (tx, rx) = std::sync::mpsc::channel();
    let (i, f) = (inp.clone(), fifo.clone());
    std::thread::spawn(move || {
        let _ = tx.send(dsd2pcm::check_output_not_source(&i, &f).is_ok());
    });
    let answer = rx.recv_timeout(std::time::Duration::from_secs(10));
    assert_eq!(answer, Ok(true), "the check waited on the FIFO");
    std::fs::remove_dir_all(&d).unwrap();
}

/// An output that appears during the conversion and cannot be read is refused at the last
/// look, not taken for "not a recording", and it is unchanged afterwards. Not as root, which
/// reads everything.
#[cfg(unix)]
#[test]
fn an_unreadable_file_appearing_during_the_conversion_is_not_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("appears-unreadable");
    let (inp, out) = (d.join("in.dsf"), d.join("out.wav"));
    std::fs::write(&inp, dsf(200_000, 2_822_400)).unwrap();
    // As root (or with a capability that reads anything) a file with mode 0200 reads anyway: the
    // case cannot be made, so say it before converting and leave.
    let probe_file = d.join("probe");
    std::fs::write(&probe_file, b"x").unwrap();
    std::fs::set_permissions(&probe_file, std::fs::Permissions::from_mode(0o200)).unwrap();
    let unreadable = std::fs::File::open(&probe_file).is_err();
    std::fs::remove_file(&probe_file).unwrap();
    if !unreadable {
        std::fs::remove_dir_all(&d).unwrap();
        return;
    }
    let o = out.clone();
    let mut probe = Probe::hooked(move |n, _| {
        if n == 1 {
            std::fs::write(&o, b"mine").unwrap();
            std::fs::set_permissions(&o, std::fs::Permissions::from_mode(0o200)).unwrap();
        }
        false
    });
    let flag = probe.flag();
    let r = convert_file_with(
        &inp,
        &out,
        &PcmOptions::new(PcmRate::Hz176400),
        &mut probe,
        &flag,
    );
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o600)).unwrap();
    if std::fs::File::open(&out).is_ok()
        && std::fs::metadata(&out).unwrap().permissions().mode() == 0
    {
        return;
    }
    assert!(matches!(r, Err(Error::Io(_))), "{r:?}");
    assert_eq!(std::fs::read(&out).unwrap(), b"mine");
    assert_eq!(names(&d), ["in.dsf", "out.wav"]);
    std::fs::remove_dir_all(&d).unwrap();
}

/// A link to a recording as output is refused before the conversion, by every caller.
#[cfg(unix)]
#[test]
fn a_link_to_a_recording_is_refused_before_converting() {
    let d = dir("link-recording");
    let (inp, other) = (d.join("in.dsf"), d.join("other.dsf"));
    std::fs::write(&inp, dsf(10_000, 2_822_400)).unwrap();
    std::fs::write(&other, dsf(20_000, 2_822_400)).unwrap();
    std::os::unix::fs::symlink("other.dsf", d.join("link.wav")).unwrap();
    let r = convert_file(
        &inp,
        &d.join("link.wav"),
        &PcmOptions::new(PcmRate::Hz176400),
    );
    let Err(Error::InvalidArgument(a)) = r else {
        panic!("{r:?}")
    };
    assert!(
        a.message().contains("link to a DSD file"),
        "{}",
        a.message()
    );
    assert_eq!(names(&d), ["in.dsf", "link.wav", "other.dsf"]);
    std::fs::remove_dir_all(&d).unwrap();
}
