//! Everything the palette can do, apart from going somewhere that was searched for.

use rune::Tx;
use serde_json::json;
use t3_core::intent::{Navigate, OpenPanel, Panel, ShareWithGuest};
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{client, server, t};
use t3_store::{self as store, Store, Timestamp, quiet};
use t3_ui::{Icon, Toast, toast};

use crate::add_project;
use crate::item::{Item, Lead};
use crate::new_thread as start;
use crate::state::{Page, Place, palette, place, push};

fn act(
    key: &str,
    title: String,
    icon: Icon,
    terms: &[&str],
    run: impl Fn(&mut App, &mut Tx) + 'static,
) -> Item {
    Item::new(format!("action:{key}"), title, Lead::Icon(icon), run).terms(terms)
}

/// A row for a command another feature provides.
fn command(key: &str, title: String, icon: Icon, terms: &[&str], id: &'static str) -> Item {
    let run = move |app: &mut App, tx: &mut Tx| {
        if !app.run_command(id, tx) {
            let title = t(app, "Unable to run command", &[]);
            toast(app, tx, Toast::error(title));
        }
    };
    act(key, title, icon, terms, run).command(id)
}

fn go(key: &str, title: String, icon: Icon, terms: &[&str], to: Route) -> Item {
    act(key, title, icon, terms, move |app, tx| app.emit(tx, Navigate(to.clone())))
}

fn page(key: &str, title: String, icon: Icon, terms: &[&str], to: Page) -> Item {
    act(key, title, icon, terms, move |app, tx| push(app, tx, to.clone(), "")).more()
}

pub fn all(app: &App) -> Vec<Item> {
    let mut items = Vec::new();
    starting(app, &mut items);
    if let Some(place) = place(app) {
        if matches!(app.route, Route::Thread(_)) {
            open_thread(app, &place, &mut items);
        }
        file_search(app, &mut items);
    }
    prompt_links(app, &mut items);
    projects(app, &mut items);
    places(app, &mut items);
    items
}

fn prompt_links(app: &App, items: &mut Vec<Item>) {
    let Some(thread) = t3_composer::current(app) else { return };
    if t3_composer::is_empty(app, &thread) {
        return;
    }
    let text = t3_composer::text(app, &thread);
    let Some(plain) = crate::link_text::plain_prompt(&text) else { return };
    let Ok((prompt, _)) = t3_desktop::link_prompt(app, plain.trim()) else { return };
    if prompt.is_empty() {
        return;
    }
    let terms = ["copy", "share", "prompt", "link"];
    let title = t(app, "Copy prompt link", &[]);
    let simple = prompt.clone();
    items.push(act("copy-prompt-link", title, Icon::Link, &terms, move |_, tx| {
        t3_ui::copy(tx, crate::link_text::share(&simple, None, None));
    }));
    let Some((project, _)) = t3_branch::project_folder(app, &thread) else { return };
    let Some(identity) = &project.repository_identity else { return };
    let url = format!("https://{}", identity.canonical_key);
    let Some(repository) = crate::link_text::repository(&url) else { return };
    let title = t(app, "Copy prompt link with repo and model", &[]);
    let terms = ["copy", "share", "prompt", "link", "repository", "model"];
    items.push(act("copy-prompt-with-context", title, Icon::Link, &terms, move |app, tx| {
        let model = t3_model_picker::choice(app, &thread).model;
        let provider = server::provider(app, &thread.environment, &model.instance_id);
        let selection = provider.map(|it| (it.driver.as_str(), model.model.as_ref()));
        t3_ui::copy(tx, crate::link_text::share(&prompt, Some(&repository), selection));
    }));
}

