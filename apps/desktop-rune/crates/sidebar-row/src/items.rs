//! The pieces a row is made of, in whatever order the person's layout puts them.

use rune::{Color, El, Side, TextStyle, Tx, row, text};
use t3_core::intent::Panel;
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t};
use t3_ui::{Icon, agent_icon, agent_mark, font, icon, machine_icon};

use crate::layout::{Item, Token};
use crate::pull_requests::{self, has_badge};
use crate::status::Facts;
use crate::{RowLook, actions};

/// Everything a row is drawn from.
pub struct RowView<'a> {
    pub app: &'a App,
    pub target: &'a ThreadRef,
    pub facts: Facts<'a>,
    pub look: RowLook,
    pub providers: Vec<&'a str>,
    pub machine: Machine<'a>,
}

#[derive(Hash)]
pub struct Machine<'a> {
    pub label: &'a str,
    pub kind: &'a str,
}

pub fn machine<'a>(app: &'a App, environment: &str) -> Machine<'a> {
    let label = app.environments.get(environment).map_or("", |it| it.label.as_str());
    let own = server::settings(app, environment).environment_icon.map(|it| it.as_str());
    let reported = || {
        let config = server::config(app, environment)?;
        config.get("environment")?.get("platform")?.get("machine")?.as_str()
    };
    Machine { label, kind: own.or_else(reported).unwrap_or("server") }
}

/// The logos a row shows: up to two agents the thread left, then the one it runs on.
pub fn providers<'a>(app: &'a App, target: &ThreadRef, facts: &Facts<'a>) -> Vec<&'a str> {
    let current = &facts.thread.provider_instance_id;
    let history = &facts.thread.provider_instance_history;
    let driver = |instance: &'a str| match server::provider(app, &target.environment, instance) {
        Some(provider) => Some(provider.driver.as_ref()),
        None => agent_mark(instance).map(|_| instance),
    };
    let mut left: Vec<&str> =
        history.iter().rev().filter(|it| *it != current).filter_map(|it| driver(it)).collect();
    left.dedup();
    left.truncate(2);
    left.reverse();
    left.into_iter().chain(driver(current)).collect()
}

