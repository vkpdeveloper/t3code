//! The strip of providers beside the models.

use rune::{El, Key, KeyEvent, ScrollSpec, Side, Tx, col, el, row};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Icon, icon, motion};

use crate::choice::status_message;
use crate::mark::{Mark, filled_star};
use crate::picker::{self, SEARCH, Subject, Tab};
use crate::provider::Entry;
use crate::rows::open_provider_settings;

const WIDTH: f32 = 44.0;
const BUTTON: f32 = 36.0;

pub fn key(tab: &Tab) -> String {
    match tab {
        Tab::Favorites => "model-tab".into(),
        Tab::Provider(id) => format!("model-tab:{id}"),
    }
}

pub fn view(app: &App, subject: &Subject, open: &Tab) -> El {
    let c = &app.colors;
    let star = filled_star(18.0).color(c.text_muted);
    let favorites = tab(app, Tab::Favorites, open, t(app, "Favorites", &[]), star);
    let rule = el().w_full().h(1.0).fill(c.hairline);
    let entries = subject.rail();
    let providers = entries.into_iter().map(|entry| provider(app, subject, entry, open));
    let add = t(app, "Add provider", &[]);
    let add = button(app, "model-tab-add".into(), add, icon(Icon::Plus, 18.0).color(c.text_muted))
        .on_press(open_provider_settings);
    let tabs = col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(
        col().w_full().padding(4.0).gap(4.0).child(favorites).child(rule).children(providers),
    );
    col()
        .w(WIDTH)
        .h_full()
        .role("toolbar")
        .focus_group()
        .label(t(app, "Providers", &[]))
        .border_sides([0.0, 1.0, 0.0, 0.0], c.hairline)
        .on_key_preview(|_: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let goes_back = event.key == Key::Right;
            if goes_back {
                tx.focus(SEARCH, false);
            }
            goes_back
        })
        .child(tabs)
        .child(el().padding(4.0).child(add))
}

fn provider(app: &App, subject: &Subject, entry: &Entry, open: &Tab) -> El {
    let mark = Mark::of(&subject.catalog.entries, entry).view(app, 20.0);
    let it = Tab::Provider(entry.id().to_owned());
    let allowed = subject.allows(entry);
    let name = entry.name.as_str();
    let label = if !entry.is_ready() {
        state(app, entry)
    } else if !allowed {
        let text =
            "{provider} is unavailable in this thread. Start a new thread to switch providers.";
        t(app, text, &[("provider", name.into())])
    } else {
        name.to_owned()
    };
    if allowed && subject.is_reachable(entry) {
        return tab(app, it, open, label, mark);
    }
    button(app, key(&it), label, mark).opacity(0.5).aria_disabled(true)
}

/// Why an account cannot be picked from.
fn state(app: &App, entry: &Entry) -> String {
    use t3_prefs::server::ProviderStatus;
    if !entry.enabled || entry.it.status == ProviderStatus::Disabled {
        return t(app, "{label}: Disabled in settings.", &[("label", entry.name.as_str().into())]);
    }
    let message = status_message(app, entry.it, &entry.name);
    let text = match entry.it.status {
        ProviderStatus::Error => "{label}: Unavailable. {message}",
        ProviderStatus::Warning => "{label}: Limited. {message}",
        _ => "{label}: Not ready. {message}",
    };
    let args = [("label", entry.name.as_str().into()), ("message", message.as_str().into())];
    t(app, text, &args)
}

fn tab(app: &App, it: Tab, open: &Tab, label: String, mark: El) -> El {
    let is_open = it == *open;
    let line = is_open.then(|| {
        el().absolute(BUTTON - 3.0, (BUTTON - 20.0) / 2.0)
            .size(3.0, 20.0)
            .radius(1.5)
            .fill(app.colors.accent)
            .matched("model-tab-line")
            .matched_motion(motion::CONTROL)
            .matched_in_place()
            .a11y_hidden()
    });
    button(app, key(&it), label, mark)
        .children(line)
        .a11y_selected(is_open)
        .focus_selected(is_open)
        .on_press(move |app: &mut App, tx: &mut Tx| picker::show_tab(app, tx, it.clone()))
}

fn button(app: &App, key: String, label: String, mark: El) -> El {
    let c = &app.colors;
    row()
        .key(key)
        .size(BUTTON, BUTTON)
        .center()
        .radius(6.0)
        .hover_fill(c.row_highlight)
        .focus_ring(1.5, -1.5, c.focus)
        .focusable(true)
        .press_on_return()
        .label(label.clone())
        .help(label)
        .help_side(Side::Left)
        .child(mark)
}