fn starting(app: &App, items: &mut Vec<Item>) {
    let t = |text| t(app, text, &[]);
    if let Some((environment, project)) = start::current_project(app) {
        let title =
            t3_prefs::t(app, "New thread in {project}", &[("project", (&project.title).into())]);
        let from = title.find(&project.title).unwrap_or(0);
        let bold = from..from + project.title.len();
        let id = project.id.clone();
        let mut item = act(
            "new-thread",
            title,
            Icon::SquarePen,
            &["chat", "create", "draft"],
            move |app, tx| {
                start::new_thread(app, tx, &environment, &id);
            },
        )
        .command("chat.newLocal");
        item.bold = Some(bold);
        items.push(item);
        let terms = ["project", "pick", "choose", "select"];
        let title = t("New thread in...");
        items.push(page("new-thread-in", title, Icon::SquarePen, &terms, Page::NewThreadIn));
    }
    if let Some(environment) = start::scratch_environment(app) {
        let terms = ["no project", "without project", "none", "chat"];
        let title = t("New thread without a project");
        let run = move |app: &mut App, tx: &mut Tx| {
            start::new_thread_without_project(app, tx, &environment);
        };
        items.push(
            act("new-thread-without-project", title, Icon::MessageSquareDashed, &terms, run)
                .command("chat.newWithoutProject"),
        );
    }
    if let Some(environment) = bot_machine(app) {
        items.push(act(
            "new-bot",
            t("New bot"),
            Icon::Bot,
            &["create bot", "agent", "pet"],
            t3_bots::open_create,
        ));
        let terms = ["new bot", "create bot", "chat", "agent", "pet"];
        items.push(act("new-bot-with-chat", t("New bot with chat"), Icon::Bot, &terms, {
            move |app, tx| crate::bots::start_maker(app, tx, &environment)
        }));
    }
    if palette(app).bots.values().any(|bots| !bots.list.is_empty()) {
        let terms = ["bot", "bots", "go to", "open"];
        items.push(page("go-to-bot", t("Go to bot..."), Icon::Bot, &terms, Page::Bots));
        items.push(page(
            "put-bot-on-desktop",
            t("Put a bot on the desktop..."),
            Icon::Monitor,
            &["desktop", "pet", "bot", "overlay"],
            Page::DesktopBots,
        ));
    }
}

fn bot_machine(app: &App) -> Option<EnvironmentId> {
    let on = |id: &EnvironmentId| {
        app.environments.contains_key(id) && server::settings(app, id).bots_enabled
    };
    let first = server::primary_environment(app).filter(on);
    first.or_else(|| app.environments.keys().filter(|id| on(id)).min().cloned())
}

