#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Read the same DSF and DFF files with dsd2pcm and with ffmpeg, and compare what they see.

    python3 -I tools/differential/readers.py --ours target/debug/examples/dsd_dump --ffmpeg FFMPEG
    ... --plant bit|rate|samples|channels    give ffmpeg a file with one difference: must exit 1

Compared: the DSD rate, the channel count, the sample count and every DSD byte. Good files are
also compared with what they were generated from. Damaged files (every cut through the headers,
cuts in the audio, every header byte changed in turn) must be refused by both or read the same
by both, except for the disagreements listed in ACCEPTED.

Exit status: 0 no difference, 1 a difference, 2 the comparison could not run. Standard library only.
README.md in this directory explains the rules and the limits.
"""

import argparse
import collections
import concurrent.futures
import dataclasses
import hashlib
import os
import random
import re
import struct
import subprocess
import sys
import tempfile

FFMPEG_VERSION = "ffmpeg version 7.0.2-static "
FFMPEG_SHA256 = "e7e7fb30477f717e6f55f9180a70386c62677ef8a4d4d1a5d948f4098aa3eb99"
TIMEOUT = 60
BLOCK = 4096  # bytes per channel and block, the only size the DSF specification allows
IDLE = 0x69
DSD64 = 2_822_400
REVERSE = bytes(int(f"{i:08b}"[::-1], 2) for i in range(256))
DSF_TYPE = {1: 1, 2: 2, 3: 3, 4: 4, 5: 6, 6: 7}
DFF_IDS = {
    1: b"C   ",
    2: b"SLFTSRGT",
    3: b"MLFTMRGTC   ",
    4: b"MLFTMRGTLS  RS  ",
    5: b"MLFTMRGTC   LS  RS  ",
    6: b"MLFTMRGTC   LFE LS  RS  ",
}
# ffmpeg prints a layout name; only the number of channels is compared.
LAYOUT = {"mono": 1, "stereo": 2, "2.1": 3, "3.0": 3, "quad": 4, "4.0": 4, "5.0": 5, "5.0(side)": 5, "5.1": 6, "5.1(side)": 6}


class CannotRun(Exception):
    """The comparison itself failed: never a pass and never a finding."""


@dataclasses.dataclass
class Seen:
    """What a reader made of a file; `refused` is its reason when it did not read it."""

    refused: str = ""
    rate: int = 0
    channels: int = 0
    samples: int = 0
    data: tuple = ()  # one bytes object per channel, the earliest sample in the MSB


# ---- the files -------------------------------------------------------------------------------


@dataclasses.dataclass
class Spec:
    kind: str
    channels: int
    rate: int
    samples: int
    bits: int = 1  # DSF: 1 is least significant bit first, 8 most significant bit first
    tag: bytes = b""

    def name(self):
        return f"{self.kind} {self.channels}ch {self.rate} Hz {self.samples} samples" + (
            " MSB first" if self.bits == 8 else "") + (" with a tag" if self.tag else "")

    def audio(self):
        """One bytes object per channel, the earliest sample in the MSB."""
        r = random.Random(self.channels * 1_000_003 + self.samples)
        return [r.randbytes(-(-self.samples // 8)) for _ in range(self.channels)]


def dsf_bytes(s, audio):
    groups = -(-len(audio[0]) // BLOCK)
    stored = [(a.translate(REVERSE) if s.bits == 1 else a).ljust(groups * BLOCK, b"\0") for a in audio]
    data = b"".join(c[g * BLOCK:(g + 1) * BLOCK] for g in range(groups) for c in stored)
    end = 28 + 52 + 12 + len(data)
    return b"".join([
        struct.pack("<4sQQQ", b"DSD ", 28, end + len(s.tag), end if s.tag else 0),
        struct.pack("<4sQIIIIIIQII", b"fmt ", 52, 1, 0, DSF_TYPE[s.channels], s.channels, s.rate, s.bits, s.samples, BLOCK, 0),
        struct.pack("<4sQ", b"data", 12 + len(data)), data, s.tag])


def chunk(name, body):
    return name + struct.pack(">Q", len(body)) + body + b"\0" * (len(body) & 1)


def dff_bytes(s, audio):
    prop = b"SND " + chunk(b"FS  ", struct.pack(">I", s.rate))
    prop += chunk(b"CHNL", struct.pack(">H", s.channels) + DFF_IDS[s.channels])
    prop += chunk(b"CMPR", b"DSD \x0enot compressed\0")
    data = bytes(b for turn in zip(*audio) for b in turn)
    return chunk(b"FRM8", b"DSD " + chunk(b"FVER", b"\1\5\0\0") + chunk(b"PROP", prop) + chunk(b"DSD ", data))


def build(s, audio=None):
    return (dsf_bytes if s.kind == "dsf" else dff_bytes)(s, audio or s.audio())


def good_specs():
    group = BLOCK * 8
    for kind in ("dsf", "dff"):
        for ch in range(1, 7):
            yield Spec(kind, ch, DSD64, group * 3)
        for base in (44_100, 48_000):
            for mult in (64, 128, 256, 512, 1024):
                yield Spec(kind, 2, base * mult, group * 2)
        # The end of the audio inside a block, on its edge, and one byte to each side of it.
        for samples in (8, group - 8, group, group + 8, group * 2 + 808):
            yield Spec(kind, 2, DSD64, samples)
            yield Spec(kind, 5, DSD64, samples)
    for samples in (group - 1, group + 13, group * 2 + 805):  # the end inside a byte: DSF only
        yield Spec("dsf", 2, DSD64, samples)
        yield Spec("dsf", 6, DSD64, samples)
    yield Spec("dsf", 2, DSD64, group * 2, bits=8)
    yield Spec("dsf", 2, DSD64, group + 808, tag=b"ID3\x04\0\0\0\0\0\x0a" + b"\0" * 10)


def damaged_files():
    """(name, bytes) of damaged copies of one small file of each kind."""
    for kind in ("dsf", "dff"):
        spec = Spec(kind, 2, DSD64, BLOCK * 8 + 808)
        whole = build(spec)
        header = 92 if kind == "dsf" else whole.index(b"DSD ", 16 + 12 + 4 + 12 + 60) + 12
        for n in range(header + 1):
            yield f"{kind} cut to {n} bytes", whole[:n]
        for n in (1, 2, 100, 201, 202, BLOCK - 1, BLOCK, BLOCK + 1, 2 * BLOCK - 1, 2 * BLOCK, 2 * BLOCK + 1):
            yield f"{kind} cut by {n} bytes", whole[:-n]
        for at in range(header):
            for name, flip in (("low bit", 1), ("high bit", 0x80), ("inverted", 0xFF)):
                yield f"{kind} byte {at} {name}", whole[:at] + bytes([whole[at] ^ flip]) + whole[at + 1:]


# ---- the readers -----------------------------------------------------------------------------


def run(cmd):
    try:
        return subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, timeout=TIMEOUT, check=False)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise CannotRun(f"{cmd[0]}: {e}") from e


def read_ours(tool, path, mode="strict"):
    p = run([tool, mode, path])
    if p.returncode == 1:
        return Seen(refused=p.stderr.decode(errors="replace").strip() or "no reason given")
    if p.returncode != 0:  # a panic is 101, a signal is negative
        raise CannotRun(f"dsd_dump {mode} ended with status {p.returncode}: {p.stderr.decode(errors='replace')[-500:]}")
    head, _, body = p.stdout.partition(b"\n")
    rate, channels, samples = map(int, head.split())
    size = -(-samples // 8)
    if len(body) != size * channels:
        raise CannotRun(f"dsd_dump wrote {len(body)} bytes for {channels} channels of {samples} samples")
    return Seen("", rate, channels, samples, tuple(body[c * size:(c + 1) * size] for c in range(channels)))


def read_ffmpeg(tool, path):
    """The stream as ffmpeg's demuxer delivers it: packets copied, nothing decoded."""
    raw = path + ".raw"
    p = run([tool, "-hide_banner", "-nostdin", "-i", path,
             "-map", "0:a:0", "-c", "copy", "-f", "data", "-y", raw, "-map", "0:a:0", "-c", "copy", "-f", "framecrc", "-"])
    text = p.stderr.decode(errors="replace")
    if p.returncode < 0:
        raise CannotRun(f"ffmpeg ended on signal {-p.returncode}: {text[-500:]}")
    if p.returncode != 0:
        return Seen(refused=text.strip().splitlines()[-1] if text.strip() else "no reason given")
    out = p.stdout.decode()
    sizes = [int(line.split(",")[4]) for line in out.splitlines() if line and not line.startswith("#")]
    with open(raw, "rb") as f:
        body = f.read()
    if sum(sizes) != len(body):
        raise CannotRun(f"ffmpeg wrote {len(body)} bytes in packets of {sum(sizes)}")
    if not body:
        return Seen(refused="no audio")
    stream = re.search(r"Stream #0:0.*?: Audio: (dsd_[lm]sbf(?:_planar)?)\b[^,]*, (\d+) Hz, ([^,]+), ", text)
    if not stream:
        raise CannotRun(f"no DSD stream line in ffmpeg's output: {text[-500:]}")
    codec, byte_rate, layout = stream.group(1), int(stream.group(2)), stream.group(3)
    many = re.fullmatch(r"(\d+) channels.*", layout)
    ch = int(many.group(1)) if many else LAYOUT.get(layout)
    if ch is None:
        raise CannotRun(f"ffmpeg layout {layout!r} is not in LAYOUT")
    parts, at = [[] for _ in range(ch)], 0
    for size in sizes:
        packet, at = body[at:at + size], at + size
        per = size // ch  # a packet cut inside a turn of the channels: the odd bytes belong to no whole turn
        for c in range(ch):
            parts[c].append(packet[c * per:(c + 1) * per] if codec.endswith("_planar") else packet[c:per * ch:ch])
    data = [b"".join(x) for x in parts]
    if "_lsbf" in codec:
        data = [d.translate(REVERSE) for d in data]
    return Seen("", byte_rate * 8, ch, len(data[0]) * 8, tuple(data))


