//! Baseline against the published release (dsd2pcm 0.2.1): SHA-256 of what the container
//! writers, readers, channel tables and a conversion give for fixed generated input. The
//! hashes in [`GOLDEN`] were computed by running this file's `all()` against the crates.io
//! release 0.2.1 (a throwaway crate depending on `dsd2pcm = "=0.2.1"` that calls `all()`),
//! never by this tree. Every later change that is meant to leave output alone (0.3's new
//! readers, writers and shared helpers) must keep them: a hash that moves is a bug to
//! report or a listed change in the CHANGELOG, not a number to update.
//!
//! Only API that 0.2.1 and later share is used here.

use dsd2pcm::dff::{DffReader, DffWriter};
use dsd2pcm::dsf::{self, DsfReader, DsfWriter};
use dsd2pcm::io::{DsdRead, DsdWrite, PcmRead};
use dsd2pcm::wav::{self, WavFormat, WavReader, WavWriter};
use dsd2pcm::{convert_file, Cutoff, Filter, PcmOptions, PcmRate};
use sha2::{Digest, Sha256};
use std::io::Cursor;

const FRAME: usize = 4704;

fn hex(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// Deterministic DSD material: random bytes, idle, patterns and full-scale runs.
fn material(ch: usize, bytes: usize, seed: u64) -> Vec<Vec<u8>> {
    let mut s = seed | 1;
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    (0..ch)
        .map(|_| {
            (0..bytes)
                .map(|i| match (i / 3000) % 5 {
                    0 | 1 => rnd() as u8,
                    2 => 0x69,
                    3 => [0x55, 0x69, 0x96, 0xAA][(rnd() % 4) as usize],
                    _ => (rnd() as u8) | 0x11,
                })
                .collect()
        })
        .collect()
}

fn dsf_bytes(ch: &[Vec<u8>], ct: Option<u32>, samples: u64) -> Vec<u8> {
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), ch.len() as u16, 2_822_400, ct).unwrap();
    w.write_bytes(ch).unwrap();
    w.finish(samples).unwrap();
    w.into_inner().into_inner()
}

fn dff_bytes(ch: &[Vec<u8>], samples: u64) -> Vec<u8> {
    let mut w = DffWriter::new(Cursor::new(Vec::new()), ch.len() as u16, 2_822_400).unwrap();
    w.write_bytes(ch).unwrap();
    w.finish(samples).unwrap();
    w.into_inner().into_inner()
}

fn read_dsd(mut r: impl DsdRead) -> String {
    let info = r.info();
    let mut out = vec![Vec::new(); info.channels as usize];
    while r.read_bytes(5000, &mut out).unwrap() > 0 {}
    let mut h = Sha256::new();
    h.update(format!(
        "{info:?} {:?} {:?}",
        r.channel_type(),
        r.channel_mask()
    ));
    for c in &out {
        h.update(c);
    }
    h.finalize().iter().map(|x| format!("{x:02x}")).collect()
}

fn read_pcm(mut r: impl PcmRead) -> String {
    let info = r.info();
    let mut out = vec![Vec::new(); info.channels as usize];
    while r.read_frames(1000, &mut out).unwrap() > 0 {}
    let mut h = Sha256::new();
    h.update(format!("{info:?} {:?}", r.channel_mask()));
    for c in &out {
        for v in c {
            h.update(v.to_bits().to_le_bytes());
        }
    }
    h.finalize().iter().map(|x| format!("{x:02x}")).collect()
}

