//! Browser profiles. A server keeps each one's cookies and logins apart.

use std::sync::{Arc, Mutex};

use rune::{El, Tx, col, el, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::client::{self, BrowserProfile, BrowserProfileKind};
use t3_prefs::{server, t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, MenuItem, Placement, SettingsRow, Toast, Tone,
    badge, confirm, font, menu, toast,
};

use crate::pages::controls::text_field;
use crate::pages::scoped::device_locked;

const DEFAULT: &str = "default";
const INCOGNITO: &str = "incognito";
const MOST: usize = 24;
const LONGEST_NAME: usize = 48;

/// Connected servers that run a browser and so hold profile data.
fn servers(app: &App) -> Vec<EnvironmentId> {
    let connected = app.environments.keys();
    connected.filter(|id| server::capability(app, id, "serverBrowser")).cloned().collect()
}

pub fn section_row(app: &App) -> El {
    let own = &client::settings(app).browser_profiles;
    let own = own.iter().filter(|profile| profile.id != DEFAULT && profile.id != INCOGNITO);
    let builtin = BrowserProfile {
        id: DEFAULT.into(),
        name: "Default".into(),
        kind: BrowserProfileKind::Persistent,
    };
    let profiles: Vec<BrowserProfile> = std::iter::once(builtin).chain(own.cloned()).collect();
    let chosen = &client::settings(app).browser_default_profile_id;
    let chosen = profiles.iter().find(|profile| profile.id == *chosen).map_or(DEFAULT, |it| &it.id);

    let full = client::settings(app).browser_profiles.len() >= MOST;
    let add = Button::new(t(app, "Add profile", &[]))
        .key("browser-profile-add")
        .lead(Icon::Plus)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .disabled(full)
        .on_press(create);
    let mut add = add;
    if full {
        add = add.tooltip(t(app, "You’ve reached the profile limit", &[]));
    }
    let list = profiles.iter().map(|profile| listed(app, profile, profile.id == chosen));
    let about = "Profiles separate cookies and logins. Incognito data is cleared when the app \
                 closes.";
    SettingsRow::new("browser-profiles", t(app, "Browser profiles", &[]))
        .description(t(app, about, &[]))
        .control(add.build(app))
        .below(col().w_full().children(list))
        .build(app)
}

fn create(app: &mut App, tx: &mut Tx) {
    let base = t(app, "New profile", &[]);
    client::update(app, tx, |settings| {
        let profiles = &mut settings.browser_profiles;
        if profiles.len() >= MOST {
            return;
        }
        let taken = |name: &str| {
            [DEFAULT, INCOGNITO].iter().any(|it| it.eq_ignore_ascii_case(name))
                || profiles.iter().any(|profile| profile.name == name)
        };
        let numbered = (2..).map(|number| format!("{base} {number}"));
        let name = std::iter::once(base.clone()).chain(numbered).find(|name| !taken(name));
        let id = format!("profile-{}", t3_store::new_id());
        let kind = BrowserProfileKind::Persistent;
        profiles.push(BrowserProfile { id, name: name.unwrap_or(base.clone()), kind });
    });
}

fn listed(app: &App, profile: &BrowserProfile, is_default: bool) -> El {
    let c = &app.colors;
    let builtin = profile.id == DEFAULT;
    let name = if builtin {
        text(profile.name.clone()).font(font::BODY).color(c.text).px(8.0).truncate()
    } else {
        let id = profile.id.clone();
        let label = t3_prefs::t!(app, "Rename {name}", name = profile.name.clone());
        let save = move |app: &mut App, typed: String, tx: &mut Tx| {
            let name: String = typed.trim().chars().take(LONGEST_NAME).collect();
            if name.is_empty() {
                return;
            }
            client::update(app, tx, |settings| {
                let mut profiles = settings.browser_profiles.iter_mut();
                if let Some(profile) = profiles.find(|profile| profile.id == id) {
                    profile.name = name;
                }
            });
        };
        let key = format!("browser-profile-name:{}", profile.id);
        el().w(208.0).child(text_field(app, &key, label, &profile.name, String::new(), save))
    };
    let mark = is_default.then(|| {
        badge(app, t_in(app, "default browser profile badge", "Default", &[]), Tone::Neutral)
    });
    row()
        .key(format!("browser-profile:{}", profile.id))
        .w_full()
        .min_h(36.0)
        .gap(8.0)
        .items_center()
        .child(name)
        .children(mark)
        .child(el().grow(1.0))
        .child(options(app, profile, is_default))
}

fn options(app: &App, profile: &BrowserProfile, is_default: bool) -> El {
    let label = t3_prefs::t!(app, "{name} options", name = profile.name.clone());
    let trigger = Button::icon(Icon::Ellipsis, label)
        .key(format!("browser-profile-more:{}", profile.id))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .build(app);
    menu(app, &format!("browser-profile-menu:{}", profile.id), trigger, |menu| {
        let offline = !available(app, &servers(app));
        let id = profile.id.clone();
        let menu = menu.placement(Placement::BottomEnd).item(
            MenuItem::new(t(app, "Set as default", &[]))
                .disabled(is_default || device_locked(app).is_some())
                .on_select(move |app, tx| {
                    let id = id.clone();
                    client::update(app, tx, |settings| settings.browser_default_profile_id = id);
                }),
        );
        let own = profile.clone();
        let menu = menu.item(
            MenuItem::new(t(app, "Clear cookies and cache", &[]))
                .disabled(offline)
                .on_select(move |app, tx| ask_to_clear(app, tx, &own)),
        );
        let own = profile.clone();
        let menu = menu.maybe((profile.id != DEFAULT).then(|| {
            MenuItem::new(t(app, "Remove profile and data", &[]))
                .danger()
                .disabled(offline)
                .on_select(move |app, tx| ask_to_remove(app, tx, &own))
        }));
        if !offline {
            return menu;
        }
        let words = t(app, "Connect to an environment to clear profile data", &[]);
        menu.separator().item(MenuItem::new(words).disabled(true))
    })
}

fn available(app: &App, servers: &[EnvironmentId]) -> bool {
    !servers.is_empty() || (cfg!(target_os = "macos") && !app.environments.is_empty())
}

fn clear(
    app: &mut App,
    tx: &mut Tx,
    profile: &str,
    remove: bool,
    done: impl Fn(&mut App, &mut Tx, bool) + Send + Sync + 'static,
) {
    let servers = servers(app);
    if !available(app, &servers) {
        return done(app, tx, false);
    }
    let left = Mutex::new((servers.len() + usize::from(cfg!(target_os = "macos")), true));
    let finish = Arc::new(move |app: &mut App, tx: &mut Tx, success| {
        let ended = {
            let mut left = left.lock().unwrap_or_else(|broken| broken.into_inner());
            left.0 -= 1;
            left.1 &= success;
            (left.0 == 0).then_some(left.1)
        };
        if let Some(ok) = ended {
            done(app, tx, ok);
        }
    });
    for environment in servers {
        let finish = finish.clone();
        let payload = json!({ "profileId": profile });
        app.call(&environment, "preview.clearProfile", payload, move |app, tx, answer| {
            finish(app, tx, answer.is_ok());
        });
    }
    #[cfg(target_os = "macos")]
    if let Some(handle) = app.handle.clone() {
        t3_preview::clear_profile(app, tx, profile, remove, move |ok| {
            let finish = finish.clone();
            handle.update(move |app: &mut App, tx: &mut Tx| finish(app, tx, ok));
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = remove;
}

fn ask_to_clear(app: &mut App, tx: &mut Tx, profile: &BrowserProfile) {
    let name = profile.name.clone();
    let title = t3_prefs::t!(app, "Clear “{name}”’s cookies and cache?", name = name.clone());
    let about = "You are signed out of its sites. Server browser tabs open in this profile close \
                 now.";
    let id = profile.id.clone();
    let question = Confirm::new(title)
        .body(t(app, about, &[]))
        .action(t(app, "Clear data", &[]))
        .danger()
        .on_confirm(move |app, tx| {
            let name = name.clone();
            clear(app, tx, &id, false, move |app, tx, ok| {
                let said = if ok {
                    let words = "Cleared {name}'s cookies and cache";
                    Toast::success(t(app, words, &[("name", name.clone().into())]))
                } else {
                    let words = "Could not clear {name}'s data";
                    Toast::error(t(app, words, &[("name", name.clone().into())]))
                };
                toast(app, tx, said);
            });
        });
    confirm(app, tx, question);
}

fn ask_to_remove(app: &mut App, tx: &mut Tx, profile: &BrowserProfile) {
    let title = t3_prefs::t!(app, "Remove “{name}”?", name = profile.name.clone());
    let about = "Its tabs close and its cookies and logins are deleted.";
    let id = profile.id.clone();
    let question = Confirm::new(title)
        .body(t(app, about, &[]))
        .action(t(app, "Remove profile", &[]))
        .danger()
        .on_confirm(move |app, tx| {
            let own = id.clone();
            clear(app, tx, &id, true, move |app, tx, ok| {
                if !ok {
                    let words = "Profile data could not be deleted. Try again.";
                    let words = t(app, words, &[]);
                    return toast(app, tx, Toast::error(words));
                }
                client::update(app, tx, |settings| {
                    settings.browser_profiles.retain(|profile| profile.id != own);
                    if settings.browser_default_profile_id == own {
                        settings.browser_default_profile_id = DEFAULT.into();
                    }
                });
            });
        });
    confirm(app, tx, question);
}
