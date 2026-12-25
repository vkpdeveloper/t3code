//! The short sounds behind notifications and snapshots.

use std::cell::RefCell;
use std::time::Instant;

use rune_media_av::{AudioClip, AudioClipPlayer};
use t3_core::App;
use t3_prefs::client::SnapShotSound;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Completion,
    Input,
    SnapShot(SnapShotSound),
}

impl Sound {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Completion => include_bytes!("../assets/notification-completion.mp3"),
            Self::Input => include_bytes!("../assets/notification-input.mp3"),
            Self::SnapShot(SnapShotSound::SoftPop) => {
                include_bytes!("../assets/snap-shot-whoosh.mp3")
            }
            Self::SnapShot(SnapShotSound::CameraShutter) => {
                include_bytes!("../assets/snap-shot-click.mp3")
            }
        }
    }
}

struct Playing {
    sound: Sound,
    until: Instant,
    _player: AudioClipPlayer,
}

/// The player is kept until its clip ends, since dropping it stops the sound.
#[derive(Default)]
struct Sounds(RefCell<Vec<Playing>>);

pub(crate) fn register(app: &mut App) {
    app.insert(Sounds::default());
}

/// Plays a sound, unless the same one is still playing: ten threads finishing together ring once.
pub fn play(app: &App, sound: Sound) {
    if rune::is_headless() {
        return;
    }
    let mut playing = app.get::<Sounds>().0.borrow_mut();
    let now = Instant::now();
    playing.retain(|one| one.until > now);
    if playing.iter().any(|one| one.sound == sound) {
        return;
    }
    let Ok(clip) = AudioClip::decode(sound.bytes().to_vec()) else { return };
    let length = clip.duration();
    // No sound device is an ordinary machine without speakers.
    if let Ok(player) = AudioClipPlayer::open(clip) {
        player.play();
        playing.push(Playing { sound, until: now + length, _player: player });
    }
}
