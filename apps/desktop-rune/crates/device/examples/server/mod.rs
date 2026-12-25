//! A stand-in for the T3 server and its device hub on a loopback port: the RPC methods the panel
//! calls, and generated H.264 in the framing serve-sim and serve-emu use. It never touches a device.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openh264::OpenH264API;
use openh264::encoder::{Encoder, EncoderConfig, FrameType};
use openh264::formats::{RgbSliceU8, YUVBuffer};
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

pub struct Fake {
    pub address: String,
    /// The `subscribeDeviceState` snapshot.
    pub state: Mutex<Value>,
    /// Every RPC call, touch, key and hub request that asked for something.
    pub heard: Mutex<Vec<String>>,
    /// Answers `/stream.avcc` with this status instead of video.
    pub refuse: Mutex<Option<(u16, String)>>,
    /// How many frames each feed sends before it goes quiet.
    pub frames: usize,
}

pub fn start(state: Value, frames: usize) -> Arc<Fake> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let fake = Arc::new(Fake {
        address: format!("127.0.0.1:{}", listener.local_addr().unwrap().port()),
        state: Mutex::new(state),
        heard: Mutex::default(),
        refuse: Mutex::default(),
        frames,
    });
    let server = Arc::clone(&fake);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let server = Arc::clone(&server);
            std::thread::spawn(move || server.answer(stream));
        }
    });
    fake
}

impl Fake {
    fn hear(&self, what: impl Into<String>) {
        self.heard.lock().unwrap().push(what.into());
    }

    fn answer(&self, mut stream: TcpStream) {
        let mut head = vec![0; 16 << 10];
        let request = loop {
            let Ok(length @ 1..) = stream.peek(&mut head) else { return };
            let text = String::from_utf8_lossy(&head[..length]).into_owned();
            if text.contains("\r\n\r\n") {
                break text;
            }
        };
        let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
        if path.contains("device-hub") && !request.contains("Bearer token") {
            return respond(&mut stream, 401, "text/plain", b"");
        }
        if request.to_lowercase().contains("upgrade: websocket") {
            let Ok(socket) = tungstenite::accept(stream) else { return };
            if path.contains("serve-sim") {
                self.sim_input(socket);
            } else if path.contains("serve-emu") {
                self.emulator(socket);
            } else {
                self.rpc(socket);
            }
            return;
        }
        // Take the request off the socket, so closing it does not reset the connection.
        let _ = stream.read(&mut head);
        self.http(&mut stream, &path);
    }

    fn http(&self, stream: &mut TcpStream, path: &str) {
        let json = |stream: &mut TcpStream, body: Value| {
            respond(stream, 200, "application/json", body.to_string().as_bytes());
        };
        if path.contains("stream.avcc") {
            if let Some((status, body)) = self.refuse.lock().unwrap().clone() {
                return respond(stream, status, "application/json", body.as_bytes());
            }
            self.sim_video(stream);
        } else if path.contains("/api/screenshot") {
            self.hear("screenshot");
            let rgb = picture(0, 360, 780);
            let rgba = rgb.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            let png = rune::Pixels::from_rgba(360, 780, rgba).to_png().unwrap();
            respond(stream, 200, "image/png", &png);
        } else if path.contains("/appstate") {
            events(stream, &[json!({ "bundleId": "com.apple.Preferences", "pid": 1 })]);
        } else if path.contains("/event-log/events") {
            let entries: Vec<Value> = ["App launched", "Tapped Settings", "Opened Wi-Fi"]
                .iter()
                .enumerate()
                .map(|(n, text)| {
                    json!({ "id": n, "timestamp": format!("2026-12-25T09:41:0{n}.000Z"), "summary": text })
                })
                .collect();
            events(stream, &[json!({ "events": entries })]);
        } else if path.contains("/ax") {
            let frame = |x, y, w, h| json!({ "x": x, "y": y, "width": w, "height": h });
            json(
                stream,
                json!([{ "frame": frame(0, 0, 360, 780), "type": "Application", "children": [
                    { "frame": frame(24, 120, 312, 60), "type": "Button", "AXLabel": "Settings" },
                    { "frame": frame(24, 200, 150, 120), "type": "Image", "AXLabel": "Photos" },
                ]}]),
            );
        } else if path.contains("/api/fold") {
            json(stream, json!({ "ok": true, "fold": { "supported": false } }));
        } else {
            json(stream, json!({ "ok": true }));
        }
    }

