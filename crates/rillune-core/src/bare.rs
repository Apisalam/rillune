//! Files made without FFmpeg, as on a phone: a recording read by the decoders the player
//! itself has, FLAC and WAV written here, and AAC carried over into a file of its own.

use anyhow::{Context, Result, ensure};
use rodio::{Decoder, Source};
use std::{
    fs::File,
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    time::Duration,
};

/// What a file is, by what it begins with.
fn codec(file: &Path) -> &'static str {
    let mut head = [0u8; 64];
    let n = File::open(file).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    let h = &head[..n];
    let has = |at: usize, what: &[u8]| h.get(at..at + what.len()) == Some(what);
    if has(4, b"ftyp") {
        "AAC"
    } else if has(0, b"fLaC") {
        "FLAC"
    } else if has(0, b"RIFF") && has(8, b"WAVE") {
        "WAV"
    } else if has(0, b"OggS") {
        if h.windows(8).any(|w| w == b"OpusHead") { "OPUS" } else { "VORBIS" }
    } else if has(0, b"ID3") || h.len() > 1 && h[0] == 0xff && h[1] & 0xe0 == 0xe0 {
        "MP3"
    } else {
        ""
    }
}
fn open(file: &Path) -> Result<Decoder<std::io::BufReader<File>>> {
    Decoder::try_from(File::open(file)?).map_err(|e| anyhow::anyhow!("The recording could not be read: {e}"))
}
pub(crate) fn probe(file: &Path) -> crate::pcm::Found {
    let mut found = crate::pcm::Found { codec: codec(file).into(), ..Default::default() };
    if let Ok(d) = open(file) {
        found.sample_rate = d.sample_rate().get();
        found.duration = d.total_duration().map_or(0., |d| d.as_secs_f64());
    }
    if let Ok(tagged) = lofty::read_from_path(file) {
        use lofty::file::AudioFile;
        found.bit_depth = tagged.properties().bit_depth().unwrap_or(0);
        if found.duration <= 0. {
            found.duration = tagged.properties().duration().as_secs_f64();
        }
    }
    found
}
/// A file's samples in stereo at a rate.
pub(crate) fn samples(file: &Path, rate: u32) -> Result<Box<dyn Iterator<Item = f32> + Send>> {
    let two = std::num::NonZero::new(2u16).context("two")?;
    let rate = std::num::NonZero::new(rate).context("A recording without a rate.")?;
    Ok(Box::new(rodio::source::UniformSourceIterator::new(open(file)?, two, rate).map(|x| if x.is_finite() { x } else { 0. })))
}

// ------------------------------------------------------------------------- writing

/// Write samples as FLAC or WAV.
pub(crate) fn encode(samples: &mut dyn Iterator<Item = f32>, rate: u32, kind: &str, deep: bool, to: &Path, canceled: &dyn Fn() -> bool, made: &mut dyn FnMut(u64)) -> Result<()> {
    let bits: u32 = if deep { 24 } else { 16 };
    let file = File::create(to).map_err(full)?;
    let mut out: Box<dyn Pack> = match kind {
        "flac" => Box::new(Flac::new(BufWriter::with_capacity(256 * 1024, file), rate, bits)?),
        _ => Box::new(Wav::new(BufWriter::with_capacity(256 * 1024, file), rate, bits)?),
    };
    let top = f64::from(1u32 << (bits - 1));
    // Sixteen bits are made from more with a little noise, so that quiet ends stay clean.
    let mut rng = fastrand::Rng::with_seed(7);
    let mut block = Vec::with_capacity(BLOCK * 2);
    let mut n = 0u64;
    for x in samples {
        let noise = if bits == 16 && x != 0. { rng.f64() - rng.f64() } else { 0. };
        block.push((f64::from(x) * top + noise * 0.5).round().clamp(-top, top - 1.) as i32);
        n += 1;
        if block.len() == BLOCK * 2 {
            out.block(&block).map_err(full)?;
            block.clear();
            ensure!(!canceled(), "Canceled");
            made(n / 2);
        }
    }
    block.truncate(block.len() / 2 * 2);
    if !block.is_empty() {
        out.block(&block).map_err(full)?;
    }
    out.finish(n / 2).map_err(full)
}
fn full(e: std::io::Error) -> anyhow::Error {
    match e.kind() {
        std::io::ErrorKind::StorageFull => anyhow::anyhow!("The disk is full."),
        std::io::ErrorKind::PermissionDenied => anyhow::anyhow!("The folder cannot be written to."),
        _ => e.into(),
    }
}
const BLOCK: usize = 4096;
trait Pack {
    /// Samples, left and right in turn.
    fn block(&mut self, samples: &[i32]) -> std::io::Result<()>;
    fn finish(self: Box<Self>, frames: u64) -> std::io::Result<()>;
}

