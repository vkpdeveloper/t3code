//! A bot's settings. Every change saves as it is made: a text once its field is left.

use std::collections::HashMap;

use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::{TimeField, TimeFieldState};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use t3_core::{App, Route, intent};
use t3_model_picker::ModelSelect;
use t3_prefs::types::ModelSelection;
use t3_prefs::{Arg, server, t, t_in};
use t3_store::{Id, Store};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, Toggle, checkbox, close, font, input,
    labelled,
};

use super::add_pet::For;
use super::fields::{self, ANTI_JOBS, INSTRUCTIONS, NAME, area, choices};
use super::{held, held_mut, pet_grid, teach};
use crate::data::{self, BotRef, bot, change, put, thread_of};
use crate::model::Bot;
use crate::{clock, copy};

pub const DIALOG: &str = "bot-settings";
const DELETE: &str = "bot-delete";
const MOST_RUNS: u32 = 1000;
const QUIET: (&str, &str) = ("22:00", "08:00");
const FAILED: &str = "Could not save it";

#[derive(Default)]
pub struct Editing {
    at: Option<BotRef>,
    name: TextEdit,
    instructions: TextEdit,
    anti_jobs: TextEdit,
    voice: TextEdit,
    cap: TextEdit,
    from: Option<TimeFieldState>,
    to: Option<TimeFieldState>,
    delete_files: bool,
    deleting: bool,
    /// Texts the server did not take. They go again when the dialog closes, now or next time.
    unsaved: HashMap<BotRef, Map<String, Value>>,
}

fn editing(app: &mut App) -> &mut Editing {
    &mut held_mut(app).settings
}

/// The bot the dialog is about, while it exists.
fn current(app: &App) -> Option<(&BotRef, &Bot)> {
    let at = held(app).settings.at.as_ref()?;
    Some((at, bot(app, at)?))
}

pub fn open(app: &mut App, tx: &mut Tx, at: &BotRef) {
    let Some(bot) = bot(app, at).cloned() else { return };
    let unsaved = std::mem::take(&mut editing(app).unsaved);
    let left = unsaved.get(at);
    let typed = |key: &str, saved: &str| {
        let text = left.and_then(|it| it.get(key)).and_then(Value::as_str);
        TextEdit::new(text.unwrap_or(saved))
    };
    let voice = bot.voice.as_ref().and_then(|it| it.custom.clone()).unwrap_or_default();
    let voice = left.and_then(|it| it.get("voice")?["custom"].as_str()).unwrap_or(&voice);
    let quiet = bot.quiet_hours.as_ref();
    *editing(app) = Editing {
        at: Some(at.clone()),
        name: typed("name", &bot.name),
        instructions: typed("instructions", &bot.instructions),
        anti_jobs: typed("antiJobs", &bot.anti_jobs),
        voice: TextEdit::new(voice),
        cap: TextEdit::new(bot.daily_run_cap.map(|cap| cap.to_string()).unwrap_or_default()),
        from: Some(clock::field(quiet.map_or(QUIET.0, |it| &it.from))),
        to: Some(clock::field(quiet.map_or(QUIET.1, |it| &it.to))),
        delete_files: false,
        deleting: false,
        unsaved,
    };
    t3_ui::open(app, tx, DIALOG);
}

pub fn choose_pet(app: &mut App, tx: &mut Tx, pet: &Id) {
    save(app, tx, json!({ "pet": pet }));
}

