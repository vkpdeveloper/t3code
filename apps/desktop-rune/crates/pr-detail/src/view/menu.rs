//! Checking out, and everything else that can be done, behind one button.

use rune::{El, Tx};
use t3_core::{App, Route, ThreadRef, intent::Navigate};
use t3_pr_code::Task;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, MenuItem, Placement, Tone, confirm, copy, menu,
    open_link, toast,
};

use super::{Scene, muted};
use crate::actions::{self, method_label, press_twice};
use crate::handoff::{self, Checkout};
use crate::logic::{self, Primary};
use crate::prompt;
use crate::state::{self, Key, Panels};
use crate::wire::*;

pub fn button(scene: &Scene) -> El {
    let app = scene.app;
    let trigger = Button::icon(Icon::Ellipsis, scene.t("More actions"))
        .key("pr-menu-trigger")
        .size(ButtonSize::Sm)
        .kind(ButtonKind::GhostMuted)
        .build(app);
    menu(app, "pr-menu", trigger, |menu| {
        let mut menu = menu.placement(Placement::BottomEnd).min_width(230.0).max_width(300.0);
        let threads = threads(scene);
        if !threads.is_empty() {
            menu = menu.label(scene.t("Threads")).items(threads).separator();
        }
        let refresh = MenuItem::new(scene.t("Refresh"))
            .icon(Icon::RefreshCw)
            .disabled(scene.pr.detail.loading)
            .on_select(scene.on(state::refresh));
        menu = menu.item(refresh).separator().items(agent(scene)).separator();
        if let Some(edits) = maintainers(scene) {
            let words = "Maintainers can push to this branch. If your fork has workflows, this can also give access to its secrets.";
            menu = menu.item(edits).custom(note(scene, words)).separator();
        }
        let merging = merging(scene);
        if !merging.is_empty() {
            menu = menu.items(merging).separator();
        }
        if logic::shows_methods(scene.detail) {
            menu = menu.items(methods(scene)).separator();
        }
        menu = menu.items(links(scene));
        let ending = ending(scene);
        if ending.is_empty() { menu } else { menu.separator().items(ending) }
    })
}

/// What an item means, under its label.
pub fn note(scene: &Scene, words: &str) -> El {
    // A set width, because the menu takes its height from the words before they wrap.
    let words = muted(scene.app, scene.t(words)).wrap().w(236.0);
    rune::el().pl(36.0).pr(8.0).pb(4.0).child(words)
}

fn threads(scene: &Scene) -> Vec<MenuItem> {
    let Some(linked) = scene.pr.threads.get() else { return Vec::new() };
    let live = linked.threads.iter().filter(|thread| thread.archived_at.is_none());
    live.take(6)
        .map(|thread| {
            let target = ThreadRef {
                environment: scene.key.environment.clone(),
                thread: thread.id.as_str().into(),
            };
            let here = scene.app.route == Route::Thread(target.clone());
            MenuItem::new(thread.title.clone())
                .key(format!("thread-{}", thread.id))
                .icon(Icon::MessageSquare)
                .disabled(here)
                .on_select(move |app, tx| app.emit(tx, Navigate(Route::Thread(target.clone()))))
        })
        .collect()
}