impl RowView<'_> {
    pub fn has(&self, item: Item) -> bool {
        let thread = self.facts.thread;
        match item {
            Item::Title | Item::Time | Item::Spacer => true,
            Item::ProjectIcon | Item::ProjectName => self.facts.project.is_some(),
            Item::Environment => !self.machine.label.is_empty(),
            Item::Branch => thread.branch.as_ref().is_some_and(|branch| !branch.is_empty()),
            // Nothing in the app keeps count of a thread's running terminals yet.
            Item::Terminals => false,
            Item::PullRequest => has_badge(thread),
            Item::Issues => !thread.issues.is_empty(),
            Item::Agents => !self.providers.is_empty(),
            Item::Subagents => thread.running_subagent_count.is_some_and(|count| count > 0),
        }
    }

    pub fn recedes(&self) -> bool {
        !self.look.selected && !self.look.marked && self.facts.recedes()
    }

    /// Steps back until the pointer is on the row, when the thread asks for nothing.
    pub fn quiet(&self, item: El) -> El {
        if self.recedes() { item.group_opacity(0.6, 1.0) } else { item }
    }

    /// Any item but the title and the time, which the row places itself.
    pub fn item(&self, token: Token) -> Option<El> {
        let (app, thread) = (self.app, self.facts.thread);
        let c = &app.colors;
        if !self.has(token.item) {
            return None;
        }
        let drawn = match token.item {
            Item::Title | Item::Time => return None,
            Item::Spacer => return Some(row().grow(1.0).min_w(0.0)),
            Item::Terminals => return None,
            Item::ProjectIcon => {
                t3_images::project(app, &self.target.environment, self.facts.project?, 16.0)
            }
            Item::ProjectName => text(self.facts.project?.title.clone())
                .font(font::SMALL)
                .color(c.text_muted)
                .truncate()
                .shrink(),
            Item::Environment => {
                let glyph = machine_icon(app, self.machine.kind, 12.0);
                self.labelled(glyph, self.machine.label, token.second, false)
            }
            Item::Branch => {
                let glyph = icon(Icon::GitBranch, 12.0).color(c.text_faint);
                self.labelled(glyph, thread.branch.as_deref()?, token.second, true)
            }
            Item::PullRequest => self.pull_request()?,
            Item::Issues => self.issues()?,
            Item::Agents => self.agents(),
            Item::Subagents => self.subagents(),
        };
        Some(self.quiet(drawn))
    }

    /// A glyph with its words, or the glyph alone with the words on hover.
    fn labelled(&self, glyph: El, words: &str, compact: bool, path: bool) -> El {
        let c = &self.app.colors;
        if compact {
            return row().center().child(glyph).role("img").label(words).help(words);
        }
        let words = text(words).font(font::SMALL).color(c.text_muted).shrink().min_w(0.0);
        let words = if path { words.elide_middle() } else { words.truncate() };
        row().gap(4.0).items_center().shrink().min_w(0.0).child(glyph).child(words)
    }

    /// A small link that opens something about the thread beside it.
    fn badge(
        &self,
        key: &str,
        glyph: Option<El>,
        words: String,
        color: Color,
        label: String,
        open: impl Fn(&mut App, &mut Tx, &ThreadRef) + 'static,
    ) -> El {
        let target = self.target.clone();
        row()
            .key(key.to_owned())
            .h(16.0)
            .gap(3.0)
            .items_center()
            .radius(4.0)
            .children(glyph)
            .child(text(words).font(numbers(font::TINY)).color(color))
            .role("link")
            .label(label.clone())
            .help(label)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 0.0, self.app.colors.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| open(app, tx, &target))
    }

    fn pull_request(&self) -> Option<El> {
        let badge = pull_requests::badge(self.app, self.facts.thread)?;
        let glyph = icon(badge.icon, 12.0).color(badge.color);
        let url = badge.url;
        let open = move |app: &mut App, tx: &mut Tx, thread: &ThreadRef| {
            actions::open_pull_request(app, tx, thread, &url);
        };
        Some(self.badge("pull-request", Some(glyph), badge.text, badge.color, badge.label, open))
    }

    fn issues(&self) -> Option<El> {
        let issues = &self.facts.thread.issues;
        let first = issues.first()?;
        let key = first.display_key.trim_start_matches('#');
        let words = match issues.len() {
            1 => key.to_owned(),
            count => format!("+{count}"),
        };
        let args =
            [("key", first.display_key.as_str().into()), ("title", first.title.as_str().into())];
        let label = t(self.app, "Issue {key}: {title}", &args);
        let c = &self.app.colors;
        let url = first.url.clone();
        let glyph = icon(Icon::CircleDot, 12.0).color(c.text_faint);
        Some(self.badge(
            "issue",
            Some(glyph),
            words,
            c.text_muted,
            label,
            move |app, tx, thread| {
                let environment = thread.environment.clone();
                actions::open_beside(
                    app,
                    tx,
                    thread,
                    Panel::Issue { environment, url: url.clone() },
                );
            },
        ))
    }

    fn subagents(&self) -> El {
        let c = &self.app.colors;
        let count = i64::from(self.facts.thread.running_subagent_count.unwrap_or_default());
        let label =
            if count == 1 { "{count} subagent running" } else { "{count} subagents running" };
        let label = t(self.app, label, &[("count", count.into())]);
        row()
            .gap(3.0)
            .items_center()
            .child(icon(Icon::Bot, 12.0).color(c.link))
            .child(text(count.to_string()).font(numbers(font::TINY)).color(c.text_muted))
            .role("img")
            .label(label.clone())
            .help(label)
    }

    fn agents(&self) -> El {
        let last = self.providers.len().saturating_sub(1);
        let logos = self.providers.iter().enumerate().map(|(at, driver)| {
            if at == last {
                row().child(agent_icon(self.app, driver, 14.0)).opacity(0.7)
            } else {
                row().child(agent_icon(self.app, driver, 12.0)).opacity(0.35)
            }
        });
        row().gap(2.0).items_center().children(logos)
    }

    /// What stands in the corner: what the thread is doing, or when it last did something.
    pub fn corner(&self, icon_only: bool) -> El {
        let c = &self.app.colors;
        let line = row().key("status").h(20.0).gap(4.0).items_center();
        let Some(mark) = self.facts.mark(self.app) else {
            let ago = text(self.facts.ago(self.app)).font(numbers(font::TINY)).color(c.text_faint);
            return self.quiet(line.child(ago));
        };
        let glyph = icon(mark.icon, 14.0).color(mark.color);
        if icon_only {
            return line.child(glyph).role("img").label(mark.label.clone()).help_side(Side::Top);
        }
        let since = mark.since.map(|since| {
            let words = self.facts.duration(self.app, since);
            text(words).font(numbers(font::TINY_MEDIUM)).color(mark.color)
        });
        let words = text(mark.label).font(font::TINY_MEDIUM).color(mark.color);
        line.child(glyph).child(words).children(since)
    }
}

/// Digits of one width, so a running time does not shake its neighbours.
pub fn numbers(style: TextStyle) -> TextStyle {
    style.features("'tnum' 1")
}
