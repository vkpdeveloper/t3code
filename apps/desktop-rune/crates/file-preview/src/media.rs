//! Audio with its waveform, and video. The system's own player does the work.

use std::time::Duration;

use rune::{
    AudioClip, Cx, Drag, El, Key, KeyEvent, Phase, Player, PlayerState, SurfaceFit, Tx, col, el,
    row, text,
};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, Icon, after, font};

use crate::asset::{self, MB};
use crate::state::{Failed, FileKey, Files, waker};
use crate::states;

const BARS: usize = 36;
/// Longer recordings play without a waveform, which would need all of them in memory.
const WAVEFORM_LIMIT: u64 = 50 * MB;
const WAVE_HEIGHT: f32 = 48.0;
const TICK: Duration = Duration::from_millis(250);

pub struct Media {
    pub player: Player,
    video: bool,
    bars: Option<Vec<f32>>,
    /// Where the pointer holds the position, before the player gets there.
    scrub: Option<f64>,
    ticking: bool,
    /// The file changed while this was playing.
    pub next: Option<Box<Media>>,
}

impl Media {
    pub fn open(app: &App, key: &FileKey, url: String, video: bool) -> Self {
        let player = if video { Player::url(url.clone()) } else { Player::audio(url.clone()) };
        // Rune starts videos muted.
        player.set_muted(false);
        player.set_waker(waker(app));
        if !video {
            let key = key.clone();
            asset::download(app, url, WAVEFORM_LIMIT, waveform, move |app, _, bars| {
                if let (Some(media), Ok(bars)) = (app.get_mut::<Files>().media_mut(&key), bars) {
                    match &mut media.next {
                        Some(next) => next.bars = bars,
                        None => media.bars = bars,
                    }
                }
            });
        }
        Self { player, video, bars: None, scrub: None, ticking: false, next: None }
    }

    fn position(&self) -> f64 {
        self.scrub.unwrap_or_else(|| self.player.time())
    }

    fn duration(&self) -> f64 {
        self.player.duration().filter(|it| it.is_finite() && *it > 0.0).unwrap_or(0.0)
    }
}

/// The loudness of each part of a recording, from 0 to 1.
fn waveform(bytes: Vec<u8>) -> Option<Vec<f32>> {
    let clip = AudioClip::decode(bytes).ok()?;
    bars(clip.samples())
}

fn bars(samples: &[f32]) -> Option<Vec<f32>> {
    let step = samples.len().div_ceil(BARS).max(1);
    let loudness = |part: &[f32]| {
        (part.iter().map(|sample| sample * sample).sum::<f32>() / part.len() as f32).sqrt()
    };
    let bars: Vec<f32> = samples.chunks(step).map(loudness).collect();
    let peak = bars.iter().copied().fold(0.0, f32::max);
    (peak > 0.0).then(|| bars.iter().map(|bar| bar / peak).collect())
}

/// Draws the position while it plays, and pauses once the panel is out of sight.
fn tick(app: &mut App, key: &FileKey) {
    let Some(media) = app.get_mut::<Files>().media_mut(key) else { return };
    if media.ticking || !media.player.is_playing() {
        return;
    }
    media.ticking = true;
    let key = key.clone();
    after(app, TICK, move |app, tx| {
        if let Some(media) = app.get_mut::<Files>().media_mut(&key) {
            media.ticking = false;
        }
        tx.read_layout(key.id(), move |app: &mut App, shown: Option<[f32; 4]>, _| {
            if shown.is_none() {
                pause(app, &key);
            }
            tick(app, &key);
        });
    });
}

fn pause(app: &mut App, key: &FileKey) {
    let Some(media) = app.get_mut::<Files>().media_mut(key) else { return };
    media.player.pause();
    if let Some(next) = media.next.take() {
        *media = *next;
    }
}

fn toggle(app: &mut App, key: &FileKey) {
    let Some(media) = app.get_mut::<Files>().media_mut(key) else { return };
    if media.player.is_playing() {
        pause(app, key);
    } else {
        media.player.play();
        tick(app, key);
    }
}

fn seek(app: &mut App, key: &FileKey, to: f64) {
    if let Some(media) = app.get_mut::<Files>().media_mut(key) {
        media.player.seek(to.clamp(0.0, media.duration()));
    }
}

fn skip(app: &mut App, key: &FileKey, seconds: f64) {
    let at = app.get_mut::<Files>().media_mut(key).map(|media| media.position());
    seek(app, key, at.unwrap_or(0.0) + seconds);
}

fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn view(app: &App, cx: &mut Cx<App>, key: &FileKey, media: &Media) -> El {
    let state = media.player.state();
    if let PlayerState::Failed(why) = &state {
        let message =
            if media.video { "This file is unavailable." } else { "Unable to load audio." };
        let failed = Failed {
            message: t(app, message, &[]),
            // Such as a codec this computer lacks.
            reason: Some(why.clone()),
            ..Failed::default()
        };
        return states::failed(app, key, &failed);
    }
    let of = key.clone();
    let stage = if media.video {
        let picture = el().w_full().grow(1.0).min_h(0.0).fill(app.colors.canvas);
        let press = key.clone();
        picture
            .key("video")
            .video(&media.player, SurfaceFit::Fit)
            .on_press(move |app: &mut App, _: &mut Tx| toggle(app, &press))
    } else {
        el().grow(1.0)
    };
    let controls = controls(app, cx, key, media, state == PlayerState::Loading);
    let page = col().w_full().grow(1.0).min_h(0.0).child(stage);
    let page = if media.video {
        page.child(el().w_full().px(12.0).py(8.0).child(controls))
    } else {
        let controls = el().grow(1.0).shrink().max_w(576.0).child(controls);
        let line = row().w_full().px(24.0).justify_center().child(controls);
        page.child(line).child(el().grow(1.0))
    };
    page.key(format!("{}:media", key.id())).on_key(move |app: &mut App, event: &KeyEvent, _| {
        match event.key {
            Key::Left => skip(app, &of, -5.0),
            Key::Right => skip(app, &of, 5.0),
            _ => return false,
        }
        true
    })
}

