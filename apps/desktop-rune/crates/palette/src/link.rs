//! Opens the thread a `t3code://new?..` link asks for. A link only ever fills in a composer: it
//! never sends, clones or checks out by itself.

use rune::{Cx, El, Tx, el};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, Slot, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Project, ShellChanged, Store};
use t3_ui::{Button, Dialog, Toast, toast};

use crate::link_text::{Link, Repository, parse};
use crate::new_thread::{failed, projects_by_use, scratch_environment};
use crate::{add_project, clone, paths};

const DIALOG: &str = "new-thread-link";

#[derive(Default)]
struct Links {
    /// Came before a machine said which projects it has.
    waiting: Option<Asked>,
    /// Names a repository no project here is a checkout of.
    missing: Option<(Repository, Asked)>,
}

#[derive(Clone, Default)]
struct Asked {
    text: String,
    hidden: usize,
    repository: Option<Repository>,
    pull_request: Option<String>,
    provider: Option<String>,
    model: Option<String>,
}

pub fn register(app: &mut App) {
    app.insert(Links::default());
    app.fill(Slot::Overlay(DIALOG), dialog);
    app.on::<ShellChanged>(|app, tx, _| {
        if let Some(asked) = app.get_mut::<Links>().waiting.take() {
            open(app, tx, asked);
        }
    });
}

/// Opens a new thread with the prompt, project and model a `t3code://new` link names, and says
/// whether it was one.
pub fn open_new_thread_link(app: &mut App, tx: &mut Tx, link: &str) -> bool {
    let Some(read) = parse(link) else { return false };
    match read.map_err(|why| t(app, why, &[])).and_then(|link| ask(app, link)) {
        Ok(asked) => open(app, tx, asked),
        Err(why) => refuse(app, tx, why),
    }
    true
}

fn ask(app: &App, link: Link) -> Result<Asked, String> {
    let (text, hidden) = t3_desktop::link_prompt(app, link.prompt.as_deref().unwrap_or_default())?;
    if text.is_empty() && link.pull_request.is_none() {
        return Err(t(app, "This link has no prompt.", &[]));
    }
    let Link { repository, pull_request, provider, model, .. } = link;
    Ok(Asked { text, hidden, repository, pull_request, provider, model })
}

fn refuse(app: &mut App, tx: &mut Tx, why: String) {
    let title = t(app, "Could not open the link", &[]);
    toast(app, tx, Toast::error(title).description(why));
}

fn open(app: &mut App, tx: &mut Tx, asked: Asked) {
    let store = app.get::<Store>();
    if !app.environments.keys().any(|id| store.shell(id).is_some()) {
        app.get_mut::<Links>().waiting = Some(asked);
        return;
    }
    if let Some(thread) = asked.pull_request.as_deref().and_then(|url| thread_of(app, url)) {
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
        return place(app, tx, &thread, &asked, None);
    }
    let Some(repository) = asked.repository.clone() else {
        return without_project(app, tx, asked);
    };
    let is_checkout = |project: &Project| {
        let identity = project.repository_identity.as_ref();
        project.archived_at.is_none()
            && identity.is_some_and(|it| {
                let origin = it.origin.as_ref().and_then(|origin| origin["canonicalKey"].as_str());
                repository.is_key(origin.unwrap_or(&it.canonical_key))
            })
    };
    let found = projects_by_use(app).into_iter().find(|(_, project)| is_checkout(project));
    match found {
        Some((environment, project)) => begin(app, tx, &environment, &project.id, &asked),
        None => {
            app.get_mut::<Links>().missing = Some((repository, asked));
            t3_ui::open(app, tx, DIALOG);
        }
    }
}

/// The latest thread linked to a pull request.
fn thread_of(app: &App, url: &str) -> Option<ThreadRef> {
    let linked = app.get::<Store>().threads().filter(|(_, thread)| {
        let links = thread.pull_requests.iter().flatten();
        let mut links =
            links.filter(|link| *link.source != *"stack-dismissed").map(|link| &link.url);
        let own = thread.linked_pull_request.as_ref().map(|link| &link.url);
        links.any(|link| link.eq_ignore_ascii_case(url))
            || own.is_some_and(|link| link.eq_ignore_ascii_case(url))
    });
    let (environment, thread) = linked.max_by_key(|(_, thread)| thread.active_at())?;
    Some(ThreadRef { environment: environment.clone(), thread: thread.id.clone() })
}

