//! The bytes serve-sim and serve-emu speak: video framing in, touches and keys out.

use std::io::{self, Read};

use rune::PhysicalKeyCode;
use serde::Deserialize;
use serde_json::{Value, json};
use tungstenite::Message;

use crate::keys;

const START_CODE: [u8; 4] = [0, 0, 0, 1];
const MAX_CHUNK: usize = 64 << 20;
const SEMU_MAGIC: u32 = 0x5345_4d55;

#[derive(Debug, PartialEq)]
pub enum SimChunk {
    Description(Vec<u8>),
    Frame {
        key: bool,
        data: Vec<u8>,
    },
    /// A JPEG to show until the first decoded frame.
    Seed(Vec<u8>),
    LeaseEnd(String),
    Other,
}

/// Reads one `[length][tag][payload]` chunk of serve-sim's `stream.avcc`. `None` at a clean end.
pub fn read_sim_chunk(stream: &mut impl Read) -> io::Result<Option<SimChunk>> {
    let mut head = [0; 4];
    match stream.read_exact(&mut head) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        read => read?,
    }
    let length = u32::from_be_bytes(head) as usize;
    if length == 0 || length > MAX_CHUNK {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid video chunk"));
    }
    let mut tag = [0];
    stream.read_exact(&mut tag)?;
    let mut payload = vec![0; length - 1];
    stream.read_exact(&mut payload)?;
    Ok(Some(match tag[0] {
        1 => SimChunk::Description(payload),
        2 => SimChunk::Frame { key: true, data: payload },
        3 => SimChunk::Frame { key: false, data: payload },
        4 => SimChunk::Seed(payload),
        7 => SimChunk::LeaseEnd(
            serde_json::from_slice::<Value>(&payload)
                .ok()
                .and_then(|end| Some(end["reason"].as_str()?.to_owned()))
                .unwrap_or_else(|| "ended".into()),
        ),
        _ => SimChunk::Other,
    }))
}

/// The decoder configuration MP4 calls `avcC`.
#[derive(Debug, PartialEq)]
pub struct AvcConfig {
    length_size: usize,
    /// SPS and PPS with start codes, sent ahead of every keyframe.
    parameter_sets: Vec<u8>,
}

impl AvcConfig {
    pub fn parse(record: &[u8]) -> Option<Self> {
        let length_size = usize::from(record.get(4)? & 3) + 1;
        let mut parameter_sets = Vec::new();
        let mut at = 5;
        for mask in [0x1f, 0xff] {
            let count = record.get(at)? & mask;
            at += 1;
            for _ in 0..count {
                let length =
                    usize::from(u16::from_be_bytes([*record.get(at)?, *record.get(at + 1)?]));
                parameter_sets.extend(START_CODE);
                parameter_sets.extend(record.get(at + 2..at + 2 + length)?);
                at += 2 + length;
            }
        }
        Some(Self { length_size, parameter_sets })
    }

    /// Swaps each NAL's length for the start code the decoder looks for.
    pub fn annex_b(&self, key: bool, frame: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(frame.len() + self.parameter_sets.len() + 16);
        if key {
            out.extend(&self.parameter_sets);
        }
        let mut rest = frame;
        while !rest.is_empty() {
            let (length, tail) = rest.split_at_checked(self.length_size)?;
            let length = length.iter().fold(0, |sum, byte| sum << 8 | usize::from(*byte));
            let (nal, tail) = tail.split_at_checked(length)?;
            out.extend(START_CODE);
            out.extend(nal);
            rest = tail;
        }
        Some(out)
    }
}

/// Splits one serve-emu packet into whether it is a keyframe and its Annex-B bytes.
pub fn read_emu_packet(packet: &[u8]) -> (bool, &[u8]) {
    let magic = packet.first_chunk().map(|head| u32::from_be_bytes(*head));
    if magic == Some(SEMU_MAGIC) && packet.len() >= 16 {
        let header = if packet[4] >= 2 { 24 } else { 16 };
        return (packet[5] & 1 == 1, packet.get(header..).unwrap_or_default());
    }
    (nals(packet).any(|nal| matches!(nal.first().map(|b| b & 0x1f), Some(5 | 7))), packet)
}