fn controls(app: &App, cx: &mut Cx<App>, key: &FileKey, media: &Media, loading: bool) -> El {
    let playing = media.player.is_playing();
    let name = key.name().to_owned();
    let (mark, label) = if loading {
        (Icon::Play, t!(app, "Loading {name}", name = name))
    } else if playing {
        (Icon::Pause, t!(app, "Pause {name}", name = name))
    } else {
        (Icon::Play, t!(app, "Play {name}", name = name))
    };
    let (press, mute) = (key.clone(), key.clone());
    let play = Button::icon(mark, label)
        .key("play")
        .size(ButtonSize::Sm)
        .disabled(loading)
        .on_press(move |app, _| toggle(app, &press));
    let muted = media.player.muted();
    let (mark, label) = if muted { (Icon::VolumeX, "Unmute") } else { (Icon::Volume2, "Mute") };
    let mute = Button::icon(mark, t(app, label, &[])).key("mute").size(ButtonSize::Sm).on_press(
        move |app, _| {
            if let Some(media) = app.get_mut::<Files>().media_mut(&mute) {
                media.player.set_muted(!muted);
            }
        },
    );
    let duration = media.duration();
    let time = text(format!("{} / {}", clock(media.position()), clock(duration)))
        .font(font::SMALL)
        .font_features([(*b"tnum", 1)])
        .color(app.colors.text_muted);
    row()
        .w_full()
        .gap(10.0)
        .items_center()
        .child(play.build(app))
        .child(track(app, cx, key, media, duration))
        .child(time)
        .child(mute.build(app))
}

/// The waveform, or a plain line where there is none, with the position on it.
fn track(app: &App, cx: &mut Cx<App>, key: &FileKey, media: &Media, duration: f64) -> El {
    let c = &app.colors;
    let track_key = format!("{}:track", key.id());
    let width = cx.layout_size(&track_key).map_or(0.0, |[width, _]| width);
    let done =
        if duration > 0.0 { (media.position() / duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let (steps, drags) = (key.clone(), key.clone());
    let track = el()
        .key(track_key)
        .grow(1.0)
        .shrink()
        .h(if media.bars.is_some() { WAVE_HEIGHT } else { 20.0 })
        .role("slider")
        .label(t(app, "Playback position", &[]))
        .focusable(true)
        .range_value(media.position(), 0.0, duration.max(1e-6))
        .a11y_value(clock(media.position()))
        .on_step(move |app: &mut App, by, _| skip(app, &steps, by as f64 * 5.0))
        .on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| {
            let Some(media) = app.get_mut::<Files>().media_mut(&drags) else { return };
            let at = f64::from((drag.x / drag.w.max(1.0)).clamp(0.0, 1.0)) * media.duration();
            match drag.phase {
                Phase::Up => {
                    media.scrub = None;
                    if !drag.cancelled() {
                        media.player.seek(at);
                    }
                }
                _ => {
                    media.scrub = Some(at);
                    media.player.seek_fast(at);
                    tx.instant();
                }
            }
        });
    let ink = c.text_strong;
    if let Some(bars) = &media.bars {
        let step = width / bars.len() as f32;
        let bar = (step * 0.45).clamp(2.0, 4.0);
        return track.children(bars.iter().enumerate().map(|(index, level)| {
            let height = 3.0 + level * (WAVE_HEIGHT - 6.0);
            let played = done == 0.0 || (index as f32 / bars.len() as f32) < done;
            el().size(bar, height)
                .absolute(index as f32 * step, (WAVE_HEIGHT - height) / 2.0)
                .radius(bar / 2.0)
                .fill(if played { ink } else { ink.alpha(0.36) })
                .a11y_hidden()
        }));
    }
    let line = |width: f32, fill| {
        el().size(width, 3.0).absolute(0.0, 8.5).radius(1.5).fill(fill).a11y_hidden()
    };
    let knob = el().size(11.0, 11.0).absolute((width - 11.0).max(0.0) * done, 4.5).radius(5.5);
    track
        .child(line(width, ink.alpha(0.2)))
        .child(line(width * done, ink))
        .child(knob.fill(ink).a11y_hidden())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waveform_is_relative_to_its_loudest_part() {
        let samples: Vec<f32> = (0..3600).map(|at| if at < 1800 { 0.1 } else { -0.4 }).collect();
        let bars = bars(&samples).unwrap();
        assert_eq!(bars.len(), BARS);
        assert!((bars[0] - 0.25).abs() < 0.01 && (bars[35] - 1.0).abs() < 0.01);
        assert!(super::bars(&[0.0; 100]).is_none());
        assert_eq!(clock(61.9), "1:01");
    }
}
