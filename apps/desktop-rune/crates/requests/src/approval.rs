//! Approvals: what the agent wants to do, and every decision the provider offers on it.

use std::sync::Arc;

use rune::{El, Key, KeyEvent, Tx, col, el, row, text};
use rune_kit::Placement;
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::{t, t_in};
use t3_store::{
    ApprovalOption, ApprovalRequest, Decision, ItemBody, PendingRequestItem, PushHooks,
    RequestKind, Store, interrupt, quiet,
};
use t3_ui::{Button, ButtonKind, ButtonSize, MenuItem, Popover, Tone, font, menu, notice};
use t3_ui::{Icon, icon};

use crate::state::Requests;
use crate::{approval_text, send};

const VERB: &str = "verb, response to an approval request";

struct Choice {
    decision: Decision,
    label: String,
    warning: Option<String>,
}

fn choices(app: &App, request: &ApprovalRequest) -> Vec<Choice> {
    let offered = |option: &ApprovalOption| {
        let decision = Decision::parse(&option.decision);
        let label = if option.scope.as_deref() == Some("project") {
            t(app, "Always allow in this project", &[])
        } else {
            option.label.clone()
        };
        let warning = option.warning.clone();
        (decision != Decision::Unknown).then_some(Choice { decision, label, warning })
    };
    if let Some(options) = &request.options {
        return options.iter().filter_map(offered).collect();
    }
    let make = |decision, label| Choice { decision, label, warning: None };
    vec![
        make(Decision::Cancel, t_in(app, VERB, "Cancel", &[])),
        make(Decision::Decline, t_in(app, VERB, "Decline", &[])),
        make(Decision::AcceptForSession, t(app, "Always allow this session", &[])),
        make(Decision::Accept, t_in(app, VERB, "Approve", &[])),
    ]
}

fn title(app: &App, request: &ApprovalRequest) -> String {
    let words = match request.request_kind {
        _ if request.push_hooks.is_some() => "Push hooks approval",
        RequestKind::FileRead => "File read approval",
        RequestKind::FileChange => "File change approval",
        RequestKind::McpElicitation => "App permission approval",
        RequestKind::Permission => "App access approval",
        _ => "Command approval",
    };
    t(app, words, &[])
}

fn override_words(app: &App, why: &str) -> String {
    let words = if why == "ask_rule" {
        "Full access skips approvals, but an ask rule in the agent's own settings matches this \
         action, so it still asks. Remove or narrow that rule to stop these prompts."
    } else {
        "Full access skips approvals, but the agent still stops for a few safety checks of its own \
         that no setting can skip, such as a delete whose path it can't verify. T3 Code can't turn \
         these off, so check the request and approve it if it's what you expect."
    };
    t(app, words, &[])
}

fn body(pending: &PendingRequestItem) -> Option<&ApprovalRequest> {
    match &pending.item.body {
        ItemBody::ApprovalRequest(request) => Some(request),
        _ => None,
    }
}

/// `leads` marks the first approval, which has the field that answers with words.
pub fn view(
    app: &App,
    thread: &ThreadRef,
    pending: &PendingRequestItem,
    leads: bool,
) -> Option<El> {
    let request = body(pending)?;
    let c = &app.colors;
    let live = is_live(pending);
    let why = request.full_access_override.as_deref().map(|why| {
        let words = override_words(app, why);
        let question = t(app, "Why am I being asked this?", &[]);
        let key = format!("why-{}", pending.id);
        let trigger = Button::icon(Icon::CircleHelp, question.clone())
            .key("why")
            .ghost()
            .size(ButtonSize::Xs);
        Popover::new(key).label(question).placement(Placement::TopEnd).width(300.0).build(
            app,
            trigger.build(app),
            move || text(words).font(font::ROW).color(c.text).wrap(),
        )
    });
    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icon(Icon::ShieldAlertFilled, 16.0).color(c.attention))
        .child(text(title(app, request)).font(font::BODY_MEDIUM).color(c.text_strong))
        .children(request.app_name.as_ref().map(|name| {
            text(name).font(font::ROW).color(c.text_muted).truncate().shrink().min_w(0.0)
        }))
        .child(el().grow(1.0))
        .children(why);
    let gone = (!live).then(|| {
        let words = "Provider process is gone. Interrupt or restart the run to respond.";
        notice(app, Tone::Warning, t(app, words, &[]), stop_button(app, thread))
    });
    let section = section(&pending.id)
        .child(head)
        .child(detail(app, &pending.id, request))
        .children(reason(app, request))
        .children(gone)
        .children(error(app, thread, pending))
        .child(
            row()
                .w_full()
                .gap(8.0)
                // In a narrow window the buttons go under the field.
                .flex_wrap()
                .items_end()
                .justify_end()
                .children((leads && live).then(|| {
                    let field = feedback(app, thread, pending);
                    col().key("words").grow(1.0).w(0.0).min_w(240.0).child(field)
                }))
                .child(actions(app, thread, pending, request, leads)),
        );
    Some(section)
}

