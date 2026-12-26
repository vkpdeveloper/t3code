//! One pull request: its title, its checks and the one thing to do about it next.

use rune::{El, Side, Tx, col, row, text};
use serde_json::json;
use t3_core::{App, ThreadRef, intent};
use t3_prefs::{server, t, t_in};
use t3_store::{PullRequestLink, Store, watch_pull_request};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, Toast, confirm, font, icon, pull_request_mark,
    toast,
};

use crate::checks::{self, Rollup, rollup};
use crate::feed::PullDetail;
use crate::live::{self, PullRef, Topic};
use crate::prompts;
use crate::row::{line, lines, name, pressable};
use crate::state::{begin, finish, is_busy, state};

/// A pull request to show, before the host has said anything about it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pull {
    pub at: PullRef,
    pub url: String,
    pub title: Option<String>,
    /// `open`, `draft`, `closed` or `merged`, when known.
    pub state: Option<&'static str>,
    pub link: Option<PullRequestLink>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Resolve,
    Ready,
    Fix,
    Merge,
}

fn can(detail: &PullDetail, action: &str) -> bool {
    let has = |actions: &[String]| actions.iter().any(|it| it == action);
    has(&detail.capabilities.actions) && has(&detail.viewer_permissions.actions)
}

fn is_conflicting(detail: &PullDetail) -> bool {
    detail.state == "open" && detail.mergeability == "conflicting"
}

fn next_action(detail: &PullDetail) -> Option<Action> {
    if detail.state != "open" {
        return None;
    }
    if is_conflicting(detail) {
        return Some(Action::Resolve);
    }
    if detail.is_draft {
        return can(detail, "ready").then_some(Action::Ready);
    }
    match rollup(&detail.checks) {
        Some(Rollup::Failing) => Some(Action::Fix),
        Some(Rollup::Pending) => None,
        _ => can(detail, "merge").then_some(Action::Merge),
    }
}

/// The project's method when the host allows it here, else the first it allows.
fn merge_method(detail: &PullDetail, preferred: Option<&str>) -> String {
    let refused = |method: &str| {
        detail.merge_capabilities.as_ref().is_some_and(|it| it.get(method) == Some(&false))
    };
    let allowed = detail.capabilities.merge_methods.iter().filter(|method| !refused(method));
    let allowed: Vec<&String> = allowed.collect();
    let preferred = allowed.iter().find(|method| Some(method.as_str()) == preferred);
    preferred.or(allowed.first()).map_or_else(|| "merge".to_owned(), |method| (*method).clone())
}

fn is_gitlab(app: &App, thread: &ThreadRef, pull: &Pull) -> bool {
    let project = app.get::<Store>().project(&thread.environment, &pull.at.project);
    let identity = project.and_then(|project| project.repository_identity.as_ref());
    identity.and_then(|it| it.provider.as_deref()) == Some("gitlab")
}

fn state_label(state: &str) -> &'static str {
    match state {
        "draft" => "Draft",
        "closed" => "Closed",
        "merged" => "Merged",
        _ => "Open",
    }
}