/// Changes the bot here at once and on its server, and takes it back when that fails.
fn save(app: &mut App, tx: &mut Tx, patch: Value) {
    let Some((at, bot)) = current(app) else { return };
    let (at, before) = (at.clone(), json!(bot));
    let patched = |bot: &Bot, patch: &Value| {
        let mut fields = json!(bot);
        for (key, value) in patch.as_object().into_iter().flatten() {
            fields[key] = value.clone();
        }
        serde_json::from_value::<Bot>(fields).ok()
    };
    if let Some(after) = patched(bot, &patch) {
        put(app, tx, &at.environment, after);
    }
    let keys: Vec<_> = patch.as_object().into_iter().flat_map(|it| it.keys().cloned()).collect();
    if let Some(unsaved) = editing(app).unsaved.get_mut(&at) {
        unsaved.retain(|key, _| !keys.contains(key));
    }
    let sent = patch.clone();
    let to = at.clone();
    change(app, &at, "bots.update", patch, FAILED, move |app, tx, done| {
        if done {
            return;
        }
        let old: Map<_, _> = keys.iter().map(|key| (key.clone(), before[key].clone())).collect();
        let undone = data::bot(app, &to).and_then(|bot| patched(bot, &Value::Object(old)));
        if let Some(bot) = undone {
            put(app, tx, &to.environment, bot);
        }
        let typed = ["name", "instructions", "antiJobs", "voice"];
        let left = sent.as_object().into_iter().flatten();
        let left = left.filter(|(key, _)| typed.contains(&key.as_str()));
        let unsaved = editing(app).unsaved.entry(to).or_default();
        unsaved.extend(left.map(|(key, value)| (key.clone(), value.clone())));
    });
}

/// Saves the texts that differ from what the bot has.
fn save_texts(app: &mut App, tx: &mut Tx) {
    let Some((_, bot)) = current(app) else { return };
    let state = &held(app).settings;
    let mut patch = Map::new();
    let name = state.name.text.trim();
    if !name.is_empty() && name != bot.name {
        patch.insert("name".into(), json!(name));
    }
    let instructions = state.instructions.text.trim();
    if instructions != bot.instructions.trim() {
        patch.insert("instructions".into(), json!(instructions));
    }
    let anti_jobs = state.anti_jobs.text.trim();
    if anti_jobs != bot.anti_jobs.trim() {
        patch.insert("antiJobs".into(), json!(anti_jobs));
    }
    let voice = bot.voice.as_ref();
    if state.voice.text.trim() != voice.and_then(|it| it.custom.as_deref()).unwrap_or("") {
        let preset = voice.and_then(|it| it.preset.as_deref());
        patch.insert("voice".into(), fields::voice_value(preset, &state.voice.text));
    }
    let cap = state.cap.text.trim().parse::<u32>().ok().map(|cap| cap.clamp(1, MOST_RUNS));
    if cap != bot.daily_run_cap {
        patch.insert("dailyRunCap".into(), json!(cap));
        editing(app).cap = TextEdit::new(cap.map(|cap| cap.to_string()).unwrap_or_default());
    }
    if !patch.is_empty() {
        save(app, tx, Value::Object(patch));
    }
}

/// Saves when the field inside is left.
fn saves(field: El) -> El {
    col().w_full().child(field).on_focus_within_change(|app: &mut App, within, tx: &mut Tx| {
        if !within {
            save_texts(app, tx);
        }
    })
}

pub fn draw(app: &App) {
    let Some((at, bot)) = current(app) else { return };
    let state = &held(app).settings;
    let title = t(app, "Bot settings", &[]);
    Dialog::new(DIALOG, title).locked(state.deleting).on_close(save_texts).build(app, |dialog| {
        dialog
            .child(about(app, state, at, bot))
            .child(chat(app, at, bot))
            .child(alone(app, state, at, bot))
            .child(notifications(app, state, at, bot))
            .child(watching(app, bot))
            .child(ending(app, state, at))
    });
    ask_delete(app, state, bot);
}

