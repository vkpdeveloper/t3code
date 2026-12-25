//! Cuts Drift's always-on microphone into what the person says. An energy gate with an adaptive
//! noise floor finds speech; a short pause cuts a piece, which is transcribed at once, and a
//! longer one ends the utterance. The numbers follow freefall's measurements: below 500 ms a
//! pause cut off words said after a short breath.

use std::collections::VecDeque;

/// Samples in a frame of 20 ms at 16 kHz.
const FRAME: usize = 320;
/// Speech is this far above the room's noise floor, and never quieter than `MIN_DB`.
const MARGIN_DB: f32 = 12.0;
const MIN_DB: f32 = -45.0;
const SILENCE_DB: f32 = -120.0;

// Lengths in frames.
/// Speech this long opens an utterance; this much sound before it is kept, for the first word.
const START: usize = 5;
const PRE_ROLL: usize = 15;
/// A pause this long cuts a piece to transcribe now; this long ends the utterance.
const PIECE_PAUSE: usize = 13;
const END_PAUSE: usize = 25;
/// Kept after the last speech of a piece, so its last word is whole.
const TAIL: usize = 8;
const LONGEST_PIECE: usize = 400;
const LONGEST_UTTERANCE: usize = 1_000;
/// After speech, a steady sound this far below its loudest part and within `STEADY_DB` of one
/// level for `STEADY` is the room (a fan, a hum), not speech, and ends the utterance.
const STEADY: usize = 38;
const ESCAPE_DB: f32 = 10.0;
const STEADY_DB: f32 = 6.0;

#[derive(Debug, PartialEq)]
pub enum Segment {
    Start,
    /// 16 kHz mono speech.
    Piece(Vec<f32>),
    End,
}

/// An utterance under way.
struct Utterance {
    frames: usize,
    peak: f32,
    silent: usize,
    /// How many frames in a row sounded like the room, and between which levels.
    steady: (usize, f32, f32),
    piece: Vec<f32>,
    /// The end of the piece's last speech, in frames.
    voiced: usize,
}

pub struct Segmenter {
    pending: Vec<f32>,
    noise: f32,
    before: VecDeque<[f32; FRAME]>,
    /// Speech heard in a row before an utterance opens, and its loudest frame.
    run: (usize, f32),
    utterance: Option<Utterance>,
}

impl Default for Segmenter {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            noise: -60.0,
            before: VecDeque::new(),
            run: (0, SILENCE_DB),
            utterance: None,
        }
    }
}

fn level(frame: &[f32; FRAME]) -> f32 {
    let energy: f32 = frame.iter().map(|sample| sample * sample).sum();
    let rms = (energy / FRAME as f32).sqrt();
    if rms > 0.0 { 20.0 * rms.log10() } else { SILENCE_DB }
}

impl Segmenter {
    /// Takes 16 kHz mono samples and returns what they completed.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Segment> {
        let mut out = Vec::new();
        self.pending.extend_from_slice(samples);
        let pending = std::mem::take(&mut self.pending);
        let (frames, rest) = pending.as_chunks::<FRAME>();
        for frame in frames {
            self.frame(frame, &mut out);
        }
        self.pending = rest.to_vec();
        out
    }

    fn frame(&mut self, frame: &[f32; FRAME], out: &mut Vec<Segment>) {
        let db = level(frame);
        let voiced = db > MIN_DB.max(self.noise + MARGIN_DB);
        let Some(utterance) = &mut self.utterance else {
            return self.wait(frame, db, voiced, out);
        };
        utterance.frames += 1;
        utterance.piece.extend_from_slice(frame);
        if voiced {
            utterance.peak = utterance.peak.max(db);
            utterance.voiced = utterance.piece.len() / FRAME;
            utterance.silent = 0;
            utterance.follow_steady(db);
        } else {
            utterance.silent += 1;
        }
        let (steady, _, loudest) = utterance.steady;
        let room = steady >= STEADY;
        if room {
            self.noise = self.noise.max(loudest);
        }
        if room || utterance.silent >= END_PAUSE || utterance.frames >= LONGEST_UTTERANCE {
            out.extend(utterance.cut());
            out.push(Segment::End);
            self.utterance = None;
        } else if utterance.silent == PIECE_PAUSE || utterance.piece.len() >= LONGEST_PIECE * FRAME
        {
            out.extend(utterance.cut());
        }
    }

    /// Listens for the start of an utterance.
    fn wait(&mut self, frame: &[f32; FRAME], db: f32, voiced: bool, out: &mut Vec<Segment>) {
        if self.before.len() == PRE_ROLL {
            self.before.pop_front();
        }
        self.before.push_back(*frame);
        if voiced {
            self.run = (self.run.0 + 1, self.run.1.max(db));
        } else {
            self.noise = 0.95 * self.noise + 0.05 * db;
            self.run = (0, SILENCE_DB);
        }
        if self.run.0 < START {
            return;
        }
        let frames = self.before.len();
        self.utterance = Some(Utterance {
            frames,
            peak: self.run.1,
            silent: 0,
            steady: (0, 0.0, 0.0),
            piece: self.before.drain(..).flatten().collect(),
            voiced: frames,
        });
        self.run = (0, SILENCE_DB);
        out.push(Segment::Start);
    }
}

