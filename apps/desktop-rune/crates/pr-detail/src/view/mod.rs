//! The panel: a header that shrinks as you read, tabs, and the tab's content.

mod activity;
mod artifacts;
mod checks;
mod comments;
mod header;
mod menu;
mod merge;
mod people;
mod stack;
mod summary;

pub use menu::copy_number;

use rune::{Color, Cx, El, ScrollPos, ScrollSpec, Spring, SpringPair, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId, motion};
use t3_prefs::{now_ms, parse_time, t, tr};
use t3_ui::{
    Button, Empty, Icon, Segmented, Tone, error_state, font, icon, open_link, palette_color,
};

use crate::forge::Forge;
use crate::state::{self, Key, Pr, Tab, pr};
use crate::wire::{Actor, Detail, State};

/// Below this the panel drops what the menus also offer.
const NARROW: f32 = 520.0;
/// From here on the summary keeps people and labels in a column of their own.
const WIDE: f32 = 900.0;
/// Left and right of everything in the panel.
pub const PAD: f32 = 20.0;
/// Below this what sits beside the tabs is down to its icon.
const TIGHT: f32 = 420.0;
/// How far the header moves before the title folds away, so a fold never undoes itself.
const FOLD: f32 = 220.0;

/// What every part of an open pull request draws from.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub app: &'a App,
    pub key: &'a Key,
    pub pr: &'a Pr,
    pub detail: &'a Detail,
    pub forge: Forge,
    pub narrow: bool,
    pub width: f32,
}

impl Scene<'_> {
    pub fn tight(&self) -> bool {
        self.width < TIGHT
    }

    pub fn wide(&self) -> bool {
        self.width >= WIDE
    }

    /// A handler that knows which pull request it is about.
    pub fn on(
        &self,
        run: impl Fn(&mut App, &mut Tx, &Key) + 'static,
    ) -> impl Fn(&mut App, &mut Tx) + 'static {
        let key = self.key.clone();
        move |app, tx| run(app, tx, &key)
    }

    pub fn t(&self, source: &str) -> String {
        t(self.app, source, &[])
    }

    pub fn count(&self, source: &str, count: usize) -> String {
        t(self.app, source, &[("count", (count as i64).into())])
    }

    pub fn ago(&self, at: &str) -> String {
        parse_time(at).map_or(String::new(), |at| tr(self.app).ago(at, now_ms()))
    }

    /// Whether to say "fix in this thread": its composer is beside the panel.
    pub fn in_thread(&self) -> bool {
        crate::handoff::beside(self.app, self.key).is_some()
    }

    /// A person's name, leading to their page where the forge has one.
    pub fn person(&self, actor: Option<&Actor>) -> El {
        let c = &self.app.colors;
        let login = actor.map_or("ghost", |actor| &actor.login);
        let bot = actor.is_some_and(|actor| actor.is_bot == Some(true));
        let url =
            actor.and_then(|_| self.forge.profile_url(login, bot, &self.pr.link.repository_url));
        let name = text(login.to_owned()).font(font::SMALL_MEDIUM).color(c.text).truncate();
        match url {
            Some(url) => name
                .group_color(c.link)
                .role("link")
                .label(login)
                .cursor(rune::Cursor::Pointer)
                .hover_group()
                .on_press(move |app: &mut App, tx: &mut Tx| open_link(app, tx, &url)),
            None => name,
        }
    }
}

/// Quiet text at the size of names and times.
pub fn faint(app: &App, words: impl Into<String>) -> El {
    text(words.into()).font(font::SMALL).color(app.colors.text_faint)
}

pub fn muted(app: &App, words: impl Into<String>) -> El {
    text(words.into()).font(font::SMALL).color(app.colors.text_muted)
}

pub fn face(app: &App, actor: Option<&Actor>, size: f32) -> El {
    let login = actor.map_or("ghost", |actor| &actor.login);
    t3_images::person(app, login, actor.and_then(|it| it.avatar_url.as_deref()), size)
}

/// "+12 -3".
pub fn stat(app: &App, additions: u32, deletions: u32) -> El {
    let c = &app.colors;
    let part = |words: String, color: Color| {
        text(words).font(font::SMALL_MEDIUM.features("'tnum' 1")).color(color)
    };
    row()
        .gap(5.0)
        .child(part(format!("+{additions}"), c.success))
        .child(part(format!("-{deletions}"), c.error))
}