fn open_thread(app: &App, place: &Place, items: &mut Vec<Item>) {
    let t = |text| t(app, text, &[]);
    let thread = &place.thread;
    let data = app.get::<Store>();
    let Some(row) = data.thread(thread).cloned() else { return };
    let on = |run: fn(&mut App, &mut Tx, &ThreadRef)| {
        let thread = thread.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &thread)
    };

    let find = ["find", "search", "messages", "plans"];
    items.push(command(
        "find-current-thread",
        t("Find in current thread"),
        Icon::TextSearch,
        &find,
        "chat.find",
    ));
    let copy = |key, title, icon, terms: &[&str], value: String| {
        act(key, title, icon, terms, move |_, tx| t3_ui::copy(tx, value.clone()))
    };
    if let Some(pr) = row.shown_pull_requests().next() {
        let terms = ["copy", "pull request", "pr", "link", "url", "reference"];
        let title = t("Copy pull request link");
        items.push(copy("copy-pull-request", title, Icon::Link, &terms, pr.url.clone()));
        let (environment, url) = (thread.environment.clone(), pr.url.clone());
        let owner = thread.clone();
        let terms = ["pull requests", "merge requests", "linked", "pr", "mr"];
        let title = t3_prefs::t(
            app,
            "Open pull request #{number}",
            &[("number", pr.number.to_string().into())],
        );
        items.push(act("open-pull-request", title, Icon::GitPullRequestArrow, &terms, {
            move |app, tx| {
                let (environment, url) = (environment.clone(), url.clone());
                let panel = Panel::PullRequest { environment, url };
                app.emit(tx, OpenPanel { thread: owner.clone(), panel });
            }
        }));
    }
    items.push(command(
        "copy-thread-link",
        t("Copy link"),
        Icon::Link,
        &["copy", "thread", "reference", "url"],
        "thread.copyReference",
    ));
    let terms = ["copy", "thread", "id"];
    let id = row.id.to_string();
    items.push(copy("copy-thread-id", t("Copy thread ID"), Icon::Hash, &terms, id));
    if let Some(branch) = &row.branch {
        let terms = ["copy", "git", "branch"];
        let branch = branch.to_string();
        items.push(copy("copy-branch", t("Copy branch"), Icon::GitBranch, &terms, branch));
    }
    let terms = ["copy", "folder", "directory", "path"];
    items.push(copy("copy-path", t("Copy path"), Icon::Folder, &terms, place.folder.clone()));

    let terms = ["restart", "reset", "reload", "agent", "session", "skills", "plugins", "mcp"];
    if data.detail(thread).is_some() {
        let title = t("Restart agent session");
        items.push(act("restart-agent-session", title, Icon::RotateCcw, &terms, on(restart)));
    }

    let (title, term) =
        if row.is_settled() { ("Un-settle thread", "active") } else { ("Settle thread", "finish") };
    let settle = on(t3_sidebar_row::toggle_settled);
    items.push(
        act("settle", t(title), Icon::CircleCheck, &["done", term], settle)
            .command("thread.settle"),
    );
    let (title, icon) =
        if row.is_pinned() { ("Unpin thread", Icon::PinOff) } else { ("Pin thread", Icon::Pin) };
    let pin = on(t3_sidebar_row::toggle_pinned);
    items.push(act("pin", t(title), icon, &[], pin).command("thread.pin"));
    let shell = data.shell(&thread.environment);
    let now = Timestamp::now();
    if shell.is_some_and(|shell| shell.is_snoozed(&row, now)) {
        let run = on(|app, tx, thread| t3_sidebar_row::wake(app, tx, std::slice::from_ref(thread)));
        items.push(act("wake", t("Wake thread"), Icon::Clock, &["unsnooze", "snooze"], run));
    } else if shell.is_some_and(|shell| shell.can_snooze(&row, now)) {
        let to = Page::Snooze(thread.clone());
        items.push(page("snooze", t("Snooze thread"), Icon::Clock, &["later", "remind"], to));
    }
    if row.latest_run_completed_at.is_some() && !row.is_unread() {
        let run = on(|app, tx, thread| store::mark_unread(app, tx, thread, quiet));
        items.push(act("mark-unread", t("Mark unread"), Icon::MailOpen, &[], run));
    }
    if t3_prefs::server::can_share_with_guests(app, &thread.environment) {
        let run = on(|app, tx, thread| app.emit(tx, ShareWithGuest(thread.clone())));
        items.push(act(
            "share-guest",
            t("Share with guest"),
            Icon::UserPlus,
            &["link", "invite"],
            run,
        ));
    }
    let run = on(|app, tx, thread| store::regenerate_title(app, tx, thread, quiet));
    items.push(
        act("regenerate-title", t("Regenerate title"), Icon::RefreshCw, &["rename", "name"], run)
            .command("thread.regenerateTitle"),
    );
    if row.can_archive() {
        items.push(act("archive", t("Archive thread"), Icon::Archive, &["remove", "hide"], {
            on(|app, tx, thread| {
                store::archive(app, tx, thread, |app, tx, result| {
                    if let Err(error) = result {
                        start::failed(app, tx, "Unable to run command", &error);
                    }
                });
                app.emit(tx, Navigate(Route::Home));
            })
        }));
    }
    let change =
        Page::Folder(thread.environment.clone(), crate::state::Purpose::Thread(thread.clone()));
    let terms = ["workspace", "folder", "directory", "worktree", "change"];
    let typed = crate::paths::as_folder(&place.folder);
    items.push(
        act("change-folder", t("Choose a workspace folder"), Icon::FolderOpen, &terms, {
            move |app, tx| push(app, tx, change.clone(), &typed)
        })
        .more(),
    );
}