struct Wav<W: Write + Seek> {
    out: W,
    bits: u32,
}
impl<W: Write + Seek> Wav<W> {
    fn new(mut out: W, rate: u32, bits: u32) -> std::io::Result<Self> {
        let frame = 2 * bits / 8;
        out.write_all(b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0")?;
        out.write_all(&rate.to_le_bytes())?;
        out.write_all(&(rate * frame).to_le_bytes())?;
        out.write_all(&(frame as u16).to_le_bytes())?;
        out.write_all(&(bits as u16).to_le_bytes())?;
        out.write_all(b"data\0\0\0\0")?;
        Ok(Self { out, bits })
    }
}
impl<W: Write + Seek> Pack for Wav<W> {
    fn block(&mut self, samples: &[i32]) -> std::io::Result<()> {
        let wide = (self.bits / 8) as usize;
        samples.iter().try_for_each(|s| self.out.write_all(&s.to_le_bytes()[..wide]))
    }
    fn finish(mut self: Box<Self>, frames: u64) -> std::io::Result<()> {
        let data = u32::try_from(frames * u64::from(2 * self.bits / 8)).unwrap_or(u32::MAX - 36);
        self.out.seek(SeekFrom::Start(4))?;
        self.out.write_all(&(data + 36).to_le_bytes())?;
        self.out.seek(SeekFrom::Start(40))?;
        self.out.write_all(&data.to_le_bytes())?;
        self.out.flush()
    }
}

/// Bits, the highest first.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    held: u64,
    n: u32,
}
impl Bits {
    fn put(&mut self, value: u64, bits: u32) {
        if bits == 0 {
            return;
        }
        self.held = self.held << bits | value & (u64::MAX >> (64 - bits));
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.bytes.push((self.held >> self.n) as u8);
        }
    }
    fn zeros(&mut self, mut n: u32) {
        while n > 0 {
            let k = n.min(32);
            self.put(0, k);
            n -= k;
        }
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}
fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |c, b| (0..8).fold(c ^ b, |c, _| if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 }))
}
/// The remainders of every byte, worked out once.
const CRC16: [u16; 256] = {
    let mut all = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 };
            k += 1;
        }
        all[i] = c;
        i += 1;
    }
    all
};
fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |c, b| c << 8 ^ CRC16[usize::from((c >> 8) as u8 ^ b)])
}