impl Utterance {
    /// Counts quiet, even sound after speech. Silence neither extends nor breaks the run.
    fn follow_steady(&mut self, db: f32) {
        let (count, low, high) = self.steady;
        let (low, high) = (low.min(db), high.max(db));
        self.steady = if db > self.peak - ESCAPE_DB {
            (0, 0.0, 0.0)
        } else if count > 0 && high - low <= STEADY_DB {
            (count + 1, low, high)
        } else {
            (1, db, db)
        };
    }

    fn cut(&mut self) -> Option<Segment> {
        let mut piece = std::mem::take(&mut self.piece);
        let voiced = std::mem::take(&mut self.voiced);
        piece.truncate((voiced + TAIL) * FRAME);
        (voiced > 0).then_some(Segment::Piece(piece))
    }
}

/// What speech models write for a short burst of noise.
const NOISES: [&str; 5] = ["you", "thank you", "thanks for watching", "bye", "thank you so much"];

/// "um", "uhh", "hmm", "ah", "err", "ooh": one sound drawn out, with or without a closing one.
fn is_filler(word: &str) -> bool {
    let mut sounds: Vec<char> = word.chars().collect();
    sounds.dedup();
    matches!(
        sounds[..],
        ['u', 'h' | 'm']
            | ['u', 'h', 'm']
            | ['h', 'm']
            | ['m']
            | ['m', 'h']
            | ['m', 'h', 'm']
            | ['a' | 'o', 'h']
            | ['e', 'r']
            | ['e', 'r', 'm']
    )
}

/// Text not worth sending: nothing, only fillers, or a model's usual words for a noise.
pub fn is_empty_utterance(text: &str, speech_ms: usize) -> bool {
    let plain: String = text
        .to_lowercase()
        .chars()
        .map(|char| if char.is_alphanumeric() || char == '\'' { char } else { ' ' })
        .collect();
    let words: Vec<_> = plain.split_whitespace().collect();
    words.iter().all(|word| is_filler(word))
        || speech_ms < 1_200 && NOISES.contains(&words.join(" ").as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 20 ms frame of a tone this loud.
    fn tone(rms: f32) -> Vec<f32> {
        let sample = |at| (std::f32::consts::TAU * 220.0 * at as f32 / 16_000.0).sin();
        (0..FRAME).map(|at| rms * std::f32::consts::SQRT_2 * sample(at)).collect()
    }

    /// What each frame completed, with the time it ended at.
    fn run(levels: &[f32]) -> Vec<(usize, Segment)> {
        let mut segmenter = Segmenter::default();
        let heard = levels.iter().enumerate().flat_map(|(at, rms)| {
            segmenter.push(&tone(*rms)).into_iter().map(move |segment| ((at + 1) * 20, segment))
        });
        heard.collect()
    }

    /// Kennedy pauses for well over half a second between phrases, in a noisy hall.
    #[test]
    fn splits_a_real_recording_into_its_phrases() {
        #[derive(serde::Deserialize)]
        struct Recording {
            rms: Vec<f32>,
        }
        let jfk = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/src/components/drift/fixtures/jfk-frame-rms.json"
        ));
        let events = run(&serde_json::from_str::<Recording>(jfk).unwrap().rms);
        let at = |kind: Segment| {
            let same = events.iter().filter(|(_, segment)| *segment == kind);
            same.map(|(at, _)| *at).collect::<Vec<_>>()
        };
        assert_eq!(at(Segment::Start), [200, 3_380, 5_520, 8_300]);
        assert_eq!(at(Segment::End), [3_260, 4_780, 8_020, 10_680]);
        let pieces = events.iter().filter_map(|(_, segment)| match segment {
            Segment::Piece(sound) => Some(sound.len() / 16),
            _ => None,
        });
        // "ask not" is two pieces: a short breath inside it cuts one early, for transcription.
        assert_eq!(pieces.collect::<Vec<_>>(), [3_260, 560, 520, 2_460, 2_320]);
    }

    #[test]
    fn a_steady_hum_ends_the_utterance_and_never_opens_one() {
        let speech = (0..50).map(|at| if at % 4 == 0 { 0.05 } else { 0.2 });
        let levels: Vec<_> = [0.001; 25].into_iter().chain(speech).chain([0.03; 200]).collect();
        let events = run(&levels);
        let [(_, Segment::Start), (_, Segment::Piece(_)), (end, Segment::End)] = &events[..] else {
            panic!("heard {} parts", events.len());
        };
        assert!(*end < (25 + 50 + 60) * 20);
    }

    #[test]
    fn drops_fillers_and_noise_but_keeps_requests() {
        for (text, ms) in [("", 400), ("Um... uh.", 800), ("Hmm, ooh", 900), ("Thank you.", 600)] {
            assert!(is_empty_utterance(text, ms), "{text}");
        }
        for (text, ms) in [("Thank you.", 2_000), ("Stop.", 400), ("open Chrome", 900), ("a", 300)]
        {
            assert!(!is_empty_utterance(text, ms), "{text}");
        }
    }
}
