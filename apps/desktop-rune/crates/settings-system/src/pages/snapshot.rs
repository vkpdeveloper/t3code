//! Pictures of other windows: whether they are on, the shortcut and the sound.

use rune::{Cx, El, Key, KeyEvent, KeyPlatform, Tx};
use t3_core::App;
use t3_desktop::{Sound, play_sound, snapshot_available, snapshot_problem};
use t3_prefs::client::{self, ClientSettingsChanged, SnapShotShortcut, SnapShotSound};
use t3_prefs::types::KeyShortcut;
use t3_prefs::{keys, t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, SettingsRow, SettingsSection, menu,
};

use super::scoped::{device_locked, device_row, device_switch};
use super::{page, words};

const RECORDER: &str = "snap-shot-shortcut-record";

#[derive(Default)]
struct Recorder {
    on: bool,
    /// A key was pressed on its own.
    needs_modifier: bool,
    /// Recorded and not saved yet.
    candidate: Option<KeyShortcut>,
}

pub fn register(app: &mut App) {
    app.insert(Recorder::default());
    keys::suspend(app, |app, tx| app.get::<Recorder>().on && tx.focus_within(RECORDER));
    app.on::<ClientSettingsChanged>(|app, _, change| {
        if change.before.snap_shot_shortcut != client::settings(app).snap_shot_shortcut {
            *app.get_mut::<Recorder>() = Recorder::default();
        }
    });
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    let settings = client::settings(app);
    let on = settings.snap_shot_enabled;
    let available = snapshot_available();
    let status = match () {
        () if !available => Some(t(app, "Not supported on this platform.", &[])),
        () if !on => Some(t(app, "Turn this on to set up snapshots.", &[])),
        () => None,
    };
    let about = "Capture a window and attach it to your current draft.";
    let mut enabled = device_row(app, "snap-shot-enabled", "SnapShots", about, on, |settings| {
        settings.snap_shot_enabled = false;
    });
    if let Some(status) = status {
        enabled = enabled.status(words::faint(app, status));
    }
    if available {
        enabled = enabled.control(device_switch(
            app,
            "snap-shot-enabled",
            "Enable snapshots",
            on,
            |settings, on| settings.snap_shot_enabled = on,
        ));
    }
    let mut section = SettingsSection::new("").row(enabled.build(app));
    if on && available {
        section = section.row(shortcut(app).build(app)).row(sound(app).build(app));
    }
    page([section.build(app)])
}

fn saved(app: &App) -> Option<KeyShortcut> {
    match &client::settings(app).snap_shot_shortcut {
        SnapShotShortcut::Keys(keys) => Some(keys.clone()),
        SnapShotShortcut::Modifiers(_) => None,
    }
}

fn shortcut(app: &App) -> SettingsRow {
    let recorder = app.get::<Recorder>();
    let shown = recorder.candidate.clone().or_else(|| saved(app));
    let taken = recorder.candidate.as_ref().and_then(|keys| taken_by(app, keys));
    let status = if recorder.on {
        Some(if recorder.needs_modifier {
            t(app, "Try a shortcut such as Ctrl+Shift+2.", &[])
        } else {
            t(app, "Press your shortcut. Esc cancels.", &[])
        })
    } else if let Some(command) = &taken {
        let command = command.as_str().into();
        Some(t(app, "T3 Code already uses this for \"{command}\".", &[("command", command)]))
    } else if recorder.candidate.is_some() {
        None
    } else if shown.is_none() {
        Some(t(app, "Try a shortcut such as Ctrl+Shift+2.", &[]))
    } else {
        snapshot_problem(app).map(str::to_owned)
    };
    let label = match shown.as_ref().and_then(KeyShortcut::chord) {
        _ if recorder.on => t(app, "Press shortcut…", &[]),
        Some(chord) => chord.label_on(KeyPlatform::current()),
        None => t(app, "Choose shortcut", &[]),
    };
    let record = Button::new(label)
        .key(RECORDER)
        .kind(if recorder.on { ButtonKind::Secondary } else { ButtonKind::Outline })
        .size(ButtonSize::Sm)
        .disabled(device_locked(app).is_some())
        .on_press(|app, tx| {
            let recorder = app.get_mut::<Recorder>();
            *recorder = Recorder { on: !recorder.on, ..Recorder::default() };
            tx.focus(RECORDER, false);
            tx.animated();
        })
        .build(app)
        .on_key(record)
        .on_focus_lost(|app: &mut App, tx: &mut Tx| {
            app.get_mut::<Recorder>().on = false;
            tx.animated();
        });
    let mut control = rune::row().gap(8.0).items_center().child(record);
    if let Some(candidate) = recorder.candidate.clone() {
        let save = Button::new(t(app, "Save", &[]))
            .key("snap-shot-shortcut-save")
            .primary()
            .size(ButtonSize::Sm)
            .disabled(taken.is_some())
            .on_press(move |app, tx| {
                let keys = SnapShotShortcut::Keys(candidate.clone());
                client::update(app, tx, |settings| settings.snap_shot_shortcut = keys);
            });
        let cancel = Button::new(t(app, "Cancel", &[]))
            .key("snap-shot-shortcut-cancel")
            .ghost()
            .size(ButtonSize::Sm)
            .on_press(|app, tx| {
                *app.get_mut::<Recorder>() = Recorder::default();
                tx.animated();
            });
        control = control.child(save.build(app)).child(cancel.build(app));
    }
    let row = device_row(
        app,
        "snap-shot-shortcut",
        "Capture shortcut",
        "Capture the window you're using without switching apps.",
        false,
        |_| (),
    );
    let row = row.control(control);
    match status {
        Some(status) => row.status(words::faint(app, status)),
        None => row,
    }
}