# ---- the rules -------------------------------------------------------------------------------


def differences(ours, ref, whole=True):
    """What differs between two readings. ffmpeg counts whole bytes, so the sample counts are
    compared in bytes and the last, partly used byte of a DSF file is left to `against_truth`.
    whole=False: `ours` may end early, by less than one block group (salvage mode's rule)."""
    out = [f"{f} {getattr(ours, f)} against {getattr(ref, f)}" for f in ("rate", "channels") if getattr(ours, f) != getattr(ref, f)]
    n, m = ours.samples // 8, ref.samples // 8
    if n != m and (whole or not 0 <= m - n < BLOCK):
        out.append(f"{n} whole bytes per channel against {m}")
    for c, (a, b) in enumerate(zip(ours.data, ref.data)):
        k = min(n, m)
        if a[:k] != b[:k]:
            at = next(i for i in range(k) if a[i] != b[i])
            out.append(f"channel {c} differs from byte {at}: {a[at]:#04x} against {b[at]:#04x}")
            break
    return out


def against_truth(spec, ours):
    """A good file must give exactly what it was made from, padding bits as the idle pattern."""
    audio = [bytearray(a) for a in spec.audio()]
    pad = -spec.samples % 8
    if pad:
        mask = (1 << pad) - 1
        for a in audio:
            a[-1] = a[-1] & ~mask | IDLE & mask
    want = Seen("", spec.rate, spec.channels, spec.samples, tuple(map(bytes, audio)))
    return [] if ours == want else ["dsd2pcm does not give what the file was made from"]


