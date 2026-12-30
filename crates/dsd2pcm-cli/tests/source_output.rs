//! A DSD file is never taken as the output (issue 668): `dsd2pcm --format wav *.dsf` in a folder
//! of two files named the second original as the output and replaced it. Every case below
//! leaves both originals byte for byte as they were, refuses with exit status 2 and says why.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A stereo DSD64 DSF of one 4096-byte block per channel; `fill` makes two files differ.
fn small_dsf(path: &Path, fill: u8) {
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
    h.resize(h.len() + data as usize, fill);
    std::fs::write(path, h).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dsd2pcm"))
        .current_dir(dir)
        .args(args.iter().map(OsString::from))
        .output()
        .unwrap()
}

/// A folder with the two originals `01.dsf` and `02.dsf` (and their bytes).
fn two() -> (tempfile::TempDir, PathBuf, Vec<u8>, Vec<u8>) {
    let t = tempfile::Builder::new()
        .prefix("src-out-")
        .tempdir()
        .unwrap();
    let d = t.path().to_path_buf();
    small_dsf(&d.join("01.dsf"), 0x69);
    small_dsf(&d.join("02.dsf"), 0x96);
    let (a, b) = (
        std::fs::read(d.join("01.dsf")).unwrap(),
        std::fs::read(d.join("02.dsf")).unwrap(),
    );
    (t, d, a, b)
}

/// The wording that tells a person what probably happened and what to run instead.
fn explains(o: &Output) -> String {
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(err.contains("wildcard"), "{err}");
    assert!(
        err.contains("for f in") || err.contains("ForEach-Object"),
        "{err}"
    );
    err
}

#[test]
fn a_dsd_file_under_another_name_is_a_usage_error_with_the_cause() {
    let (_t, d, a, b) = two();
    std::fs::rename(d.join("02.dsf"), d.join("second.bin")).unwrap();
    for f in ["wav", "flac"] {
        let o = run(&d, &["--format", f, "01.dsf", "second.bin"]);
        assert_eq!(
            o.status.code(),
            Some(2),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(explains(&o).contains("DSD file"));
    }
    let o = run(&d, &["01.dsf", "second.bin"]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(std::fs::read(d.join("second.bin")).unwrap(), b);
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
}

#[test]
fn a_name_with_a_source_ending_explains_too() {
    let (_t, d, a, b) = two();
    let o = run(&d, &["--format", "wav", "01.dsf", "02.dsf"]);
    assert_eq!(o.status.code(), Some(2));
    explains(&o);
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
    assert_eq!(std::fs::read(d.join("02.dsf")).unwrap(), b);
}

#[test]
fn dff_by_first_bytes() {
    let (_t, d, a, _) = two();
    std::fs::write(d.join("x.wav"), b"FRM8 not really a file").unwrap();
    let o = run(&d, &["01.dsf", "x.wav"]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(
        std::fs::read(d.join("x.wav")).unwrap(),
        b"FRM8 not really a file"
    );
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
}

#[cfg(unix)]
#[test]
fn hard_link_and_symlink_of_the_input() {
    let (_t, d, a, b) = two();
    std::fs::hard_link(d.join("01.dsf"), d.join("link.wav")).unwrap();
    std::os::unix::fs::symlink("01.dsf", d.join("sym.wav")).unwrap();
    for out in ["link.wav", "sym.wav"] {
        for f in ["wav", "flac"] {
            let o = run(&d, &["--format", f, "01.dsf", out]);
            assert_eq!(o.status.code(), Some(2), "{out} {f}");
            explains(&o);
        }
    }
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
    assert_eq!(std::fs::read(d.join("link.wav")).unwrap(), a);
    assert_eq!(std::fs::read(d.join("02.dsf")).unwrap(), b);
}

#[cfg(unix)]
#[test]
fn symlink_to_another_original_leaves_that_original() {
    let (_t, d, a, b) = two();
    std::os::unix::fs::symlink("02.dsf", d.join("sym.wav")).unwrap();
    // The link points to a recording: refused, as the content check follows the link.
    let o = run(&d, &["01.dsf", "sym.wav"]);
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(std::fs::read(d.join("02.dsf")).unwrap(), b);
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
}

#[test]
fn three_files_double_dash_and_folder() {
    let (_t, d, a, b) = two();
    small_dsf(&d.join("03.dsf"), 0x55);
    let o = run(&d, &["--format", "wav", "01.dsf", "02.dsf", "03.dsf"]);
    assert_eq!(o.status.code(), Some(2));
    let o = run(&d, &["--format", "wav", "--", "01.dsf", "02.dsf"]);
    assert_eq!(o.status.code(), Some(2));
    std::fs::create_dir(d.join("out")).unwrap();
    let o = run(&d, &["--format", "wav", "01.dsf", "out"]);
    assert_eq!(o.status.code(), Some(1));
    let o = run(&d, &["--format", "wav", "01.dsf", "out/"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
    assert_eq!(std::fs::read(d.join("02.dsf")).unwrap(), b);
}

#[test]
fn a_normal_conversion_still_works() {
    let (_t, d, a, _) = two();
    for (f, out) in [("wav", "o.wav"), ("flac", "o.flac")] {
        let o = run(&d, &["--format", f, "01.dsf", out]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!(d.join(out).metadata().unwrap().len() > 0);
    }
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
}

/// A FIFO as output is refused at once (exit status 1), with and without `-n`: the check for a
/// DSD file must not open it, which would wait for a writer without end.
#[cfg(unix)]
#[test]
fn a_fifo_as_output_is_refused_without_waiting() {
    let (_t, d, a, _) = two();
    assert!(Command::new("mkfifo")
        .arg(d.join("fifo.wav"))
        .status()
        .unwrap()
        .success());
    for args in [
        &["01.dsf", "fifo.wav"][..],
        &["-n", "01.dsf", "fifo.wav"],
        &["--format", "wav", "01.dsf", "fifo.wav"],
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dsd2pcm"))
            .current_dir(&d)
            .args(args)
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break Some(s);
            }
            if start.elapsed().as_secs() > 10 {
                child.kill().unwrap();
                child.wait().unwrap();
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(status.and_then(|s| s.code()), Some(1), "{args:?}");
    }
    assert_eq!(std::fs::read(d.join("01.dsf")).unwrap(), a);
}
