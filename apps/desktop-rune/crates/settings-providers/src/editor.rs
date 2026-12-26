//! Everything about one instance: its state, name, set-up, runtime, variables and models.

use std::rc::Rc;

use rune::{Cursor, El, Side, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::server::{self, AuthStatus, ServerProvider};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, Confirm, Icon, SettingsRow, Toast, Tone,
    agent_icon, badge, confirm, disclosure_chevron, font, motion, open_link, settings_line,
    status_dot, switch, toast,
};

use crate::catalog::find;
use crate::fields::{self, email, saved_field};
use crate::form::{Change, Form};
use crate::instances::{
    self, Row, Target, config, config_mut, is_enabled, is_managed_codex, registry_agent,
};
use crate::policy::{self, Locks};
use crate::secret::{SecretInput, saved_secret};
use crate::status::{UpdateState, advisory, status, update_state, version_label};
use crate::{codex, colour, models_view, sessions, setup, updates, variables};

pub fn view(app: &App, target: &Target, row_now: &Row) -> El {
    let provider = server::provider(app, &target.env, &target.id);
    let name = row_now.label(provider);
    let locks = Locks::of(app, &target.env, row_now.driver());
    let mark = agent_icon(app, row_now.driver(), 18.0);
    let actions = header_actions(app, target, row_now, provider, &name);

    let mut about = vec![status_row(app, target, row_now, provider)];
    about.extend(setup::view(app, target, row_now, provider, &name));
    about.extend(environment_fields(app, target, row_now, &locks));
    let mut launch = launch_rows(app, target, row_now, provider, &locks, &mut about);
    about.extend(usage_row(app, target, row_now, &name));
    let mut sections = vec![section(app, Some(mark), &name, Some(actions), about)];

    let variables = variables::view(app, target);
    let variables = match locks.environment() {
        Some(why) => el().w_full().help(why).child(variables.disabled(true).opacity(0.5)),
        None => variables,
    };
    launch.push(variables);
    sections.push(section(app, None, &t!(app, "Launch settings"), None, launch));
    sections.push(section(
        app,
        None,
        &t!(app, "Appearance"),
        None,
        vec![name_row(app, target, row_now)],
    ));
    if let Some(provider) = provider {
        let rows = sessions::view(app, target, provider);
        if !rows.is_empty() {
            sections.push(group(app, rows));
        }
    }
    if find(row_now.driver()).is_some() {
        sections.push(models_view::view(app, target, row_now, provider));
    }
    col().w_full().py(16.0).gap(24.0).children(sections)
}

