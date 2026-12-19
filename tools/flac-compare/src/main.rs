//! Measures claxon, flac-codec and symphonia's FLAC decoder on one corpus.
//!
//! Subcommands (each prints a plain report; the exit code is 0 unless the harness itself fails):
//!   exact            bit-exactness on the corpus (generated, plus tests/data/flac)
//!   hostile DECODER  truncated and bit-flipped inputs: panics, errors, output size, peak memory
//!   speed DECODER    decode throughput on a long 24-bit stereo file, and peak memory
//! DECODER is one of: claxon, flac-codec, symphonia.

use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

const DECODERS: [&str; 3] = ["claxon", "flac-codec", "symphonia"];

/// What a decoder returns: interleaved samples, right-aligned to the declared depth.
type Decoded = Result<Vec<i32>, String>;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

fn decode_claxon(data: &[u8]) -> Decoded {
    let mut r = claxon::FlacReader::new(Cursor::new(data)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut blocks = r.blocks();
    let mut buf = Vec::new();
    loop {
        match blocks.read_next_or_eof(std::mem::take(&mut buf)) {
            Ok(Some(b)) => {
                for i in 0..b.duration() {
                    for c in 0..b.channels() {
                        out.push(b.sample(c, i));
                    }
                }
                buf = b.into_buffer();
            }
            Ok(None) => return Ok(out),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn decode_flac_codec(data: &[u8]) -> Decoded {
    let mut r = flac_codec::decode::FlacSampleReader::new(Cursor::new(data))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    r.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn decode_symphonia(data: &[u8], bits: u32) -> Decoded {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error as SErr;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    let mss = MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
    let probed = symphonia::default::get_probe()
        .format(
            &Hint::new(),
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| e.to_string())?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("no track")?;
    let id = track.id;
    let mut dec = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| e.to_string())?;
    let shift = 32u32.saturating_sub(bits.max(1));
    let mut out = Vec::new();
    loop {
        let pkt = match format.next_packet() {
            Ok(p) => p,
            Err(SErr::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if pkt.track_id() != id {
            continue;
        }
        let buf = dec.decode(&pkt).map_err(|e| e.to_string())?;
        let mut sb = SampleBuffer::<i32>::new(buf.capacity() as u64, *buf.spec());
        sb.copy_interleaved_ref(buf);
        out.extend(sb.samples().iter().map(|s| s >> shift));
    }
    Ok(out)
}

fn decode(name: &str, data: &[u8], bits: u32) -> Decoded {
    match name {
        "claxon" => decode_claxon(data),
        "flac-codec" => decode_flac_codec(data),
        _ => decode_symphonia(data, bits),
    }
}

/// One corpus entry: the file, what it must decode to, and its parameters.
struct Case {
    name: String,
    data: Vec<u8>,
    expect: Vec<i32>,
    bits: u32,
}

fn signal(rng: &mut Rng, bits: u32, ch: usize, frames: usize) -> Vec<i32> {
    let max = (1i64 << (bits - 1)) - 1;
    let min = -(1i64 << (bits - 1));
    let mut v = Vec::with_capacity(ch * frames);
    for i in 0..frames {
        for c in 0..ch {
            let t = i as f64 * (0.01 + 0.003 * c as f64);
            let noise = (rng.next() >> 40) as f64 / (1u64 << 24) as f64 - 0.5;
            let s = 0.6 * t.sin() + 0.3 * (t * 7.3).sin() + 0.05 * noise;
            let mut x = (s * max as f64) as i64;
            // exercise the extremes now and then
            match rng.next() % 997 {
                0 => x = max,
                1 => x = min,
                _ => {}
            }
            v.push(x.clamp(min, max) as i32);
        }
    }
    v
}

fn encode(
    samples: &[i32],
    rate: u32,
    bits: u32,
    ch: u8,
    block: Option<u16>,
    total_known: bool,
) -> Result<Vec<u8>, String> {
    use flac_codec::encode::{FlacSampleWriter, Options};
    let mut opts = Options::default();
    if let Some(b) = block {
        opts = opts.block_size(b).map_err(|e| e.to_string())?;
    }
    let total = samples.len() as u64; // flac-codec counts interleaved samples
    let mut cur = Cursor::new(Vec::new());
    let mut w = FlacSampleWriter::new(&mut cur, opts, rate, bits, ch, Some(total))
        .map_err(|e| e.to_string())?;
    w.write(samples).map_err(|e| e.to_string())?;
    w.finalize().map_err(|e| e.to_string())?;
    let mut data = cur.into_inner();
    if !total_known {
        // STREAMINFO body starts at byte 8; the 36-bit total is the low nibble of body byte 13
        // and body bytes 14..18; the MD5 is body bytes 18..34.
        data[8 + 13] &= 0xF0;
        for b in &mut data[8 + 14..8 + 18] {
            *b = 0;
        }
        for b in &mut data[8 + 18..8 + 34] {
            *b = 0;
        }
    }
    Ok(data)
}

fn corpus() -> Vec<Case> {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut cases = Vec::new();
    let bits_l = [8u32, 12, 16, 20, 24, 32];
    let ch_l = [1usize, 2, 3, 4, 6, 8];
    let rate_l = [8_000u32, 44_100, 48_000, 96_000, 192_000, 384_000];
    let block_l: [Option<u16>; 5] = [None, Some(16), Some(17), Some(1000), Some(4608)];
    let mut k = 0usize;
    for &bits in &bits_l {
        for &ch in &ch_l {
            let rate = rate_l[k % rate_l.len()];
            let block = block_l[k % block_l.len()];
            let frames = 3000 + (k * 137) % 5000;
            k += 1;
            let s = signal(&mut rng, bits, ch, frames);
            match encode(&s, rate, bits, ch as u8, block, true) {
                Ok(data) => cases.push(Case {
                    name: format!("gen_{bits}b_{ch}ch_{rate}_blk{block:?}"),
                    data,
                    expect: s,
                    bits,
                }),
                Err(e) => eprintln!("encoder refused {bits}b {ch}ch {rate} {block:?}: {e}"),
            }
        }
    }
    // STREAMINFO with total 0 (unknown) and MD5 absent
    for &(bits, ch) in &[(16u32, 2usize), (24, 2), (8, 1)] {
        let s = signal(&mut rng, bits, ch, 5000);
        if let Ok(data) = encode(&s, 44_100, bits, ch as u8, None, false) {
            cases.push(Case {
                name: format!("gen_{bits}b_{ch}ch_total0"),
                data,
                expect: s,
                bits,
            });
        }
    }
    // The repository's fixtures: compared across decoders, not against a formula.
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/dsd2pcm/tests/data/flac");
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut names: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        names.sort();
        for p in names {
            if p.extension().and_then(|e| e.to_str()) == Some("flac") {
                let data = std::fs::read(&p).unwrap();
                let bits = u32::from(data[8 + 12] & 1) << 4 | u32::from(data[8 + 13] >> 4);
                cases.push(Case {
                    name: format!("fixture_{}", p.file_name().unwrap().to_string_lossy()),
                    data,
                    expect: Vec::new(),
                    bits: bits + 1,
                });
            }
        }
    }
    cases
}

fn run_guarded(name: &str, data: &[u8], bits: u32) -> Result<Decoded, ()> {
    catch_unwind(AssertUnwindSafe(|| decode(name, data, bits))).map_err(|_| ())
}

fn peak_rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

fn exact() {
    let cases = corpus();
    println!("exact: {} files", cases.len());
    let mut mismatches = [0usize; 3];
    for c in &cases {
        let mut outs: Vec<Option<Vec<i32>>> = Vec::new();
        let mut line = format!("{:<44}", c.name);
        for (i, d) in DECODERS.iter().enumerate() {
            let r = run_guarded(d, &c.data, c.bits);
            let tag = match &r {
                Err(()) => {
                    mismatches[i] += 1;
                    outs.push(None);
                    "PANIC".to_string()
                }
                Ok(Err(e)) => {
                    outs.push(None);
                    format!("err({})", e.chars().take(40).collect::<String>())
                }
                Ok(Ok(v)) => {
                    let ok = if c.expect.is_empty() { true } else { *v == c.expect };
                    if !ok {
                        mismatches[i] += 1;
                    }
                    outs.push(Some(v.clone()));
                    if ok { "ok".to_string() } else { format!("DIFF(len {} want {})", v.len(), c.expect.len()) }
                }
            };
            line.push_str(&format!(" {d}={tag}"));
        }
        // fixtures: pairwise agreement
        if c.expect.is_empty() {
            let some: Vec<_> = outs.iter().flatten().collect();
            let same = some.windows(2).all(|w| w[0] == w[1]);
            line.push_str(if same { "  agree" } else { "  DISAGREE" });
            if !same {
                mismatches[0] += 1;
            }
        }
        println!("{line}");
    }
    println!("mismatches/panics: claxon={} flac-codec={} symphonia={}", mismatches[0], mismatches[1], mismatches[2]);
}

fn hostile(name: &str) {
    // keep the first few panic messages: they go to the report
    let seen = std::sync::atomic::AtomicUsize::new(0);
    std::panic::set_hook(Box::new(move |info| {
        if seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
            println!("panic: {info}");
        }
    }));
    let cases = corpus();
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let (mut runs, mut panics, mut errs, mut oks, mut max_out) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut panic_cases: Vec<String> = Vec::new();
    for c in &cases {
        let n = c.data.len();
        let mut mutants: Vec<Vec<u8>> = Vec::new();
        for cut in [0, 4, 8, 20, 42, 43, 60, n / 3, n / 2, n - 1] {
            if cut < n {
                mutants.push(c.data[..cut].to_vec());
            }
        }
        for _ in 0..150 {
            let mut m = c.data.clone();
            let flips = 1 + (rng.next() % 4) as usize;
            for _ in 0..flips {
                // bias towards the header and the first frames
                let pos = if rng.next() % 2 == 0 { (rng.next() as usize) % n.min(200) } else { (rng.next() as usize) % n };
                m[pos] ^= 1 << (rng.next() % 8);
            }
            mutants.push(m);
        }
        for m in &mutants {
            runs += 1;
            match run_guarded(name, m, c.bits) {
                Err(()) => {
                    panics += 1;
                    if panic_cases.len() < 5 {
                        panic_cases.push(c.name.clone());
                    }
                }
                Ok(Err(_)) => errs += 1,
                Ok(Ok(v)) => {
                    oks += 1;
                    max_out = max_out.max(v.len());
                }
            }
        }
    }
    println!(
        "hostile {name}: runs={runs} panics={panics} errors={errs} decoded={oks} largest_output_samples={max_out} peak_rss_kb={} first_panics={panic_cases:?}",
        peak_rss_kb()
    );
}

fn speed(name: &str) {
    let mut rng = Rng(42);
    let (bits, ch, rate) = (24u32, 2usize, 96_000u32);
    let frames = rate as usize * 60;
    let s = signal(&mut rng, bits, ch, frames);
    let data = encode(&s, rate, bits, ch as u8, None, true).expect("encode");
    drop(s);
    let mut best = f64::MAX;
    let mut times = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let r = decode(name, &data, bits).expect("decode");
        let dt = t.elapsed().as_secs_f64();
        assert_eq!(r.len(), frames * ch);
        times.push(dt);
        best = best.min(dt);
    }
    let msamp = (frames * ch) as f64 / 1e6;
    println!(
        "speed {name}: file={} bytes, best={:.3}s ({:.1} Msamples/s), runs={:?}, peak_rss_kb={}",
        data.len(),
        best,
        msamp / best,
        times.iter().map(|t| (t * 1000.0).round() / 1000.0).collect::<Vec<_>>(),
        peak_rss_kb()
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match (args.get(1).map(String::as_str), args.get(2).map(String::as_str)) {
        (Some("exact"), _) => exact(),
        (Some("hostile"), Some(d)) if DECODERS.contains(&d) => hostile(d),
        (Some("speed"), Some(d)) if DECODERS.contains(&d) => speed(d),
        _ => eprintln!("usage: flac-compare exact | hostile DECODER | speed DECODER"),
    }
}