fn section(id: &str) -> El {
    col().key(format!("approval-{id}")).w_full().px(16.0).pt(14.0).pb(12.0).gap(10.0)
}

fn is_live(pending: &PendingRequestItem) -> bool {
    &*pending.request.response_capability.kind == "live"
}

fn reason(app: &App, request: &ApprovalRequest) -> Option<El> {
    let words = request.reason.as_deref().map(str::trim).filter(|words| !words.is_empty())?;
    Some(text(words).font(font::ROW).color(app.colors.text_muted).wrap().selectable(true))
}

fn error(app: &App, thread: &ThreadRef, pending: &PendingRequestItem) -> Option<El> {
    problem(app, &(thread.clone(), pending.id.clone()))
}

/// What went wrong with the last answer to a request.
pub fn problem(app: &App, key: &crate::state::Key) -> Option<El> {
    let words = app.get::<Requests>().errors.get(key)?;
    let line = text(words).key("error").font(font::ROW).color(app.colors.error).wrap();
    Some(line.role("alert").transition(rune::Transition::opacity()))
}

/// Stops the run, for a request that nothing can answer any more.
pub fn stop_button(app: &App, thread: &ThreadRef) -> Option<Button> {
    let run = app.get::<Store>().detail(thread)?.active_run()?.id.clone();
    let thread = thread.clone();
    let button = Button::icon(Icon::CircleStop, t(app, "Stop generation", &[])).key("stop");
    Some(button.on_press(move |app, tx| interrupt(app, tx, &thread, Some(&run), quiet)))
}

fn detail(app: &App, id: &str, request: &ApprovalRequest) -> El {
    let c = &app.colors;
    let frame = col().w_full().gap(6.0).px(12.0).py(10.0).radius(8.0).fill(c.text.alpha(0.05));
    if let Some(hooks) = &request.push_hooks {
        return push_hooks(app, frame, hooks);
    }
    let label = title(app, request);
    let prompt = request.prompt.as_deref().filter(|prompt| !prompt.trim().is_empty());
    let command = request.request_kind == RequestKind::Command && prompt.is_some();
    let shown = prompt.unwrap_or(&label);
    frame.children(approval_text::view(app, id, &label, shown, command))
}

fn push_hooks(app: &App, frame: El, hooks: &PushHooks) -> El {
    let c = &app.colors;
    let line = |name: String, value: &str, note: Option<&str>| {
        col()
            .w_full()
            .gap(2.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .child(text(name).font(font::SMALL).color(c.text_muted))
                    .children(note.map(|note| {
                        text(note).font(font::SMALL_MEDIUM).color(c.text).truncate().shrink()
                    })),
            )
            .children(approval_text::view(app, value, value, value, true))
    };
    let question = t(app, "Run this repository's push hooks?", &[]);
    let configured = "a hook Git's configuration defines";
    let configured = t_in(app, configured, "Configured hook", &[]);
    frame
        .child(text(question).font(font::ROW_MEDIUM).color(c.text).wrap())
        .child(line(t_in(app, "field label", "Branch", &[]), &hooks.branch, None))
        .children(hooks.files.iter().map(|file| line(t(app, "Hook file", &[]), file, None)))
        .children(
            hooks
                .commands
                .iter()
                .map(|hook| line(configured.clone(), &hook.command, Some(&hook.name))),
        )
}

fn feedback(app: &App, thread: &ThreadRef, pending: &PendingRequestItem) -> El {
    let supported = pending.request.response_capability.supports_feedback == Some(true);
    let placeholder = if supported {
        t(app, "Send feedback to decline this request", &[])
    } else {
        t(app, "Send a message to decline and redirect the agent", &[])
    };
    let state = app.get::<Requests>();
    let empty = rune::TextEdit::default();
    let edit = state.feedback.get(thread).unwrap_or(&empty);
    let (mine, submitted) = (thread.clone(), thread.clone());
    t3_ui::text_area(edit, placeholder.clone(), 1, 5)
        .placeholder(placeholder)
        .disabled(state.outbox.contains(&(thread.clone(), pending.id.clone())))
        .on_edit(move |app: &mut App| {
            app.get_mut::<Requests>().feedback.entry(mine.clone()).or_default()
        })
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let send = event.key == Key::Enter && !event.mods.shift && !event.mods.alt;
            if send && !tx.key_repeat() {
                send::decline_with_feedback(app, tx, &submitted);
            }
            send
        })
        .build(&app.kit)
        .key("feedback")
}