TRUNCATED = re.compile(r"runs past the end of the file|exceeds the audio data present")
RATE = r"only dsd2pcm refuses: .*DSD sample rate \d+ Hz is not DSD64\.\.DSD1024"

#: The accepted disagreements on damaged files: file (whole name), finding, reason. A finding with no
#: entry is a difference, and so is an entry that no file shows any more.
ACCEPTED = [
    (r"dsf byte (56|57|58|59) .*", RATE,
     "`fmt ` sample rate: dsd2pcm takes only the DSD rates of the 44.1 and 48 kHz families; ffmpeg takes any number"),
    (r"dff byte (60|61|62|63) .*", RATE,
     "`FS  ` sample rate: the same rule"),
    (r"dsf byte 48 .*", r"only dsd2pcm reads it: .*",
     "`fmt ` channel type that does not fit the channel count: dsd2pcm reads the audio and reports no speaker layout; ffmpeg refuses the file"),
    (r"dsf byte 65 .*", r"\d+ whole bytes per channel against 4096",
     "`fmt ` sample count lowered so far that a block group is left over: dsd2pcm stops at the count; ffmpeg gives the rest of the block too"),
    (r"dsf byte 7[23] .*", r"4197 whole bytes per channel against 8192",
     "`fmt ` block size changed: dsd2pcm stops at the sample count; ffmpeg reads to the end of the data"),
    (r"dsf byte 7[34] .*", r"salvage refuses it: .*holds no complete block of audio",
     "`fmt ` block size larger than the audio: dsd2pcm's salvage mode needs one whole block group; ffmpeg reads the part of one"),
    (r"dsf byte 7[45] .*", r"only dsd2pcm refuses: .*DSF block size \d+ is invalid",
     "`fmt ` block size over 1 MiB: dsd2pcm refuses it, to bound its memory"),
    (r"dff byte 1[6-9] .*", r"only dsd2pcm reads it: .*",
     "`FVER` chunk gone (its name is damaged): dsd2pcm skips the unknown chunk and reads the intact audio; ffmpeg refuses the file"),
    (r"dff byte 28 .*", r"only dsd2pcm refuses: .*DSDIFF version \d+\.\d+",
     "`FVER` major version other than 1: dsd2pcm refuses an unknown format version; ffmpeg reads it"),
    (r"dff byte 6[4-7] .*", r"only dsd2pcm refuses: .*'DSD ' chunk before the sample rate and channels",
     "`CHNL` chunk gone: dsd2pcm refuses a file that does not say how many channels it has; ffmpeg reads it"),
    (r"dff byte 9[0-7] .*", r"only dsd2pcm refuses: .*property chunk runs past its 'PROP' chunk",
     "`CMPR` chunk longer than the `PROP` chunk around it: dsd2pcm refuses the contradiction; ffmpeg reads the file"),
]


