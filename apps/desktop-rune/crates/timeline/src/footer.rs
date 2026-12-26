//! The line under an answer: when it came, and what can be done with it.

use rune::{El, row, text};
use t3_core::intent::AddContext;
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, t, tr};
use t3_store::{Item, Status, Store};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, motion};

use crate::derive::Row;
use crate::state::row_key;

#[derive(Clone, Copy, PartialEq)]
pub enum Shown {
    OnHover,
    Always,
}

/// How an answer that did not finish ended, in a word.
pub fn ended(app: &App, status: Status) -> El {
    let label = match status {
        Status::Failed => "Failed",
        Status::Cancelled => "Cancelled",
        _ => "Interrupted",
    };
    let failed = status == Status::Failed;
    let ink = if failed { app.colors.error } else { app.colors.text_muted };
    text(t(app, label, &[])).font(font::SMALL).color(ink)
}

/// A few words that name a passage: its start, on one line.
pub fn excerpt(passage: &str) -> String {
    const LONGEST: usize = 60;
    let words = passage.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words,
    }
}

fn text_of(app: &App, thread: &ThreadRef, item: &str) -> String {
    let detail = app.get::<Store>().detail(thread);
    detail.and_then(|it| it.item(item)?.text().map(str::to_owned)).unwrap_or_default()
}

pub fn footer(app: &App, thread: &ThreadRef, of: &Row, item: &Item, shown: Shown) -> El {
    let c = &app.colors;
    let detail = app.get::<Store>().detail(thread);
    let has_text = item.text().is_some_and(|text| !text.trim().is_empty());
    let action = |icon, label: &str, key: &str| {
        Button::icon(icon, t(app, label, &[]))
            .key(format!("{key}:{}", item.id))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
    };

    let copy = has_text.then(|| {
        let (thread, id) = (thread.clone(), item.id.clone());
        let label = t(app, "Copy", &[]);
        let key = format!("copy:{id}");
        t3_ui::copy_button(app, &key, &label, ButtonSize::Xs, move |app| text_of(app, &thread, &id))
    });
    let run = item.run_id.as_ref().and_then(|run| detail?.run(run));
    let agent = app.get::<Store>().thread(thread);
    let read_only = agent.is_some_and(|it| it.is_provider_subagent());
    let embedded_agent = t3_core::ChatPane::of(app, thread) == t3_core::ChatPane::Side
        && agent.is_some_and(|it| it.is_subagent());
    let fork = run
        .filter(|run| !embedded_agent && !read_only && run.status == Status::Completed)
        .map(|run| {
            let (thread, run) = (thread.clone(), run.id.clone());
            action(Icon::GitFork, "Fork from this response", "fork")
                .on_press(move |app, tx| t3_timeline_user::fork_from_run(app, tx, &thread, &run))
                .build(app)
        });
    let reply = (has_text && !read_only).then(|| {
        let (thread, id) = (thread.clone(), item.id.clone());
        action(Icon::Reply, "Reply to this response", "reply")
            .on_press(move |app, tx| {
                let body = text_of(app, &thread, &id);
                let label = excerpt(&body);
                app.emit(tx, AddContext { thread: thread.clone(), label, body });
            })
            .build(app)
    });
    let badge =
        (item.status != Status::Completed && !item.is_streaming()).then(|| ended(app, item.status));
    let words = tr(app);
    let time = text(words.day_time(item.updated_at.0, now_ms()))
        .font(font::SMALL.features("'tnum' 1"))
        .color(c.text_faint)
        .help(words.full_time(item.updated_at.0));
    let actions = row().ml(-5.0).gap(2.0).children(copy).children(fork).children(reply);
    let line = row().min_h(24.0).gap(8.0).center_y().children(badge).child(actions).child(time);
    match shown {
        Shown::Always => line,
        Shown::OnHover => {
            motion::reveal_on_hover(line, row_key(t3_core::ChatPane::of(app, thread), &of.key))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn an_excerpt_is_one_short_line() {
        assert_eq!(excerpt("  The index\n\nloads once. "), "The index loads once.");
        let long = excerpt(&"é ".repeat(100));
        assert!(long.chars().count() <= 61 && long.ends_with("é…"), "{long}");
    }
}
