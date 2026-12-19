//! The progress and cancel arguments of `dsd64_to_pcm_with` and `convert_file_with`: the
//! progress is initialised with the total and set before the first block and after each block
//! with the samples done, worker threads count through its shared counter, the output does
//! not change, and the cancel flag stops the conversion with `Error::Cancelled`.

mod common;
use common::Probe;

use dsd2pcm::convert::{dsd64_to_pcm, dsd64_to_pcm_with};
use dsd2pcm::dsf::{DsfReader, DsfWriter};
use dsd2pcm::io::DsdWrite;
use dsd2pcm::wav::{WavFormat, WavWriter};
use dsd2pcm::{convert_file, convert_file_with, Error, Filter, PcmOptions, PcmRate, Threads};
use prodash::Count;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

/// A stereo DSF of `bytes` bytes per channel, in memory.
fn dsf(bytes: usize) -> Vec<u8> {
    let mut s = 0x1234_5678u64;
    let chans: Vec<Vec<u8>> = (0..2)
        .map(|_| {
            (0..bytes)
                .map(|_| {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    s as u8
                })
                .collect()
        })
        .collect();
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), 2, 2_822_400, None).unwrap();
    w.write_bytes(&chans).unwrap();
    w.finish(bytes as u64 * 8).unwrap();
    w.into_inner().into_inner()
}

fn run(
    file: &[u8],
    opts: &PcmOptions,
    hook: Option<(&mut Probe, &AtomicBool)>,
) -> dsd2pcm::Result<Vec<u8>> {
    let r = DsfReader::new(Cursor::new(file.to_vec())).unwrap();
    let mut w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I24, 2, opts.rate.hz())?;
    match hook {
        Some((p, c)) => dsd64_to_pcm_with(Box::new(r), &mut w, opts, p, c)?,
        None => dsd64_to_pcm(Box::new(r), &mut w, opts)?,
    };
    w.finish()?;
    Ok(w.into_inner().into_inner())
}

#[test]
fn progress_is_reported_and_output_unchanged() {
    let file = dsf(300_000);
    for (threads, filter) in [
        (false, Filter::Precise),
        (true, Filter::Precise),
        (false, Filter::Fast),
        (true, Filter::Fast),
        (false, Filter::Pysacd),
        (true, Filter::Pysacd),
    ] {
        let mut opts = PcmOptions::new(PcmRate::Hz176400);
        opts.threads = if threads {
            Threads::All
        } else {
            Threads::Single
        };
        opts.filter = filter;
        let plain = run(&file, &opts, None).unwrap();
        let mut probe = Probe::new();
        let hooked = run(&file, &opts, Some((&mut probe, &AtomicBool::new(false)))).unwrap();
        assert!(plain == hooked);
        let total = 300_000 * 8 / 16;
        let seen = probe.seen();
        assert_eq!(probe.max(), Some(total));
        assert_eq!(seen[0], 0);
        assert_eq!(*seen.last().unwrap(), total);
        assert!(seen.len() >= 3, "{filter:?} {seen:?}");
        assert!(seen.windows(2).all(|w| w[0] < w[1]));
        // Worker threads counted through the shared counter: after the last block it
        // holds the total, and the counter is the progress's own.
        assert_eq!(probe.counter().load(Ordering::Relaxed), total);
        assert_eq!(probe.step(), total);
    }
}

/// Every thread setting gives the same bytes, with every filter: all cores, one thread,
/// counts of 2, 3 and 7, and a count above `Threads::MAX` (capped).
#[test]
fn thread_counts_give_the_same_bytes() {
    use std::num::NonZeroUsize;
    let file = dsf(300_000);
    for filter in [Filter::Fast, Filter::Precise, Filter::Pysacd] {
        let opts = PcmOptions::new(PcmRate::Hz176400).with_filter(filter);
        let one = run(&file, &opts.with_threads(Threads::Single), None).unwrap();
        for t in [
            Threads::All,
            Threads::Count(NonZeroUsize::MIN),
            Threads::Count(NonZeroUsize::new(2).unwrap()),
            Threads::Count(NonZeroUsize::new(3).unwrap()),
            Threads::Count(NonZeroUsize::new(7).unwrap()),
            Threads::Count(NonZeroUsize::new(Threads::MAX + 1).unwrap()),
        ] {
            let got = run(&file, &opts.with_threads(t), None).unwrap();
            assert!(got == one, "{filter:?} {t:?}");
        }
    }
}

#[test]
fn break_cancels() {
    let file = dsf(300_000);
    for (filter, stop) in [
        (Filter::Precise, 0usize),
        (Filter::Precise, 1),
        (Filter::Fast, 0),
        (Filter::Fast, 1),
        (Filter::Pysacd, 0),
        (Filter::Pysacd, 1),
    ] {
        let mut opts = PcmOptions::new(PcmRate::Hz88200);
        opts.filter = filter;
        let mut probe = Probe::cancelling(stop);
        let flag = probe.flag();
        let r = run(&file, &opts, Some((&mut probe, &flag)));
        assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
        assert_eq!(probe.seen().len(), stop + 1);
    }
}

#[test]
fn convert_file_with_progress_and_cancel() {
    let dir = std::env::temp_dir().join(format!("dsd2pcm-progress-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (inp, a, b) = (dir.join("in.dsf"), dir.join("a.wav"), dir.join("b.wav"));
    std::fs::write(&inp, dsf(100_000)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz352800);
    let mut probe = Probe::new();
    let rep = convert_file_with(&inp, &a, &opts, &mut probe, &AtomicBool::new(false)).unwrap();
    convert_file(&inp, &b, &opts).unwrap();
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    assert_eq!(probe.max(), Some(rep.out_samples as usize));
    assert_eq!(*probe.seen().last().unwrap(), rep.out_samples as usize);
    let r = convert_file_with(&inp, &a, &opts, &mut Probe::new(), &AtomicBool::new(true));
    assert!(matches!(r, Err(Error::Cancelled)));
    assert_eq!(Error::Cancelled.to_string(), "conversion cancelled");
    std::fs::remove_dir_all(&dir).unwrap();
}