pub fn state_mark(app: &App, state: State, draft: bool) -> (Icon, Color, &'static str) {
    let c = &app.colors;
    match state {
        State::Merged => (Icon::GitMerge, palette_color("violet").unwrap_or(c.link), "Merged"),
        State::Closed => (Icon::GitPullRequestClosed, c.error, "Closed"),
        _ if draft => (Icon::GitPullRequestDraft, c.text_muted, "Draft"),
        _ => (Icon::GitPullRequestArrow, c.success, "Open"),
    }
}

pub fn panel(app: &App, cx: &mut Cx<App>, environment: &EnvironmentId, url: &str) -> El {
    let key = Key::new(environment, url);
    let id = format!("pr-{environment}-{url}");
    let width = cx.layout_size(id.as_str()).map_or_else(|| cx.window_width(), |[width, _]| width);
    let (opened, closed) = (key.clone(), key.clone());
    let content = content(app, cx, &key, width);
    col()
        .key(id)
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(app.colors.canvas)
        .on_mount(move |app: &mut App, tx: &mut Tx| state::open(app, tx, &opened))
        .on_unmount(move |app: &mut App, _: &mut Tx| state::close(app, &closed))
        .child(content)
}

fn content(app: &App, cx: &mut Cx<App>, key: &Key, width: f32) -> El {
    let Some(pr) = pr(app, key) else {
        return el().w_full().grow(1.0);
    };
    let Some(detail) = pr.detail.get() else {
        return unloaded(app, key, pr);
    };
    let scene = Scene { app, key, pr, detail, forge: pr.forge(), narrow: width < NARROW, width };
    let tab = shown_tab(&scene);
    let body = match tab {
        Tab::Summary => scroller(&scene, "summary", summary::tab(&scene, cx)),
        Tab::Timeline => scroller(&scene, "timeline", activity::tab(&scene, cx)),
        Tab::Code => t3_pr_code::tab(app, cx, &key.environment, &key.url),
        Tab::Guide => t3_pr_code::guide_tab(app, cx, &key.environment, &key.url),
        Tab::Artifacts => scroller(&scene, "artifacts", artifacts::tab(&scene, cx)),
    };
    let body = el()
        .key(format!("pr-tab-{tab:?}"))
        .w_full()
        .h_full()
        // Keeping the outgoing tab alive can break layout rollback when the dock becomes a sheet.
        .transition(motion::swap().springs(SpringPair::new(motion::CONTROL, Spring::NONE)))
        .child(body);
    let review = t3_pr_code::review_button(app, cx, &key.environment, &key.url);
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header::header(&scene))
        .children(header::new_commits(&scene))
        .child(tab_bar(&scene, tab))
        .child(
            el().w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(body)
                .child(el().pin(None, None, Some(16.0), Some(16.0)).child(review)),
        )
}

/// The panel before its first answer, or when there will be none.
fn unloaded(app: &App, key: &Key, pr: &Pr) -> El {
    let number = pr.link.number.to_string();
    let name = format!("{} #{number}", pr.forge().term_title());
    let host = pr.link.forge.label();
    let open = {
        let url = key.url.clone();
        Button::new(t(app, "Open on {host}", &[("host", host.into())]))
            .key("pr-open-host")
            .kind(t3_ui::ButtonKind::Outline)
            .lead(Icon::ExternalLink)
            .on_press(move |app, tx| open_link(app, tx, &url))
    };
    let connected = app.environments.contains_key(&key.environment);
    let state = match &pr.detail.error {
        Some(failure) if failure.missing => Empty::new(format!("{name} not found"))
            .icon(Icon::GitPullRequestClosed)
            .description(t(
                app,
                "It may be an issue rather than a pull request, or this account can't see it.",
                &[],
            ))
            .action(open)
            .build(app),
        Some(failure) => {
            let retry = key.clone();
            col()
                .items_center()
                .gap(8.0)
                .child(error_state(
                    app,
                    format!("Could not load {} #{number}", pr.forge().term()),
                    failure.text.clone(),
                    move |app: &mut App, tx: &mut Tx| state::reload(app, tx, &retry),
                ))
                .child(open.build(app))
        }
        None if connected && pr.project.is_none() && !pr.detail.loading => {
            Empty::new(t(app, "No project for this repository", &[]))
                .icon(Icon::FolderGit2)
                .description(t(
                    app,
                    "Add a project from {host} to read its pull requests here.",
                    &[("host", host.into())],
                ))
                .action(open)
                .build(app)
        }
        None => ghost(app),
    };
    el().key("pr-unloaded").w_full().grow(1.0).min_h(0.0).center().child(state)
}