def judge_damaged(ours, ref, salvage):
    """(class, findings) of a damaged file. `salvage` reads the file in salvage mode."""
    if ours.refused and ref.refused:
        return "both refuse", []
    if ref.refused:
        return "only dsd2pcm reads", [f"only dsd2pcm reads it: {ref.refused}"]
    if not ours.refused:
        return "both read", differences(ours, ref)
    if TRUNCATED.search(ours.refused):
        s = salvage()
        if s.refused:
            # Salvage mode needs one whole block group (DSF) or turn of the channels (DFF).
            short = ref.samples // 8 < BLOCK
            return "cut, too short to salvage", [] if short else [f"salvage refuses it: {s.refused}"]
        return "cut, salvage compared", differences(s, ref, whole=False)
    return "only ffmpeg reads", [f"only dsd2pcm refuses: {ours.refused}"]


def accept(results):
    """Splits the findings into (accepted per entry, the rest); an entry never used is a finding."""
    used, rest = [0] * len(ACCEPTED), []
    for name, _, found in results:
        for f in found:
            hit = [i for i, (file, finding, _) in enumerate(ACCEPTED) if re.fullmatch(file, name) and re.fullmatch(finding, f, re.DOTALL)]
            if hit:
                used[hit[0]] += 1
            else:
                rest.append((name, f))
    rest += [(file, "this accepted disagreement no longer occurs: remove it") for n, (file, _, _) in zip(used, ACCEPTED) if n == 0]
    return used, rest


