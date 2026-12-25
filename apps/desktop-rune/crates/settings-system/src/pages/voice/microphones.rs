//! Which microphone is tried first, and a recording to hear oneself by.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

use rune::{Anim, Drag, El, Phase, Tx, col, el, row, text};
use t3_core::{App, motion};
use t3_prefs::client::{self, VoiceMicrophone, VoiceShortcutMode};
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, SettingsRow, font, icon, slider};

use super::models::quiet;
use super::playback::{self, RATE};
use super::{VoicePage, state};
use crate::pages::scoped::{choice, device_row};
use crate::voice::microphone::{self, Event, Recording};
use crate::voice::{Voice, refresh_microphones, setup};

const ROW: f32 = 40.0;
const SECONDS: f32 = 10.0;
const BARS: usize = 48;

/// A microphone being dragged to another place.
pub struct Held {
    key: String,
    from: usize,
    dy: f32,
}

impl Held {
    fn to(&self, count: usize) -> usize {
        let to = self.from as f32 + (self.dy / ROW).round();
        to.clamp(0.0, count.saturating_sub(1) as f32) as usize
    }
}

pub fn look(app: &mut App, _: &mut Tx) {
    refresh_microphones(app);
}

pub fn rows(app: &App) -> Vec<El> {
    vec![order(app), test(app), shortcut(app)]
}

/// Tries the microphones in a new order. A test of another one ends.
fn reorder(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut Vec<VoiceMicrophone>)) {
    let before = first(app);
    client::update(app, tx, |settings| {
        let mut order = microphone::order(settings);
        change(&mut order);
        settings.voice_microphones = order;
    });
    if first(app) != before {
        state(app).take = Take::default();
    }
    tx.animated();
}

/// The one a recording would use now.
fn first(app: &App) -> Option<String> {
    let found = &app.get::<Voice>().microphones.found;
    let order = microphone::order(client::settings(app));
    microphone::preferred(&order, found).map(|entry| microphone::key(entry).to_owned())
}

fn order(app: &App) -> El {
    let order = microphone::order(client::settings(app));
    let microphones = &app.get::<Voice>().microphones;
    let used = first(app);
    let count = order.len();
    let rows = order.iter().enumerate().map(|(at, entry)| {
        let key = microphone::key(entry);
        let device = microphones.found.iter().find(|found| found.id == key);
        let name = match entry {
            VoiceMicrophone::Default => t(app, "System default", &[]),
            VoiceMicrophone::Device { label, .. } if !label.is_empty() => label.clone(),
            VoiceMicrophone::Device { .. } => {
                device.map_or_else(|| t(app, "Saved microphone", &[]), |found| found.label.clone())
            }
        };
        let is_device = matches!(entry, VoiceMicrophone::Device { .. });
        let status = if used.as_deref() == Some(key) {
            Some("In use")
        } else if is_device && !microphones.found.is_empty() && device.is_none() {
            Some("Not connected")
        } else {
            None
        };
        line(app, key, &name, at, count, status, is_device)
    });
    let list = col()
        .w_full()
        .radius(8.0)
        .border(1.0, app.colors.hairline)
        .role("list")
        .label(t(app, "Microphones, preferred first", &[]))
        .children(rows);
    let about = "Voice input uses the first connected microphone in this list.";
    SettingsRow::new("voice-microphone", t(app, "Microphone", &[]))
        .description(t(app, about, &[]))
        .control(setup::refresh_button(app))
        .below(list)
        .build(app)
}

