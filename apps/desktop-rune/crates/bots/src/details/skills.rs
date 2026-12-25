//! What the bot learned to do.

use rune::{El, Tx, col, el, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::{Arg, t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, Confirm, Icon, confirm, font, icon, open_link};

use super::{Part, details, listed, opens, read_part, row_actions, row_button, set_saving, small};
use crate::data::{BotRef, ask, thread_of};
use crate::model::{Bot, Skill};
use crate::{composer, events};

pub fn view(app: &App, at: &BotRef, bot: &Bot) -> El {
    listed(app, Part::Skills, &details(app).skills, |skills| {
        if skills.is_empty() {
            return none(app);
        }
        col().w_full().children(skills.iter().map(|skill| row_of(app, at, bot, skill)))
    })
}

fn none(app: &App) -> El {
    let button =
        |button: Button| button.kind(ButtonKind::Secondary).size(ButtonSize::Xs).build(app);
    let teach = Button::new(t(app, "Teach it something", &[])).key("teach").on_press(
        |app: &mut App, tx: &mut Tx| {
            let context = "start of a message to a bot; what it should learn follows";
            let words = t_in(app, context, "Learn how to ", &[]);
            composer::write(app, tx, &words);
        },
    );
    let browse = Button::new(t(app, "Browse skills", &[]))
        .key("browse")
        .on_press(|app: &mut App, tx: &mut Tx| open_link(app, tx, "https://skills.sh"));
    col()
        .gap(8.0)
        .child(small(app, t(app, "No skills yet", &[])))
        .child(row().gap(6.0).child(button(teach)).child(button(browse)))
}

fn row_of(app: &App, at: &BotRef, bot: &Bot, skill: &Skill) -> El {
    let c = &app.colors;
    let count = [("count", Arg::from(i64::from(skill.uses)))];
    let uses = t(app, if skill.uses == 1 { "{count} use" } else { "{count} uses" }, &count);
    let (thread, path) = (thread_of(at, bot), skill.path.clone());
    let name = opens(app, skill.name.clone(), font::SMALL, c.text, move |app, tx| {
        events::open_file(app, tx, &thread, &path);
    });
    let about = skill.description.clone();
    let name = if about.is_empty() { name } else { name.help(about) };
    let label = t(app, "Delete {name}", &[("name", Arg::from(&*skill.name))]);
    let (to, bot_name, skill_name) = (at.clone(), bot.name.clone(), skill.name.clone());
    let key = format!("skill-{}", skill.name);
    let remove = row_button("delete", Icon::Trash2, label, ButtonKind::GhostDanger)
        .disabled(details(app).saving.contains(&key))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            ask_delete(app, tx, &to, &bot_name, &skill_name);
        });
    let actions = row_actions(&key, vec![remove.build(app)]);
    row()
        .key(key)
        .hover_group()
        .w_full()
        .h(28.0)
        .gap(6.0)
        .items_center()
        .child(icon(Icon::Box, 14.0).color(c.text_muted))
        .child(name)
        .child(el().grow(1.0))
        .child(text(uses).font(font::SMALL).color(c.text_muted))
        .child(actions)
}

fn ask_delete(app: &mut App, tx: &mut Tx, at: &BotRef, bot: &str, skill: &str) {
    let words = "{name} will not be able to do this any more. The skill's saved data stays.";
    let (at, name) = (at.clone(), skill.to_owned());
    let question =
        Confirm::new(t(app, "Delete the skill \"{name}\"?", &[("name", Arg::from(skill))]))
            .body(t(app, words, &[("name", Arg::from(bot))]))
            .action(t(app, "Delete", &[]))
            .danger()
            .on_confirm(move |app, tx| {
                let key = format!("skill-{name}");
                set_saving(app, tx, &key, true);
                let payload = json!({ "botId": at.bot, "name": name });
                let failed = "Could not delete the skill";
                let environment = at.environment.clone();
                ask(app, &environment, "bots.skillDelete", payload, failed, move |app, tx, _| {
                    set_saving(app, tx, &key, false);
                    read_part(app, Part::Skills);
                });
            });
    confirm(app, tx, question);
}