pub(crate) fn row_of(app: &App, thread: &ThreadRef, pull: &Pull) -> El {
    let c = &app.colors;
    let number = pull.at.number;
    let key = format!("pull-{}/{}#{number}", pull.at.host, pull.at.repository);
    let detail = state(app).live.pulls.get(&pull.at);
    let known = detail.map(|it| match &*it.state {
        "open" if it.is_draft => "draft",
        "closed" => "closed",
        "merged" => "merged",
        _ => "open",
    });
    let now = known.or(pull.state);
    let mark = match now {
        Some(now) => {
            let (glyph, color) = pull_request_mark(app, now);
            icon(glyph, 16.0).color(color)
        }
        None => icon(Icon::GitPullRequestArrow, 16.0).color(c.text_muted),
    };
    let gitlab = is_gitlab(app, thread, pull);
    let title = detail.map(|it| it.title.clone()).or_else(|| pull.title.clone());
    let title = title.map(|it| it.trim().to_owned()).filter(|it| !it.is_empty());
    let kind = if gitlab { "Merge request" } else { "Pull request" };
    let mut label = format!("{} #{number}", t(app, kind, &[]));
    if let Some(now) = now {
        label = format!("{label}, {}", t(app, state_label(now), &[]).to_lowercase());
    }
    if let Some(title) = &title {
        label = format!("{label}: {title}");
    }
    let open = {
        let (reference, url) = (thread.clone(), pull.url.clone());
        move |app: &mut App, tx: &mut Tx| {
            if tx.mods().cmd || tx.mods().ctrl {
                t3_ui::open_link(app, tx, &url);
                return;
            }
            let environment = reference.environment.clone();
            let panel = intent::Panel::PullRequest { environment, url: url.clone() };
            app.emit(tx, intent::OpenPanel { thread: reference.clone(), panel });
        }
    };
    let watch = pull.link.clone().filter(|link| link.watch.is_some());
    let watch = watch.filter(|_| matches!(now, None | Some("open" | "draft")));
    let watch = watch.map(|link| eye(app, thread, &key, link));

    let Some(detail) = detail else {
        let words = title.map_or_else(|| format!("#{number}"), |it| format!("#{number}: {it}"));
        let row = line(key).help_when_truncated(words.clone()).child(mark).child(name(app, words));
        return pressable(app, row, label, open).children(watch);
    };

    let title = text(detail.title.clone())
        .font(font::ROW_MEDIUM)
        .color(c.text_prose)
        .wrap()
        .max_lines(2)
        .min_w(0.0)
        .shrink()
        .grow(1.0);
    let head = row()
        .key(format!("{key}-title"))
        .w_full()
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .help(about(app, number, detail))
        .help_side(Side::Left)
        .child(mark)
        .child(title);
    let head = pressable(app, head, label, open);
    let action =
        next_action(detail).map(|next| action_button(app, thread, pull, detail, next, gitlab));
    let shows_checks = !is_conflicting(detail) && !detail.is_draft;
    let checks = rollup(&detail.checks).filter(|_| shows_checks);
    let checks = checks.map(|it| checks::button(app, &format!("{key}-checks"), it, &detail.checks));
    if action.is_none() && checks.is_none() && watch.is_none() {
        return head.key(key);
    }
    let foot = row()
        .key("pull-foot")
        .w_full()
        .h(20.0)
        .pl(36.0)
        .pr(10.0)
        .gap(2.0)
        .items_center()
        .child(text(format!("#{number}")).font(font::SMALL).color(c.text_muted).mr(4.0))
        .children(checks)
        .children(watch)
        .child(rune::el().grow(1.0))
        .children(action);
    col().key(key).w_full().pb(6.0).child(head).child(foot)
}

fn about(app: &App, number: u64, detail: &PullDetail) -> String {
    let state = if detail.is_draft && detail.state == "open" { "draft" } else { &*detail.state };
    let has_checks = detail.state == "open" && !detail.checks.is_empty();
    let conflict = detail.is_draft && is_conflicting(detail);
    let files = t3_prefs::t!(
        app,
        "{count, plural, one {{count} file} other {{count} files}}",
        count = detail.changed_files as i64
    );
    lines([
        Some(format!("{} #{number}", detail.title)),
        Some(t(app, state_label(state), &[])),
        Some(format!("{} ← {}", detail.base_branch, detail.head_branch)),
        has_checks.then(|| checks::summary(app, &detail.checks)),
        conflict.then(|| {
            t3_prefs::t!(app, "Merge conflicts with {base}", base = detail.base_branch.clone())
        }),
        Some(format!("{files} +{} -{}", detail.additions, detail.deletions)),
    ])
}