/// Items that put the pull request in front of an agent.
fn agent(scene: &Scene) -> Vec<MenuItem> {
    let busy = scene.app.get::<Panels>().handing_off;
    let beside = scene.in_thread();
    let hand = |label: &str, icon: Icon, task: fn(&Detail) -> Task| {
        MenuItem::new(scene.t(label)).icon(icon).disabled(busy).on_select(
            scene.on(move |app, tx, key| handoff::hand_off(app, tx, key, |it, _| task(it))),
        )
    };
    let fix = if beside { "Fix findings in this thread" } else { "Fix findings in a thread" };
    let open = scene.detail.state == State::Open;
    let ready = open && scene.pr.activity.get().is_some();
    let checkout = MenuItem::new(scene.t("Check out")).icon(Icon::GitBranch).submenu(|menu| {
        let to = |label: &str, icon: Icon, mode: Checkout| {
            MenuItem::new(scene.t(label)).icon(icon).disabled(busy).on_select(
                scene.on(move |app, tx, key| handoff::check_out(app, tx, key, mode, None)),
            )
        };
        menu.max_width(300.0)
            .item(to("In a separate worktree", Icon::FolderGit2, Checkout::Worktree))
            .custom(note(scene, "Its own folder and thread. Nothing you have open moves."))
            .item(to("In this repository", Icon::GitBranch, Checkout::Here))
            .custom(note(scene, "Switches the branch you are working in."))
    });
    vec![
        checkout,
        hand("Ask a question", Icon::MessageCircleQuestion, prompt::ask),
        hand("Explain this PR", Icon::Eye, prompt::explain),
        MenuItem::new(scene.t(fix)).icon(Icon::Wrench).disabled(busy || !ready).on_select(
            scene.on(|app, tx, key| {
                let activity = state::pr(app, key).and_then(|pr| pr.activity.value.clone());
                let Some(activity) = activity else { return };
                handoff::hand_off(app, tx, key, |detail, beside| {
                    prompt::fix_all(detail, &activity, beside)
                });
            }),
        ),
    ]
}

fn maintainers(scene: &Scene) -> Option<MenuItem> {
    let detail = scene.detail;
    let on = detail.maintainer_can_modify?;
    let may = detail.state == State::Open
        && detail.capabilities.edit.maintainer_edits
        && detail.viewer_permissions.maintainer_edits;
    may.then(|| {
        MenuItem::new(scene.t("Allow edits from maintainers"))
            .checked(on)
            .keep_open()
            .disabled(scene.pr.is_busy("maintainers"))
            .on_select(scene.on(move |app, tx, key| {
                actions::allow_maintainers(app, tx, key, !on);
            }))
    })
}

/// An item that turns into its own question and stays open until it is answered.
fn twice(scene: &Scene, id: &'static str, label: &str, ask: &str, action: Action) -> MenuItem {
    let armed = scene.pr.is_armed(id);
    let item = MenuItem::new(scene.t(if armed { ask } else { label }))
        .key(id)
        .disabled(scene.pr.is_busy(action.as_str()))
        .on_select(scene.on(move |app, tx, key| {
            let to = key.clone();
            press_twice(app, tx, key, id, move |app, tx| actions::run(app, tx, &to, action));
        }));
    if armed { item } else { item.keep_open() }
}

fn merging(scene: &Scene) -> Vec<MenuItem> {
    let (detail, pr) = (scene.detail, scene.pr);
    let run = |label: &str, icon: Icon, action: Action| {
        MenuItem::new(scene.t(label))
            .icon(icon)
            .disabled(pr.is_busy(action.as_str()))
            .on_select(scene.on(move |app, tx, key| actions::run(app, tx, key, action)))
    };
    let shown = logic::primary(detail);
    let mut items = Vec::new();
    if logic::can(detail, Action::Ready) && shown != Some(Primary::Ready) {
        items.push(run("Ready for review", Icon::GitPullRequestArrow, Action::Ready));
    }
    if logic::can(detail, Action::Draft) {
        items.push(run("Convert to draft", Icon::GitPullRequestDraft, Action::Draft));
    }
    let alone = !super::stack::owns_merge(scene) && super::merge::blocked_by_stack(scene).is_none();
    if logic::shows_merge_now(detail) && alone {
        let item = twice(scene, "merge", "Merge now", "Confirm merge?", Action::Merge);
        items.push(item.icon(Icon::GitMerge));
    }
    if logic::can(detail, Action::DisableAutoMerge) {
        let queued = detail.merge_queue.is_some();
        let label = if queued { "Remove from queue" } else { "Disable auto-merge" };
        items.push(run(label, Icon::X, Action::DisableAutoMerge));
    } else if logic::can(detail, Action::EnableAutoMerge)
        && shown != Some(Primary::AutoMerge)
        && alone
    {
        let (label, ask) = ("Enable auto-merge", "Confirm auto-merge?");
        let item = twice(scene, "auto-merge", label, ask, Action::EnableAutoMerge);
        items.push(item.icon(Icon::Clock));
    }
    items
}

