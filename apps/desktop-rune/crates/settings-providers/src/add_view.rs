//! The dialog that adds a provider.

use std::rc::Rc;

use rune::{Cursor, El, TextEdit, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, AuthStatus};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, Dialog, FieldSize, Icon, SettingsRow, Tone,
    agent_icon, badge, close, disclosure_chevron, font, icon, input, link, motion, notice,
    open_link, separator,
};

use crate::accounts::{self, Auth};
use crate::add::{Adding, DIALOG, Draft, choose, draft_mut, drivers, go_to, save};
use crate::catalog::{ACP_REGISTRY, Driver};
use crate::colour;
use crate::fields::error_line;
use crate::form::{Change, Config, Form, note, panel};
use crate::instances::{self, Target};
use crate::page::environment_label;
use crate::policy::Locks;
use crate::registry::{self, Agent, text_of};
use crate::wizard::{Step, steps};
use crate::{chatgpt, setup, sign_in, variables};

const FAQ: &str = "https://github.com/pingdotgg/t3code/blob/main/docs/user/faq.md\
                   #can-i-add-a-bunch-of-accounts-for-one-provider";

pub fn dialog(app: &App) {
    let Some(draft) = &app.get::<Adding>().draft else { return };
    let words = "Add an account or configure a provider on {environmentLabel}.";
    let words = t!(app, words, environmentLabel = environment_label(app, &draft.env));
    let dialog = Dialog::new(DIALOG, t!(app, "Add provider")).description(words).width(672.0);
    dialog.build(app, |dialog| {
        let number = draft.number;
        let dialog = dialog.child(steps(app, DIALOG, header(app, draft), draft.step, {
            move |app, tx, step| go_to(app, tx, number, step)
        }));
        if let Some(target) = &draft.created {
            return account(app, dialog, target);
        }
        let dialog = match draft.step {
            0 => dialog.child(choice(app, draft)),
            1 => dialog.child(identity(app, draft)),
            _ => dialog.child(settings(app, draft)),
        };
        footer(app, dialog, draft)
    });
}

fn header(app: &App, draft: &Draft) -> Vec<Step> {
    let label = draft.identity().label.text.trim().to_owned();
    let workspace = || t!(app, "{provider} Workspace", provider = draft.driver.label);
    let label = if label.is_empty() { workspace() } else { label };
    let provider = if draft.is_local() {
        Some(t!(app, "Local ACP command"))
    } else if draft.is_acp() {
        let typed = text_of(draft.config(), "agentId");
        let picked = draft.agent.as_ref().map(|agent| agent.name.clone());
        picked.or_else(|| (!typed.is_empty()).then(|| typed.to_owned()))
    } else {
        Some(draft.driver.label.to_owned())
    };
    let disabled = draft.is_busy() || draft.created.is_some();
    let step = |label: &str, summary| Step {
        label: t_in(app, "wizard step", label, &[]),
        summary,
        disabled,
    };
    let mut all = vec![step("Provider", provider), step("Identity", Some(label))];
    if !draft.is_acp() {
        all.push(step("Config", None));
    } else if !draft.is_local() {
        all.push(step("Sign in", None));
    }
    all
}