    fn sim_video(&self, stream: &mut TcpStream) {
        let head = "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\nconnection: close\r\n\r\n";
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let mut chunk = |tag: u8, payload: &[u8]| {
            stream.write_all(&(payload.len() as u32 + 1).to_be_bytes())?;
            stream.write_all(&[tag])?;
            stream.write_all(payload)
        };
        let mut film = Film::new(360, 780);
        for frame in 0..self.frames {
            let (key, unit) = film.frame(frame);
            let nals = split(&unit);
            let mut data = Vec::new();
            if key {
                let find = |kind| nals.iter().find(|nal| nal[0] & 0x1f == kind).unwrap();
                let (sps, pps) = (find(7), find(8));
                let mut record = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
                record.extend((sps.len() as u16).to_be_bytes());
                record.extend(*sps);
                record.push(1);
                record.extend((pps.len() as u16).to_be_bytes());
                record.extend(*pps);
                if chunk(1, &record).is_err() {
                    return;
                }
            }
            for nal in nals.iter().filter(|nal| !matches!(nal[0] & 0x1f, 7 | 8)) {
                data.extend((nal.len() as u32).to_be_bytes());
                data.extend(*nal);
            }
            if chunk(if key { 2 } else { 3 }, &data).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        // An idle simulator keeps the response open.
        let _ = stream.read(&mut [0; 16]);
    }

    fn sim_input(&self, mut socket: WebSocket<TcpStream>) {
        let screen = json!({ "width": 360, "height": 780, "orientation": "portrait" });
        let _ = socket.send(Message::binary([&[0x82][..], screen.to_string().as_bytes()].concat()));
        let _ = socket.send(Message::binary(vec![0x83]));
        while let Ok(message) = socket.read() {
            let Message::Binary(bytes) = message else { continue };
            let body: Value = serde_json::from_slice(&bytes[1..]).unwrap();
            self.hear(format!("sim {} {body}", bytes[0]));
            if bytes[0] == 7 {
                let screen =
                    json!({ "width": 360, "height": 780, "orientation": body["orientation"] });
                let config = [&[0x82][..], screen.to_string().as_bytes()].concat();
                let _ = socket.send(Message::binary(config));
            }
        }
    }

    fn emulator(&self, mut socket: WebSocket<TcpStream>) {
        let mut film = Film::new(360, 800);
        for frame in 0..self.frames {
            let (key, unit) = film.frame(frame);
            let mut packet = 0x5345_4d55u32.to_be_bytes().to_vec();
            packet.extend([1, u8::from(key), 0, 0]);
            packet.extend((frame as u64 * 16_667).to_be_bytes());
            packet.extend(unit);
            if socket.send(Message::binary(packet)).is_err() {
                return;
            }
        }
        while let Ok(message) = socket.read() {
            if let Message::Text(text) = message {
                self.hear(format!("emu {text}"));
            }
        }
    }

    fn rpc(&self, mut socket: WebSocket<TcpStream>) {
        let mut updates = Value::Null;
        while let Ok(message) = socket.read() {
            let Message::Text(text) = message else { continue };
            let request: Value = serde_json::from_str(&text).unwrap();
            if request["_tag"] != "Request" {
                continue;
            }
            let (id, payload) = (&request["id"], &request["payload"]);
            let method = request["tag"].as_str().unwrap();
            if method == "subscribeDeviceState" {
                updates = id.clone();
            } else if method != "subscribeServerConfig" {
                self.hear(format!("{method} {payload}"));
            }
            let mut snapshot = false;
            let result = match method {
                "subscribeServerConfig" => None,
                "subscribeDeviceState" => {
                    snapshot = true;
                    None
                }
                "device.open" => {
                    let session = json!({
                        "threadId": payload["threadId"], "hostId": payload["hostId"],
                        "deviceId": payload["deviceId"], "platform": payload["platform"],
                        "openedAt": "2026-12-25T09:41:00.000Z",
                    });
                    let mut state = self.state.lock().unwrap();
                    state["sessions"].as_array_mut().unwrap().push(session.clone());
                    snapshot = true;
                    Some(session)
                }
                "device.configure" => {
                    let mut state = self.state.lock().unwrap();
                    if let Some(on) = payload["enabled"].as_bool() {
                        state["hostStatus"] = json!(if on { "ready" } else { "disabled" });
                    }
                    for setting in ["agentAccessEnabled", "onboardingCompleted"] {
                        if payload[setting].is_boolean() {
                            state[setting] = payload[setting].clone();
                        }
                    }
                    snapshot = true;
                    Some(Value::Null)
                }
                "device.detail" | "device.action" => Some(json!({
                    "hostId": payload["hostId"], "deviceId": payload["deviceId"],
                    "settings": { "appearance": "dark", "textSize": "large", "reduceMotion": false,
                        "increaseContrast": false, "reduceTransparency": false, "showBorders": true,
                        "voiceOver": false, "liquidGlass": "clear", "colorFilter": "none" },
                    "foregroundApp": { "id": "com.apple.mobilesafari", "name": "Safari" },
                    "readAt": "2026-12-25T09:41:00.000Z",
                })),
                _ => Some(Value::Null),
            };
            let mut send = |value: Value| socket.send(Message::text(value.to_string())).is_ok();
            if snapshot {
                let state = self.state.lock().unwrap().clone();
                send(json!({ "_tag": "Chunk", "requestId": updates, "values": [state] }));
            }
            if let Some(result) = result {
                send(json!({
                    "_tag": "Exit", "requestId": id, "exit": { "_tag": "Success", "value": result },
                }));
            }
        }
    }
}

fn respond(stream: &mut TcpStream, status: u16, kind: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len(),
    );
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
}