fn about(app: &App, state: &Editing, at: &BotRef, bot: &Bot) -> El {
    let name = t(app, "Name", &[]);
    let name_field = fields::line(
        app,
        "bot-name",
        name.clone(),
        &state.name,
        NAME,
        |app| &mut editing(app).name,
        String::new(),
    );
    let grid = pet_grid::view(app, &at.environment, &bot.pet, For::Settings, choose_pet);
    let taught = at.clone();
    let teach = Button::new(t(app, "Teach a motion", &[]))
        .key("teach")
        .lead(Icon::PawPrint)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(move |app: &mut App, tx: &mut Tx| teach::open(app, tx, &taught));
    let pet = col().w_full().gap(4.0).child(grid).child(row().child(teach.build(app)));
    let does = t(app, "What it does", &[]);
    let does_field =
        area(app, "bot-instructions", does.clone(), &state.instructions, INSTRUCTIONS, |app| {
            &mut editing(app).instructions
        });
    let not = t(app, "Things it must not do", &[]);
    let not_field = area(app, "bot-anti-jobs", not.clone(), &state.anti_jobs, ANTI_JOBS, |app| {
        &mut editing(app).anti_jobs
    });
    let preset = bot.voice.as_ref().and_then(|it| it.preset.as_deref());
    let voice = fields::voice(app, preset, &state.voice, |app| &mut editing(app).voice, pick_voice);
    col()
        .w_full()
        .gap(16.0)
        .child(labelled(app, name, saves(name_field), None))
        .child(labelled(app, t(app, "Pet", &[]), pet, None))
        .child(labelled(app, does, saves(does_field), None))
        .child(labelled(app, t(app, "How it talks", &[]), saves(voice), None))
        .child(labelled(app, not, saves(not_field), None))
}

fn pick_voice(app: &mut App, tx: &mut Tx, preset: &'static str) {
    let Some((_, bot)) = current(app) else { return };
    let on = bot.voice.as_ref().and_then(|it| it.preset.as_deref()) == Some(preset);
    let voice = fields::voice_value((!on).then_some(preset), &held(app).settings.voice.text);
    save(app, tx, json!({ "voice": voice }));
}

fn group(app: &App, title: String) -> El {
    let c = &app.colors;
    let title = text(title).font(font::SMALL_MEDIUM).color(c.text_muted);
    let line = el().w_full().h(1.0).fill(c.hairline);
    col().w_full().gap(16.0).child(line).child(title)
}

fn switched(app: &App, key: &str, label: String, on: bool, set: fn(bool) -> Value) -> El {
    let toggle = Toggle::new(key, label.clone(), on)
        .on_change(move |app: &mut App, on, tx: &mut Tx| save(app, tx, set(on)))
        .switch(app);
    between(app, label, toggle)
}

fn between(app: &App, label: String, control: El) -> El {
    let label = text(label).font(font::ROW).color(app.colors.text).wrap().grow(1.0).shrink();
    row().w_full().min_h(32.0).gap(12.0).items_center().child(label).child(control)
}

/// The store and the preferences each have their own type for what the server sends as one.
fn same_model<T: DeserializeOwned + Default>(model: &impl Serialize) -> T {
    serde_json::to_value(model).and_then(serde_json::from_value).unwrap_or_default()
}

fn chat(app: &App, at: &BotRef, bot: &Bot) -> El {
    let thread = thread_of(at, bot);
    let live = app.get::<Store>().thread(&thread).map(|it| same_model(&it.model_selection));
    let model: ModelSelection = live.unwrap_or_else(|| same_model(&bot.model_selection));
    let picker = ModelSelect::new("bot-chat", &*at.environment).current(Some(&model)).on_change(
        move |app, tx, model| {
            t3_store::set_model(app, tx, &thread, same_model(&model), |app, tx, done| {
                if let Err(error) = done {
                    copy::say_failed(app, tx, FAILED, &error);
                }
            });
        },
    );
    let label = t(app, "Model for chat", &[]);
    group(app, t_in(app, "a bot's settings for its chat", "Chat", &[])).child(labelled(
        app,
        label,
        row().child(picker.build(app)),
        None,
    ))
}