fn line(
    app: &App,
    key: &str,
    name: &str,
    at: usize,
    count: usize,
    status: Option<&str>,
    is_device: bool,
) -> El {
    let c = &app.colors;
    let named = |words: &str| t(app, words, &[("name", name.into())]);
    let small = |glyph: Icon, label: &str, id: &str| {
        let label = named(label);
        Button::icon(glyph, label.clone())
            .key(format!("microphone-{id}-{key}"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .tooltip(label)
    };
    let step = |to: usize| {
        let key = key.to_owned();
        move |app: &mut App, tx: &mut Tx| reorder(app, tx, |order| place(order, &key, to))
    };
    let up = small(Icon::ArrowUp, "Move {name} up", "up")
        .disabled(at == 0)
        .on_press(step(at.saturating_sub(1)));
    let down = small(Icon::ArrowDown, "Move {name} down", "down")
        .disabled(at + 1 == count)
        .on_press(step(at + 1));
    let own = key.to_owned();
    let forget = if is_device {
        small(Icon::X, "Forget {name}", "forget")
            .on_press(move |app, tx| {
                reorder(app, tx, |order| order.retain(|entry| microphone::key(entry) != own));
            })
            .build(app)
    } else {
        el().w(24.0)
    };
    let status = status
        .map(|status| text(t(app, status, &[])).font(font::SMALL).color(c.text_muted).nowrap());
    let grip = el()
        .key(format!("microphone-grip-{key}"))
        .size(24.0, 24.0)
        .center()
        .a11y_hidden()
        .cursor(rune::Cursor::Pointer)
        .child(icon(Icon::GripVertical, 14.0).color(c.text_faint));
    let line = row()
        .key(format!("microphone-{key}"))
        .role("listitem")
        .w_full()
        .h(ROW)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .fill(c.surface)
        .child(text((at + 1).to_string()).font(font::SMALL).color(c.text_faint).w(16.0))
        .child(text(name).font(font::BODY).color(c.text).truncate().grow(1.0).min_w(0.0))
        .children(status)
        .child(dragged(grip, key, at, count))
        .child(row().items_center().child(up.build(app)).child(down.build(app)).child(forget));
    let line = if at > 0 { line.border_sides([1.0, 0.0, 0.0, 0.0], c.hairline) } else { line };
    match &app.get::<VoicePage>().dragging {
        Some(held) if held.key == key => {
            line.offset(0.0, held.dy).offset_motion(Anim::INSTANT).paint_order(1)
        }
        Some(held) => {
            let (from, to) = (held.from, held.to(count));
            let shift = if (from + 1..=to).contains(&at) {
                -ROW
            } else if (to..from).contains(&at) {
                ROW
            } else {
                0.0
            };
            line.offset(0.0, shift).offset_motion(motion::CONTROL)
        }
        None => line.offset(0.0, 0.0).offset_motion(Anim::INSTANT),
    }
}

fn place(order: &mut Vec<VoiceMicrophone>, key: &str, to: usize) {
    if let Some(at) = order.iter().position(|entry| microphone::key(entry) == key) {
        let entry = order.remove(at);
        order.insert(to.min(order.len()), entry);
    }
}

fn dragged(grip: El, key: &str, at: usize, count: usize) -> El {
    let key = key.to_owned();
    grip.on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| {
        let page = state(app);
        match drag.phase {
            Phase::Down => tx.live_only(),
            Phase::Move => {
                page.dragging = Some(Held { key: key.clone(), from: at, dy: drag.dy });
                tx.animated();
            }
            Phase::Up => {
                tx.animated();
                let Some(held) = page.dragging.take().filter(|_| !drag.cancelled()) else { return };
                let to = held.to(count);
                if to != at {
                    reorder(app, tx, |order| place(order, &key, to));
                }
            }
        }
    })
}

/// A recording made only to be heard.
#[derive(Default)]
pub struct Take {
    /// Late news of an earlier recording is dropped.
    turn: u64,
    stage: Stage,
}

#[derive(Default)]
enum Stage {
    #[default]
    None,
    Opening(Recording),
    Recording {
        recording: Recording,
        since: Instant,
        levels: VecDeque<f32>,
    },
    /// Closing, until the sound arrives.
    Closing,
    Ready {
        samples: Vec<f32>,
        at: f32,
        /// Plays for as long as it is held.
        playing: Option<Sender<f32>>,
        failed: bool,
    },
    Failed(String),
}

fn next_turn() -> u64 {
    static TURNS: AtomicU64 = AtomicU64::new(1);
    TURNS.fetch_add(1, Ordering::Relaxed)
}

fn record(app: &mut App, _: &mut Tx) {
    let Some(handle) = app.handle.clone() else { return };
    let order = microphone::order(client::settings(app));
    let turn = next_turn();
    crate::voice::cancel(app);
    crate::read_aloud::stop(app);
    let recording = microphone::record(order, None, move |event| {
        handle.update(move |app: &mut App, _: &mut Tx| heard(app, turn, event));
    });
    state(app).take = Take { turn, stage: Stage::Opening(recording) };
}

fn heard(app: &mut App, turn: u64, event: Event) {
    let take = &mut state(app).take;
    if take.turn != turn {
        return;
    }
    let stage = std::mem::take(&mut take.stage);
    take.stage = match (event, stage) {
        (Event::Started, Stage::Opening(recording)) => {
            Stage::Recording { recording, since: Instant::now(), levels: VecDeque::new() }
        }
        (Event::Level(level), Stage::Recording { recording, since, mut levels }) => {
            if levels.len() == BARS {
                levels.pop_front();
            }
            levels.push_back(level);
            if since.elapsed().as_secs_f32() >= SECONDS {
                recording.finish();
                Stage::Closing
            } else {
                Stage::Recording { recording, since, levels }
            }
        }
        (Event::Failed(why), _) => Stage::Failed(why),
        (Event::Finished(samples), _) if samples.is_empty() => {
            Stage::Failed("No audio was recorded. Try again.".into())
        }
        (Event::Finished(samples), _) => {
            Stage::Ready { samples, at: 0.0, playing: None, failed: false }
        }
        (_, stage) => stage,
    };
    // The first access can bring devices to light.
    if matches!(state(app).take.stage, Stage::Ready { .. }) {
        refresh_microphones(app);
    }
}

fn finish(app: &mut App, _: &mut Tx) {
    let stage = &mut state(app).take.stage;
    match std::mem::replace(stage, Stage::Closing) {
        Stage::Recording { recording, .. } => recording.finish(),
        // Nothing was heard yet, so there is nothing to keep.
        _ => *stage = Stage::None,
    }
}

fn clock(seconds: f32) -> String {
    let seconds = seconds.max(0.0) as u32;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn test(app: &App) -> El {
    let c = &app.colors;
    let stage = &app.get::<VoicePage>().take.stage;
    let button = match stage {
        Stage::Opening(_) | Stage::Recording { .. } | Stage::Closing => {
            Button::new(t(app, "Stop", &[]))
                .lead(Icon::Square)
                .disabled(matches!(stage, Stage::Closing))
                .on_press(finish)
        }
        Stage::Ready { .. } => {
            Button::new(t(app, "Record again", &[])).lead(Icon::RotateCcw).on_press(record)
        }
        Stage::None | Stage::Failed(_) => {
            Button::new(t(app, "Record", &[])).lead(Icon::Mic).on_press(record)
        }
    };
    let button = button.key("microphone-test-button").size(ButtonSize::Sm).build(app);
    let about = "Record ten seconds and play it back. The audio stays on this device.";
    let row_ = SettingsRow::new("microphone-test", t(app, "Test microphone", &[]))
        .description(t(app, about, &[]))
        .control(button);
    let time = |now: f32, all: f32| {
        let words = format!("{} / {}", clock(now), clock(all));
        text(words).font(font::SMALL).color(c.text_muted).nowrap()
    };
    let panel = match stage {
        Stage::None => return row_.build(app),
        Stage::Failed(why) => {
            let why = text(t(app, why, &[])).font(font::SMALL).color(c.error).wrap();
            row().grow(1.0).w(0.0).child(why.role("alert"))
        }
        Stage::Opening(_) | Stage::Closing => {
            row().grow(1.0).child(quiet(app, t(app, "Opening microphone…", &[])))
        }
        Stage::Recording { since, levels, .. } => {
            let elapsed = since.elapsed().as_secs_f32().min(SECONDS);
            row()
                .grow(1.0)
                .w(0.0)
                .gap(12.0)
                .items_center()
                .child(waveform(app, levels))
                .child(time(elapsed, SECONDS))
        }
        Stage::Ready { samples, at, playing, failed } => {
            let all = samples.len() as f32 / RATE as f32;
            let (glyph, label) = match playing {
                Some(_) => (Icon::Pause, "Pause recording"),
                None => (Icon::Play, "Play recording"),
            };
            let toggle = Button::icon(glyph, t(app, label, &[]))
                .key("microphone-test-play")
                .size(ButtonSize::Sm)
                .on_press(|app, _| toggle(app));
            let track = if *failed {
                let why = "Could not play this recording. Try recording again.";
                text(t(app, why, &[])).font(font::SMALL).color(c.error).wrap().role("alert")
            } else {
                let label = t(app, "Recording playback position", &[]);
                let key = "microphone-test-position";
                slider(app, key, label, at.min(all), 0.0..=all, 0.01, |app, to, _, _| seek(app, to))
            };
            row()
                .grow(1.0)
                .w(0.0)
                .gap(12.0)
                .items_center()
                .child(toggle.build(app))
                .child(el().grow(1.0).w(0.0).child(track))
                .child(time(*at, all))
        }
    };
    let label = match stage {
        Stage::Ready { .. } => "Discard recording",
        _ => "Cancel microphone test",
    };
    let close = Button::icon(Icon::X, t(app, label, &[]))
        .key("microphone-test-close")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(|app, _| state(app).take = Take::default());
    let panel = row()
        .w_full()
        .min_h(44.0)
        .pl(12.0)
        .pr(6.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .border(1.0, c.hairline)
        .child(panel)
        .child(close.build(app));
    row_.below(panel).build(app)
}

fn waveform(app: &App, levels: &VecDeque<f32>) -> El {
    let color = app.colors.text;
    let bar = |at: usize| {
        let level = (levels.len() + at).checked_sub(BARS).map_or(0.0, |at| levels[at]);
        let height = 20.0 * (0.15 + 0.85 * level);
        el().w(2.0).h(height).radius(1.0).fill(color.alpha(0.3 + level * 0.55))
    };
    let bars = row().h(20.0).gap(2.0).items_center().children((0..BARS).map(bar));
    row().grow(1.0).w(0.0).h(20.0).clip_x().justify_end().a11y_hidden().child(bars)
}

fn toggle(app: &mut App) {
    let Some(handle) = app.handle.clone() else { return };
    let take = &mut state(app).take;
    let turn = take.turn;
    let Stage::Ready { samples, at, playing, failed } = &mut take.stage else { return };
    if playing.take().is_some() {
        return;
    }
    *failed = false;
    if *at >= samples.len() as f32 / RATE as f32 - 0.05 {
        *at = 0.0;
    }
    *playing = Some(playback::play(samples.clone(), *at, move |event| {
        handle.update(move |app: &mut App, _: &mut Tx| {
            let take = &mut state(app).take;
            let Stage::Ready { samples, at, playing, failed } = &mut take.stage else { return };
            if take.turn != turn || playing.is_none() {
                return;
            }
            match event {
                playback::Event::At(now) => *at = now,
                playback::Event::Done => {
                    *at = samples.len() as f32 / RATE as f32;
                    *playing = None;
                }
                playback::Event::Failed => {
                    *failed = true;
                    *playing = None;
                }
            }
        });
    }));
}

fn seek(app: &mut App, to: f32) {
    if let Stage::Ready { at, playing, .. } = &mut state(app).take.stage {
        *at = to;
        if let Some(playing) = playing {
            _ = playing.send(to);
        }
    }
}

fn shortcut(app: &App) -> El {
    let id = "dictation-shortcut-mode";
    let mode = &client::settings(app).voice_shortcut_mode;
    let auto = t_in(app, "dictation shortcut mode", "Auto", &[]);
    let held = "dictation shortcut mode: record while the key is held";
    let hold = t_in(app, held, "Hold", &[]);
    let tapped = "dictation shortcut mode: tap to start and stop";
    let toggle = t_in(app, tapped, "Toggle", &[]);
    let about = match mode {
        VoiceShortcutMode::Auto => "Tap to toggle, hold to talk",
        VoiceShortcutMode::Hold => "Record while held",
        VoiceShortcutMode::Toggle => "Tap to start, tap to stop",
    };
    let options = vec![
        (VoiceShortcutMode::Auto, auto),
        (VoiceShortcutMode::Hold, hold),
        (VoiceShortcutMode::Toggle, toggle),
    ];
    let label = t(app, "Dictation shortcut mode", &[]);
    let picker = choice(app, id, &label, options, Some(mode), 120.0, |app, mode, tx| {
        client::update(app, tx, |settings| settings.voice_shortcut_mode = mode);
    });
    let changed = *mode != VoiceShortcutMode::Auto;
    device_row(app, id, "Dictation shortcut", "", changed, |settings| {
        settings.voice_shortcut_mode = VoiceShortcutMode::Auto;
    })
    .description(format!("{}.", t(app, about, &[])))
    .control(picker)
    .build(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_microphone_lands_where_it_was_let_go() {
        let held = |dy| Held { key: "b".into(), from: 1, dy };
        assert_eq!([-90.0, -19.0, 21.0, 500.0].map(|dy| held(dy).to(4)), [0, 1, 2, 3]);
        let device = |id: &str| VoiceMicrophone::Device { device_id: id.into(), label: id.into() };
        let mut order = vec![device("a"), VoiceMicrophone::Default, device("c")];
        place(&mut order, "a", 2);
        let keys: Vec<&str> = order.iter().map(microphone::key).collect();
        assert_eq!(keys, ["default", "c", "a"]);
    }
}
