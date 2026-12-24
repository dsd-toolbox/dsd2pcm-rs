//! Clipped samples: a second line on standard error names a lower `--gain`; the exit status stays 0.

use dsd2pcm::dsf::DsfWriter;
use dsd2pcm::io::DsdWrite;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A stereo DSD64 DSF whose bytes are all `byte`.
fn dsf_of(path: &Path, byte: u8) {
    let bytes = 8192;
    let mut w = DsfWriter::new(std::fs::File::create(path).unwrap(), 2, 2_822_400, None).unwrap();
    w.write_bytes(&[vec![byte; bytes], vec![byte; bytes]])
        .unwrap();
    w.finish(bytes as u64 * 8).unwrap();
}

fn stderr_of(dir: &Path, args: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_dsd2pcm"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(0), "{args:?}: {err}");
    err
}

#[test]
fn clipping_names_a_lower_gain() {
    let d: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli-clip");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    dsf_of(&d.join("loud.dsf"), 0xFF); // 100 % modulation: full scale at 0 dB
    dsf_of(&d.join("silence.dsf"), 0x69);

    let err = stderr_of(&d, &["loud.dsf", "a.wav"]);
    assert!(
        err.contains("warning") && err.trim_end().ends_with("--gain -3"),
        "{err}"
    );
    // A raised gain: back to 0 dB first.
    let err = stderr_of(&d, &["loud.dsf", "b.wav", "--gain", "6"]);
    assert!(err.trim_end().ends_with("--gain 0"), "{err}");
    // The advice works, and nothing is said without clipping.
    for args in [
        ["loud.dsf", "c.wav", "--gain", "-3"],
        ["silence.dsf", "d.wav", "--gain", "0"],
    ] {
        let err = stderr_of(&d, &args);
        assert!(
            err.contains("clipped samples: 0 [0, 0]") && !err.contains("warning"),
            "{err}"
        );
    }
}