fn methods(scene: &Scene) -> Vec<MenuItem> {
    let current = actions::merge_method(scene.app, scene.key);
    let methods = logic::merge_methods(scene.detail).into_iter();
    methods
        .map(|method| {
            MenuItem::new(scene.t(method_label(method)))
                .key(format!("method-{}", method.as_str()))
                .radio(current == Some(method))
                .on_select(scene.on(move |app, tx, key| {
                    actions::choose_method(app, tx, key, method);
                }))
        })
        .collect()
}

fn links(scene: &Scene) -> Vec<MenuItem> {
    let url = scene.detail.url.clone();
    let host = t3_prefs::t(scene.app, "Open on {host}", &[("host", scene.forge.label().into())]);
    let copied = url.clone();
    vec![
        MenuItem::new(host)
            .brand(scene.forge.brand())
            .on_select(move |app, tx| open_link(app, tx, &url)),
        MenuItem::new(scene.t("Copy link"))
            .icon(Icon::Link)
            .on_select(move |_, tx| copy(tx, copied.clone())),
        MenuItem::new(scene.t("Copy PR number")).icon(Icon::Hash).on_select(scene.on(copy_number)),
    ]
}

pub fn copy_number(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(pr) = state::pr(app, key) else { return };
    let number = format!("#{}", pr.link.number);
    copy(tx, number.clone());
    let copied = t3_prefs::t(app, "Copied {value}", &[("value", number.as_str().into())]);
    toast(app, tx, t3_ui::Toast::success(copied).key("pr-copied"));
}

/// Closing, and what follows a merge.
fn ending(scene: &Scene) -> Vec<MenuItem> {
    let (detail, pr) = (scene.detail, scene.pr);
    let mut items = Vec::new();
    if logic::can(detail, Action::Close) {
        let item = twice(scene, "close", "Close pull request", "Confirm close?", Action::Close);
        items.push(item.icon(Icon::GitPullRequestClosed).danger());
    }
    if logic::can(detail, Action::Reopen) {
        items.push(
            MenuItem::new(scene.t("Reopen pull request"))
                .icon(Icon::GitPullRequestArrow)
                .disabled(pr.is_busy(Action::Reopen.as_str()))
                .on_select(scene.on(|app, tx, key| actions::run(app, tx, key, Action::Reopen))),
        );
    }
    if logic::can(detail, Action::Revert) {
        let item = twice(scene, "revert", "Revert changes", "Confirm revert?", Action::Revert);
        items.push(item.icon(Icon::Undo2).danger());
    }
    if logic::can(detail, Action::DeleteBranch) {
        let busy = pr.is_busy(Action::DeleteBranch.as_str());
        items.push(
            MenuItem::new(scene.t(if busy { "Deleting branch..." } else { "Delete branch" }))
                .icon(Icon::Trash2)
                .danger()
                .disabled(busy)
                .on_select(scene.on(ask_delete_branch)),
        );
    }
    items
}

fn ask_delete_branch(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(detail) = state::pr(app, key).and_then(|pr| pr.detail.get()) else { return };
    let repository =
        detail.head_repository_name_with_owner.as_ref().unwrap_or(&detail.repository).clone();
    let branch = detail.head_branch.clone();
    let args = [("branch", branch.as_str().into()), ("repository", repository.as_str().into())];
    let title = t3_prefs::t(app, "Delete branch {branch}?", &args);
    let body = t3_prefs::t(
        app,
        "This deletes {branch} from {repository}. Local branches and worktrees are not changed.",
        &args,
    );
    let action = t3_prefs::t(app, "Delete branch", &[]);
    let key = key.clone();
    let question = Confirm::new(title)
        .body(body)
        .action(action)
        .danger()
        .on_confirm(move |app, tx| actions::run(app, tx, &key, Action::DeleteBranch));
    confirm(app, tx, question);
}

/// The colour a check or verdict reads in.
pub fn tone_of(status: CheckStatus) -> Tone {
    match status {
        CheckStatus::Success => Tone::Success,
        CheckStatus::Failure | CheckStatus::Cancelled => Tone::Error,
        CheckStatus::ActionRequired | CheckStatus::Pending => Tone::Warning,
        _ => Tone::Neutral,
    }
}