def planted(spec, what):
    """The file ffmpeg gets instead: one thing changed."""
    if what == "bit":
        audio = [bytearray(x) for x in spec.audio()]
        audio[-1][0] ^= 0x10
        return build(spec, audio)
    if what == "rate":
        return build(dataclasses.replace(spec, rate=spec.rate // 2 if spec.rate > 6_000_000 else spec.rate * 2))
    if what == "samples":
        return build(dataclasses.replace(spec, samples=spec.samples + 8))
    return build(dataclasses.replace(spec, channels=spec.channels % 6 + 1))


def check_ffmpeg(tool):
    try:
        with open(tool, "rb") as f:
            digest = hashlib.sha256(f.read()).hexdigest()
    except OSError as e:
        raise CannotRun(f"no reference reader: {e}") from e
    if digest != FFMPEG_SHA256:
        raise CannotRun(f"{tool} is not the pinned ffmpeg (SHA-256 {digest})")
    version = run([tool, "-version"]).stdout.decode().splitlines()[0]
    if not version.startswith(FFMPEG_VERSION):
        raise CannotRun(f"unexpected {version!r}")
    return version


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--ours", required=True, help="the built example dsd_dump")
    ap.add_argument("--ffmpeg", required=True, help="the pinned ffmpeg program")
    ap.add_argument("--plant", choices=["bit", "rate", "samples", "channels"])
    a = ap.parse_args()
    print("reference reader:", check_ffmpeg(a.ffmpeg))
    good = list(good_specs())
    bad = [] if a.plant else list(damaged_files())
    if len(good) < 50 or (not a.plant and len(bad) < 800):
        raise CannotRun(f"only {len(good)} good and {len(bad)} damaged files were generated")

    with tempfile.TemporaryDirectory(prefix="dsd-differential-") as tmp:
        def write(i, tag, content):
            path = os.path.join(tmp, f"{i}-{tag}")
            with open(path, "wb") as f:
                f.write(content)
            return path

        def tidy(i):
            for name in (f"{i}-a", f"{i}-b", f"{i}-b.raw"):
                if os.path.exists(os.path.join(tmp, name)):
                    os.unlink(os.path.join(tmp, name))

        def good_file(job):
            i, spec = job
            content = build(spec)
            ours = read_ours(a.ours, write(i, "a", content))
            ref = read_ffmpeg(a.ffmpeg, write(i, "b", planted(spec, a.plant) if a.plant else content))
            tidy(i)
            for who, seen in (("dsd2pcm", ours), ("ffmpeg", ref)):
                if seen.refused:
                    return spec.name(), "good", [f"{who} refuses it: {seen.refused}"]
            return spec.name(), "good", differences(ours, ref) + against_truth(spec, ours)

        def damaged_file(job):
            i, (name, content) = job
            path = write(i, "b", content)
            kind, found = judge_damaged(read_ours(a.ours, path), read_ffmpeg(a.ffmpeg, path), lambda: read_ours(a.ours, path, "salvage"))
            tidy(i)
            return name, kind, found

        with concurrent.futures.ThreadPoolExecutor(os.cpu_count() or 1) as pool:
            results = list(pool.map(good_file, enumerate(good)))
            results += list(pool.map(damaged_file, enumerate(bad, len(good))))

    count = collections.Counter(kind for _, kind, _ in results)
    for kind, n in sorted(count.items()):
        print(f"{n:5} {kind}")
    if a.plant:
        findings = [(name, f) for name, _, found in results for f in found]
    else:
        used, findings = accept(results)
        for n, (_, _, reason) in zip(used, ACCEPTED):
            print(f"{n:5} accepted: {reason}")
    for name, f in findings[:200]:
        print(f"DIFFERENCE {name}: {f}")
    if a.plant:
        # Every file must show the planted difference, not only one of them.
        unseen = [name for name, _, fs in results if not fs]
        if unseen:
            raise CannotRun(f"planted {a.plant}: not seen in {len(unseen)} of {len(results)} files, first {unseen[0]}")
    print(f"{len(results)} files, {len(findings)} differences" + ("" if a.plant else f", {sum(used)} accepted"))
    return 1 if findings else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except CannotRun as e:
        print(f"CANNOT RUN: {e}", file=sys.stderr)
        sys.exit(2)
