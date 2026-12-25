//! Playing sound and video. One thing plays at a time.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use rune::{El, Player, PlayerState, Tx, row, text};
use rune_kit::{ControlSize, Slider};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font};

use crate::media::{self, Source};

#[derive(Default)]
pub(crate) struct Sounds {
    players: RefCell<HashMap<Source, Player>>,
    /// Pressed before its address was known, so it starts once it is.
    wanted: RefCell<Option<Source>>,
}

/// The player of a sound someone has started, if there is one.
pub(crate) fn sound(app: &App, source: &Source) -> Option<Player> {
    let sounds = app.get::<Sounds>();
    if sounds.wanted.borrow().as_ref() == Some(source) {
        start(app, source);
    }
    sounds.players.borrow().get(source).cloned()
}

pub(crate) fn toggle_sound(app: &App, source: &Source) {
    let known = app.get::<Sounds>().players.borrow().get(source).cloned();
    match known.filter(|player| !matches!(player.state(), PlayerState::Failed(_))) {
        Some(player) => toggle(app, &player),
        None => start(app, source),
    }
}

fn start(app: &App, source: &Source) {
    let sounds = app.get::<Sounds>();
    let Some(player) = media::player(app, source, true) else {
        *sounds.wanted.borrow_mut() = Some(source.clone());
        return;
    };
    *sounds.wanted.borrow_mut() = None;
    sounds.players.borrow_mut().insert(source.clone(), player.clone());
    toggle(app, &player);
}

pub(crate) fn toggle(app: &App, player: &Player) {
    if player.is_playing() {
        player.pause();
        return;
    }
    hush(app);
    player.play();
    follow(app, player.clone());
}

/// Pauses every sound, before something else is heard.
pub(crate) fn hush(app: &App) {
    app.get::<Sounds>().players.borrow().values().for_each(Player::pause);
}

/// Redraws the time while it plays, and stops with it.
fn follow(app: &App, player: Player) {
    t3_ui::after(app, Duration::from_millis(200), move |app, _| {
        media::changed(app);
        if player.is_playing() || player.state() == PlayerState::Loading {
            follow(app, player);
        }
    });
}

/// Minutes and seconds: 3:07.
pub(crate) fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    match whole / 3600 {
        0 => format!("{}:{:02}", whole / 60, whole % 60),
        hours => format!("{hours}:{:02}:{:02}", whole / 60 % 60, whole % 60),
    }
}

pub(crate) fn play_button(app: &App, key: &str, playing: bool) -> Button {
    let (icon, label) =
        if playing { (Icon::Pause, t!(app, "Pause")) } else { (Icon::Play, t!(app, "Play")) };
    Button::icon(icon, label).key(key).kind(ButtonKind::Ghost).size(ButtonSize::Compact)
}

/// Where it is, a bar to move through it, and its length.
pub(crate) fn progress(app: &App, key: &str, player: &Player) -> El {
    let c = &app.colors;
    let length = player.duration().unwrap_or(0.0);
    let at = player.time().min(length);
    let time = |seconds| text(clock(seconds)).font(font::TINY).color(c.text_muted);
    let moved = player.clone();
    let bar = Slider::new(format!("{key}-bar"), at as f32)
        .label(t!(app, "Seek"))
        .hide_label()
        .control_size(ControlSize::Mini)
        .fill()
        .range(0.0..=(length as f32).max(0.01))
        .step(0.01)
        .on_change_tx(move |app: &mut App, to: f32, done, _: &mut Tx| {
            if done {
                moved.seek(to.into())
            } else {
                moved.seek_fast(to.into())
            }
            media::changed(app);
        })
        .build(&app.kit);
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(time(at))
        .child(row().grow(1.0).min_w(0.0).child(bar))
        .child(time(length))
}
