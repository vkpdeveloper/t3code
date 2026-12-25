use rune::{Cx, El};
use t3_core::{App, Route, intent};
use t3_prefs::server::{AgentFeedback, AgentFeedbackMode};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, SettingsRow, SettingsSection};

use super::scoped::{Scoped, choice, field};
use super::{background, page, storage};

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scoped = Scoped::new(app);
    let updates = SettingsSection::new(t(app, "Updates", &[]))
        .row(scoped.switch_row(
            app,
            "provider-update-checks",
            "Provider update checks",
            "enableProviderUpdateChecks",
            "Check installed provider CLIs for newer available versions and fetch model catalog updates. When off, new models may not appear.",
            field!(enable_provider_update_checks),
        ))
        .row(scoped.switch_row(
            app,
            "continue-threads-after-server-update",
            "Continue threads after restarts",
            "continueThreadsAfterServerUpdate",
            "Automatically resume interrupted threads after an update, crash, or machine restart on the selected environments.",
            field!(continue_threads_after_server_update),
        ));
    let background = SettingsSection::new(t(app, "Background activity", &[]))
        .row(background::view(app, cx, &scoped))
        .row(scoped.switch_row(
            app,
            "keep-awake-while-agents-work",
            "Keep awake while agents work",
            "keepAwakeWhileAgentsWork",
            "Stop the computer from going to sleep while agents are working, and let it sleep once they finish. Closing a laptop lid still puts it to sleep.",
            field!(keep_awake_while_agents_work),
        ));
    let mut sections = vec![updates.build(app), background.build(app)];
    sections.extend(storage::sections(app, &scoped));
    let one = scoped.only_environment().is_some();
    let about = match one {
        true => "Inspect processes, resource use, and logs on this environment.",
        false => "Inspect processes, resource use, and logs on one environment at a time.",
    };
    let open = Button::new(t(app, "View diagnostics", &[]))
        .key("diagnostics-open")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| app.emit(tx, intent::Navigate(Route::Settings("diagnostics"))));
    let diagnostics = SettingsRow::new("diagnostics", t(app, "Diagnostics", &[]))
        .description(t(app, about, &[]))
        .control(open.build(app))
        .build(app);
    let section = SettingsSection::new(t(app, "Diagnostics", &[]))
        .rows(feedback(app, &scoped))
        .row(diagnostics);
    sections.push(section.build(app));
    page(sections)
}

fn feedback(app: &App, scoped: &Scoped) -> Option<El> {
    const MODES: [(AgentFeedbackMode, &str, &str); 3] = [
        (AgentFeedbackMode::Off, "Off", "Agents send no feedback to the T3 team."),
        (
            AgentFeedbackMode::OnRequest,
            "When I ask",
            "When you ask, agents show you a short report about T3 Code and send it to the T3 team if you approve.",
        ),
        (
            AgentFeedbackMode::Auto,
            "Automatic",
            "Agents also report T3 Code problems they hit on their own, such as a T3 tool that failed.",
        ),
    ];
    let offered =
        !scoped.in_project() && !scoped.targets.is_empty() && scoped.all_can(app, "agentFeedback");
    if !offered {
        return None;
    }
    let title = t(app, "Agent feedback", &[]);
    let field = field!(agent_feedback);
    let shown = scoped.shown(app, field.get);
    let about = match shown.mixed {
        true => "The selected machines use different agent feedback modes.",
        false => {
            let mode = MODES.iter().find(|(mode, ..)| *mode == shown.value.mode);
            mode.map_or("", |(_, _, about)| about)
        }
    };
    let options = MODES.iter().map(|(mode, name, _)| (*mode, t(app, name, &[]))).collect();
    let current = (!shown.mixed).then_some(&shown.value.mode);
    let change = scoped.clone();
    let select =
        choice(app, "agent-feedback", &title, options, current, 150.0, move |app, mode, tx| {
            change.set(app, tx, field, AgentFeedback { mode });
        });
    let row = scoped.row(app, "agent-feedback", &title, "agentFeedback", field);
    Some(row.description(t(app, about, &[])).control(select).build(app))
}