fn grid(app: &App, draft: &Draft, label: String, options: &[&'static Driver]) -> El {
    let rows = options.chunks(2).map(|pair| {
        let line = row().w_full().gap(8.0).children(pair.iter().map(|&it| tile(app, draft, it)));
        if pair.len() < 2 { line.child(el().grow(1.0).w(0.0).px(12.0)) } else { line }
    });
    col().w_full().gap(8.0).role("radiogroup").label(label).children(rows)
}

fn tile(app: &App, draft: &Draft, driver: &'static Driver) -> El {
    let c = &app.colors;
    let selected = draft.driver.id == driver.id;
    let (fill, line) = if selected { (c.accent_soft(), c.accent) } else { (c.canvas, c.hairline) };
    let number = draft.number;
    row()
        .key(format!("add-driver-{}", driver.id))
        .grow(1.0)
        .w(0.0)
        .h(44.0)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .fill(fill)
        .border(1.0, line)
        .hover_fill(if selected { fill } else { c.hover() })
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .role("radio")
        .label(driver.label)
        .a11y_selected(selected)
        .on_press(move |app: &mut App, tx: &mut Tx| choose(app, tx, number, driver))
        .child(agent_icon(app, driver.id, 16.0))
        .child(text(driver.label).font(font::ROW_MEDIUM).color(c.text).truncate().grow(1.0).w(0.0))
        .children(selected.then(|| icon(Icon::Check, 14.0).color(c.text_strong)))
        .children(driver.badge.map(|label| badge(app, &t!(app, label), Tone::Warning)))
}

/// Shown when the environment already has an account of a provider that expects one per person.
pub fn accounts_note(app: &App, env: &EnvironmentId, driver: &str) -> Option<El> {
    let name = match driver {
        "codex" => "Codex",
        "claudeAgent" => "Claude",
        _ => return None,
    };
    let signed_in = server::providers(app, env).iter().any(|provider| {
        provider.driver == driver && provider.auth.status == AuthStatus::Authenticated
    });
    let words = "We do not recommend managing multiple {providerName} accounts in T3 Code.";
    let more = || {
        Button::new(t!(app, "More info"))
            .key("accounts-note-more")
            .size(ButtonSize::Xs)
            .kind(ButtonKind::Ghost)
            .on_press(|app, tx| open_link(app, tx, FAQ))
    };
    signed_in.then(|| notice(app, Tone::Info, t!(app, words, providerName = name), Some(more())))
}

fn choice(app: &App, draft: &Draft) -> El {
    let number = draft.number;
    let all = drivers(app, &draft.env);
    let acp = all.iter().any(|driver| driver.id == ACP_REGISTRY);
    let named = all.into_iter().filter(|driver| driver.id != ACP_REGISTRY);
    let (featured, more): (Vec<_>, Vec<_>) = named.partition(|driver| driver.featured);
    let title = t_in(app, "wizard step", "Provider", &[]);
    let heading = text(title.clone()).font(font::BODY_MEDIUM).color(app.colors.text);
    let locked = Locks::of(app, &draft.env, "codex").config("setupMode").is_some();
    let chatgpt = (draft.driver.id == "codex" && !locked).then(|| {
        Button::new(t!(app, "Connect a ChatGPT account instead"))
            .key("add-chatgpt")
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .on_press(move |app, tx| {
                let Some(env) = draft_mut(app, number).map(|draft| draft.env.clone()) else {
                    return;
                };
                close(app, tx, DIALOG);
                chatgpt::open(app, tx, &env);
            })
            .build(app)
    });
    let part = col()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(heading)
        .child(grid(app, draft, title, &featured))
        .children(accounts_note(app, &draft.env, draft.driver.id))
        .children(chatgpt);
    if more.is_empty() && !acp {
        return part;
    }
    let label = if draft.more { t!(app, "Show less") } else { t!(app, "Show more") };
    let fold = Button::new(label)
        .key("add-more")
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .trail_el(disclosure_chevron(app, draft.more, 12.0))
        .on_press(move |app, tx| {
            if let Some(draft) = draft_mut(app, number) {
                draft.more = !draft.more;
            }
            tx.animated();
        });
    let content = || {
        let mut rest = col().w_full().gap(16.0).pt(8.0);
        if !more.is_empty() {
            rest = rest.child(grid(app, draft, t!(app, "More providers"), &more));
        }
        if acp {
            let words = text(t!(app, "Or choose from ACP Registry"));
            let words = words.font(font::SMALL).color(app.colors.text_muted);
            let side = || el().grow(1.0).child(separator(app));
            let line = row().w_full().gap(12.0).items_center();
            rest = rest
                .child(line.child(side()).child(words).child(side()))
                .child(acp_part(app, draft));
        }
        rest
    };
    part.child(fold.build(app)).child(motion::expand("add-more-panel", draft.more, content()))
}

fn acp_part(app: &App, draft: &Draft) -> El {
    let c = &app.colors;
    let number = draft.number;
    let problem = draft.agent_problem(app).filter(|_| draft.tried);
    let problem = problem.map(|problem| error_line(app, problem));
    if !(draft.is_acp() && draft.manual) {
        let search = registry::view(app, &draft.env, number, &draft.search);
        return col().w_full().gap(8.0).child(search).children(problem);
    }
    let environment = environment_label(app, &draft.env);
    let (title, words) = if draft.is_local() {
        let words = "Run an installed ACP executable on {environment}.";
        (t!(app, "Local ACP command"), t!(app, words, environment = environment))
    } else {
        let words = "Enter an official registry ID and any local executable or auth override.";
        (t!(app, "Enter manually"), t!(app, words))
    };
    let back = Button::new(t!(app, "Search registry"))
        .key("add-search-registry")
        .size(ButtonSize::Xs)
        .kind(ButtonKind::Ghost)
        .on_press(move |app, tx| {
            if let Some(draft) = draft_mut(app, number) {
                draft.manual = false;
                draft.tried = false;
            }
            tx.animated();
        });
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(title).font(font::BODY_MEDIUM).color(c.text))
        .child(text(words).font(font::SMALL).color(c.text_muted).wrap());
    let variables = draft.is_local().then(|| variables::view(app, &draft.variables()));
    col()
        .w_full()
        .gap(12.0)
        .child(row().w_full().gap(12.0).items_start().child(words).child(back.build(app)))
        .children(problem)
        .child(panel(app, form(app, draft).into_iter().chain(variables)))
}

