//! Plays a test recording back. The speakers open when it is first played.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use rodio::buffer::SamplesBuffer;
use rodio::{DeviceSinkBuilder, Player, nz};

/// Samples a second, as the microphone module records them.
pub const RATE: usize = 16_000;

pub enum Event {
    /// Seconds from the start.
    At(f32),
    Done,
    Failed,
}

/// Plays from `from` seconds. Sending seconds jumps there; dropping the sender stops it.
pub fn play(samples: Vec<f32>, from: f32, on: impl Fn(Event) + Send + 'static) -> Sender<f32> {
    let (jump, jumps) = channel();
    std::thread::spawn(move || {
        let Ok(output) = DeviceSinkBuilder::open_default_sink() else {
            return on(Event::Failed);
        };
        let start = |from: f32| {
            let player = Player::connect_new(output.mixer());
            let at = ((from * RATE as f32) as usize).min(samples.len());
            player.append(SamplesBuffer::new(nz!(1), nz!(16_000), samples[at..].to_vec()));
            player
        };
        let (mut base, mut player) = (from, start(from));
        loop {
            match jumps.recv_timeout(Duration::from_millis(100)) {
                Ok(to) => (base, player) = (to, start(to)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if player.empty() {
                return on(Event::Done);
            }
            on(Event::At(base + player.get_pos().as_secs_f32()));
        }
    });
    jump
}