struct Flac<W: Write + Seek> {
    out: W,
    bits: u32,
    number: u64,
}
impl<W: Write + Seek> Flac<W> {
    fn new(mut out: W, rate: u32, bits: u32) -> std::io::Result<Self> {
        let mut b = Bits::default();
        b.bytes.extend_from_slice(b"fLaC\0\0\0\x22");
        b.put(BLOCK as u64, 16);
        b.put(BLOCK as u64, 16);
        b.zeros(48);
        b.put(u64::from(rate), 20);
        b.put(1, 3);
        b.put(u64::from(bits - 1), 5);
        b.zeros(36 + 128);
        // An empty last block: tags written behind the only one would stand after a header
        // that says nothing follows, and players would take them for sound.
        b.bytes.extend_from_slice(&[0x81, 0, 4, 0]);
        b.bytes.extend_from_slice(&[0; 1024]);
        out.write_all(&b.bytes)?;
        Ok(Self { out, bits, number: 0 })
    }
}
/// What is left of a channel after the predictor that leaves the least: its order, and that.
fn predict(x: &[i64]) -> (usize, Vec<i64>) {
    let mut rest = x.to_vec();
    let mut best = (0, rest.clone(), u64::MAX);
    for order in 0..=4usize.min(x.len().saturating_sub(1)) {
        let sum = rest[order..].iter().map(|r| r.unsigned_abs()).sum::<u64>();
        if sum < best.2 {
            best = (order, rest.clone(), sum);
        }
        for i in (order + 1..rest.len()).rev() {
            rest[i] -= rest[i - 1];
        }
    }
    (best.0, best.1)
}
fn rice(rest: &[u64]) -> (u32, u64) {
    let sum: u64 = rest.iter().sum();
    let mean = sum / rest.len().max(1) as u64;
    let guess = 64 - mean.leading_zeros();
    (guess.saturating_sub(2)..=(guess + 1).min(30))
        .map(|k| (k, rest.iter().map(|r| (r >> k) + 1 + u64::from(k)).sum::<u64>()))
        .min_by_key(|x| x.1)
        .unwrap_or((0, 0))
}
fn channel(b: &mut Bits, x: &[i64], bits: u32) {
    if x.iter().all(|v| *v == x[0]) {
        b.put(0, 8);
        b.put(x[0] as u64, bits);
        return;
    }
    let (order, rest) = predict(x);
    b.put(0b0001_0000 | (order as u64) << 1, 8);
    for v in &x[..order] {
        b.put(*v as u64, bits);
    }
    let folded: Vec<u64> = rest.iter().map(|r| if *r < 0 { (!*r as u64) << 1 | 1 } else { (*r as u64) << 1 }).collect();
    // As many parts as divide the block and leave the first one something.
    let most = (0..=5u32).rev().find(|p| x.len() % (1 << p) == 0 && x.len() >> p > order).unwrap_or(0);
    let parts = |p: u32| (0..1usize << p).map(move |i| (if i == 0 { order } else { i * (x.len() >> p) }, (i + 1) * (x.len() >> p)));
    let cost = |p: u32| parts(p).map(|(from, to)| rice(&folded[from..to]).1 + 5).sum::<u64>();
    let p = (0..=most).min_by_key(|p| cost(*p)).unwrap_or(0);
    b.put(0b01, 2);
    b.put(u64::from(p), 4);
    for (from, to) in parts(p) {
        let (k, _) = rice(&folded[from..to]);
        b.put(u64::from(k), 5);
        for r in &folded[from..to] {
            b.zeros((r >> k) as u32);
            b.put(1, 1);
            b.put(*r, k);
        }
    }
}
impl<W: Write + Seek> Pack for Flac<W> {
    fn block(&mut self, samples: &[i32]) -> std::io::Result<()> {
        let n = samples.len() / 2;
        let left: Vec<i64> = samples.iter().step_by(2).map(|s| i64::from(*s)).collect();
        let right: Vec<i64> = samples.iter().skip(1).step_by(2).map(|s| i64::from(*s)).collect();
        let side: Vec<i64> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
        let mid: Vec<i64> = left.iter().zip(&right).map(|(l, r)| (l + r) >> 1).collect();
        let size = |x: &[i64]| x.windows(2).map(|w| (w[1] - w[0]).unsigned_abs()).sum::<u64>();
        let both = size(&mid) + size(&side) < size(&left) + size(&right);
        let mut b = Bits::default();
        b.put(0b1111_1111_1111_1000, 16);
        b.put(if n == BLOCK { 0b1100 } else { 0b0111 }, 4);
        b.put(0, 4);
        b.put(if both { 0b1010 } else { 0b0001 }, 4);
        b.put(if self.bits == 24 { 0b110 } else { 0b100 }, 3);
        b.put(0, 1);
        // The frame's number, as UTF-8 writes one.
        match self.number {
            n if n < 0x80 => b.put(n, 8),
            n => {
                let more = (1..6u32).find(|k| n < 1u64 << (5 * k + 6)).unwrap_or(5);
                b.put((0xff00u64 >> (more + 1)) & 0xff | n >> (6 * more), 8);
                for k in (0..more).rev() {
                    b.put(0x80 | n >> (6 * k) & 0x3f, 8);
                }
            }
        }
        if n != BLOCK {
            b.put(n as u64 - 1, 16);
        }
        let check = crc8(&b.bytes);
        b.put(u64::from(check), 8);
        if both {
            channel(&mut b, &mid, self.bits);
            channel(&mut b, &side, self.bits + 1);
        } else {
            channel(&mut b, &left, self.bits);
            channel(&mut b, &right, self.bits);
        }
        b.align();
        let check = crc16(&b.bytes);
        b.put(u64::from(check), 16);
        self.number += 1;
        self.out.write_all(&b.bytes)
    }
    fn finish(mut self: Box<Self>, frames: u64) -> std::io::Result<()> {
        self.out.flush()?;
        // How many frames there are: 36 bits, of which the first four share a byte.
        self.out.seek(SeekFrom::Start(8 + 13))?;
        let first = (self.bits - 1) as u8 & 0x0f;
        self.out.write_all(&[first << 4 | (frames >> 32) as u8 & 0x0f, (frames >> 24) as u8, (frames >> 16) as u8, (frames >> 8) as u8, frames as u8])?;
        self.out.flush()
    }
}

