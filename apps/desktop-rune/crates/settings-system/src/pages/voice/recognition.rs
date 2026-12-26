//! The language spoken and how the transcript is made.

use rune::El;
use t3_core::{App, EnvironmentId};
use t3_prefs::client;
use t3_prefs::{t, t_in};
use t3_ui::{CONTROL_WIDTH, FieldSize, Select, SelectOption, SettingsRow};

use super::models::quiet;
use super::{VoicePage, engine, switch_row};
use crate::pages::scoped::device_row;
use crate::voice::consent::Destination;
use crate::voice::languages;
use crate::voice::speech::{SpeechStatus, cloud_languages, effective_language};

pub fn status<'a>(app: &'a App, server: Option<&EnvironmentId>) -> Option<&'a SpeechStatus> {
    let status = app.get::<VoicePage>().catalogs.get(server?)?.status.as_ref()?;
    status.supported.then_some(status)
}

pub fn language(app: &App, server: Option<&EnvironmentId>, cloud: bool) -> Option<El> {
    let status = status(app, server);
    if status.is_none() && !cloud {
        let catalog = app.get::<VoicePage>().catalogs.get(server?);
        let loading = catalog.is_none_or(super::catalog::Catalog::loading);
        return loading.then(|| {
            let about = t(app, "Checking which languages the model supports…", &[]);
            let title = t(app, "Language", &[]);
            SettingsRow::new("speech-language-loading", title).description(about).build(app)
        });
    }
    let about = match status {
        None => t(app, "The provider detects your language automatically.", &[]),
        Some(status) => {
            let words = if status.supports_language_detection {
                "{model} detects the language automatically."
            } else {
                "{model} uses one fixed language."
            };
            t(app, words, &[("model", status.model.as_str().into())])
        }
    };
    let offered;
    let (spoken, detects) = match status {
        Some(status) => (&status.languages, status.supports_language_detection),
        None => {
            offered = cloud_languages();
            (&offered, true)
        }
    };
    let changed = client::settings(app).speech_language != "auto";
    let row = device_row(app, "speech-language", "Language", "", changed, |settings| {
        settings.speech_language = "auto".into();
    });
    Some(row.description(about).control(picker(app, spoken, detects)).build(app))
}

/// What the closed picker says for the language `asked` for.
fn shown(app: &App, spoken: &[String], detects: bool, asked: &str) -> String {
    let effective = effective_language(spoken, detects, asked);
    let name = languages::name(effective);
    if asked == "auto" {
        return match effective {
            "auto" => t(app, "Auto-detect", &[]),
            _ => t(app, "Auto ({language})", &[("language", name.into())]),
        };
    }
    if spoken.iter().any(|known| known == asked) {
        return languages::name(asked).to_owned();
    }
    let effective = if effective == "auto" { t(app, "Auto-detect", &[]) } else { name.to_owned() };
    let missing = languages::name(asked);
    let missing = t(app, "{language} unavailable", &[("language", missing.into())]);
    format!("{effective} ({missing})")
}

fn picker(app: &App, spoken: &[String], detects: bool) -> El {
    let asked = &client::settings(app).speech_language;
    let label = shown(app, spoken, detects, asked);
    let mut known: Vec<&String> = spoken.iter().collect();
    known.sort_by_key(|code| languages::name(code));
    let mut select = Select::new("speech-language-select", t(app, "Transcription language", &[]))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .current(asked);
    if asked == "auto" {
        select = select.option("auto", label);
    } else {
        select = select.option("auto", t_in(app, "automatic language detection", "Auto", &[]));
        if !spoken.contains(asked) {
            select = select.item(SelectOption::new(asked, label).disabled(true));
        }
    }
    for code in known {
        select = select.option(code, languages::name(code));
    }
    select
        .on_change(|app, code, tx| {
            let code = code.to_owned();
            client::update(app, tx, |settings| settings.speech_language = code);
        })
        .build(app)
}

pub fn rows(app: &App, server: Option<&EnvironmentId>, cloud: Option<&Destination>) -> Vec<El> {
    let settings = client::settings(app);
    let status = status(app, server);
    let mut rows = Vec::new();
    if status.is_some_and(|status| status.supports_translation) {
        rows.push(switch_row(
            app,
            [
                "speech-translate",
                "Translate to English",
                "Speak any language and get English text.",
            ],
            settings.speech_translate_to_english,
            true,
            |settings, on| settings.speech_translate_to_english = on,
            |settings| settings.speech_translate_to_english = false,
            false,
        ));
    }
    let openai = cloud.is_some_and(|to| to.provider() == Some("openai"));
    rows.push(switch_row(
        app,
        [
            "speech-silence-filtering",
            "Silence filtering",
            if openai {
                "OpenAI handles silence itself."
            } else {
                "Skip silence and background noise before transcribing."
            },
        ],
        settings.speech_silence_filtering,
        !openai,
        |settings, on| settings.speech_silence_filtering = on,
        |settings| settings.speech_silence_filtering = true,
        true,
    ));
    rows.push(switch_row(
        app,
        ["remove-filler-words", "Remove filler words", "Drop “um” and “uh” from transcripts."],
        settings.speech_remove_filler_words,
        true,
        |settings, on| settings.speech_remove_filler_words = on,
        |settings| settings.speech_remove_filler_words = true,
        true,
    ));
    if let (Some(server), Some(status)) = (server, status) {
        rows.extend(engine::rows(app, server, status));
    }
    rows
}

/// Why a server cannot transcribe, for the rows that need it to.
pub fn unsupported(app: &App, status: &SpeechStatus) -> El {
    let words = "This environment can’t transcribe audio: {reason}.";
    quiet(app, t(app, words, &[("reason", status.reason.as_str().into())]))
}