fn form(app: &App, draft: &Draft) -> Vec<El> {
    let (number, driver) = (draft.number, draft.driver.id);
    let change: Change = Rc::new(move |app: &mut App, _: &mut Tx, edit: &dyn Fn(&mut Config)| {
        if let Some(draft) = draft_mut(app, number) {
            edit(draft.configs.entry(driver).or_default());
        }
    });
    let locks = Locks::of(app, &draft.env, driver);
    Form {
        key: format!("add-{number}-{driver}-"),
        env: &draft.env,
        driver: draft.driver,
        config: draft.config(),
        locks: &locks,
        change,
    }
    .rows(app)
}

fn settings(app: &App, draft: &Draft) -> El {
    let rows = form(app, draft);
    if rows.is_empty() {
        let words = "This driver has no required configuration. You can add the instance now.";
        return note(app, t!(app, words));
    }
    panel(app, rows)
}

fn identity(app: &App, draft: &Draft) -> El {
    let (number, is_acp) = (draft.number, draft.is_acp());
    let identity = draft.identity();
    let go_on = move |app: &mut App, tx: &mut Tx| {
        if is_acp { save(app, tx, number, false) } else { go_to(app, tx, number, 2) }
    };
    let title = t_in(app, "noun, display name", "Label", &[]);
    let label = input(&identity.label, title.clone(), FieldSize::Sm)
        .placeholder(t!(app, "e.g. Work"))
        .autofocus()
        .on_edit(move |app: &mut App| &mut kept(app).identity_mut().label)
        .on_submit(go_on)
        .build(&app.kit)
        .key("add-label");
    let label = SettingsRow::new("add-label-row", title)
        .description(t!(app, "Shown in the provider list."))
        .control(el().w(CONTROL_WIDTH).child(label));

    let derived = draft.id(app);
    let shown = identity.id.clone().unwrap_or_else(|| TextEdit::new(derived.as_str()));
    let problem = draft.id_problem(app).filter(|_| draft.tried);
    let title = t!(app, "Instance ID");
    let start = derived.clone();
    let id = input(&shown, title.clone(), FieldSize::Sm)
        .placeholder(format!("{}_work", draft.driver.id))
        .invalid(problem.is_some())
        .on_edit(move |app: &mut App| {
            let id = &mut kept(app).identity_mut().id;
            id.get_or_insert_with(|| TextEdit::new(start.as_str()))
        })
        .on_submit(go_on)
        // An id that was only looked at goes on following the label.
        .on_blur(move |app: &mut App, _: &mut Tx| {
            let Some(draft) = draft_mut(app, number) else { return };
            let typed = draft.identity_mut().id.take();
            let draft = app.get::<Adding>().draft.as_ref();
            let derived = draft.map(|draft| draft.id(app)).unwrap_or_default();
            kept(app).identity_mut().id = typed.filter(|id| id.text != derived);
        })
        .build(&app.kit)
        .key("add-id");
    let id = SettingsRow::new("add-id-row", title)
        .description(t!(app, "Letters, digits, '-', or '_'."))
        .control(el().w(CONTROL_WIDTH).child(id));
    let id = match problem {
        Some(problem) => id.status(error_line(app, problem)),
        None => id,
    };

    let colour = colour::picker(
        app,
        &format!("add-colour-{number}"),
        identity.colour.as_deref(),
        move |app, _, picked| {
            if let Some(draft) = draft_mut(app, number) {
                draft.identity_mut().colour = picked;
            }
        },
    );
    let colour = SettingsRow::new("add-colour-row", t!(app, "Accent color"))
        .description(t!(app, "Optional marker shown in the picker."))
        .control(colour);
    let agent = draft.agent.as_ref().filter(|_| is_acp).map(|agent| agent_head(app, agent));
    let rows = [label.build(app), id.build(app), colour.build(app)];
    col().w_full().gap(12.0).children(agent).child(panel(app, rows))
}

/// The draft a field of this opening writes to. The dialog keeps it until the next one opens, and
/// a field that is told about lost focus after that writes to a draft nobody shows.
fn kept(app: &mut App) -> &mut Draft {
    app.get_mut::<Adding>().draft.as_mut().expect("fields are only drawn with a draft")
}

fn agent_head(app: &App, agent: &Agent) -> El {
    let c = &app.colors;
    let about = format!("v{} · {}", agent.version, agent.distribution);
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(agent.name.as_str()).font(font::BODY_MEDIUM).color(c.text).truncate())
        .child(text(about).font(font::SMALL).color(c.text_muted).truncate());
    let source = t_in(app, "link to source code", "Source", &[]);
    let links = [(t!(app, "Docs"), &agent.website), (source, &agent.repository)];
    let links = links.into_iter().filter_map(|(label, url)| {
        let url = url.as_ref().filter(|url| !url.is_empty())?;
        Some(link(app, &label, url.as_str()))
    });
    row().w_full().gap(12.0).items_start().child(words).children(links)
}

