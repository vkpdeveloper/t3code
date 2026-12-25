//! The voice, its speed, what it skips, and a sample.

use rune::{El, el};
use t3_core::App;
use t3_prefs::{client, t, t_in};
use t3_ui::{
    Button, ButtonSize, CONTROL_WIDTH, ComboboxOption, FieldSize, SearchSelect, Select, SettingsRow,
};

use super::{Model, change};
use crate::pages::controls::text_field;
use crate::pages::scoped::{device_locked, device_row, device_switch};
use crate::read_aloud::{self as reader, SPEEDS};

pub const SAMPLE: &str = "read-aloud-preview";
pub const VOICE: &str = "read-aloud-voice";

pub fn voice(app: &App, model: Option<&Model>) -> El {
    let saved = &client::settings(app).read_aloud.voice;
    let name = t(app, "Read-aloud voice", &[]);
    let voices = model.map(|model| &model.voices).filter(|voices| !voices.is_empty());
    let field = if let (Some(model), Some(voices)) = (model, voices) {
        // An empty id would read as "nothing chosen".
        let default = ComboboxOption::new("default", t_in(app, "default voice", "Default", &[]));
        let voices = voices.iter().map(|id| {
            ComboboxOption::new(format!("voice:{id}"), model.voice_names.get(id).unwrap_or(id))
        });
        let current =
            if saved.is_empty() { "default".to_owned() } else { format!("voice:{saved}") };
        let now = saved.clone();
        SearchSelect::new("read-aloud-voice-select", name)
            .options(std::iter::once(default).chain(voices).collect())
            .current(current)
            .placeholder(saved.as_str())
            .search_placeholder(t(app, "Search voices", &[]))
            .empty(t(app, "No voice matches.", &[]))
            .width(CONTROL_WIDTH)
            .on_change(move |app, id, tx| {
                let voice = id.strip_prefix("voice:").unwrap_or_default();
                if voice != now {
                    change(app, tx, |settings| settings.voice = voice.to_owned());
                }
            })
            .build(app)
            .h(t3_ui::CONTROL_HEIGHT)
    } else {
        let hint = t(app, "Default voice", &[]);
        let field = text_field(app, VOICE, name, saved, hint, |app, voice, tx| {
            change(app, tx, |settings| settings.voice = voice);
        });
        el().w(CONTROL_WIDTH).child(field)
    };
    let title = t_in(app, "the speaker voice used to read text aloud", "Voice", &[]);
    let about = "An empty value uses the provider’s default voice.";
    SettingsRow::new("read-aloud-voice", title)
        .description(t(app, about, &[]))
        .locked(device_locked(app))
        .control(field)
        .build(app)
}

pub fn speed(app: &App) -> El {
    let speed = client::settings(app).read_aloud.speed;
    let times = |speed: f64| format!("{speed}×");
    let mut select = Select::new("read-aloud-speed-select", t(app, "Read-aloud speed", &[]))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .placeholder(times(speed))
        .current(speed.to_string());
    for option in SPEEDS {
        select = select.option(option.to_string(), times(option));
    }
    let select = select.on_change(|app, id, tx| {
        if let Ok(speed) = id.parse::<f64>() {
            change(app, tx, |settings| settings.speed = speed);
        }
    });
    device_row(app, "read-aloud-speed-row", "Speed", "Playback speed.", speed != 1.0, |settings| {
        settings.read_aloud.speed = 1.0;
    })
    .control(select.build(app))
    .build(app)
}

pub fn code_blocks(app: &App) -> El {
    let on = client::settings(app).read_aloud.skip_code_blocks;
    let id = "read-aloud-skip-code";
    let switch = device_switch(app, id, "Skip code blocks when reading", on, |settings, on| {
        settings.read_aloud.skip_code_blocks = on;
    });
    let about = "Read the prose and inline identifiers without narrating fenced code blocks.";
    device_row(app, id, "Skip code blocks", about, !on, |settings| {
        settings.read_aloud.skip_code_blocks = true;
    })
    .control(switch)
    .build(app)
}

pub fn sample(app: &App) -> El {
    let playing = reader::status(app, SAMPLE);
    let label = if playing.is_some() { "Stop preview" } else { "Play preview" };
    let button = Button::new(t(app, label, &[]))
        .key("read-aloud-sample")
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| {
            if playing.is_some() {
                return reader::stop(app);
            }
            let words = "This is T3 Code. Your agent’s response is ready to read aloud.";
            let words = t(app, words, &[]);
            reader::read_from(app, tx, SAMPLE, &words, 0);
        });
    let title = t_in(app, "noun, a sample of the voice", "Preview", &[]);
    SettingsRow::new("read-aloud-sample-row", title)
        .description(t(app, "Play a short sample using the selected speech provider.", &[]))
        .control(button.build(app))
        .build(app)
}