fn file_search(app: &App, items: &mut Vec<Item>) {
    let t = |text| t(app, text, &[]);
    let terms = ["go to file", "open file", "file picker", "find file", "quick open"];
    items.push(
        page("open-file-picker", t("Go to file"), Icon::FileSearch, &terms, Page::Files)
            .command("filePicker.toggle"),
    );
    let terms = ["search project", "find in files", "grep", "content search", "text search"];
    let title = t("Search project contents");
    items.push(
        page("search-project-contents", title, Icon::TextSearch, &terms, Page::Content)
            .command("projectSearch.toggle"),
    );
}

/// Ends the agent's process. The next message starts it again with the conversation kept.
fn restart(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(row) = app.get::<Store>().thread(thread).cloned() else { return };
    let project = app.get::<Store>().project(&thread.environment, &row.project_id).cloned();
    let instance = row.provider_instance_id.clone();
    let home = thread.environment.clone();
    let folder = row.worktree_path.as_ref().map(|path| path.to_string());
    let folder = folder.or_else(|| project.map(|project| project.workspace_root.clone()));
    let data = app.get::<Store>();
    let sessions: Vec<_> = data.detail(thread).map_or(Vec::new(), |detail| {
        detail.provider_sessions.iter().map(|session| session.id.clone()).collect()
    });
    for session in sessions {
        store::detach_session(app, tx, thread, &session, quiet);
    }
    let title = t(app, "Agent session will restart", &[]);
    let help = "Your next message restarts the agent. This conversation is kept.";
    let help = t(app, help, &[]);
    toast(app, tx, Toast::success(title).description(help));
    let Some(folder) = folder else { return };
    let input = json!({ "instanceId": instance, "cwd": folder, "fresh": true });
    app.call(&home, "server.refreshProviders", input, |app, tx, answer| {
        if let Err(error) = answer {
            start::failed(app, tx, "Unable to run command", &error);
        }
    });
}

fn projects(app: &App, items: &mut Vec<Item>) {
    let t = |text| t(app, text, &[]);
    if let Some(environment) = add_project::new_project_machine(app) {
        let terms = ["create project", "empty", "repository", "repo", "git init"];
        let to = Page::NewProject(environment);
        items.push(page("new-project", t("New project"), Icon::FolderGit2, &terms, to));
    }
    let terms = [
        "folder",
        "directory",
        "browse",
        "clone",
        "remote",
        "repository",
        "repo",
        "git",
        "github",
        "gitlab",
        "bitbucket",
        "azure",
        "devops",
        "forgejo",
        "gitea",
        "url",
        "environment",
    ];
    let add = act("add-project", t("Add project"), Icon::FolderPlus, &terms, add_project::start);
    items.push(add.more());
}

