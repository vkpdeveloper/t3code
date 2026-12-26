//! The sign-in a tool waits for: a card when the agent just added it, or an offer beside the notice.

use rune::{El, Tx, col, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t, t_in};
use t3_settings_tools as tools;
use t3_store::{Item, SystemNotice};
use t3_ui::{Button, ButtonSize, Icon, font, icon, text_button};

use crate::line::{self, Line};

/// The agent session a notice came from, and the server it names.
struct Asked<'a> {
    thread: ThreadRef,
    session: &'a str,
    server: &'a str,
}

/// A fork shows notices of the thread it came from, which is where the session is.
fn asked<'a>(thread: &ThreadRef, item: &'a Item, notice: &'a SystemNotice) -> Option<Asked<'a>> {
    let thread =
        ThreadRef { environment: thread.environment.clone(), thread: item.thread_id.clone() };
    let server = notice.mcp_sign_in.as_ref()?["server"].as_str()?;
    Some(Asked { thread, session: item.provider_thread_id.as_deref()?, server })
}

/// The whole row of a server the agent added for the person. None for any other notice.
pub(crate) fn card(
    app: &App,
    thread: &ThreadRef,
    item: &Item,
    notice: &SystemNotice,
) -> Option<El> {
    if notice.mcp_sign_in.as_ref()?["requested"] != true {
        return None;
    }
    let asked = asked(thread, item, notice)?;
    let c = &app.colors;
    let environment = thread.environment.clone();
    let key = format!("tool-sign-in-{}", item.id);
    let named = [("server", asked.server.into())];
    let signed_in = tools::signed_in_since(app, &asked.thread, asked.server, item.updated_at)
        || tools::is_tool_signed_in(app, &environment, asked.server);
    let row = if signed_in {
        let label = t(app, "Signed in to {server}", &named);
        let words = row()
            .min_w(0.0)
            .gap(6.0)
            .items_center()
            .child(line::words(app, label.clone()))
            .child(icon(Icon::Check, 14.0).color(c.success));
        Line::new(key.clone(), line::mark(app, Icon::Globe), words, label).build(app)
    } else {
        let title = t(app, "Sign in to {server}", &named);
        let small = |words: String| text(words).font(font::SMALL).color(c.text_muted);
        let where_it_is = tools::tool_summary(app, &environment, asked.server);
        let why =
            "The agent needs this sign-in to use the server. You'll finish it in your browser.";
        let body = col()
            .w_full()
            .gap(4.0)
            .children(where_it_is.map(|it| small(it.to_owned()).truncate()))
            .child(small(t(app, why, &[])).wrap());
        let press = begin(&asked);
        let button = Button::new(t(app, "Sign in", &[]))
            .key(format!("{key}-go"))
            .primary()
            .size(ButtonSize::Sm)
            .on_press(press)
            .build(app);
        let name = text(title.clone()).truncate();
        line::card(app, key.clone(), Icon::Globe, name, &title, Some(button), Some(body))
    };
    let ask = move |app: &mut App, _: &mut Tx| tools::ask_tool_sign_ins(app, &environment);
    Some(col().key(format!("{key}-row")).w_full().pb(6.0).on_mount(ask).child(row))
}

/// What goes at the end of a notice that names a server which needs a sign-in.
pub(crate) fn offer(
    app: &App,
    thread: &ThreadRef,
    item: &Item,
    notice: &SystemNotice,
) -> Option<El> {
    let asked = asked(thread, item, notice)?;
    let c = &app.colors;
    let environment = thread.environment.clone();
    let settings = server::settings(app, &environment);
    let own = tools::is_own_tool(app, &environment, asked.server);
    let done = |words: String, color| Some(text(words).font(font::SMALL_MEDIUM).color(color));
    if tools::signed_in_since(app, &asked.thread, asked.server, item.updated_at) {
        return done(t(app, "Signed in", &[]), c.success);
    }
    if !own && settings.disabled_agent_mcp_servers.iter().any(|off| off == asked.server) {
        let context = "an MCP server agents no longer load";
        return done(t_in(app, context, "Turned off", &[]), c.text_muted);
    }
    let key = format!("tool-sign-in-{}", item.id);
    let named = [("server", asked.server.into())];
    let sign_in = text_button(app, format!("{key}-go"), t(app, "Sign in", &[]), begin(&asked))
        .label(t(app, "Sign in to {server}", &named));
    let name = asked.server.to_owned();
    let dismissed = settings.dismissed_mcp_sign_ins.iter().any(|it| it == asked.server);
    // Codex splits names at dots, so its own server with one cannot be turned off.
    let refuse = if !own && !asked.server.contains('.') {
        let label = t_in(app, "stops agents loading an MCP server", "Turn off", &[]);
        let off = move |app: &mut App, tx: &mut Tx| {
            tools::turn_agent_server_off(app, tx, &environment, &name);
        };
        let about = t(app, "Turn off {server} for agents in T3 Code", &named);
        Some(text_button(app, format!("{key}-off"), label, off).label(about))
    } else if !dismissed {
        let stop = move |app: &mut App, tx: &mut Tx| {
            server::update(app, tx, &environment, |settings| {
                settings.dismissed_mcp_sign_ins.push(name.as_str().into());
            });
        };
        let label = t(app, "Don't ask again", &[]);
        let about = t(app, "Don't ask to sign in to {server} again", &named);
        Some(text_button(app, format!("{key}-stop"), label, stop).label(about))
    } else {
        None
    };
    Some(row().gap(12.0).items_center().child(sign_in).children(refuse))
}

fn begin(asked: &Asked) -> impl Fn(&mut App, &mut Tx) + 'static {
    let (thread, session, server) =
        (asked.thread.clone(), asked.session.to_owned(), asked.server.to_owned());
    move |app, tx| tools::sign_in_to_tool(app, tx, &thread, &session, &server)
}
