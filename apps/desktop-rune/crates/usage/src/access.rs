//! Asking whether this app may read an agent's records, on the page or from beside a meter.

use rune::{El, TextStyle, Tx, col, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::{server, t};
use t3_ui::{
    Button, ButtonKind, Dialog, Toast, Toggle, agent_icon, close, font, open, separator, toast,
};

use crate::limits::driver_name;
use crate::look::{MEDIUM, muted};
use crate::state::{AccessPrompt, Usage};

const DIALOG: &str = "usage-access";

/// The page's content until every agent has an answer.
pub fn question(app: &App, prompts: &[AccessPrompt], height: f32) -> El {
    let c = &app.colors;
    let title = text(t!(app, "Show agent usage?")).font(TextStyle::new(20.0, 600.0).lh(28.0));
    let about = text(intro(app)).font(font::BODY).color(c.text_muted).wrap();
    let [deny, allow] = answers(app, prompts, false);
    let question = col()
        .key("usage-access-question")
        .w_full()
        .max_w(384.0)
        .gap(20.0)
        .child(
            col().w_full().gap(4.0).child(title.color(c.text_strong).role("heading")).child(about),
        )
        .child(rows(app, prompts))
        .child(
            row().w_full().gap(8.0).justify_end().child(deny.build(app)).child(allow.build(app)),
        );
    col().w_full().min_h((height * 0.7).min(544.0)).items_center().justify_center().child(question)
}

fn intro(app: &App) -> String {
    t!(app, "T3 Code reads these from each agent, system-wide. Pick which agents to allow.")
}

/// What access lets the app read, as the note beside an agent's switch.
fn reads(app: &App, driver: &str) -> String {
    match driver {
        "claudeAgent" | "grok" | "antigravity" => t!(app, "Session history and sign-in"),
        "opencode" => t!(app, "Usage database and Go key"),
        "cursor" => t!(app, "Account usage from Cursor"),
        _ => t!(app, "Session history"),
    }
}

fn rows(app: &App, prompts: &[AccessPrompt]) -> El {
    let c = &app.colors;
    let usage = app.get::<Usage>();
    let groups: Vec<&[AccessPrompt]> =
        prompts.chunk_by(|a, b| a.environment == b.environment).collect();
    let several = groups.len() > 1;
    let agent = |prompt: &AccessPrompt| {
        let known = server::provider(app, &prompt.environment, &prompt.instance);
        let name = known.and_then(|known| known.display_name.as_deref()).map(str::trim);
        let name = name.filter(|name| !name.is_empty()).unwrap_or(driver_name(&prompt.driver));
        let key = prompt.key();
        let on = !usage.declined.contains(&key);
        let switch = Toggle::new(format!("usage-access-{key}"), name.to_owned(), on)
            .hide_label()
            .disabled(usage.saving_access)
            .on_change(move |app: &mut App, on, tx: &mut Tx| {
                let declined = &mut app.get_mut::<Usage>().declined;
                if on {
                    declined.remove(&key)
                } else {
                    declined.insert(key.clone())
                };
                tx.animated();
            })
            .switch(app);
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(text(name.to_owned()).font(MEDIUM).color(c.text).truncate())
            .child(muted(app, reads(app, &prompt.driver)));
        row()
            .w_full()
            .items_center()
            .gap(12.0)
            .px(14.0)
            .py(12.0)
            .child(agent_icon(app, &prompt.driver, 20.0))
            .child(words)
            .child(switch)
    };
    let groups = groups.into_iter().map(|group| {
        let mut card = col().w_full().radius(12.0).border(1.0, c.hairline).fill(c.surface);
        for (index, prompt) in group.iter().enumerate() {
            card = card.children((index > 0).then(|| separator(app))).child(agent(prompt));
        }
        let label = several.then(|| {
            text(group[0].label.clone()).font(font::SMALL_MEDIUM).color(c.text_muted).px(4.0)
        });
        col().w_full().gap(8.0).children(label).child(card)
    });
    col().w_full().gap(16.0).children(groups)
}

fn answers(app: &App, prompts: &[AccessPrompt], in_dialog: bool) -> [Button; 2] {
    let usage = app.get::<Usage>();
    let none = prompts.iter().all(|prompt| usage.declined.contains(&prompt.key()));
    let answer = |allow: bool| {
        let prompts = prompts.to_vec();
        move |app: &mut App, tx: &mut Tx| save(app, tx, &prompts, allow, in_dialog)
    };
    let deny = Button::new(t!(app, "Don't allow"))
        .key("usage-access-deny")
        .kind(ButtonKind::Outline)
        .disabled(usage.saving_access)
        .on_press(answer(false));
    let allow = Button::new(t!(app, "Allow"))
        .key("usage-access-allow")
        .primary()
        .disabled(usage.saving_access || none)
        .on_press(answer(true));
    [deny, allow]
}

/// Saves an answer for every agent, so none is asked about again.
fn save(app: &mut App, tx: &mut Tx, prompts: &[AccessPrompt], allow: bool, in_dialog: bool) {
    if app.get::<Usage>().saving_access || prompts.is_empty() {
        return;
    }
    let usage = app.get_mut::<Usage>();
    usage.saving_access = true;
    usage.access_saves = prompts.len();
    usage.access_failure = None;
    tx.animated();
    for prompt in prompts {
        let allowed = allow && !app.get::<Usage>().declined.contains(&prompt.key());
        let known = &server::settings(app, &prompt.environment).provider_instances;
        let mut instance = match known.get(&prompt.instance) {
            Some(known) => json!(known),
            None => json!({ "driver": prompt.driver }),
        };
        instance["usageAccess"] = if allowed { "allowed" } else { "denied" }.into();
        let change =
            json!({ "operation": "upsert", "instanceId": prompt.instance, "instance": instance });
        let payload = json!({ "patch": {}, "providerInstanceMutation": change });
        app.call(&prompt.environment, "server.updateSettings", payload, move |app, tx, result| {
            let usage = app.get_mut::<Usage>();
            usage.access_saves -= 1;
            if let Err(why) = result {
                usage.access_failure = Some(why.to_string());
            }
            if usage.access_saves == 0 {
                saved(app, tx, in_dialog);
            }
            tx.animated();
        });
    }
}

fn saved(app: &mut App, tx: &mut Tx, in_dialog: bool) {
    let usage = app.get_mut::<Usage>();
    usage.saving_access = false;
    match usage.access_failure.take() {
        Some(why) => {
            let title = t!(app, "Could not save usage access");
            toast(app, tx, Toast::error(title).description(why));
        }
        None if in_dialog => close(app, tx, DIALOG),
        None => {}
    }
}

/// Asks about one agent from outside the page.
pub fn ask(app: &mut App, tx: &mut Tx, prompt: AccessPrompt) {
    app.get_mut::<Usage>().asked = vec![prompt];
    open(app, tx, DIALOG);
}

pub fn dialog(app: &App) {
    let prompts = &app.get::<Usage>().asked;
    Dialog::new(DIALOG, t!(app, "Show agent usage?")).description(intro(app)).width(448.0).build(
        app,
        |dialog| {
            let [deny, allow] = answers(app, prompts, true);
            dialog.child(rows(app, prompts)).action(deny).action(allow)
        },
    );
}