fn places(app: &App, items: &mut Vec<Item>) {
    let t = |text| t(app, text, &[]);
    let terms = ["change theme", "appearance", "colors", "palette"];
    let theme = page("change-theme", t("Change theme"), Icon::Palette, &terms, Page::Themes);
    items.push(theme.command("theme.select"));
    let terms = ["change appearance", "light", "dark", "system", "mode", "toggle"];
    let look =
        page("change-appearance", t("Change appearance"), Icon::Monitor, &terms, Page::Appearance);
    items.push(look.command("appearance.cycle"));
    items.push(command(
        "theme-editor",
        t("Toggle theme editor"),
        Icon::Palette,
        &["appearance", "colors", "palette", "customize"],
        "themeEditor.toggle",
    ));

    let boring = client::settings(app).boring_sidebar_enabled;
    let title = if boring { "Turn off boring sidebar" } else { "Turn on boring sidebar" };
    let terms = ["toggle boring sidebar", "group by project", "project folders"];
    items.push(act("toggle-boring-sidebar", t(title), Icon::Folder, &terms, move |app, tx| {
        client::update(app, tx, |settings| settings.boring_sidebar_enabled = !boring);
    }));

    if !app.environments.is_empty() {
        let terms = [
            "pull requests",
            "prs",
            "pr",
            "merge requests",
            "mrs",
            "mr",
            "github",
            "gitlab",
            "bitbucket",
            "azure devops",
            "forgejo",
            "review",
            "merge",
            "branch",
        ];
        let to = Route::Page("pull-requests");
        let title = t("Open pull requests");
        items.push(go("pull-requests", title, Icon::GitPullRequestArrow, &terms, to));
    }
    if app.environments.keys().any(|id| server::capability(app, id, "issues")) {
        let terms = ["issues", "issue", "bugs", "tracker", "github", "triage"];
        let to = Route::Page("issues");
        items.push(go("issues", t("Open issues"), Icon::CircleDot, &terms, to));
    }
    let terms = ["mcp", "connector", "another app", "outside agents", "server address"];
    let title = t("Use T3 Code in another app (MCP)");
    items.push(act("use-in-another-app", title, Icon::Plug, &terms, |app, tx| {
        if let Some(home) = crate::search::home_machine(app) {
            t3_settings_connections::show_access(app, tx, &home);
            t3_settings_general::open_setting(app, tx, "mcp-url");
        } else {
            app.emit(tx, Navigate(Route::Settings("connections")));
        }
    }));
    if app.environments.keys().any(|id| server::settings(app, id).workflows_enabled) {
        let terms = ["workflows", "workflow", "runs", "automation", "definitions", "schedule"];
        let to = Route::Page("workflows");
        items.push(go("workflows", t("Open workflows"), Icon::Workflow, &terms, to));
    }
    let terms = ["usage", "use", "tokens", "cost", "spend", "limits", "stats", "analytics"];
    let to = Route::Page("usage");
    let usage = go("usage", t("Open usage"), Icon::ChartNoAxesColumn, &terms, to);
    items.push(usage.command("usage.open"));
    if server::any_capability(app, "wrappedHistory") {
        let terms = ["wrapped", "year", "recap", "review", "2026", "stats", "share"];
        items.push(go(
            "wrapped",
            t("Open Wrapped 2026"),
            Icon::Package,
            &terms,
            Route::Page("wrapped"),
        ));
    }
    for (key, title, id) in [
        ("focus-next", "Focus Next Workspace Area", "workspace.focusNext"),
        ("focus-previous", "Focus Previous Workspace Area", "workspace.focusPrevious"),
    ] {
        let terms = ["accessibility", "navigation", "focus", "F6"];
        items.push(command(key, t(title), Icon::Monitor, &terms, id));
    }
    let terms = ["settings", "preferences", "configuration", "keybindings"];
    let to = Route::Settings("general");
    items.push(go("settings", t("Open settings"), Icon::Settings, &terms, to));

    if let Some((environment, project)) = start::current_project(app) {
        let pinned = project.pinned_at.is_some();
        let (title, icon) =
            if pinned { ("Unpin project", Icon::PinOff) } else { ("Pin project", Icon::Pin) };
        let (home, id) = (environment.clone(), project.id.clone());
        let terms = ["pin", "unpin", "project", "favorite"];
        let pin = act("project-pin", t(title), icon, &terms, move |app, tx| {
            pin_project(app, tx, &home, &id, !pinned);
        });
        items.push(pin.note(project.title.clone()));
        let terms = [
            "name",
            "icon",
            "scripts",
            "model",
            "workspace",
            "grouping",
            "checkout",
            "remove",
            "t3.json",
        ];
        let id = project.id.clone();
        let settings =
            act("project-settings", t("Project settings"), Icon::Folder, &terms, move |app, tx| {
                use t3_settings_general::scope;
                let groups = t3_sidebar_chrome::scope(app);
                let project = groups.group_of(&environment, &id).map(|group| group.key.clone());
                let selection = scope::Selection { project, ..Default::default() };
                if scope::selection(app) != &selection {
                    scope::select(app, tx, selection);
                }
                app.emit(tx, Navigate(Route::Settings("projects")));
            });
        items.push(settings.note(project.title.clone()));
    }
}

pub fn pin_project(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    id: &str,
    pinned: bool,
) {
    let change = store::ProjectChange { pinned: Some(pinned), ..Default::default() };
    let done = |app: &mut App, tx: &mut Tx, result| {
        if let Err(error) = result {
            start::failed(app, tx, "Unable to run command", &error);
        }
    };
    store::update_project(app, tx, environment, &id.into(), &change, done);
}