fn record(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !app.get::<Recorder>().on || matches!(event.key, Key::Tab) {
        return false;
    }
    let mods = event.mods;
    let held = mods.cmd || mods.ctrl || mods.alt || mods.shift || mods.logo;
    let pressed = keys::recorded(event, tx).and_then(|chord| from_wire(&keys::wire_text(&chord)?));
    let current = saved(app);
    let recorder = app.get_mut::<Recorder>();
    if matches!(event.key, Key::Escape) {
        *recorder = Recorder::default();
    } else if let Some(pressed) = pressed {
        // Without a modifier it would take that key from every app.
        if held {
            let candidate = Some(pressed).filter(|pressed| Some(pressed) != current.as_ref());
            *recorder = Recorder { candidate, ..Recorder::default() };
        } else {
            recorder.needs_modifier = true;
        }
    }
    tx.animated();
    true
}

/// `mod+shift+2` as the settings keep it.
fn from_wire(written: &str) -> Option<KeyShortcut> {
    let (held, key) = match written.strip_suffix("++") {
        Some(held) => (held, "+"),
        None => written.rsplit_once('+').unwrap_or(("", written)),
    };
    let key = if key == "space" { " " } else { key };
    let mut shortcut = KeyShortcut { key: key.into(), ..KeyShortcut::default() };
    for held in held.split('+').filter(|held| !held.is_empty()) {
        match held {
            "mod" => shortcut.mod_key = true,
            "ctrl" => shortcut.ctrl_key = true,
            "meta" => shortcut.meta_key = true,
            "alt" => shortcut.alt_key = true,
            "shift" => shortcut.shift_key = true,
            _ => return None,
        }
    }
    Some(shortcut)
}

/// The command of this app that already has the keys.
fn taken_by(app: &App, shortcut: &KeyShortcut) -> Option<String> {
    let clash = keys::conflicts(app, &shortcut.chord()?, "").pop()?;
    Some(command_label(&clash.command))
}

/// `commandPalette.toggle` as "Command Palette: Toggle".
fn command_label(command: &str) -> String {
    let title = |part: &str| {
        let mut words = String::new();
        for (at, letter) in part.chars().enumerate() {
            if at == 0 {
                words.extend(letter.to_uppercase());
            } else if letter == '-' {
                words.push(' ');
            } else {
                if letter.is_uppercase() || words.ends_with(' ') {
                    words = words.trim_end().to_owned() + " ";
                    words.extend(letter.to_uppercase());
                    continue;
                }
                words.push(letter);
            }
        }
        words
    };
    command.split('.').map(title).collect::<Vec<_>>().join(": ")
}

fn sound(app: &App) -> SettingsRow {
    let settings = client::settings(app);
    let chosen = settings.snap_shot_play_sound.then_some(settings.snap_shot_sound);
    let name = |sound: Option<SnapShotSound>| match sound {
        None => t_in(app, "snapshot sound turned off", "Off", &[]),
        Some(SnapShotSound::SoftPop) => t(app, "Whoosh (Default)", &[]),
        Some(SnapShotSound::CameraShutter) => {
            t_in(app, "name of a camera-shutter sound", "Click", &[])
        }
    };
    let trigger = Button::new(name(chosen))
        .key("snap-shot-sound-open")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .trail(Icon::ChevronDown)
        .disabled(device_locked(app).is_some())
        .build(app);
    let pick = |sound: Option<SnapShotSound>| {
        MenuItem::new(name(sound)).radio(chosen == sound).on_select(move |app, tx| {
            client::update(app, tx, |settings| {
                settings.snap_shot_play_sound = sound.is_some();
                settings.snap_shot_sound = sound.unwrap_or(settings.snap_shot_sound);
            });
        })
    };
    let hear = |label: &str, sound: SnapShotSound| {
        MenuItem::new(t(app, label, &[]))
            .icon(Icon::Play)
            .keep_open()
            .on_select(move |app, _| play_sound(app, Sound::SnapShot(sound)))
    };
    let choice = menu(app, "snap-shot-sound-menu", trigger, |menu| {
        menu.placement(Placement::BottomEnd)
            .item(pick(None))
            .item(pick(Some(SnapShotSound::SoftPop)))
            .item(pick(Some(SnapShotSound::CameraShutter)))
            .separator()
            .item(hear("Play Whoosh", SnapShotSound::SoftPop))
            .item(hear("Play Click", SnapShotSound::CameraShutter))
    });
    let changed = chosen != Some(SnapShotSound::SoftPop);
    let about = "Choose the sound played when capture starts.";
    device_row(app, "snap-shot-sound", "Capture sound", about, changed, |settings| {
        settings.snap_shot_play_sound = true;
        settings.snap_shot_sound = SnapShotSound::SoftPop;
    })
    .control(choice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_keys_are_kept_as_the_settings_write_them() {
        let keys = from_wire("mod+shift+2").unwrap();
        assert_eq!((keys.key.as_str(), keys.mod_key, keys.shift_key), ("2", true, true));
        assert_eq!(from_wire("ctrl++").unwrap().key, "+");
        assert_eq!(from_wire("alt+space").unwrap().key, " ");
        assert_eq!(
            from_wire("f5").unwrap(),
            KeyShortcut { key: "f5".into(), ..Default::default() }
        );
    }

    #[test]
    fn a_command_reads_as_words() {
        assert_eq!(command_label("commandPalette.toggle"), "Command Palette: Toggle");
        assert_eq!(command_label("thread.pull-request"), "Thread: Pull Request");
    }
}
