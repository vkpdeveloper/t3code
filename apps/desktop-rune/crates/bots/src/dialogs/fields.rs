//! Form parts more than one of the dialogs has.

use rune::{El, TextEdit, Tx, row};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, input, text_area};

use crate::model::Voice;

pub const NAME: usize = 48;
pub const INSTRUCTIONS: usize = 8000;
pub const ANTI_JOBS: usize = 4000;
pub const VOICE: usize = 300;

/// Where a field's text is held.
pub type Place = fn(&mut App) -> &mut TextEdit;

/// Cuts what was typed or pasted past the server's limit.
pub fn keep_within(edit: &mut TextEdit, most: usize) {
    if edit.text.chars().count() > most {
        *edit = TextEdit::new(edit.text.chars().take(most).collect::<String>());
    }
}

pub fn area(app: &App, key: &str, label: String, edit: &TextEdit, most: usize, place: Place) -> El {
    text_area(edit, label, 3, 8)
        .on_edit(place)
        .on_change(move |app: &mut App, _: &mut Tx| keep_within(place(app), most))
        .build(&app.kit)
        .key(key)
}

pub fn line(
    app: &App,
    key: &str,
    label: String,
    edit: &TextEdit,
    most: usize,
    place: Place,
    placeholder: String,
) -> El {
    input(edit, label, FieldSize::Md)
        .placeholder(placeholder)
        .on_edit(place)
        .on_change(move |app: &mut App, _: &mut Tx| keep_within(place(app), most))
        .build(&app.kit)
        .key(key)
}

/// A few words of which one can be on.
pub fn choices(
    app: &App,
    key: &str,
    label: String,
    options: &[(&'static str, String)],
    on: Option<&str>,
    pick: impl Fn(&mut App, &mut Tx, &'static str) + Clone + 'static,
) -> El {
    let button = |(id, words): &(&'static str, String)| {
        let (id, pick) = (*id, pick.clone());
        Button::new(words.clone())
            .key(id)
            .kind(ButtonKind::Secondary)
            .size(ButtonSize::Sm)
            .pressed(on == Some(id))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                pick(app, tx, id);
                tx.animated();
            })
            .build(app)
    };
    row()
        .key(key)
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .role("group")
        .label(label)
        .children(options.iter().map(button))
}

pub fn voices(app: &App) -> [(&'static str, String); 5] {
    let named = |id, words| (id, t_in(app, "how a bot talks", words, &[]));
    [
        named("plain", "Plain"),
        named("warm", "Warm"),
        named("playful", "Playful"),
        named("formal", "Formal"),
        named("genz", "Gen Z"),
    ]
}

/// How it talks: one of the presets, the user's own words, or both. Picking the one that is on
/// clears it.
pub fn voice(
    app: &App,
    preset: Option<&str>,
    custom: &TextEdit,
    place: Place,
    pick: impl Fn(&mut App, &mut Tx, &'static str) + Clone + 'static,
) -> El {
    let label = t(app, "Talking style", &[]);
    let words = t(app, "Or in your own words", &[]);
    let presets = choices(app, "voice-preset", label, &voices(app), preset, pick);
    let own = line(app, "voice-custom", words.clone(), custom, VOICE, place, words);
    rune::col().w_full().gap(8.0).child(presets).child(own)
}

/// A voice as the server takes it, null when neither part is set.
pub fn voice_value(preset: Option<&str>, custom: &str) -> Value {
    let custom = custom.trim();
    if preset.is_none() && custom.is_empty() {
        return Value::Null;
    }
    json!(Voice {
        preset: preset.map(Into::into),
        custom: (!custom.is_empty()).then(|| custom.to_owned()),
    })
}