fn begin(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, project: &str, asked: &Asked) {
    let thread = t3_composer::new_thread(app, tx, environment, &project.into());
    let note = asked
        .provider
        .as_deref()
        .and_then(|provider| pick_model(app, tx, &thread, provider, asked.model.as_deref()));
    place(app, tx, &thread, asked, note);
    if let Some(url) = &asked.pull_request {
        // Checking out runs the project's setup on someone's code, so a person starts it.
        t3_branch::open_pull_request_checkout(app, tx, &thread, url);
    }
}

/// Applies the agent and model the link asks for. Returns what to say when they are not there.
fn pick_model(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    provider: &str,
    model: Option<&str>,
) -> Option<String> {
    let driver = if provider == "claude" { "claudeagent" } else { provider };
    let mut usable: Vec<_> = server::providers(app, &thread.environment)
        .iter()
        .filter(|it| it.driver.eq_ignore_ascii_case(driver) && it.enabled)
        .filter(|it| it.availability.as_deref() != Some("unavailable"))
        .filter(|it| {
            matches!(it.status, server::ProviderStatus::Ready | server::ProviderStatus::Warning)
        })
        .collect();
    usable.sort_by_key(|it| it.status == server::ProviderStatus::Warning);
    let exact = model.and_then(|model| {
        let is = |it: &&server::ProviderModel| {
            it.slug.eq_ignore_ascii_case(model)
                || it.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(model))
        };
        usable.iter().find_map(|it| Some((*it, it.models.iter().find(is)?)))
    });
    let usual = || {
        let first = *usable.first()?;
        let models = &first.models;
        Some((first, models.iter().find(|it| it.is_default).or(models.first())?))
    };
    let provider = provider.to_owned();
    let Some((instance, found)) = exact.or_else(usual) else {
        let text = "The link asked for {provider}, which is not set up here, so your default model is used.";
        return Some(t(app, text, &[("provider", provider.into())]));
    };
    let note = model.filter(|_| exact.is_none()).map(|model| {
        let text = "The link asked for {model}, which {provider} does not offer here, so its default model is used.";
        t(app, text, &[("model", model.into()), ("provider", provider.into())])
    });
    let (instance, found) = (instance.instance_id.clone(), found.slug.clone());
    t3_model_picker::pick_model(app, tx, thread, &instance, &found, false);
    note
}

fn place(app: &mut App, tx: &mut Tx, thread: &ThreadRef, asked: &Asked, note: Option<String>) {
    if asked.hidden > 0 {
        let title = t(app, "This prompt had hidden characters, it may be malicious", &[]);
        let text = "{count, plural, one {T3 Code removed {count} hidden character. Read the prompt before you send it.} other {T3 Code removed {count} hidden characters. Read the prompt before you send it.}}";
        let text = t(app, text, &[("count", asked.hidden.into())]);
        toast(app, tx, Toast::warning(title).description(text).persistent());
    }
    if asked.text.is_empty() {
        return;
    }
    let written = t3_composer::text(app, thread);
    let has_own = !(written.trim().is_empty() || written == asked.text);
    if !has_own && t3_attachments::count(app, thread) == 0 {
        return write(app, tx, thread, &asked.text, note.as_deref());
    }
    let title = t(app, "Linked prompt ready", &[]);
    let why = "This thread already has a draft. Replace it with the linked prompt?";
    let ready = Toast::info(title).description(t(app, why, &[])).persistent();
    let (thread, prompt) = (thread.clone(), asked.text.clone());
    let replace = move |app: &mut App, tx: &mut Tx| {
        t3_attachments::discard(app, tx, &thread);
        write(app, tx, &thread, &prompt, note.as_deref());
    };
    toast(app, tx, ready.action(t(app, "Replace draft", &[]), replace));
}