fn alone(app: &App, state: &Editing, at: &BotRef, bot: &Bot) -> El {
    let own = bot.routine_model_selection.as_ref();
    let model: ModelSelection = same_model(own.unwrap_or(&bot.model_selection));
    let picker = ModelSelect::new("bot-alone", &*at.environment)
        .current(Some(&model))
        .on_change(|app, tx, model| save(app, tx, json!({ "routineModelSelection": model })));
    let same = own.map(|_| {
        Button::new(t(app, "Same as chat", &[]))
            .key("same")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .on_press(|app: &mut App, tx: &mut Tx| {
                save(app, tx, json!({ "routineModelSelection": null }));
            })
            .build(app)
    });
    let models = row().gap(8.0).flex_wrap().items_center().child(picker.build(app)).children(same);
    let effort = |id, words| (id, t_in(app, "reasoning effort", words, &[]));
    let efforts = [
        effort("low", "Low"),
        effort("medium", "Medium"),
        effort("high", "High"),
        effort("xhigh", "Extra High"),
    ];
    let thinks = t(app, "How hard it thinks", &[]);
    let limit = Some(&*bot.reasoning_limit);
    let efforts = choices(app, "effort", thinks.clone(), &efforts, limit, |app, tx, id| {
        save(app, tx, json!({ "reasoningLimit": id }));
    });
    let most = t(app, "Most runs per day", &[]);
    let cap = input(&state.cap, most.clone(), FieldSize::Md)
        .placeholder(t(app, "No limit", &[]))
        .on_edit(|app: &mut App| &mut editing(app).cap)
        .on_change(|app: &mut App, _: &mut Tx| {
            let cap = &mut editing(app).cap;
            if cap.text.contains(|c: char| !c.is_ascii_digit()) {
                *cap = TextEdit::new(cap.text.replace(|c: char| !c.is_ascii_digit(), ""));
            }
        })
        .build(&app.kit)
        .key("bot-cap");
    let today = bot.runs_today.map(|runs| {
        let count = [("count", Arg::from(i64::from(runs)))];
        text(t(app, "{count} today", &count)).font(font::ROW).color(app.colors.text_muted)
    });
    let cap = row().gap(12.0).items_center().child(row().w(128.0).child(cap)).children(today);
    let whole = t(app, "Keeps the whole chat in mind", &[]);
    group(app, t(app, "When it works alone", &[]))
        .child(labelled(app, t(app, "Model", &[]), models, None))
        .child(labelled(app, thinks, efforts, None))
        .child(labelled(app, most, saves(cap), None))
        .child(switched(
            app,
            "whole-chat",
            whole,
            bot.remember_whole_conversation,
            |on| json!({ "rememberWholeConversation": on }),
        ))
}

fn save_quiet(app: &mut App, tx: &mut Tx, on: bool) {
    let Some((at, bot)) = current(app) else { return };
    let state = &held(app).settings;
    let read = |field: &Option<TimeFieldState>| field.as_ref().and_then(clock::read);
    let hours = match (on, read(&state.from), read(&state.to)) {
        (false, ..) => Value::Null,
        (true, Some(from), Some(to)) => {
            let saved = bot.quiet_hours.as_ref();
            if saved.is_some_and(|it| it.from == from && it.to == to) {
                return;
            }
            json!({ "from": from, "to": to, "timeZone": clock::zone_at(app, &at.environment) })
        }
        // A time that is only half typed is not one yet.
        _ => return,
    };
    save(app, tx, json!({ "quietHours": hours }));
}