/// The NAL units of an Annex-B stream, without start codes.
pub fn nals(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let next = |from: usize| {
        let found = stream.get(from..)?.windows(3).position(|bytes| bytes == [0, 0, 1])?;
        Some(from + found + 3)
    };
    let mut start = next(0);
    std::iter::from_fn(move || {
        let from = start?;
        start = next(from);
        let end = start.map_or(stream.len(), |after| after - 3);
        let mut nal = &stream[from..end];
        // A four byte start code leaves its first zero on the NAL before it.
        while let Some((0, rest)) = nal.split_last() {
            nal = rest;
        }
        Some(nal)
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    Portrait,
    LandscapeLeft,
    PortraitUpsideDown,
    LandscapeRight,
}

impl Orientation {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Portrait => "portrait",
            Self::LandscapeLeft => "landscape_left",
            Self::PortraitUpsideDown => "portrait_upside_down",
            Self::LandscapeRight => "landscape_right",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Portrait => Self::LandscapeLeft,
            Self::LandscapeLeft => Self::PortraitUpsideDown,
            Self::PortraitUpsideDown => Self::LandscapeRight,
            Self::LandscapeRight => Self::Portrait,
        }
    }

    pub fn sideways(self) -> bool {
        matches!(self, Self::LandscapeLeft | Self::LandscapeRight)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Screen {
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub orientation: Orientation,
    #[serde(default)]
    pub input_unavailable: bool,
}

impl Screen {
    /// serve-sim sends portrait framebuffers even when iOS is sideways, so the picture is turned.
    pub fn degrees(&self) -> f32 {
        if self.width > self.height {
            return 0.0;
        }
        match self.orientation {
            Orientation::Portrait => 0.0,
            Orientation::LandscapeLeft => 90.0,
            Orientation::PortraitUpsideDown => 180.0,
            Orientation::LandscapeRight => -90.0,
        }
    }

    /// Width over height as the person sees it.
    pub fn aspect(&self) -> f32 {
        let (short, long) = (self.width.min(self.height), self.width.max(self.height));
        if self.orientation.sideways() { long / short } else { short / long }
    }

    /// Maps a point on the turned picture back to the framebuffer. Both run from 0 to 1.
    fn raw(&self, x: f32, y: f32) -> (f32, f32) {
        match self.degrees() as i32 {
            90 => (y, 1.0 - x),
            180 => (1.0 - x, 1.0 - y),
            -90 => (1.0 - y, x),
            _ => (x, y),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Down,
    Move,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardwareButton {
    Home,
    Back,
    Recents,
}

#[derive(Clone, Debug)]
pub enum Input {
    /// A point on the picture as shown, from 0 to 1 on each axis.
    Touch(Touch, f32, f32),
    Button(HardwareButton),
    Key {
        code: PhysicalKeyCode,
        down: bool,
        /// What the key types, when it types something and no shortcut key is held.
        text: Option<String>,
    },
    Text(String),
    Turn(Orientation),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    Sim,
    Emu,
}

impl Input {
    pub fn encode(&self, wire: Wire, screen: Option<&Screen>) -> Vec<Message> {
        match wire {
            Wire::Sim => self.sim(screen).into_iter().collect(),
            Wire::Emu => self.emu().into_iter().map(|v| Message::text(v.to_string())).collect(),
        }
    }

    fn sim(&self, screen: Option<&Screen>) -> Option<Message> {
        let (tag, body) = match self {
            Self::Touch(touch, x, y) => {
                let (x, y) = screen.map_or((*x, *y), |screen| screen.raw(*x, *y));
                let kind = match touch {
                    Touch::Down => "begin",
                    Touch::Move => "move",
                    Touch::Up => "end",
                };
                (0x03, json!({ "type": kind, "x": x, "y": y }))
            }
            Self::Button(button) => {
                let button = match button {
                    HardwareButton::Home => "home",
                    HardwareButton::Back => "back",
                    HardwareButton::Recents => "app_switcher",
                };
                (0x04, json!({ "button": button }))
            }
            Self::Key { code, down, .. } => {
                let kind = if *down { "down" } else { "up" };
                (0x06, json!({ "type": kind, "usage": keys::hid_usage(*code)? }))
            }
            Self::Text(_) => return None,
            Self::Turn(to) => (0x07, json!({ "orientation": to.wire() })),
        };
        let mut message = vec![tag];
        message.extend(body.to_string().into_bytes());
        Some(Message::binary(message))
    }

    fn emu(&self) -> Vec<Value> {
        match self {
            Self::Touch(touch, x, y) => {
                let action = match touch {
                    Touch::Down => "down",
                    Touch::Move => "move",
                    Touch::Up => "up",
                };
                vec![json!({ "type": "touch", "action": action, "x": x, "y": y })]
            }
            Self::Button(button) => {
                let kind = match button {
                    HardwareButton::Home => "home",
                    HardwareButton::Back => "back",
                    HardwareButton::Recents => "recents",
                };
                vec![json!({ "type": kind })]
            }
            Self::Key { down: false, .. } | Self::Turn(_) => Vec::new(),
            Self::Key { code: PhysicalKeyCode::Escape, .. } => vec![json!({ "type": "back" })],
            Self::Key { code, text, .. } => match (keys::android_keycode(*code), text) {
                (Some(keycode), _) => vec![json!({ "type": "key", "keycode": keycode })],
                (None, Some(text)) => vec![json!({ "type": "text", "text": text })],
                (None, None) => Vec::new(),
            },
            Self::Text(text) => {
                text_chunks(text).map(|text| json!({ "type": "text", "text": text })).collect()
            }
        }
    }
}

/// serve-emu refuses a text message over 300 bytes, and a paste is capped at 64 of them.
fn text_chunks(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let (chunk, tail) = rest.split_at(rest.floor_char_boundary(300));
        rest = tail;
        (!chunk.is_empty()).then_some(chunk)
    })
    .take(64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_chunks_become_annex_b() {
        let record = [1, 0x42, 0, 31, 0xff, 0xe1, 0, 2, 0x67, 9, 1, 0, 1, 0x68];
        let mut stream = Vec::new();
        for (tag, payload) in [(1u8, &record[..]), (9, &[1]), (2, &[0, 0, 0, 2, 0x65, 7])] {
            stream.extend((payload.len() as u32 + 1).to_be_bytes());
            stream.push(tag);
            stream.extend(payload);
        }
        let mut stream = &stream[..];
        let Some(SimChunk::Description(record)) = read_sim_chunk(&mut stream).unwrap() else {
            panic!("the first chunk describes the video")
        };
        let config = AvcConfig::parse(&record).unwrap();
        assert_eq!(read_sim_chunk(&mut stream).unwrap(), Some(SimChunk::Other));
        let Some(SimChunk::Frame { key: true, data }) = read_sim_chunk(&mut stream).unwrap() else {
            panic!("the last chunk is a keyframe")
        };
        let frame = config.annex_b(true, &data).unwrap();
        assert_eq!(nals(&frame).collect::<Vec<_>>(), [&[0x67, 9][..], &[0x68], &[0x65, 7]]);
        assert_eq!(read_sim_chunk(&mut stream).unwrap(), None);
        assert_eq!(config.annex_b(false, &[0, 0, 0, 9, 1]), None, "a cut frame is refused");
    }

    #[test]
    fn emu_packets_with_and_without_headers() {
        for (version, header) in [(1u8, 16), (2, 24)] {
            let mut packet = vec![0; header];
            packet[..4].copy_from_slice(&SEMU_MAGIC.to_be_bytes());
            packet[4] = version;
            packet[5] = 1;
            packet.extend([0, 0, 0, 1, 0x65]);
            assert_eq!(read_emu_packet(&packet), (true, &[0, 0, 0, 1, 0x65][..]));
        }
        assert!(read_emu_packet(&[0, 0, 0, 1, 9, 16, 0, 0, 0, 1, 0x67]).0);
        assert!(!read_emu_packet(&[0, 0, 0, 1, 0x41]).0);
    }

    fn sim_json(input: Input, screen: Screen) -> (u8, Value) {
        let bytes = input.encode(Wire::Sim, Some(&screen))[0].clone().into_data();
        (bytes[0], serde_json::from_slice(&bytes[1..]).unwrap())
    }

    #[test]
    fn touches_follow_a_turned_simulator() {
        let screen =
            |orientation| Screen { width: 1.0, height: 2.0, orientation, ..Screen::default() };
        let at = |orientation| {
            let (_, body) = sim_json(Input::Touch(Touch::Down, 0.25, 0.125), screen(orientation));
            (body["x"].as_f64().unwrap(), body["y"].as_f64().unwrap())
        };
        assert_eq!(at(Orientation::Portrait), (0.25, 0.125));
        assert_eq!(at(Orientation::LandscapeLeft), (0.125, 0.75));
        assert_eq!(at(Orientation::LandscapeRight), (0.875, 0.25));
        assert_eq!(at(Orientation::PortraitUpsideDown), (0.75, 0.875));
    }

    #[test]
    fn keys_and_text_reach_each_kind_of_device() {
        let key = |code, down, text: &str| Input::Key {
            code,
            down,
            text: (!text.is_empty()).then(|| text.into()),
        };
        let (tag, body) = sim_json(key(PhysicalKeyCode::KeyC, true, "c"), Screen::default());
        assert_eq!((tag, body), (6, json!({ "type": "down", "usage": 6 })));

        let emu = |input: Input| input.emu();
        assert_eq!(emu(key(PhysicalKeyCode::KeyC, true, "ç")), [json!({"type":"text","text":"ç"})]);
        assert_eq!(
            emu(key(PhysicalKeyCode::Enter, true, "\r")),
            [json!({"type":"key","keycode":66})]
        );
        assert_eq!(emu(key(PhysicalKeyCode::Escape, true, "")), [json!({"type":"back"})]);
        assert!(emu(key(PhysicalKeyCode::KeyC, false, "")).is_empty());

        let pasted = "é".repeat(200);
        let chunks: Vec<&str> = text_chunks(&pasted).collect();
        assert_eq!((chunks.len(), chunks[0].len(), chunks.concat()), (2, 300, pasted.clone()));
    }
}