/// Every name and hash of the baseline, in a fixed order.
pub fn all() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    let mut add = |n: String, h: String| v.push((n, h));

    // DSF and DFF writers and readers, 1 to 6 channels, a sample count that is not a
    // multiple of 8 or of a block.
    for ch in 1..=6usize {
        let m = material(ch, 9000, 0xBA5E ^ ch as u64);
        let samples = 9000 * 8 - 3;
        let f = dsf_bytes(&m, None, samples);
        add(format!("dsf-write-{ch}ch"), hex(&f));
        add(
            format!("dsf-read-{ch}ch"),
            read_dsd(DsfReader::new(Cursor::new(f)).unwrap()),
        );
        let d = dff_bytes(&m, samples);
        add(format!("dff-write-{ch}ch"), hex(&d));
        add(
            format!("dff-read-{ch}ch"),
            read_dsd(DffReader::new(Cursor::new(d)).unwrap()),
        );
    }
    for t in 1..=7u32 {
        let ch = match t {
            1 => 1,
            2 => 2,
            3 => 3,
            4 | 5 => 4,
            6 => 5,
            _ => 6,
        };
        let m = material(ch, 4200, 0x7E57 ^ u64::from(t));
        let f = dsf_bytes(&m, Some(t), 4200 * 8);
        add(format!("dsf-write-type{t}"), hex(&f));
        add(
            format!("dsf-read-type{t}"),
            read_dsd(DsfReader::new(Cursor::new(f)).unwrap()),
        );
    }

    // WAV writer and reader, every format, 1 to 6 channels, default and 4-channel type-5 mask.
    let formats = [
        WavFormat::I16,
        WavFormat::I24,
        WavFormat::I32,
        WavFormat::F32,
        WavFormat::F64,
    ];
    for (fi, fmt) in formats.into_iter().enumerate() {
        for ch in 1..=6u16 {
            let frames = 37usize;
            let raw: Vec<u8> = (0..frames * usize::from(ch) * fmt.bytes())
                .map(|i| (i.wrapping_mul(2654435761) >> 7) as u8)
                .collect();
            let masks: Vec<Option<u32>> = if ch == 4 {
                vec![None, Some(0x0F)]
            } else {
                vec![None]
            };
            for mask in masks {
                let mut w = match mask {
                    None => WavWriter::new(Cursor::new(Vec::new()), fmt, ch, 176_400).unwrap(),
                    Some(m) => {
                        WavWriter::with_channel_mask(Cursor::new(Vec::new()), fmt, ch, 176_400, m)
                            .unwrap()
                    }
                };
                w.write_raw(&raw).unwrap();
                w.finish().unwrap();
                let bytes = w.into_inner().into_inner();
                let name = format!(
                    "wav-f{fi}-{ch}ch-{}",
                    mask.map_or("def".to_string(), |m| format!("{m:x}"))
                );
                if matches!(fmt, WavFormat::I16 | WavFormat::I24 | WavFormat::F32) || ch == 2 {
                    add(
                        format!("{name}-read"),
                        read_pcm(WavReader::new(Cursor::new(bytes.clone())).unwrap()),
                    );
                }
                add(name, hex(&bytes));
            }
        }
    }
    // An odd data length is padded.
    let mut w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I24, 1, 88_200).unwrap();
    w.write_raw(&[1, 2, 3]).unwrap();
    w.finish().unwrap();
    add("wav-odd".into(), hex(&w.into_inner().into_inner()));

    // Channel tables.
    let mut t = String::new();
    for c in 0..=7u16 {
        t += &format!(
            "{c}:{:#x}:{};",
            wav::channel_mask(c),
            dsf::default_channel_type(c)
        );
    }
    for ty in 0..=8u32 {
        for c in 1..=6u16 {
            t += &format!("{ty}/{c}:{:?};", dsf::channel_mask_for_type(ty, c));
        }
    }
    for m in [0u32, 1, 3, 4, 7, 0xF, 0x33, 0x37, 0x3F, 0x63F, 0x30] {
        for c in 1..=6u16 {
            t += &format!("{m:x}/{c}:{};", dsf::channel_type_for_mask(m, c));
        }
    }
    add("channel-tables".into(), hex(t.as_bytes()));

    // Whole-file conversions: DSF input to WAV, fast, precise and pysacd.
    let dir = std::env::temp_dir().join(format!("dsd2pcm-baseline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for ch in [1usize, 2, 6] {
        let m = material(ch, 3 * FRAME, 0xC0DE ^ ch as u64);
        let inp = dir.join(format!("in{ch}.dsf"));
        std::fs::write(&inp, dsf_bytes(&m, None, (3 * FRAME * 8) as u64)).unwrap();
        for (name, rate, cutoff, filter) in [
            ("fast-88", PcmRate::Hz88200, Cutoff::Standard, Filter::Fast),
            ("fast-176-low", PcmRate::Hz176400, Cutoff::Low, Filter::Fast),
            (
                "fast-352-wide",
                PcmRate::Hz352800,
                Cutoff::Wide,
                Filter::Fast,
            ),
            (
                "precise-176",
                PcmRate::Hz176400,
                Cutoff::Standard,
                Filter::Precise,
            ),
            (
                "pysacd-88",
                PcmRate::Hz88200,
                Cutoff::Standard,
                Filter::Pysacd,
            ),
        ] {
            let out = dir.join("out.wav");
            let mut o = PcmOptions::new(rate);
            o.cutoff = cutoff;
            o.filter = filter;
            convert_file(&inp, &out, &o).unwrap();
            add(
                format!("convert-{ch}ch-{name}"),
                hex(&std::fs::read(&out).unwrap()),
            );
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    v
}

/// Name and SHA-256, computed on 0.2.1.
const GOLDEN: &[(&str, &str)] = &[
    (
        "dsf-write-1ch",
        "bceea20ee7799ab49fc55ce95800c18c6950452d5f6687d71a39372badd135c2",
    ),
    (
        "dsf-read-1ch",
        "d0c51057b6d38470b3a1415726ee2c6bfa2b63cd530bd650d9bedf09c689ec14",
    ),
    (
        "dff-write-1ch",
        "eafe0e1c05dac3e8df496300f3a59fcd734062ddfbccc9f95088cefdd5a0500f",
    ),
    (
        "dff-read-1ch",
        "812504eb9ff4d3b0779d00dd358b21c8eddff2bce02e5ce6646705ca158da431",
    ),
    (
        "dsf-write-2ch",
        "32d7dbe730845ebc469611e31e723f90407815b1782009e0b1a13e0b7e6e9601",
    ),
    (
        "dsf-read-2ch",
        "fafc28be1c536527c25da6d21c5a337e41c4f0de7f30734fa72b27a55375c585",
    ),
    (
        "dff-write-2ch",
        "ba12fd67c0edd9ba52c60e7bfdcb94aa62b2588d19915570ead1dc5a8ce805cf",
    ),
    (
        "dff-read-2ch",
        "670bcc77962d621ac9b3073d8ec107335bbbe10c83f59dbee3b8ac2502fbf0ad",
    ),
    (
        "dsf-write-3ch",
        "8bccbe54c557e9a37c42f8b262458a6b42c7079c8d9828bb93b3eded7ef09a62",
    ),
    (
        "dsf-read-3ch",
        "40fd6c25584869d55210668148703f79d95eb99642ca218d45b2660dacb2974f",
    ),
    (
        "dff-write-3ch",
        "e13173099cbb89cc8589171478b5fa6f9f4a21574cb112c1b46ea2ba7b0b33af",
    ),
    (
        "dff-read-3ch",
        "ed167c7418e3a7dfc2fae8e0eec51c44351e68c108ffbfa30fcd51cbd30a380c",
    ),
    (
        "dsf-write-4ch",
        "d43cc7a9115f14c72ae0278b7274b3dc9e9fcf0741457db564a5a5101bf21fc2",
    ),
    (
        "dsf-read-4ch",
        "f96dc7b6d6cd9051409b0f9e0a903d3de9209a75ef38df99f3c2b8287796eb13",
    ),
    (
        "dff-write-4ch",
        "850a8b1173db7015ba3a237cad78d9a9ef2cbda4331e84e23fa06be08a78cbae",
    ),
    (
        "dff-read-4ch",
        "79bee8b6d6d4aadc146bde13990c4be78fe8d81e35d687c2bee04ccca25703d8",
    ),
    (
        "dsf-write-5ch",
        "90c71d669c245ac99cdca82eefad2d68030c765d9223a6fe5bb9cfbe75a2b094",
    ),
    (
        "dsf-read-5ch",
        "1d57040e794b88d481d4ea3a1825baea1cb7e032dba585e45c25503f7e25e320",
    ),
    (
        "dff-write-5ch",
        "0cee431fa8c6cd7c4dc1013d7d37dd60c7a4ad42cb84d3eae259efb25ddac9a2",
    ),
    (
        "dff-read-5ch",
        "be344cccc9e6de1a92bf54617c95200a61f042e1c534f5e3d33505a5a4f6a1e2",
    ),
    (
        "dsf-write-6ch",
        "cd9db957815ad63a4698e983f0aa4b97096e7de72e8cbc9883228d0fb2a4e614",
    ),
    (
        "dsf-read-6ch",
        "ccc5d34083bc23ad5bd4fa2449d530d3dcdfe5c7f05e8758dd2ae29d0f2bed69",
    ),
    (
        "dff-write-6ch",
        "1d1ec35ffb64dad217d30bf78dd0aee7e7f4c682db6aab0bd81a8092c7ac32bd",
    ),
    (
        "dff-read-6ch",
        "418dd80096d12848e4305b76be0a708317ede4e657c7f8e70dba8707c851d774",
    ),
    (
        "dsf-write-type1",
        "9f3cd31470fc055d0881f40ecb868f33f6af3cd2d358e15e6f4a6767459d4737",
    ),
    (
        "dsf-read-type1",
        "05eae4112fce88a09bf237b6e5a98d74011abe273d2cf24be823d41735a1dc52",
    ),
    (
        "dsf-write-type2",
        "5e5b8d6a392af4577dc550d9e1c013e4f63b827f6a7243b6cc70aa335acc16bc",
    ),
    (
        "dsf-read-type2",
        "a527a4f7858742d94b704091464133fabdbad62df47b73ac7dd14982ca9d780e",
    ),
    (
        "dsf-write-type3",
        "5a741294572eb70923ca371d1cf500b4c8a87ae547034af28d78991667632eb3",
    ),
    (
        "dsf-read-type3",
        "f91033acb2f93eba14a41d923f6baed99dcecd75d23f8e8bda493259ad991325",
    ),
    (
        "dsf-write-type4",
        "e8696c9caa127dd81350259459de7edd126a97162702e7cab4570ebc3132b853",
    ),
    (
        "dsf-read-type4",
        "28d089baaf963efb30d5d8f9d3f7b3de26e8b4ab65f30a66e482c9e8c262d941",
    ),
    (
        "dsf-write-type5",
        "88b21c009be6a195e376c59f73108127e5e3bea47f65522a9bf8ad2c3eb34467",
    ),
    (
        "dsf-read-type5",
        "67216427b4b1d070171cdd60316c4c31df7b3dd3ac8a5616f3bf5539923a5bc5",
    ),
    (
        "dsf-write-type6",
        "6befe17df54f5968a0c42c8a0a0816ab9ecd90b932d7056abc6d8da85677756a",
    ),
    (
        "dsf-read-type6",
        "1d9b438afd6e524f881a86c639c55386a8e52f08d52c2faa9a2696749a78cebd",
    ),
    (
        "dsf-write-type7",
        "127e9f82b830b760eefcc59c8ed8b53c004f4dfd7ca52b8559259904f02653bb",
    ),
    (
        "dsf-read-type7",
        "66422c1737daf62ef7169abbf2de44dc7c8efb1e1fd508ec680703acafc6bb26",
    ),
    (
        "wav-f0-1ch-def-read",
        "b3e1d8efaf6ad1522d9301cdd37377e14cfdf292932b7a9854c57f1a881e5241",
    ),
    (
        "wav-f0-1ch-def",
        "e2496e24c381da28111ef61091802dc3f7c5ed9ab3f08ccdf5d1fdbcfd1257c3",
    ),
    (
        "wav-f0-2ch-def-read",
        "b82a21e09c9a6300c785d42e73d9faf762c81ac94b4b27ecdbd3d687e036a5c4",
    ),
    (
        "wav-f0-2ch-def",
        "1f9fb005b4f669d4bc166ac3a7f094f45372329e8d309435e6d84f5b8091229b",
    ),
    (
        "wav-f0-3ch-def-read",
        "4ee5f2f4484a2c8194945bcc62c45a897e7f93ff90078905677caeda90c66b10",
    ),
    (
        "wav-f0-3ch-def",
        "07afb4a5f339ef048ee24f04cafafc84dda2e615888190e3e003fa30b9d13543",
    ),
    (
        "wav-f0-4ch-def-read",
        "a65e991863c34b67712c06ff7c54a643d5fc6f6eece48bc7db736dbf934d0bed",
    ),
    (
        "wav-f0-4ch-def",
        "e7f60b4241c6fbf71f85c5da0da88793836c14d5fd4369fc0ebc59e006f9925c",
    ),
    (
        "wav-f0-4ch-f-read",
        "689c098f214410ea10ed7334f592ea7fec386fe7241c5e2d7f97e084b4b2a41c",
    ),
    (
        "wav-f0-4ch-f",
        "8b65c0736a2924d270d61aa865981861fe775c982ac628338edbb754d6f813f5",
    ),
    (
        "wav-f0-5ch-def-read",
        "09a9316f9a1d2086c18afe51d1cfc95cebc0f9b73972dff35da2c40047279839",
    ),
    (
        "wav-f0-5ch-def",
        "84e05073364a1985e6197ebf4021942e877f50d3207f8af2a7a01ad4d39475fa",
    ),
    (
        "wav-f0-6ch-def-read",
        "32876d675b71ca1978bfe26c0c7c10f6dfb7f64105b8c65ffc3b1ed9a77f013a",
    ),
    (
        "wav-f0-6ch-def",
        "1a791f2cf2774b1416d2a3d609f9fdfbf2fa08e3fa84db93701174d70d7f3668",
    ),
    (
        "wav-f1-1ch-def-read",
        "562539dd9bd9a2830ebff837a7690d04365cb71810ffcdf96f8a653d0a57088a",
    ),
    (
        "wav-f1-1ch-def",
        "7ad5dfe6140994b8239ab1a35da5d4b5c4fe4423cc7e4322a6b54cd83c40956e",
    ),
    (
        "wav-f1-2ch-def-read",
        "9ee39b1e5132f4d584fae1984e669276d4fde285ae84f5450c14dddb3cb1cda6",
    ),
    (
        "wav-f1-2ch-def",
        "19307525ef5c6f2832f070432d0b7d334089dee02632d835340f7ce49fa92901",
    ),
    (
        "wav-f1-3ch-def-read",
        "571ecbd1afac888fce498c5bb68319c7ded07059541f278e2ba6be7c615a5fd9",
    ),
    (
        "wav-f1-3ch-def",
        "02cfdb7a06daf27b32e1454669ea949ada8ed99271d81211294188dcb245163c",
    ),
    (
        "wav-f1-4ch-def-read",
        "358a91fd4e4d66643c56aed35812f29e49c432b1e2900cde5a6a44a9345efc7e",
    ),
    (
        "wav-f1-4ch-def",
        "5f7032d45f576eac4942946b46294447be3fedcd696f94d342b2b47616aa6f2d",
    ),
    (
        "wav-f1-4ch-f-read",
        "663eb87b4fa5252b76030b5834683d0ae15d0e3d0c347d54bab362dd33278a36",
    ),
    (
        "wav-f1-4ch-f",
        "e84165fa6c283ae28b05fb7c79b8aecf6f3489164ea144403a2ac9a215bab13b",
    ),
    (
        "wav-f1-5ch-def-read",
        "798c7b218ff26de5dae8214fcbc620b27f3717a74452e28e0d824d73e6182c26",
    ),
    (
        "wav-f1-5ch-def",
        "45f072647b50db4f44f1b85dc7b9dcd2a47662c216524d99b63a5094c4cfa270",
    ),
    (
        "wav-f1-6ch-def-read",
        "eda1835d4ef4282919c7e4211c85b05a381aeac26a39321c35f88891383d0380",
    ),
    (
        "wav-f1-6ch-def",
        "c957b0be1eabb79d97d24ce81500114c14a93293a51b39b523e035817d922e2e",
    ),
    (
        "wav-f2-1ch-def",
        "715b5cbbc2e1e67075615f5c1090afd2fa1a3af51a05527c110701da6579d6c3",
    ),
    (
        "wav-f2-2ch-def-read",
        "46e9d7b6affb449df998337cdcce418ae68d17587aaa68771d54cfbc9b4e85d2",
    ),
    (
        "wav-f2-2ch-def",
        "f7de5b9e89d6f74269d46eaf2af4115e1f3a08afba09f7ebdda7bc385b660579",
    ),
    (
        "wav-f2-3ch-def",
        "1a333d0adc61874c1e78157ece5bcf3e2dece790484e45fdd37690a43955203e",
    ),
    (
        "wav-f2-4ch-def",
        "978a83e65110c82e8ef8540b6731bb1982fe49cf22a4b7f497fbc8ce383712cb",
    ),
    (
        "wav-f2-4ch-f",
        "ceaecf12123cc4762aa70e5e189b1e2a7d4d32033b2009ae47ed08d5065dcb28",
    ),
    (
        "wav-f2-5ch-def",
        "26ed0e9f8d3a49f44fcbf6d2dde78607b3917362404576d90df541d5808a1167",
    ),
    (
        "wav-f2-6ch-def",
        "bd92a14ec73192d33682b11fbaac25243b5dc29b432065c819ed1aca58663a89",
    ),
    (
        "wav-f3-1ch-def-read",
        "37faaef9e55ca1d749aad050c0ee781bcf831c2c94ec4aa4b5ed1f0906f2aacf",
    ),
    (
        "wav-f3-1ch-def",
        "60b7c75849acbcfea9f89e7e990a46190bf93173caac7f379b629c5f48b79b06",
    ),
    (
        "wav-f3-2ch-def-read",
        "d927de775488eea90951f9d0a9dd72d32cf1dc113c8921b8dde0d8d5199c7377",
    ),
    (
        "wav-f3-2ch-def",
        "c0aa1223d5775d50c0f7386205c289818ec25c441c9c562ef6386f59f2d1fd5c",
    ),
    (
        "wav-f3-3ch-def-read",
        "98a857a82e712f576e5bca1f741e8b964ad55e6125bccc71149f0bfa67e3a5a3",
    ),
    (
        "wav-f3-3ch-def",
        "85a08fa98f5e285860dc962571c7ba66220fa9a2780b2003719586bf4df176ef",
    ),
    (
        "wav-f3-4ch-def-read",
        "1c85b702c93b8aa9e92e8ae8f89645662b1bfee7d2f420dccf56d28719ff196b",
    ),
    (
        "wav-f3-4ch-def",
        "627733f0affd1c6ade7f74219661ae3bdb99e7909b74ecbad2e4b208cbbe5a16",
    ),
    (
        "wav-f3-4ch-f-read",
        "a77acf0238e5f7fb780a3ab23626adce601449346dfd48ff591d56267712b256",
    ),
    (
        "wav-f3-4ch-f",
        "17010d5c8fff0b5ff73c8de9ac171953f9d6ba4d618544c7e28003f5c4734b7a",
    ),
    (
        "wav-f3-5ch-def-read",
        "052e0dd575a280ff71b9c722c8da9b055062ac7ad71c98fa60464f302df04f30",
    ),
    (
        "wav-f3-5ch-def",
        "35325d463c710e939b27d1300d0db8b88398c24d637db0f951bc23169b7b323d",
    ),
    (
        "wav-f3-6ch-def-read",
        "24183ccf2f70602cfd7f1de318c3c251fcf5740f81d2fa7c77967ad1350e88ab",
    ),
    (
        "wav-f3-6ch-def",
        "a27fa433f2c61e36df448022554a85981f8e130fc4fbf6aa48c6c8738fe1d40f",
    ),
    (
        "wav-f4-1ch-def",
        "7cd9b39f6a07e3f6ec1de040983c810a831759f1540ec50da73bc1ca2a01cc2b",
    ),
    (
        "wav-f4-2ch-def-read",
        "f52e1eb41dbe24d0e41aa85f9a13a63929833a6cbf508daaf4ff0f0fcd02ee03",
    ),
    (
        "wav-f4-2ch-def",
        "961dbfe4e93ffc2113a835047d50b7e7f32e4cbb4f44bd7fa8c3082fc5899b1f",
    ),
    (
        "wav-f4-3ch-def",
        "b5120b93147b23a8b39f787c79f97384198f9d09f2d158f5d79654e01a569ab5",
    ),
    (
        "wav-f4-4ch-def",
        "e2030bdf93f6b33a0b1b932a59d00de89b4d626fbe6c75ffca0b5bd0b8c06760",
    ),
    (
        "wav-f4-4ch-f",
        "ddb73834491ff0bb738da8488cbb3c159b4af351efc1f746eaac2a0ba02acbd8",
    ),
    (
        "wav-f4-5ch-def",
        "3052326814199cff5ed90c78efd6b28736a2c9b1f5b42ad12e9fc5814965dbd0",
    ),
    (
        "wav-f4-6ch-def",
        "c1ce33361f270fbb4c88d063be0df2c44b65204110b00654c29f15499d7da6a8",
    ),
    (
        "wav-odd",
        "f6a89a8bfad6ed2012d0588bd7e42c5b8e4ffe139335a636f47a9c61bdd98ba9",
    ),
    (
        "channel-tables",
        "b530209364482be6f53389b953a83275daff80bccb5adb9e90508688bde012bb",
    ),
    (
        "convert-1ch-fast-88",
        "5d124945ed1015c8f457e1b65059bbc67f88755c80fff2f323ae22e0079ddef4",
    ),
    (
        "convert-1ch-fast-176-low",
        "eb3769f294bcc649e2c001583297615849f577c9f400bc46b4d062d2916ac236",
    ),
    (
        "convert-1ch-fast-352-wide",
        "e65d45fbd756a836904cfaf76e31ddf1344e539059d78940d7c378995c455ccd",
    ),
    (
        "convert-1ch-precise-176",
        "16d2cb53355d570d5380fe175a5086f60f702d44799e10de6628f98b6978f039",
    ),
    (
        "convert-1ch-pysacd-88",
        "f040a55d7f4f9e942db7acbb6226f3ec97a56660a2e72693fc4e3f73221ac867",
    ),
    (
        "convert-2ch-fast-88",
        "9645e55faaf99b134cc6c4b94cde06e79af40ff5bac1303823e8014907c7b8ef",
    ),
    (
        "convert-2ch-fast-176-low",
        "32d8d137751ce5c6054836215ed6ad0e55312fcc2db2e653041086fc01870cbe",
    ),
    (
        "convert-2ch-fast-352-wide",
        "f4dbcc5489fc9c7fba166b8bda475dbb6e838cb5b408bf7f321633cf038147b5",
    ),
    (
        "convert-2ch-precise-176",
        "348122d801658682b9dcc006ab96adcd38800daac0a35525cf2705c1f2e5082a",
    ),
    (
        "convert-2ch-pysacd-88",
        "1b37325015d5d73dc992e45c86d917c67f34db04d622331f8b5683ff9fdfcc1a",
    ),
    (
        "convert-6ch-fast-88",
        "1fb21648149cd2b67a5d6ec38c3c5bbf4042d4aec2d18feeb095409f6b106328",
    ),
    (
        "convert-6ch-fast-176-low",
        "97ba5b720fd7ed71fa3d96ceba11d0bcef1e639a8bf55fbba60b5bb8a8130318",
    ),
    (
        "convert-6ch-fast-352-wide",
        "6af30228471d0bbd277d77a22e7302770e2f46266e3b2f1413a44fc17846683a",
    ),
    (
        "convert-6ch-precise-176",
        "977810d6fade50cda75bf1cc0dc9ac63fe07b012ec24d3593ea018dcff468ba2",
    ),
    (
        "convert-6ch-pysacd-88",
        "312cfe1ed29d355a4be91fc5ce32a4bbbbe6cfc0c322ff669cae034d10554763",
    ),
];

#[test]
fn output_equals_the_published_release() {
    let got = all();
    for (n, h) in &got {
        eprintln!("    (\"{n}\", \"{h}\"),");
    }
    assert_eq!(got.len(), GOLDEN.len(), "baseline entries");
    for ((n, h), (gn, gh)) in got.iter().zip(GOLDEN) {
        assert_eq!(n, gn);
        assert_eq!(h, gh, "{n} differs from dsd2pcm 0.2.1");
    }
}