fn events(stream: &mut TcpStream, events: &[Value]) {
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    let _ = stream.write_all(head.as_bytes());
    for event in events {
        let _ = stream.write_all(format!("data: {event}\n\n").as_bytes());
    }
    let _ = stream.read(&mut [0; 16]);
}

/// Encodes the picture frame by frame, as a device's screen capture would.
struct Film {
    encoder: Encoder,
    width: usize,
    height: usize,
}

impl Film {
    fn new(width: usize, height: usize) -> Self {
        let config = EncoderConfig::new();
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config).unwrap();
        Self { encoder, width, height }
    }

    fn frame(&mut self, number: usize) -> (bool, Vec<u8>) {
        let rgb = picture(number, self.width, self.height);
        let source = RgbSliceU8::new(&rgb, (self.width, self.height));
        let unit = self.encoder.encode(&YUVBuffer::from_rgb_source(source)).unwrap();
        (matches!(unit.frame_type(), FrameType::IDR), unit.to_vec())
    }
}

/// A plain home screen: a sky, a card and rows of icons, with one bar that moves each frame.
fn picture(number: usize, width: usize, height: usize) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let shade = (y * 90 / height) as u8;
            let icon = (x % 84 > 20) && (y % 100 > 36) && y > 340 && y < height - 120 && x < 340;
            let card = (24..336).contains(&x) && (120..180).contains(&y);
            let moving = y > height - 60 && (x + 360 - number * 4 % 360) % 360 < 60;
            rgb.extend(if moving {
                [255, 255, 255]
            } else if card {
                [220, 60, 60]
            } else if icon {
                [(x / 84 * 60) as u8 + 40, 170, (y / 100 * 28) as u8]
            } else {
                [20 + shade / 3, 40 + shade / 2, 90 + shade]
            });
        }
    }
    rgb
}

fn split(unit: &[u8]) -> Vec<&[u8]> {
    let starts: Vec<usize> =
        unit.windows(3).enumerate().filter(|(_, w)| *w == [0, 0, 1]).map(|(at, _)| at).collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, at)| {
            let end = starts.get(n + 1).copied().unwrap_or(unit.len());
            let nal = &unit[at + 3..end];
            &nal[..nal.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1)]
        })
        .collect()
}