fn write(app: &mut App, tx: &mut Tx, thread: &ThreadRef, prompt: &str, note: Option<&str>) {
    t3_composer::set_text(app, tx, thread, prompt);
    let title = t(app, "Prompt added from a link", &[]);
    let mut text = t(app, "Read it before you send.", &[]);
    if let Some(note) = note {
        text = format!("{text} {note}");
    }
    toast(app, tx, Toast::info(title).description(text));
}

fn without_project(app: &mut App, tx: &mut Tx, mut asked: Asked) {
    let Some(environment) = scratch_environment(app) else {
        let why = "None of your machines can start a thread without a project right now.";
        return refuse(app, tx, t(app, why, &[]));
    };
    // With no checkout to put it on, the agent gets the address.
    if let Some(url) = asked.pull_request.take() {
        asked.text = format!("{}\n\n{url}", asked.text).trim().to_owned();
    }
    let home = environment.clone();
    let empty = serde_json::json!({});
    app.call(&environment, "projects.ensureScratch", empty, move |app, tx, answer| match answer {
        Ok(value) => {
            begin(app, tx, &home, value["projectId"].as_str().unwrap_or_default(), &asked);
        }
        Err(error) => failed(app, tx, "Could not start the thread", &error),
    });
}

fn clone_first(app: &mut App, tx: &mut Tx, repository: &Repository, asked: Asked) {
    let machine = add_project::new_project_machine(app);
    let root = machine.and_then(|id| Some((add_project::new_projects_root(app, &id)?, id)));
    let Some((root, environment)) = root else {
        let why = "This machine cannot clone from a link. Update T3 Code on it, or clone the repository from the command palette.";
        return refuse(app, tx, t(app, why, &[]));
    };
    let url = repository.url();
    let settings = server::settings(app, &environment);
    let to = match paths::clone_host_path(&url).filter(|_| settings.ghq_clone_layout) {
        Some(folder) => paths::join(&paths::first(&settings.add_project_base_directory), &folder),
        None => paths::join(&root, &paths::clone_name(&url)),
    };
    let (home, name) = (environment.clone(), repository.name());
    let input = clone::request(&url, &to);
    app.call(&environment, "projectClone.start", input, move |app, tx, answer| match answer {
        // The pull request can be checked out only once its repository is here.
        Ok(_) if asked.pull_request.is_some() => {
            let title = t(app, "Cloning {repository}", &[("repository", name.into())]);
            let text = t(app, "Open this link again when the clone finishes.", &[]);
            toast(app, tx, Toast::info(title).description(text));
        }
        Ok(value) => {
            begin(app, tx, &home, value["projectId"].as_str().unwrap_or_default(), &asked);
        }
        Err(error) => failed(app, tx, "Clone failed", &error),
    });
}

fn answer(app: &mut App, tx: &mut Tx) -> Option<(Repository, Asked)> {
    t3_ui::close(app, tx, DIALOG);
    app.get_mut::<Links>().missing.take()
}

fn dialog(app: &App, _: &mut Cx<App>) -> El {
    let Some((repository, _)) = &app.get::<Links>().missing else { return el() };
    let named = [("repository", repository.name().into())];
    let text = "Clone it to work on it here, or start without a project.";
    Dialog::new(DIALOG, t(app, "You don't have {repository}", &named))
        .description(t(app, text, &[]))
        .width(460.0)
        .build(app, |dialog| {
            let scratch = Button::new(t(app, "Use without project", &[]))
                .key("new-thread-link-scratch")
                .on_press(|app, tx| {
                    if let Some((_, asked)) = answer(app, tx) {
                        without_project(app, tx, asked);
                    }
                });
            let clone = Button::new(t(app, "Clone {repository}", &named))
                .key("new-thread-link-clone")
                .primary()
                .on_press(|app, tx| {
                    if let Some((repository, asked)) = answer(app, tx) {
                        clone_first(app, tx, &repository, asked);
                    }
                });
            dialog.action(scratch).action(clone)
        });
    el()
}