fn notifications(app: &App, state: &Editing, at: &BotRef, bot: &Bot) -> El {
    let mute = t_in(app, "turns a bot's notifications off", "Mute", &[]);
    let mute = switched(app, "mute", mute, bot.muted, |on| json!({ "muted": on }));
    let group = group(app, t(app, "Notifications", &[])).child(mute);
    if !server::capability(app, &at.environment, "botCare") {
        return group;
    }
    let label = t(app, "Quiet hours", &[]);
    let toggle = Toggle::new("quiet", label.clone(), bot.quiet_hours.is_some())
        .on_change(|app: &mut App, on, tx: &mut Tx| save_quiet(app, tx, on))
        .switch(app);
    let time = |key: &str, label: &str, field: &Option<TimeFieldState>, place| {
        let place: fn(&mut App) -> &mut Option<TimeFieldState> = place;
        field.as_ref().map(|field| {
            TimeField::new(field)
                .key(key)
                .label(t(app, label, &[]))
                .width(Some(112.0))
                .on_edit(move |app: &mut App| {
                    place(app).get_or_insert_with(|| clock::field(QUIET.0))
                })
                .build(&app.kit)
        })
    };
    let hours = bot.quiet_hours.is_some().then(|| {
        row()
            .key("quiet-hours")
            .gap(8.0)
            .items_center()
            .children(time("from", "Quiet hours start", &state.from, |app| &mut editing(app).from))
            .child(text("-").font(font::ROW).color(app.colors.text_muted))
            .children(time("to", "Quiet hours end", &state.to, |app| &mut editing(app).to))
            .on_focus_within_change(|app: &mut App, within, tx: &mut Tx| {
                if !within {
                    save_quiet(app, tx, true);
                }
            })
    });
    group.child(col().w_full().gap(8.0).child(between(app, label, toggle)).children(hours))
}

fn watching(app: &App, bot: &Bot) -> El {
    let label = t(app, "Follow every session on this machine", &[]);
    group(app, t_in(app, "which sessions a bot follows", "Watching", &[])).child(switched(
        app,
        "watch-all",
        label,
        bot.watches_machine(),
        |on| json!({ "watchAll": if on { "machine" } else { "off" } }),
    ))
}

fn ending(app: &App, state: &Editing, at: &BotRef) -> El {
    let c = &app.colors;
    let machine = copy::machine_name(app, &at.environment).unwrap_or_default();
    let machine = text(machine).font(font::ROW).color(c.text_muted).truncate();
    let delete = Button::new(t(app, "Delete bot", &[]))
        .key("delete")
        .lead(Icon::Trash2)
        .kind(ButtonKind::GhostDanger)
        .size(ButtonSize::Sm)
        .disabled(state.deleting)
        .on_press(|app: &mut App, tx: &mut Tx| {
            editing(app).delete_files = false;
            t3_ui::open(app, tx, DELETE);
        });
    col()
        .w_full()
        .gap(16.0)
        .child(el().w_full().h(1.0).fill(c.hairline))
        .child(between(app, t(app, "Machine", &[]), machine))
        .child(row().child(delete.build(app)))
}

fn ask_delete(app: &App, state: &Editing, bot: &Bot) {
    let words = "Delete {name}? Its routines go too. Its chat is archived.";
    let title = t(app, words, &[("name", Arg::from(&*bot.name))]);
    Dialog::new(DELETE, title).alert().width(420.0).build(app, |dialog| {
        let label = t(app, "Also delete its files and memory", &[]);
        let files = checkbox(app, "delete-files", label, state.delete_files, |app, on, tx| {
            editing(app).delete_files = on;
            tx.animated();
        });
        let delete = Button::new(t(app, "Delete bot", &[]))
            .key("delete-bot")
            .kind(ButtonKind::Danger)
            .on_press(delete);
        dialog.child(files).cancel(t(app, "Cancel", &[])).action(delete)
    });
}

fn delete(app: &mut App, tx: &mut Tx) {
    let Some((at, _)) = current(app) else { return };
    let at = at.clone();
    let payload = json!({ "deleteFiles": held(app).settings.delete_files });
    editing(app).deleting = true;
    close(app, tx, DELETE);
    let failed = "Could not delete the bot.";
    let gone = at.clone();
    change(app, &at, "bots.delete", payload, failed, move |app, tx, done| {
        editing(app).deleting = false;
        if done {
            close(app, tx, DIALOG);
            data::forget(app, tx, &gone);
            app.emit(tx, intent::Navigate(Route::Home));
        }
        tx.animated();
    });
}
