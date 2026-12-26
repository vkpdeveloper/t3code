use std::time::Duration;

use rune::{TextEdit, Tx, text};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_store::{PullRequestLink, Store};
use t3_ui::{Button, Dialog, FieldSize, Icon, font, input};

use crate::forge::{self, Forge};

const DIALOG: &str = "link-pull-request";

#[derive(Default)]
pub(crate) struct Linking {
    thread: Option<ThreadRef>,
    reference: TextEdit,
    pending: bool,
    error: Option<String>,
    title: Option<String>,
}

pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    *app.get_mut::<Linking>() = Linking { thread: Some(thread.clone()), ..Linking::default() };
    t3_ui::open(app, tx, DIALOG);
}

fn resolve(
    app: &App,
    thread: &ThreadRef,
    value: &str,
) -> Result<(PullRequestLink, String), String> {
    let value = value.trim();
    let invalid = || t(app, "Use a pull request URL, 123, or #123.", &[]);
    let digits = value.strip_prefix('#').unwrap_or(value);
    let url = if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
        let store = app.get::<Store>();
        let project = store
            .thread(thread)
            .and_then(|row| store.project(&thread.environment, &row.project_id));
        let identity = project.and_then(|project| project.repository_identity.as_ref());
        let Some((identity, web)) = identity.and_then(|it| Some((it, it.web_url.as_deref()?)))
        else {
            return Err(t(
                app,
                "Paste the full pull request URL; this thread has no repository to resolve the number against.",
                &[],
            ));
        };
        let path = match Forge::from_kind(identity.provider.as_deref().unwrap_or_default()) {
            Forge::GitLab => "-/merge_requests",
            Forge::Bitbucket | Forge::BitbucketDataCenter => "pull-requests",
            Forge::AzureDevOps => "pullrequest",
            Forge::Forgejo => "pulls",
            _ => "pull",
        };
        format!("{}/{path}/{digits}", web.trim_end_matches('/'))
    } else {
        value.to_owned()
    };
    let link = forge::parse(&url)
        .filter(|link| {
            !url.contains(char::is_whitespace)
                && !link.host.is_empty()
                && !link.host.contains('@')
                && link.number <= 9_007_199_254_740_991
        })
        .ok_or_else(invalid)?;
    let Some(project) = forge::project_for(app, &thread.environment, &link) else {
        return Err(t3_prefs::t!(
            app,
            "No project in this environment can read {host}/{repository}.",
            host = link.host,
            repository = link.repository
        ));
    };
    Ok((
        PullRequestLink {
            host: link.host,
            repository: link.repository,
            number: link.number,
            url,
            repository_web_url: Some(link.repository_url),
            source: "manual".into(),
            ..Default::default()
        },
        project,
    ))
}

fn changed(app: &mut App, _: &mut Tx) {
    let state = app.get_mut::<Linking>();
    state.error = None;
    state.title = None;
    let Some(thread) = state.thread.clone() else { return };
    let value = state.reference.text.clone();
    t3_ui::after(app, Duration::from_millis(300), move |app, _| {
        let state = app.get::<Linking>();
        if !t3_ui::is_open(app, DIALOG)
            || state.thread.as_ref() != Some(&thread)
            || state.reference.text != value
        {
            return;
        }
        let Ok((link, project)) = resolve(app, &thread, &value) else { return };
        let input = json!({
            "projectId": project, "host": link.host,
            "repository": link.repository, "number": link.number,
        });
        app.call(
            &thread.environment.clone(),
            "pullRequests.detail",
            input,
            move |app, tx, result| {
                let state = app.get_mut::<Linking>();
                if state.thread.as_ref() == Some(&thread) && state.reference.text == value {
                    state.title =
                        result.ok().and_then(|detail| detail["title"].as_str().map(str::to_owned));
                    tx.animated();
                }
            },
        );
    });
}

fn submit(app: &mut App, tx: &mut Tx) {
    let state = app.get::<Linking>();
    let Some(thread) = state.thread.clone().filter(|_| !state.pending && !tx.key_repeat()) else {
        return;
    };
    let Ok((link, _)) = resolve(app, &thread, &state.reference.text) else { return };
    app.get_mut::<Linking>().pending = true;
    let owner = thread.clone();
    t3_store::link_pull_request(app, tx, &thread, &link, move |app, tx, result| {
        let state = app.get_mut::<Linking>();
        if state.thread.as_ref() != Some(&owner) {
            return;
        }
        state.pending = false;
        match result {
            Ok(()) => t3_ui::close(app, tx, DIALOG),
            Err(t3_core::RpcError::Disconnected(_)) => {
                let message = t(app, "This environment is not connected.", &[]);
                app.get_mut::<Linking>().error = Some(message);
            }
            Err(error) => state.error = Some(error.to_string()),
        }
        tx.animated();
    });
}

pub fn dialog(app: &App, thread: &ThreadRef) {
    let state = app.get::<Linking>();
    if state.thread.as_ref() != Some(thread) {
        return;
    }
    Dialog::new(DIALOG, t(app, "Link pull request", &[]))
        .description(t(app, "Paste a pull request URL or enter 123 / #123.", &[]))
        .width(440.0)
        .locked(state.pending)
        .build(app, |dialog| {
            let value = &state.reference.text;
            let resolved = resolve(app, thread, value);
            let error = state
                .error
                .as_ref()
                .or_else(|| resolved.as_ref().err().filter(|_| !value.is_empty()));
            let label = t(app, "Pull request URL or #42", &[]);
            let field = input(&state.reference, label.clone(), FieldSize::Md)
                .placeholder(label)
                .leading_icon(Icon::Link2.glyph())
                .autofocus()
                .read_only(state.pending)
                .invalid(error.is_some())
                .on_edit(|app: &mut App| &mut app.get_mut::<Linking>().reference)
                .on_change(changed)
                .on_submit(submit)
                .build(&app.kit)
                .key("link-reference");
            let mut dialog = dialog.child(field);
            if let Ok((link, _)) = &resolved {
                if let Some(title) = &state.title {
                    dialog = dialog.child(
                        text(title.clone()).font(font::ROW_MEDIUM).color(app.colors.text).wrap(),
                    );
                }
                let identity = format!("{}/{} #{}", link.host, link.repository, link.number);
                dialog = dialog
                    .child(text(identity).font(font::SMALL).color(app.colors.text_muted).wrap());
            }
            if let Some(error) = error {
                dialog = dialog.child(
                    text(error.clone())
                        .font(font::SMALL)
                        .color(app.colors.error)
                        .wrap()
                        .role("alert"),
                );
            }
            let label = if state.pending {
                t(app, "Linking...", &[])
            } else {
                t_in(app, "verb, button", "Link", &[])
            };
            dialog.cancel(t(app, "Cancel", &[])).action(
                Button::new(label)
                    .key("link-submit")
                    .primary()
                    .disabled(state.pending || resolved.is_err())
                    .on_press(submit),
            )
        });
}