/// Rows under a heading, for the inside of a card.
pub fn section(app: &App, mark: Option<El>, title: &str, action: Option<El>, rows: Vec<El>) -> El {
    let c = &app.colors;
    let header = row()
        .w_full()
        .min_h(28.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .children(mark)
        .child(
            text(title).font(font::BODY_MEDIUM).color(c.text).truncate().shrink().role("heading"),
        )
        .child(el().grow(1.0))
        .children(action);
    col().w_full().gap(8.0).child(header).child(group(app, rows))
}

fn group(app: &App, rows: Vec<El>) -> El {
    let mut body = col().w_full();
    for (index, row) in rows.into_iter().enumerate() {
        body = body.children((index > 0).then(|| settings_line(app))).child(row);
    }
    body
}

fn header_actions(
    app: &App,
    target: &Target,
    row_now: &Row,
    provider: Option<&ServerProvider>,
    name: &str,
) -> El {
    let stage = find(row_now.driver()).and_then(|driver| driver.badge);
    let enabled = is_enabled(&row_now.instance);
    let mark = provider.and_then(|p| updates::advisory_mark(app, target, p, enabled, "editor"));
    let is_saved = server::settings(app, &target.env).provider_instances.contains_key(&*target.id);
    let removal = (is_saved || !row_now.is_default).then(|| {
        let (icon, kind, label, tip) = if row_now.is_default {
            let label = t!(app, "Reset {provider} provider settings to default", provider = name);
            (Icon::Undo2, ButtonKind::GhostMuted, label, t!(app, "Reset to default"))
        } else {
            let label = t!(app, "Remove provider {instanceId}", instanceId = &*target.id);
            (Icon::Trash2, ButtonKind::GhostDanger, label.clone(), label)
        };
        let denial = policy::removal_denial(app, target);
        let to = target.clone();
        Button::icon(icon, label)
            .key(target.key("remove"))
            .size(ButtonSize::Xs)
            .kind(kind)
            .tooltip(denial.clone().unwrap_or(tip))
            .tooltip_side(Side::Top)
            .disabled(denial.is_some())
            .on_press(move |app, tx| ask_remove(app, tx, &to))
            .build(app)
    });
    row()
        .gap(6.0)
        .items_center()
        .children(crate::page::save_mark(app, target))
        .children(stage.map(|stage| badge(app, t!(app, stage), Tone::Warning)))
        .children(mark)
        .children(removal)
}

fn ask_remove(app: &mut App, tx: &mut Tx, target: &Target) {
    let Some(row) = instances::row(app, target) else { return };
    let name = row.label(None);
    let mut body = t!(app, "Its saved settings, including any custom command, will be removed.");
    let fresh = server::ProviderInstance { driver: row.driver().into(), ..Default::default() };
    if row.is_default && is_enabled(&row.instance) && !is_enabled(&fresh) {
        body = format!("{body} {}", t!(app, "It will also be turned off."));
    }
    let (title, action) = if row.is_default {
        (t!(app, "Reset the {provider} provider to its defaults?", provider = &name), "Reset")
    } else {
        (t!(app, "Remove the {provider} provider?", provider = &name), "Remove")
    };
    let to = target.clone();
    let question = Confirm::new(title)
        .body(body)
        .action(t!(app, action))
        .danger()
        .on_confirm(move |app, _| remove(app, &to, &row));
    confirm(app, tx, question);
}

fn remove(app: &App, target: &Target, row: &Row) {
    let agent = registry_agent(&row.instance).filter(|_| !row.is_default).map(str::to_owned);
    let failed =
        if row.is_default { "Could not reset provider" } else { "Could not remove provider" };
    let payload = json!({
        "patch": {},
        "providerInstanceMutation": { "operation": "remove", "instanceId": *target.id },
    });
    let env = target.env.clone();
    let removed = (!row.is_default).then(|| target.clone());
    app.call(&target.env, "server.updateSettings", payload, move |app, tx, reply| {
        if let Err(why) = reply {
            let toast_now = Toast::error(t!(app, failed)).description(why.to_string());
            return toast(app, tx, toast_now);
        }
        if let Some(target) = removed {
            crate::page::removed(app, &target);
            tx.animated();
        }
        let Some(agent) = agent else { return };
        // The server keeps the files while another instance uses the same agent.
        let payload = json!({ "agentId": agent });
        app.call(&env, "server.uninstallAcpRegistryManagedBinary", payload, |app, tx, reply| {
            if let Err(why) = reply {
                let title = t!(app, "Provider removed, but its installed files remain");
                toast(app, tx, Toast::warning(title).description(why.to_string()));
            }
        });
    });
}

fn status_row(app: &App, target: &Target, row_now: &Row, provider: Option<&ServerProvider>) -> El {
    let c = &app.colors;
    let status = status(app, row_now, provider);
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
    let dot = status.tone.map(|tone| status_dot(tone.color(app), 6.0));
    let version = provider.and_then(|provider| provider.version.as_deref()).map(version_label);
    let address = provider.filter(|p| {
        p.auth.status == AuthStatus::Authenticated
            && p.enabled
            && setup::kind(row_now, Some(p)) == setup::Kind::None
    });
    let address = address.and_then(|p| Some((p.auth.email.as_deref()?.trim(), &p.auth.label)));
    let head = match address.filter(|(address, _)| !address.is_empty()) {
        Some((address, label)) => row()
            .gap(4.0)
            .items_center()
            .flex_wrap()
            .children(dot)
            .child(small(t!(app, "Authenticated as")))
            .child(email(app, address))
            .children(label.as_ref().map(|label| small(format!("· {label}")))),
        None => row().gap(6.0).items_center().children(dot).child(small(status.headline)),
    };
    let head = head.w_full().flex_wrap().children(version.map(|v| small(format!("· {v}"))));
    let mut lines = vec![head];
    lines.extend(status.detail.map(small));
    if let Some(provider) = provider {
        if let UpdateState::NeedsRestart(note) = update_state(provider) {
            lines.push(small(note).color(c.text));
        }
        let advice = advisory(provider, is_enabled(&row_now.instance));
        if let Some(advice) = advice {
            lines.push(small(advice.title(app)).color(c.text));
            let detail = advice.detail(app);
            if !detail.is_empty() {
                lines.push(small(detail));
            }
            lines.extend(updates::action(app, target, provider, &advice, "editor"));
        }
        lines.extend(url_sign_in(app, target, provider));
    }
    col()
        .key(target.key("status"))
        .w_full()
        .px(16.0)
        .pb(10.0)
        .gap(4.0)
        .items_start()
        .children(lines)
}

/// An agent that wants something confirmed on a web page.
fn url_sign_in(app: &App, target: &Target, provider: &ServerProvider) -> Option<El> {
    let c = &app.colors;
    let wanted = provider.auth.rest.get("action")?;
    let url = wanted.get("url")?.as_str()?.to_owned();
    let message = wanted.get("message")?.as_str()?.to_owned();
    let elicitation = wanted.get("elicitationId")?.clone();
    let (to, page) = (target.clone(), url.clone());
    let go = Button::new(t!(app, "Continue authentication"))
        .key(target.key("url-auth"))
        .size(ButtonSize::Xs)
        .lead(Icon::ExternalLink)
        .on_press(move |app, tx| {
            open_link(app, tx, &page);
            accept(app, &to, &elicitation);
        });
    let words = col()
        .gap(6.0)
        .pt(4.0)
        .max_w(576.0)
        .items_start()
        .child(text(message).font(font::SMALL).color(c.text).wrap())
        .child(text(url).font(font::MONO).color(c.text_muted).wrap().selectable(true))
        .child(go.build(app));
    Some(words)
}

fn accept(app: &App, target: &Target, elicitation: &Value) {
    let payload = json!({ "instanceId": *target.id, "elicitationId": elicitation });
    app.call(&target.env, "server.acceptAcpRegistryUrlAuth", payload, |app, tx, reply| {
        let toast_now = match reply {
            Ok(value) if value["accepted"] == false => {
                let words = "Refresh the provider and start the authentication flow again.";
                Toast::warning(t!(app, "Authentication request expired"))
                    .description(t!(app, words))
            }
            Ok(_) => return,
            Err(why) => Toast::error(t!(app, "Could not continue authentication"))
                .description(why.to_string()),
        };
        toast(app, tx, toast_now);
    });
}

fn name_row(app: &App, target: &Target, row_now: &Row) -> El {
    let label = t!(app, "Display name");
    let to = target.clone();
    let accent = row_now.instance.accent_color.as_deref();
    let accent = colour::picker(app, &target.key("accent"), accent, move |app, tx, picked| {
        instances::edit(app, tx, &to, |instance| instance.accent_color = picked);
    });
    let placeholder = match find(row_now.driver()) {
        Some(driver) => driver.label.to_owned(),
        None => t!(app, "Instance label"),
    };
    let to = target.clone();
    let own = row_now.instance.display_name.as_deref().unwrap_or_default();
    let field = saved_field(
        app,
        &target.key("display-name"),
        label.clone(),
        own,
        |input| input.placeholder(placeholder),
        move |app, tx, typed| {
            let typed = (!typed.is_empty()).then(|| typed.to_owned());
            instances::edit(app, tx, &to, |instance| instance.display_name = typed);
            Ok(())
        },
    );
    SettingsRow::new(target.key("name"), label)
        .description(t!(app, "Shown in the model picker and in threads."))
        .control(
            row()
                .w(CONTROL_WIDTH + 36.0)
                .max_w_full()
                .gap(8.0)
                .items_center()
                .child(accent)
                .child(el().w(0.0).grow(1.0).child(field)),
        )
        .build(app)
}

fn usage_row(app: &App, target: &Target, row_now: &Row, name: &str) -> Option<El> {
    let reads = match row_now.driver() {
        "claudeAgent" | "grok" | "antigravity" => {
            "Counts its session history, and uses its sign-in to check limits."
        }
        "opencode" => "Counts its usage history, and uses its Go key to check limits.",
        "cursor" => "Gets your usage and limits from Grok Build.",
        "codex" | "pi" | "muse" | "githubCopilot" => {
            "Counts its session history on your Usage page."
        }
        _ => return None,
    };
    let on = row_now.instance.rest.get("usageAccess").is_some_and(|access| access == "allowed");
    let to = target.clone();
    let label = t!(app, "Show {provider} in Usage", provider = name);
    let toggle = switch(app, target.key("usage-access"), &label, on, move |app, on, tx| {
        let access = if on { "allowed" } else { "denied" };
        instances::edit(app, tx, &to, |instance| {
            instance.rest.insert("usageAccess".into(), access.into());
        });
    });
    let row = SettingsRow::new(target.key("usage"), t!(app, "Show in Usage"));
    Some(row.description(t!(app, reads)).control(toggle).build(app))
}

/// Variables the driver gives a row of their own, such as an API key.
fn environment_fields(app: &App, target: &Target, row_now: &Row, locks: &Locks) -> Vec<El> {
    let fields = find(row_now.driver()).map_or(&[][..], |driver| driver.environment);
    let row = |field: &'static crate::catalog::EnvironmentField| {
        let input = SecretInput {
            key: target.key(&format!("variable-{}", field.name)),
            label: t!(app, field.title),
            env: &target.env,
            placeholder: t!(app, field.placeholder),
        };
        let to = target.clone();
        let stored = variables::stored(row_now, field.name);
        let control = saved_secret(app, input, &stored, move |app, tx, value| {
            variables::set(app, tx, &to, field.name, value);
        });
        SettingsRow::new(target.key(field.name), t!(app, field.title))
            .description(t!(app, field.description))
            .control(el().w(320.0).max_w_full().child(control))
            .locked(locks.variable(field.name))
            .build(app)
    };
    let managed = server::provider(app, &target.env, &target.id).is_some_and(|provider| {
        crate::sign_in::can_manage(provider)
            || crate::sign_in::setup_flag(provider, "canInstall") == Some(true)
    });
    fields
        .iter()
        .filter(|field| {
            !managed
                || fields::is_open(app, &target.key(field.name))
                || crate::secret::is_stored(&variables::stored(row_now, field.name))
        })
        .map(row)
        .collect()
}

