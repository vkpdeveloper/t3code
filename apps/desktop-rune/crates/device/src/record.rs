//! Writes the device's own H.264 into an MP4, so recording costs no encoding.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::Instant;

use crate::protocol::nals;

/// Ticks per second for every duration in the file.
const TIMESCALE: u32 = 90_000;
const FTYP: &[u8] = b"\0\0\0\x18ftypisom\0\0\x02\0isomavc1";
/// `mdat` with room for its 64-bit length, filled in at the end.
const MDAT: &[u8] = b"\0\0\0\x01mdat\0\0\0\0\0\0\0\0";

pub struct Recorder {
    path: PathBuf,
    file: BufWriter<File>,
    written: u64,
    samples: Vec<Sample>,
    started: Option<Header>,
    failed: Option<String>,
}

struct Header {
    size: (u32, u32),
    sps: Vec<u8>,
    pps: Vec<u8>,
}

struct Sample {
    size: u32,
    key: bool,
    at: Instant,
}

impl Recorder {
    pub fn create(path: PathBuf) -> Result<Self, String> {
        let file = File::create(&path).map_err(|error| error.to_string())?;
        let mut file = BufWriter::new(file);
        file.write_all(FTYP).and_then(|()| file.write_all(MDAT)).map_err(|e| e.to_string())?;
        Ok(Self { path, file, written: 0, samples: Vec::new(), started: None, failed: None })
    }

    /// Takes one Annex-B access unit. Everything before the first keyframe is left out.
    pub fn push(&mut self, key: bool, unit: &[u8], size: (u32, u32)) {
        if self.started.is_none() {
            let find = |kind| nals(unit).find(|nal| nal.first().is_some_and(|b| b & 0x1f == kind));
            let (true, Some(sps), Some(pps)) = (key, find(7), find(8)) else { return };
            self.started = Some(Header { size, sps: sps.to_vec(), pps: pps.to_vec() });
        }
        let mut sample = Vec::with_capacity(unit.len() + 8);
        for nal in nals(unit).filter(|nal| nal.first().is_some_and(|b| b & 0x1f != 9)) {
            sample.extend((nal.len() as u32).to_be_bytes());
            sample.extend(nal);
        }
        if let Err(error) = self.file.write_all(&sample) {
            self.failed.get_or_insert(error.to_string());
        }
        self.written += sample.len() as u64;
        self.samples.push(Sample { size: sample.len() as u32, key, at: Instant::now() });
    }

    pub fn finish(mut self) -> Result<PathBuf, String> {
        let done = match (self.failed.take(), &self.started) {
            (Some(why), _) => Err(why),
            (None, None) => Err("No video was recorded.".into()),
            (None, Some(header)) => {
                let index = index(header, &self.samples);
                let length = (self.written + MDAT.len() as u64).to_be_bytes();
                self.file
                    .write_all(&index)
                    .and_then(|()| self.file.seek(SeekFrom::Start(FTYP.len() as u64 + 8)))
                    .and_then(|_| self.file.write_all(&length))
                    .and_then(|()| self.file.flush())
                    .map_err(|error| error.to_string())
            }
        };
        if done.is_err() {
            let _ = std::fs::remove_file(&self.path);
        }
        done.map(|()| self.path)
    }
}

fn atom(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let length = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut out = Vec::with_capacity(length);
    out.extend((length as u32).to_be_bytes());
    out.extend(kind);
    parts.iter().for_each(|part| out.extend(*part));
    out
}

fn words(values: impl IntoIterator<Item = u32>) -> Vec<u8> {
    values.into_iter().flat_map(u32::to_be_bytes).collect()
}

/// The `moov` atom: one track, one chunk.
fn index(header: &Header, samples: &[Sample]) -> Vec<u8> {
    const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];
    let ends = samples.iter().skip(1).map(|sample| sample.at).chain([Instant::now()]);
    let durations: Vec<u32> = samples
        .iter()
        .zip(ends)
        .map(|(sample, end)| ((end - sample.at).as_secs_f64() * f64::from(TIMESCALE)) as u32)
        .collect();
    let total = durations.iter().fold(0u32, |sum, length| sum.saturating_add(*length));
    let count = samples.len() as u32;
    let (width, height) = header.size;

    let mvhd = [0, 0, 0, TIMESCALE, total, 0x1_0000, 0x0100_0000, 0, 0];
    let mvhd = words(mvhd.into_iter().chain(MATRIX).chain([0, 0, 0, 0, 0, 0, 2]));
    let tkhd = [3, 0, 0, 1, 0, total, 0, 0, 0, 0];
    let tkhd = words(tkhd.into_iter().chain(MATRIX).chain([width << 16, height << 16]));
    let mdhd = words([0, 0, 0, TIMESCALE, total, 0x55c4_0000]);

    let sps = &header.sps;
    let mut avcc = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    avcc.extend((sps.len() as u16).to_be_bytes());
    avcc.extend(sps);
    avcc.push(1);
    avcc.extend((header.pps.len() as u16).to_be_bytes());
    avcc.extend(&header.pps);
    let size = words([width << 16 | height]);
    let entry = [
        &[0, 0, 0, 0, 0, 0, 0, 1][..],
        &[0; 16],
        &size,
        &words([0x48_0000, 0x48_0000, 0]),
        &[0, 1],
        &[0; 32],
        &[0, 24, 0xff, 0xff],
        &atom(b"avcC", &[&avcc]),
    ];
    let stsd = atom(b"stsd", &[&words([0, 1]), &atom(b"avc1", &entry)]);
    let keys: Vec<u32> =
        (1..).zip(samples).filter(|(_, s)| s.key).map(|(number, _)| number).collect();
    let stbl = atom(
        b"stbl",
        &[
            &stsd,
            &atom(
                b"stts",
                &[&words([0, count]), &words(durations.into_iter().flat_map(|d| [1, d]))],
            ),
            &atom(b"stss", &[&words([0, keys.len() as u32]), &words(keys)]),
            &atom(b"stsc", &[&words([0, 1, 1, count, 1])]),
            &atom(b"stsz", &[&words([0, 0, count]), &words(samples.iter().map(|s| s.size))]),
            &atom(b"stco", &[&words([0, 1, (FTYP.len() + MDAT.len()) as u32])]),
        ],
    );
    let dref = atom(b"dref", &[&words([0, 1]), &atom(b"url ", &[&words([1])])]);
    let minf =
        atom(b"minf", &[&atom(b"vmhd", &[&words([1, 0, 0])]), &atom(b"dinf", &[&dref]), &stbl]);
    let hdlr = atom(b"hdlr", &[&words([0, 0]), b"vide", &[0; 12], b"Video\0"]);
    let mdia = atom(b"mdia", &[&atom(b"mdhd", &[&mdhd]), &hdlr, &minf]);
    let trak = atom(b"trak", &[&atom(b"tkhd", &[&tkhd]), &mdia]);
    atom(b"moov", &[&atom(b"mvhd", &[&mvhd]), &trak])
}