/// Where the parts will be while they load. It holds still.
fn ghost(app: &App) -> El {
    let bar = |width: f32, height: f32| {
        el().w(width).h(height).radius(4.0).fill(app.colors.row_highlight).max_w(300.0)
    };
    col()
        .key("pr-ghost")
        .role("status")
        .label("Loading pull request")
        .w_full()
        .h_full()
        .px(PAD)
        .py(20.0)
        .gap(14.0)
        .child(bar(140.0, 12.0))
        .child(bar(300.0, 18.0))
        .child(bar(200.0, 12.0))
        .child(el().h(12.0))
        .child(bar(260.0, 12.0))
        .child(bar(290.0, 12.0))
        .child(bar(180.0, 12.0))
}

/// A tab's content in its own scroller, which folds the title away once it is out of sight.
fn scroller(scene: &Scene, name: &str, content: El) -> El {
    let key = scene.key.clone();
    let watch = move |app: &mut App, at: ScrollPos, tx: &mut Tx| {
        let Some(pr) = state::pr_mut(app, &key) else { return };
        let (offset, room) = (at.offset[1], at.max[1]);
        let next = if pr.condensed { offset > 4.0 } else { offset > 48.0 && room > FOLD };
        if next != pr.condensed {
            pr.condensed = next;
            tx.animated();
        }
    };
    col()
        .key(format!("pr-scroll-{name}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(watch)
        .child(content)
}

fn tabs_of(scene: &Scene) -> Vec<Tab> {
    let mut tabs = vec![Tab::Summary];
    let code = scene.detail.capabilities.diff;
    if code && t3_pr_code::has_guide_tab(scene.app, &scene.key.environment) {
        tabs.push(Tab::Guide);
    }
    tabs.push(Tab::Timeline);
    if code {
        tabs.push(Tab::Code);
    }
    let artifacts = scene.detail.capabilities.artifacts;
    if artifacts && scene.forge.artifacts_url(&scene.detail.url).is_some() {
        tabs.push(Tab::Artifacts);
    }
    tabs
}

/// A tab the pull request does not have reads as the summary.
fn shown_tab(scene: &Scene) -> Tab {
    if tabs_of(scene).contains(&scene.pr.tab) { scene.pr.tab } else { Tab::Summary }
}

fn tab_bar(scene: &Scene, shown: Tab) -> El {
    let app = scene.app;
    let tabs = tabs_of(scene);
    let labels: Vec<String> = tabs
        .iter()
        .map(|tab| {
            scene.t(match tab {
                Tab::Summary => "Summary",
                Tab::Guide => "Guide",
                Tab::Timeline => "Timeline",
                Tab::Code => "Code",
                Tab::Artifacts => "Artifacts",
            })
        })
        .collect();
    let selected = tabs.iter().position(|tab| *tab == shown).unwrap_or(0);
    let key = scene.key.clone();
    let pick = move |app: &mut App, index, tx: &mut Tx| {
        if let Some(tab) = tabs.get(index) {
            state::show_tab(app, tx, &key, *tab);
        }
    };
    let strip = if scene.narrow {
        t3_ui::tabs(app, "pr-tabs", &labels, selected, pick).w_full().flex_wrap().gaps(0.0, 12.0)
    } else {
        Segmented::new("pr-tabs", &labels, selected).on_change(pick).build(app)
    };
    let side = match shown {
        Tab::Summary => checks::status(scene),
        Tab::Timeline => Some(activity::controls(scene)),
        Tab::Code | Tab::Guide | Tab::Artifacts => None,
    };
    row()
        .w_full()
        .min_h(44.0)
        .px(PAD)
        .py(6.0)
        .gaps(6.0, 12.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(strip)
        .children(side)
}

/// Markdown someone wrote, no wider than is comfortable to read.
pub fn prose(scene: &Scene, cx: &mut Cx<App>, key: &str, body: &str) -> El {
    let thread = crate::handoff::beside(scene.app, scene.key);
    // The panel moves between the dock and a sheet. Retaining its old Markdown subtrees
    // across those moves can break Rune's layout rollback when a dialog opens.
    let words = t3_markdown::preview(scene.app, cx, key, body, thread.as_ref());
    el().w_full().max_w(680.0).child(words)
}

/// A small line of trouble or explanation inside the page, with a mark in its colour.
pub fn remark(app: &App, tone: Tone, words: impl Into<String>) -> El {
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(icon(Icon::CircleAlert, 14.0).color(tone.color(app)).mt(1.0))
        .child(muted(app, words).wrap().shrink())
}