fn launch_rows(
    app: &App,
    target: &Target,
    row_now: &Row,
    provider: Option<&ServerProvider>,
    locks: &Locks,
    account: &mut Vec<El>,
) -> Vec<El> {
    if is_managed_codex(&row_now.instance) {
        return vec![folded(
            app,
            target,
            &t!(app, "Managed by T3 Code"),
            codex::runtime_rows(app, target, provider),
        )];
    }
    let Some(driver) = find(row_now.driver()) else {
        let unavailable = provider.and_then(|provider| provider.unavailable_reason.clone());
        let words = unavailable.filter(|_| row_now.driver() == "grok").unwrap_or_else(|| {
            let words = "This instance uses {driver}, which is not available in this build. Its \
                         configuration is preserved.";
            t!(app, words, driver = row_now.driver())
        });
        let row = SettingsRow::new(target.key("driver"), t!(app, "Driver")).description(words);
        return vec![row.build(app)];
    };
    let to = target.clone();
    let change: Change = Rc::new(move |app, tx, edit| {
        instances::edit(app, tx, &to, |instance| edit(config_mut(instance)));
    });
    let form = Form {
        key: target.key(""),
        env: &target.env,
        driver,
        config: config(&row_now.instance),
        locks,
        change,
    };
    account.extend(form.part(app, Some(true)));
    form.part(app, Some(false))
}

/// A section that starts closed: nothing in it can be changed.
fn folded(app: &App, target: &Target, title: &str, rows: Vec<El>) -> El {
    let c = &app.colors;
    let key = target.key("runtime-fold");
    let is_open = fields::is_open(app, &key);
    let flip = key.clone();
    let header = row()
        .key(key.clone())
        .mx(10.0)
        .px(6.0)
        .h(28.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(c.hover())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .cursor(Cursor::Pointer)
        .role("button")
        .expanded(is_open)
        .child(text(title).font(font::BODY_MEDIUM).color(c.text))
        .child(disclosure_chevron(app, is_open, 14.0))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            fields::toggle(app, &flip);
            tx.animated();
        });
    let body = el().w_full().pt(8.0).child(group(app, rows));
    let body = motion::expand(format!("{key}-body"), is_open, body);
    col().w_full().items_start().child(header).child(body)
}