// ------------------------------------------------------------------------ carrying

/// Carry a recording over, untouched. AAC comes from the services in pieces made for
/// streaming; it goes into a whole file, as other players expect one.
pub(crate) fn copy(from: &Path, to: &Path, ending: &str) -> Result<()> {
    if ending == "m4a" && codec(from) == "AAC" && whole(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map(|_| ()).map_err(full)
}
const BEGIN: &[u8] = b"\0\0\0\x1cftypM4A \0\0\x02\0M4A isommp42";
fn whole(from: &Path, to: &Path) -> Result<()> {
    use symphonia::core::{codecs::CODEC_TYPE_AAC, formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint};
    let mut hint = Hint::new();
    hint.with_extension("m4a");
    let stream = MediaSourceStream::new(Box::new(File::open(from)?), Default::default());
    let mut format = symphonia::default::get_probe().format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())?.format;
    let track = format.default_track().context("no track")?;
    let (id, p) = (track.id, track.codec_params.clone());
    ensure!(p.codec == CODEC_TYPE_AAC, "It is not AAC.");
    let config = p.extra_data.clone().context("It does not say how it was made.")?;
    let rate = p.time_base.map(|t| t.denom).or(p.sample_rate).context("no clock")?;
    let mut out = BufWriter::with_capacity(256 * 1024, File::create(to)?);
    out.write_all(BEGIN)?;
    out.write_all(b"\0\0\0\0mdat")?;
    let begin = BEGIN.len() as u64;
    let mut place = begin + 8;
    let (mut sizes, mut lengths, mut chunks): (Vec<u32>, Vec<(u32, u32)>, Vec<u64>) = Default::default();
    const CHUNK: usize = 40;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != id {
            continue;
        }
        if sizes.len() % CHUNK == 0 {
            chunks.push(place);
        }
        out.write_all(packet.buf())?;
        place += packet.buf().len() as u64;
        sizes.push(packet.buf().len() as u32);
        let long = packet.dur() as u32;
        match lengths.last_mut() {
            Some(l) if l.1 == long => l.0 += 1,
            _ => lengths.push((1, long)),
        }
    }
    ensure!(!sizes.is_empty() && place < u64::from(u32::MAX), "There is nothing in it.");
    let duration: u64 = lengths.iter().map(|(n, d)| u64::from(*n) * u64::from(*d)).sum();
    let channels = p.channels.map_or(2, |c| c.count()) as u16;
    let sound = Sound { rate, channels, sample_rate: p.sample_rate.unwrap_or(rate), config: &config, sizes: &sizes, lengths: &lengths, chunks: &chunks, per: CHUNK, duration, bytes: place - begin - 8 };
    out.write_all(&moov(&sound))?;
    out.seek(SeekFrom::Start(begin))?;
    out.write_all(&((place - begin) as u32).to_be_bytes())?;
    out.flush()?;
    Ok(())
}
struct Sound<'a> {
    rate: u32,
    channels: u16,
    sample_rate: u32,
    config: &'a [u8],
    sizes: &'a [u32],
    lengths: &'a [(u32, u32)],
    chunks: &'a [u64],
    per: usize,
    duration: u64,
    bytes: u64,
}
fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = ((body + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    parts.iter().for_each(|p| out.extend_from_slice(p));
    out
}
fn words(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|w| w.to_be_bytes()).collect()
}
fn moov(s: &Sound) -> Vec<u8> {
    const UNIT: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
    let long = s.duration.min(u64::from(u32::MAX)) as u32;
    let mvhd = atom(b"mvhd", &[&words(&[0, 0, 0, s.rate, long, 0x10000, 0x0100_0000, 0, 0]), &words(&UNIT), &words(&[0, 0, 0, 0, 0, 0, 2])]);
    let tkhd = atom(b"tkhd", &[&words(&[7, 0, 0, 1, 0, long, 0, 0, 0, 0x0100_0000]), &words(&UNIT), &words(&[0, 0])]);
    let mdhd = atom(b"mdhd", &[&words(&[0, 0, 0, s.rate, long, 0x55c4_0000])]);
    let hdlr = atom(b"hdlr", &[&words(&[0, 0]), b"soun", &words(&[0, 0, 0]), b"Rillune\0"]);
    let smhd = atom(b"smhd", &[&words(&[0, 0])]);
    let dinf = atom(b"dinf", &[&atom(b"dref", &[&words(&[0, 1]), &atom(b"url ", &[&words(&[1])])])]);
    let average = ((s.bytes as f64 * 8. * f64::from(s.rate)) / s.duration.max(1) as f64) as u32;
    let special = [&[5u8, s.config.len() as u8][..], s.config].concat();
    let decoder = [&[4u8, (13 + special.len()) as u8, 0x40, 0x15, 0, 0, 0][..], &words(&[average, average]), &special].concat();
    let es = [&[3u8, (3 + decoder.len() + 3) as u8, 0, 1, 0][..], &decoder, &[6, 1, 2]].concat();
    let esds = atom(b"esds", &[&words(&[0]), &es]);
    let mut entry = vec![0u8, 0, 0, 0, 0, 0, 0, 1];
    entry.extend(words(&[0, 0]));
    entry.extend(s.channels.to_be_bytes());
    entry.extend([0, 16, 0, 0, 0, 0]);
    entry.extend((s.sample_rate.min(0xffff) << 16).to_be_bytes());
    let stsd = atom(b"stsd", &[&words(&[0, 1]), &atom(b"mp4a", &[&entry, &esds])]);
    let runs: Vec<u32> = s.lengths.iter().flat_map(|(n, d)| [*n, *d]).collect();
    let stts = atom(b"stts", &[&words(&[0, s.lengths.len() as u32]), &words(&runs)]);
    let last = (s.sizes.len() - 1) % s.per + 1;
    let mut runs = vec![[1, s.per as u32, 1]];
    if s.chunks.len() == 1 {
        runs[0][1] = last as u32;
    } else if last != s.per {
        runs.push([s.chunks.len() as u32, last as u32, 1]);
    }
    let stsc = atom(b"stsc", &[&words(&[0, runs.len() as u32]), &words(&runs.concat())]);
    let stsz = atom(b"stsz", &[&words(&[0, 0, s.sizes.len() as u32]), &words(s.sizes)]);
    let places: Vec<u8> = s.chunks.iter().flat_map(|c| (*c as u32).to_be_bytes()).collect();
    let stco = atom(b"stco", &[&words(&[0, s.chunks.len() as u32]), &places]);
    let stbl = atom(b"stbl", &[&stsd, &stts, &stsc, &stsz, &stco]);
    let minf = atom(b"minf", &[&smhd, &dinf, &stbl]);
    let mdia = atom(b"mdia", &[&mdhd, &hdlr, &minf]);
    atom(b"moov", &[&mvhd, &atom(b"trak", &[&tkhd, &mdia])])
}