fn actions(
    app: &App,
    thread: &ThreadRef,
    pending: &PendingRequestItem,
    request: &ApprovalRequest,
    leads: bool,
) -> El {
    let sent = app.get::<Requests>().outbox.contains(&(thread.clone(), pending.id.clone()));
    let off = sent || !is_live(pending);
    let press = |decision: Decision| {
        let (thread, id) = (thread.clone(), pending.id.clone());
        move |app: &mut App, tx: &mut Tx| {
            let feedback = app.get::<Requests>().feedback.get(&thread);
            let typed = feedback.is_some_and(|edit| !edit.text.trim().is_empty());
            // Words in the field are the reason for declining, so they go along.
            if decision == Decision::Decline && leads && typed {
                send::decline_with_feedback(app, tx, &thread);
            } else {
                send::decide(app, tx, &thread, &id, decision);
            }
        }
    };
    let (mut main, mut more) = (Vec::new(), Vec::new());
    for choice in choices(app, request) {
        match choice.decision {
            Decision::Decline | Decision::Accept => main.push(choice),
            _ => more.push(choice),
        }
    }
    main.sort_by_key(|choice| choice.decision == Decision::Accept);
    let rest = (!more.is_empty()).then(|| {
        let label = t(app, "More approval options", &[]);
        let trigger = Button::icon(Icon::Ellipsis, label).key("more").ghost().size(ButtonSize::Sm);
        let items = more.into_iter().map(|choice| {
            let mut item = MenuItem::new(choice.label)
                .key(choice.decision.as_str())
                .on_select(press(choice.decision));
            if let Some(warning) = choice.warning {
                item = item.icon(Icon::TriangleAlert).detail(warning);
            }
            item
        });
        menu(app, &format!("more-{}", pending.id), trigger.disabled(off).build(app), |menu| {
            menu.items(items).placement(Placement::TopEnd)
        })
    });
    let main = main.into_iter().map(|choice| {
        let accept = choice.decision == Decision::Accept;
        let kind = if accept { ButtonKind::Primary } else { ButtonKind::Secondary };
        let mut button = Button::new(choice.label)
            .key(choice.decision.as_str())
            .kind(kind)
            .size(ButtonSize::Sm)
            .disabled(off)
            .on_press(press(choice.decision));
        if let Some(warning) = choice.warning {
            button = button.lead(Icon::TriangleAlert).tooltip(warning);
        }
        button.build(app)
    });
    // As tall as the field beside it, so they share a middle while it has one line.
    row().h(36.0).gap(8.0).items_center().children(rest).children(main)
}

/// The approvals of a subagent, answered in its own thread.
pub fn child(app: &App, thread: &ThreadRef) -> Option<El> {
    let c = &app.colors;
    let store = app.get::<Store>();
    let name: Arc<_> = store.thread(thread)?.clone();
    let approvals = store.detail(thread)?.pending_requests();
    let parts =
        approvals.iter().filter_map(|pending| {
            let request = body(pending)?;
            let to = thread.clone();
            let words = t!(app, "Approval needed from {title}", title = name.title.as_str());
            let open = t3_ui::text_button(app, "open", words, move |app, tx| {
                app.emit(tx, intent::Navigate(Route::Thread(to.clone())));
            });
            let gone = (!is_live(pending)).then(|| {
                let words =
                    "Provider process is gone. Interrupt or restart the child thread to respond.";
                notice(app, Tone::Warning, t(app, words, &[]), None)
            });
            let why = request.full_access_override.as_deref().map(|why| {
                text(override_words(app, why)).font(font::SMALL).color(c.text_muted).wrap()
            });
            let head = row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(icon(Icon::ShieldAlertFilled, 16.0).color(c.attention))
                .child(open.shrink().min_w(0.0))
                .children(request.app_name.as_ref().map(|name| {
                    text(name).font(font::SMALL).color(c.text_muted).truncate().shrink()
                }));
            let label = t!(app, "Approval from {title}", title = name.title.as_str());
            let view = section(&pending.id)
                .role("group")
                .label(label)
                .child(head)
                .child(detail(app, &pending.id, request))
                .children(gone)
                .children(reason(app, request))
                .children(why)
                .children(error(app, thread, pending))
                .child(actions(app, thread, pending, request, false).self_end());
            Some(view)
        });
    let parts: Vec<El> = parts.collect();
    let key = format!("child-{}", thread.thread);
    (!parts.is_empty()).then(|| col().key(key).w_full().children(parts))
}