fn eye(app: &App, thread: &ThreadRef, key: &str, link: PullRequestLink) -> El {
    let tip = "Watching: the agent wakes when checks finish, someone comments, or the branch conflicts. Click to stop.";
    let what = format!("{key}-watch");
    let reference = thread.clone();
    Button::icon(
        Icon::Eye,
        t3_prefs::t!(app, "Stop watching #{number}", number = link.number as i64),
    )
    .key(what.clone())
    .kind(ButtonKind::GhostMuted)
    .size(ButtonSize::Micro)
    .tooltip(t(app, tip, &[]))
    .busy(is_busy(app, &what))
    .on_press(move |app, tx| {
        if !begin(app, tx, &what) {
            return;
        }
        let what = what.clone();
        watch_pull_request(app, tx, &reference, &link, None, move |app, tx, done| {
            finish(app, tx, &what);
            if let Err(error) = done {
                let title = t(app, "Could not stop watching", &[]);
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
        });
    })
    .build(app)
}

fn action_button(
    app: &App,
    thread: &ThreadRef,
    pull: &Pull,
    detail: &PullDetail,
    next: Action,
    gitlab: bool,
) -> El {
    let what = busy_key(&pull.at);
    let is_waiting = is_busy(app, &what);
    let term = if gitlab { "merge request" } else { "pull request" };
    let settings = server::project_settings(app, &thread.environment, &pull.at.project);
    let preferred = settings.pull_request_merge_method.map(|method| method.as_str());
    let method = merge_method(detail, preferred);
    let (label, tip) = match next {
        Action::Resolve => (
            t_in(app, "verb, resolves merge conflicts", "Resolve", &[]),
            t(app, "Resolve the conflicts in this thread", &[]),
        ),
        Action::Fix => (
            t_in(app, "verb, fixes failing checks", "Fix", &[]),
            t(app, "Fix the failing checks in this thread", &[]),
        ),
        Action::Ready if is_waiting => (t(app, "Marking...", &[]), String::new()),
        Action::Ready => (
            t_in(app, "verb, marks a draft pull request ready for review", "Ready", &[]),
            t3_prefs::t!(app, "Mark this {term} as ready for review", term = term),
        ),
        Action::Merge if is_waiting => (t(app, "Merging...", &[]), String::new()),
        Action::Merge => (
            t_in(app, "verb, merges a pull request", "Merge", &[]),
            t3_prefs::t!(app, "Merge this {term} ({method})", term = term, method = method.clone()),
        ),
    };
    let blocked = next == Action::Merge && detail.unresolved_threads_block_merge;
    let tip = if blocked { t(app, "Resolve all threads before merging", &[]) } else { tip };
    let (reference, pull, detail) = (thread.clone(), pull.clone(), detail.clone());
    let kind = match next {
        Action::Resolve | Action::Fix => ButtonKind::GhostDanger,
        Action::Ready | Action::Merge => ButtonKind::Ghost,
    };
    Button::new(label)
        .key(format!("{what}-action"))
        .kind(kind)
        .size(ButtonSize::Micro)
        .tooltip(tip)
        .disabled(is_waiting || blocked)
        .on_press(move |app, tx| {
            let (number, url) = (pull.at.number, &*pull.url);
            match next {
                Action::Resolve => {
                    write(app, tx, &reference, prompts::resolve(&detail, number, url))
                }
                Action::Fix => write(app, tx, &reference, prompts::fix(&detail, number, url)),
                Action::Ready => run(app, tx, &reference, &pull.at, "ready", None, &detail),
                Action::Merge => ask(app, tx, &reference, &pull.at, &method, &detail, gitlab),
            }
        })
        .build(app)
}

fn write(app: &mut App, tx: &mut Tx, thread: &ThreadRef, text: String) {
    app.emit(tx, intent::InsertText { thread: thread.clone(), text });
    let words = t(app, "The task is in the composer. Read it over, then send.", &[]);
    toast(app, tx, Toast::success(t(app, "Added to the composer", &[])).description(words));
}

/// The merge lands the commit that was shown when this asked, even if a newer one arrives.
fn ask(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    pull: &PullRef,
    method: &str,
    detail: &PullDetail,
    gitlab: bool,
) {
    let title = if gitlab { "Merge merge request?" } else { "Merge pull request?" };
    let number = pull.number as i64;
    let body = t3_prefs::t!(
        app,
        "This merges #{number} using {method}.",
        number = number,
        method = method.to_owned()
    );
    let action = t_in(app, "verb, merges a pull request", "Merge", &[]);
    let (thread, pull, method, detail) =
        (thread.clone(), pull.clone(), method.to_owned(), detail.clone());
    let question = Confirm::new(t(app, title, &[]))
        .body(body)
        .action(action)
        .on_confirm(move |app, tx| run(app, tx, &thread, &pull, "merge", Some(&method), &detail));
    confirm(app, tx, question);
}

fn busy_key(pull: &PullRef) -> String {
    format!("pull-{}/{}#{}", pull.host, pull.repository, pull.number)
}

fn run(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    pull: &PullRef,
    action: &'static str,
    method: Option<&str>,
    detail: &PullDetail,
) {
    let what = busy_key(pull);
    if !begin(app, tx, &what) {
        return;
    }
    let mut payload = pull.payload();
    payload["action"] = json!(action);
    if let Some(method) = method {
        payload["mergeMethod"] = json!(method);
    }
    if let Some(head) = &detail.head_sha {
        payload["expectedHeadSha"] = json!(head);
    }
    let pull = pull.clone();
    app.call(&thread.environment, "pullRequests.runAction", payload, move |app, tx, done| {
        finish(app, tx, &what);
        if let Err(error) = done {
            let title = match action {
                "merge" => t(app, "Could not merge", &[]),
                _ => t(app, "Could not mark as ready", &[]),
            };
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
        // A refusal usually means what was shown is out of date.
        live::refresh(app, &Topic::Pull(pull.clone()));
        live::refresh(app, &Topic::Checks(pull));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::{Check, PullCapabilities, PullPermissions};

    fn open() -> PullDetail {
        let actions = vec!["merge".to_owned(), "ready".to_owned()];
        PullDetail {
            state: "open".into(),
            mergeability: "mergeable".into(),
            capabilities: PullCapabilities {
                actions: actions.clone(),
                merge_methods: vec!["merge".into(), "squash".into()],
            },
            viewer_permissions: PullPermissions { actions },
            ..PullDetail::default()
        }
    }

    #[test]
    fn the_button_offers_what_stands_in_the_way() {
        let check = |status: &str| vec![Check { status: status.into(), ..Check::default() }];
        let mut detail = open();
        assert_eq!(next_action(&detail), Some(Action::Merge));
        detail.checks = check("pending");
        assert_eq!(next_action(&detail), None);
        detail.checks = check("failure");
        assert_eq!(next_action(&detail), Some(Action::Fix));
        detail.is_draft = true;
        assert_eq!(next_action(&detail), Some(Action::Ready));
        detail.viewer_permissions.actions.clear();
        assert_eq!(next_action(&detail), None);
        detail.mergeability = "conflicting".into();
        assert_eq!(next_action(&detail), Some(Action::Resolve));
        detail.state = "merged".into();
        assert_eq!(next_action(&detail), None);
    }

    #[test]
    fn a_merge_uses_the_projects_method_only_where_it_is_allowed() {
        let mut detail = open();
        assert_eq!(merge_method(&detail, Some("squash")), "squash");
        assert_eq!(merge_method(&detail, Some("rebase")), "merge");
        detail.merge_capabilities = Some([("merge".to_owned(), false)].into());
        assert_eq!(merge_method(&detail, None), "squash");
    }
}