// ------------------------------------------------------------------------- looking

/// How loud each piece of a recording is, from left to right, 0 to 1. Little of it is in
/// memory at a time, and it ends when it is not wanted any more.
pub fn outline(file: &Path, n: usize, stop: &dyn Fn() -> bool) -> Result<Vec<f32>> {
    let d = open(file)?;
    let (channels, rate) = (u64::from(d.channels().get()), u64::from(d.sample_rate().get()));
    // Every eighth sample of the first channel says how loud it is well enough.
    let step = (rate / 5500).max(1) * channels;
    let piece = (rate * channels / step / 10).max(1);
    let (mut levels, mut sum, mut k) = (Vec::new(), 0f64, 0u64);
    for (i, x) in (0u64..).zip(d) {
        if i % step == 0 {
            sum += f64::from(x) * f64::from(x);
            k += 1;
            if k == piece {
                levels.push((sum / k as f64).sqrt() as f32);
                (sum, k) = (0., 0);
                ensure!(!stop(), "Canceled");
            }
        }
    }
    if k > 0 {
        levels.push((sum / k as f64).sqrt() as f32);
    }
    ensure!(!levels.is_empty() && n > 0, "Nothing could be read.");
    let out: Vec<f32> = (0..n)
        .map(|i| {
            let (a, b) = (i * levels.len() / n, ((i + 1) * levels.len() / n).min(levels.len()));
            let part = &levels[a.min(levels.len() - 1)..b.max(a + 1).min(levels.len())];
            part.iter().sum::<f32>() / part.len().max(1) as f32
        })
        .collect();
    let top = out.iter().copied().fold(0.005, f32::max);
    Ok(out.into_iter().map(|l| (l / top).powf(0.9)).collect())
}
/// How long a recording is, if it says so.
pub fn length(file: &Path) -> Option<Duration> {
    open(file).ok()?.total_duration()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rillune-bare-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }
    /// Music-like, with a silence, a click and a channel that is the other's opposite.
    fn music(n: usize) -> Vec<f32> {
        (0..n)
            .flat_map(|i| {
                let t = i as f32 / 44_100.;
                let a = if (20_000..26_000).contains(&i) { 0. } else { (t * 440. * 6.283).sin() * 0.4 + (t * 97.3 * 6.283).sin() * 0.3 };
                let a = if i == 9000 { 0.999 } else { a };
                [a, if i > 30_000 { -a } else { a * 0.6 }]
            })
            .collect()
    }
    fn read(file: &Path) -> Vec<f32> {
        samples(file, 44_100).unwrap().collect()
    }
    #[test]
    fn what_is_written_is_what_is_read_back() {
        let all = music(44_100 + 777);
        for (kind, deep) in [("flac", false), ("flac", true), ("wav", false), ("wav", true)] {
            let path = place(&format!("{kind}-{deep}.{kind}"));
            let mut told = 0;
            encode(&mut all.iter().copied(), 44_100, kind, deep, &path, &|| false, &mut |n| told = n).unwrap();
            let back = read(&path);
            assert_eq!(back.len(), all.len(), "{kind} {deep}");
            let most = all.iter().zip(&back).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            assert!(most < if deep { 4e-7 } else { 5e-5 }, "{kind} {deep} is off by {most}");
            assert!(told > 40_000);
            assert!((probe(&path).duration - all.len() as f64 / 88_200.).abs() < 0.01, "{kind} {deep} says how long it is: {}", probe(&path).duration);
        }
        let (flac, wav) = (place("flac-false.flac").metadata().unwrap().len(), place("wav-false.wav").metadata().unwrap().len());
        assert!(flac < wav * 8 / 10, "FLAC is smaller: {flac} of {wav}");
    }
    #[test]
    fn ffmpeg_reads_it_too_without_a_word() {
        let ffmpeg = crate::provider::Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            return;
        }
        // Long enough for frame numbers of two bytes, and noise, which is the hardest.
        let mut rng = fastrand::Rng::with_seed(3);
        let all: Vec<f32> = (0..44_100 * 2 * 16).map(|i| if i % 70_000 < 9000 { rng.f32() * 1.9 - 0.95 } else { ((i / 2) as f32 * 0.03).sin() * 0.7 }).collect();
        for deep in [false, true] {
            let path = place(&format!("long-{deep}.flac"));
            encode(&mut all.iter().copied(), 44_100, "flac", deep, &path, &|| false, &mut |_| ()).unwrap();
            let out = std::process::Command::new(&ffmpeg).args(["-v", "error", "-i"]).arg(&path).args(["-f", "f32le", "-"]).output().unwrap();
            assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(out.stdout.len(), all.len() * 4);
        }
    }
    #[test]
    fn a_tagged_flac_keeps_its_tags_and_every_sample() {
        let all = music(44_100 * 2 + 777);
        let path = place("tagged.flac");
        encode(&mut all.iter().copied(), 44_100, "flac", false, &path, &|| false, &mut |_| ()).unwrap();
        let track = crate::model::Track { title: "Tagged".into(), artist: "Somebody".into(), ..Default::default() };
        crate::render::tag_for_test(&path, &track);
        // Every block but the last says that more follow, and the sound stands behind the last.
        let bytes = std::fs::read(&path).unwrap();
        let mut at = 4;
        let mut kinds = Vec::new();
        loop {
            let (head, long) = (bytes[at], usize::from(bytes[at + 1]) << 16 | usize::from(bytes[at + 2]) << 8 | usize::from(bytes[at + 3]));
            kinds.push(head & 127);
            at += 4 + long;
            if head & 128 != 0 {
                break;
            }
        }
        assert!(kinds.contains(&4), "{kinds:?}");
        assert_eq!(bytes[at..at + 2], [0xff, 0xf8]);
        assert_eq!(read(&path).len(), all.len());
        let ffmpeg = crate::provider::Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            return;
        }
        let out = std::process::Command::new(&ffmpeg).args(["-v", "warning", "-i"]).arg(&path).args(["-f", "f32le", "-"]).output().unwrap();
        assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout.len(), all.len() * 4);
        let shown = std::process::Command::new(&ffmpeg).arg("-i").arg(&path).output().unwrap();
        assert!(String::from_utf8_lossy(&shown.stderr).contains("Tagged"));
    }
    #[test]
    fn a_song_that_came_in_pieces_is_saved_whole() {
        let ffmpeg = crate::provider::Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            return;
        }
        let (pieces, to) = (place("pieces.m4a"), place("whole.m4a"));
        let made = std::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=330:d=12:r=44100", "-ac", "2", "-c:a", "aac", "-b:a", "128k", "-movflags", "frag_keyframe+empty_moov+default_base_moof+dash", "-f", "mp4"])
            .arg(&pieces)
            .status()
            .unwrap();
        assert!(made.success());
        copy(&pieces, &to, "m4a").unwrap();
        assert!(!std::fs::read(&to).unwrap().windows(4).any(|w| w == b"moof"), "it is one piece");
        let track = crate::model::Track { title: "Whole".into(), artist: "Somebody".into(), ..Default::default() };
        crate::render::tag_for_test(&to, &track);
        let said = std::process::Command::new(&ffmpeg).args(["-v", "warning", "-i"]).arg(&to).args(["-f", "null", "-"]).output().unwrap();
        assert!(said.stderr.is_empty(), "{}", String::from_utf8_lossy(&said.stderr));
        let shown = std::process::Command::new(&ffmpeg).arg("-i").arg(&to).output().unwrap();
        let shown = String::from_utf8_lossy(&shown.stderr).into_owned();
        assert!(shown.contains("Duration: 00:00:12") && shown.contains("Whole") && shown.contains("aac"), "{shown}");
        assert!((read(&to).len() as f64 / 88_200. - 12.).abs() < 0.1);
        assert!(length(&to).is_some_and(|d| (d.as_secs_f64() - 12.).abs() < 0.1));
    }
    #[test]
    fn an_outline_follows_the_song() {
        let path = place("outline.wav");
        let all: Vec<f32> = (0..88_200 * 4).map(|i| ((i / 2) as f32 * 0.06).sin() * if i < 88_200 * 2 { 0.1 } else { 0.8 }).collect();
        encode(&mut all.iter().copied(), 44_100, "wav", false, &path, &|| false, &mut |_| ()).unwrap();
        let o = outline(&path, 40, &|| false).unwrap();
        assert_eq!(o.len(), 40);
        assert!(o[4] < 0.3 && o[35] > 0.9, "{o:?}");
        assert!(outline(&path, 40, &|| true).is_err(), "it ends when it is not wanted");
    }
    #[test]
    fn a_recording_nobody_can_read_is_an_error() {
        let path = place("not.m4a");
        std::fs::write(&path, b"\0\0\0\x18ftypM4A nothing in here at all").unwrap();
        assert!(samples(&path, 44_100).is_err() && outline(&path, 10, &|| false).is_err());
    }
}