fn footer(app: &App, dialog: Dialog, draft: &Draft) -> Dialog {
    let (number, step, busy) = (draft.number, draft.step, draft.is_busy());
    let back = match step {
        0 => Button::new(t!(app, "Cancel"))
            .kind(ButtonKind::GhostMuted)
            .on_press(|app, tx| close(app, tx, DIALOG)),
        _ => Button::new(t!(app, "Back"))
            .kind(ButtonKind::Outline)
            .on_press(move |app, tx| go_to(app, tx, number, step - 1)),
    };
    let dialog = dialog.action(back.key("add-back").disabled(busy));
    let next = |label: String, key: &str, step: usize| {
        Button::new(label)
            .key(key)
            .disabled(busy)
            .on_press(move |app, tx| go_to(app, tx, number, step))
    };
    if step == 0 && draft.driver.id == "codex" {
        let label = if draft.saving { "Adding..." } else { "Sign in to Codex" };
        let sign_in = Button::new(t!(app, label))
            .key("add-sign-in")
            .primary()
            .disabled(busy || draft.id_problem(app).is_some())
            .on_press(move |app, tx| save(app, tx, number, true));
        let configure = next(t!(app, "Configure manually"), "add-configure", 1);
        return dialog.action(configure.kind(ButtonKind::Outline)).action(sign_in);
    }
    let last = if draft.is_acp() { 1 } else { 2 };
    if step < last {
        return dialog.action(next(t!(app, "Next"), "add-next", step + 1).primary());
    }
    let label = if draft.saving {
        "Adding..."
    } else if draft.is_acp() && !draft.is_local() {
        "Continue to sign-in"
    } else {
        "Add instance"
    };
    let save = Button::new(t!(app, label))
        .key("add-save")
        .primary()
        .disabled(busy)
        .on_press(move |app, tx| save(app, tx, number, false));
    dialog.action(save)
}

/// The sign-in of the instance that was just added.
fn account(app: &App, dialog: Dialog, target: &Target) -> Dialog {
    let row_now = instances::row(app, target);
    let provider = server::provider(app, &target.env, &target.id);
    let account = accounts::account(app, target);
    let auth = account.and_then(|account| account.auth.as_ref());
    let methods = auth.and_then(|auth| auth.methods.as_ref());
    let signed_in =
        provider.is_some_and(|provider| provider.auth.status == AuthStatus::Authenticated);
    let installs = provider.is_some_and(|p| sign_in::setup_flag(p, "canInstall") == Some(true));
    let error = account.and_then(|account| account.error.clone());
    let has_methods = methods.is_some_and(|methods| !methods.is_empty());
    let rows = match (&row_now, provider) {
        (Some(row_now), Some(provider)) if installs => {
            setup::view(app, target, row_now, Some(provider), &row_now.label(Some(provider)))
        }
        (_, Some(provider)) if has_methods || signed_in => {
            vec![sign_in::view(app, target, provider)]
        }
        _ => {
            let row = SettingsRow::new(target.key("discovering"), t!(app, "Account"));
            if !signed_in && error.is_none() && methods.is_none() {
                let wait = Button::new(t!(app, "Sign in"))
                    .key("add-discovering")
                    .size(ButtonSize::Sm)
                    .kind(ButtonKind::Outline)
                    .disabled(true);
                let words = t!(app, "Discovering sign-in methods…");
                vec![row.description(words).control(wait.build(app)).build(app)]
            } else {
                let words =
                    "No in-app sign-in advertised. Follow the provider's docs to finish setup.";
                let message = error.or_else(|| auth.and_then(|auth| auth.message.clone()));
                let row = row.description(message.unwrap_or_else(|| t!(app, words)));
                let docs = provider.and_then(|provider| {
                    provider.rest.get("setup")?.get("documentationUrl")?.as_str()
                });
                let docs = docs.map(|url| {
                    let url = url.to_owned();
                    Button::new(t!(app, "Open docs"))
                        .key("add-docs")
                        .size(ButtonSize::Sm)
                        .kind(ButtonKind::Outline)
                        .on_press(move |app, tx| open_link(app, tx, &url))
                        .build(app)
                });
                vec![match docs {
                    Some(docs) => row.control(docs).build(app),
                    None => row.build(app),
                }]
            }
        }
    };
    let done = if signed_in {
        Button::new(t!(app, "Done")).primary()
    } else {
        Button::new(t!(app, "Skip for now")).kind(ButtonKind::Outline)
    };
    let done = done
        .key("add-done")
        .disabled(auth.is_some_and(Auth::is_active))
        .on_press(|app, tx| close(app, tx, DIALOG));
    dialog.child(panel(app, rows)).action(done)
}
