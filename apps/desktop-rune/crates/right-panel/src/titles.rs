//! What a tab is called and the mark beside it.

use rune::{Color, El};
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Store, Thread};
use t3_ui::{Icon, agent_icon, file_icon, icon, pull_request_mark};

use crate::state::Surface;

pub fn title(app: &App, owner: &ThreadRef, surface: &Surface) -> String {
    let store = app.get::<Store>();
    match surface {
        Surface::FromChat { surface, .. } => title(app, owner, surface),
        Surface::Diff => t(app, "Diff", &[]),
        Surface::Files => t(app, "Files", &[]),
        Surface::File { path } => path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned(),
        Surface::Browser => t(app, "Browser", &[]),
        Surface::Device => crate::tabs(app, owner)
            .and_then(|tabs| tabs.device_title.as_deref())
            .or_else(|| t3_device::active_name(app, owner))
            .map_or_else(|| t(app, "Device", &[]), str::to_owned),
        Surface::Terminal => t(app, "Terminal", &[]),
        Surface::WorkflowRun { environment, run } => t3_workflows::run_title(app, environment, run)
            .unwrap_or_else(|| t(app, "Workflow", &[])),
        Surface::LinkedItems => t(app, "Linked items", &[]),
        Surface::Subagents => t(app, "Subagents", &[]),
        Surface::Thread { .. } => surface
            .child()
            .and_then(|child| store.thread(&child).map(|child| thread_title(child)))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| t(app, "Thread", &[])),
        Surface::PullRequest { url, .. } => format!("#{}", last_segment(url)),
        Surface::Issue { url, .. } => {
            let mut links = store.thread(owner).into_iter().flat_map(|thread| &thread.issues);
            let known = links.find(|link| link.url == *url);
            known.map_or_else(|| issue_key(url), |link| link.display_key.clone())
        }
    }
}

pub fn mark(app: &App, owner: &ThreadRef, surface: &Surface, size: f32) -> El {
    let plain = |glyph| icon(glyph, size).color(app.colors.text_muted);
    match surface {
        Surface::FromChat { surface, .. } => mark(app, owner, surface, size),
        Surface::Diff => plain(Icon::FileDiff),
        Surface::Files => plain(Icon::Files),
        Surface::File { path } => file_icon(path, size),
        Surface::Browser => plain(Icon::Globe),
        Surface::Device => plain(Icon::Smartphone),
        Surface::Terminal => plain(Icon::SquareTerminal),
        Surface::WorkflowRun { .. } => plain(Icon::Workflow),
        Surface::LinkedItems => plain(Icon::Link2),
        Surface::Subagents => plain(Icon::Bot),
        Surface::Issue { .. } => plain(Icon::CircleDot),
        Surface::Thread { .. } => {
            let store = app.get::<Store>();
            let driver = surface.child().and_then(|child| {
                let instance = &store.thread(&child)?.provider_instance_id;
                Some(driver(app, &child.environment, instance))
            });
            agent_icon(app, driver.unwrap_or_default(), size)
        }
        Surface::PullRequest { url, .. } => {
            let thread = app.get::<Store>().thread(owner);
            let link = thread
                .into_iter()
                .flat_map(|thread| thread.shown_pull_requests())
                .find(|link| link.url == *url);
            let (glyph, color) = pull_request_mark(app, link.map_or("open", link_state));
            icon(glyph, size).color(color)
        }
    }
}

/// A thread at work or waiting for the person, on its own tab and on the subagents tab, and a file
/// that is not saved yet.
pub fn dot(app: &App, owner: &ThreadRef, surface: &Surface) -> Option<Color> {
    let store = app.get::<Store>();
    let color = |thread: &ThreadRef| {
        let status = store.status(thread);
        if status.needs_user() {
            Some(app.colors.link)
        } else {
            status.is_busy().then_some(app.colors.text_muted)
        }
    };
    match surface {
        Surface::FromChat { surface: inner, .. } => dot(app, &surface.source()?, inner),
        Surface::Thread { .. } => color(&surface.child()?),
        Surface::File { path } => {
            t3_file_preview::is_pending(app, owner, path).then_some(app.colors.text_muted)
        }
        Surface::Subagents => {
            let dots = crate::subagents::descendants(app, owner);
            let dots = dots.iter().filter_map(|(child, _)| color(child));
            dots.fold(
                None,
                |shown, dot| if shown == Some(app.colors.link) { shown } else { Some(dot) },
            )
        }
        _ => None,
    }
}

pub fn link_state(link: &t3_store::PullRequestLink) -> &'static str {
    match &link.snapshot {
        Some(snapshot) if snapshot.state == t3_store::PullRequestState::Open => {
            if snapshot.is_draft { "draft" } else { "open" }
        }
        Some(snapshot) => snapshot.state.as_str(),
        None => "open",
    }
}

/// The kind of agent behind a provider instance. Built-in instances are named after it.
pub fn driver<'a>(app: &'a App, environment: &str, instance: &'a str) -> &'a str {
    let provider = server::providers(app, environment)
        .iter()
        .find(|provider| *provider.instance_id == *instance);
    provider.map_or(instance, |provider| &provider.driver)
}

pub fn thread_title(thread: &Thread) -> String {
    if thread.is_subagent() { subagent_title(&thread.title) } else { thread.title.clone() }
}

/// Providers name subagents after a path (`/root/review/check_tests`) or with a prefix.
pub fn subagent_title(title: &str) -> String {
    const PREFIX: &str = "subagent:";
    let title = match title.get(..PREFIX.len()) {
        Some(start) if start.eq_ignore_ascii_case(PREFIX) => title[PREFIX.len()..].trim_start(),
        _ => title,
    };
    let Some(path) = title.strip_prefix("/root/") else { return title.to_owned() };
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let words = name.split(|c: char| c == '_' || c.is_whitespace()).filter(|word| !word.is_empty());
    let words: Vec<String> = words
        .map(|word| {
            let mut letters = word.chars();
            letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
        })
        .collect();
    if words.is_empty() { title.to_owned() } else { words.join(" ") }
}

fn last_segment(url: &str) -> &str {
    url.trim_end_matches('/').rsplit('/').next().unwrap_or(url)
}

/// `#12` for a numbered issue, `ENG-7` for one whose address goes on with its title.
fn issue_key(url: &str) -> String {
    let segments: Vec<&str> = url.trim_end_matches('/').split('/').collect();
    let at = segments.iter().rposition(|part| matches!(*part, "issue" | "issues" | "browse"));
    let key = at.and_then(|at| segments.get(at + 1)).copied().unwrap_or(last_segment(url));
    if key.bytes().all(|byte| byte.is_ascii_digit()) { format!("#{key}") } else { key.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_like_the_web_app() {
        assert_eq!(subagent_title("Subagent: Check the tests"), "Check the tests");
        assert_eq!(subagent_title("/root/review/check_the_tests"), "Check The Tests");
        assert_eq!(subagent_title("Fix é"), "Fix é");
        assert_eq!(issue_key("https://github.com/acme/atlas/issues/31"), "#31");
        assert_eq!(issue_key("https://linear.app/acme/issue/ENG-7/fix-dates"), "ENG-7");
    }
}
