//! The chosen fonts, applied when the app starts and whenever they
//! change, and the fonts installed on this machine.

use std::collections::BTreeMap;

use rune::{FontSmoothing, Tx};
use t3_core::App;
use t3_prefs::client::{self, ClientSettings, ClientSettingsChanged};
use t3_prefs::ui_state;

const SEPARATE: &str = "appearance.separate-fonts";
/// The prompt and terminal choices put aside while the fonts are shared.
const ASIDE: &str = "appearance.separate-fonts-aside";

/// Family names, and whether every character is as wide.
pub(crate) type Installed = BTreeMap<String, bool>;

#[derive(Default)]
struct Fonts {
    installed: Option<Installed>,
    asked: bool,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Fonts::default());
    app.on::<ClientSettingsChanged>(|app, tx, changed| {
        let now = client::settings(app);
        let look = |s: &ClientSettings| {
            (s.font_family_sans.clone(), s.font_family_code.clone(), s.font_smoothing)
        };
        if look(now) != look(&changed.before) {
            apply(app, tx);
        }
    });
    if let Some(handle) = app.handle.clone() {
        handle.update(|app: &mut App, tx| apply(app, tx));
    }
}

fn apply(app: &App, tx: &mut Tx) {
    let settings = client::settings(app);
    t3_ui::font::apply(tx, Some(&settings.font_family_sans), Some(&settings.font_family_code));
    if cfg!(target_os = "macos") {
        // The setting asks for the thinner text of browsers, which is smoothing turned off.
        let thin = settings.font_smoothing;
        tx.set_font_smoothing(if thin { FontSmoothing::Off } else { FontSmoothing::On });
    }
}

pub(crate) fn installed(app: &App) -> Option<&Installed> {
    app.get::<Fonts>().installed.as_ref()
}

/// Reads the machine's fonts, once.
pub(crate) fn look_up(app: &mut App) {
    if std::mem::replace(&mut app.get_mut::<Fonts>().asked, true) {
        return;
    }
    let read = || {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        let mut found = Installed::new();
        for face in database.faces() {
            let Some((name, _)) = face.families.first() else { continue };
            // macOS hides families that start with a dot from people.
            if !name.starts_with('.') {
                *found.entry(name.clone()).or_default() |= face.monospaced;
            }
        }
        found
    };
    crate::in_background(app, read, |app, _, found| {
        app.get_mut::<Fonts>().installed = Some(found);
    });
}

/// Whether the prompt, code and terminal each have their own font. The other crates only know the
/// separate settings, so sharing one font means writing it to all of them.
pub(crate) fn are_separate(app: &App) -> bool {
    ui_state::get(app, SEPARATE).unwrap_or_else(|| {
        let (now, default) = (client::settings(app), ClientSettings::default());
        prompt(now) != prompt(&default) || terminal(now) != shared_terminal(now)
    })
}

fn prompt(s: &ClientSettings) -> (String, u32) {
    (s.font_family_composer.clone(), s.font_size_prompt)
}

fn terminal(s: &ClientSettings) -> (String, u32) {
    (s.font_family_terminal.clone(), s.font_size_terminal)
}

/// The terminal's font while code and terminal share one. At the defaults each keeps its own size.
fn shared_terminal(s: &ClientSettings) -> (String, u32) {
    let default = ClientSettings::default();
    let is_default = s.font_size_code == default.font_size_code;
    let size = if is_default { default.font_size_terminal } else { s.font_size_code };
    (s.font_family_code.clone(), size)
}

pub(crate) fn set_separate(app: &mut App, tx: &mut Tx, separate: bool) {
    let now = client::settings(app);
    let own = (prompt(now), terminal(now));
    let aside = ui_state::get(app, ASIDE).filter(|_| separate);
    ui_state::set(app, SEPARATE, &separate);
    if separate {
        ui_state::remove(app, ASIDE);
    } else {
        ui_state::set(app, ASIDE, &own);
    }
    client::update(app, tx, |s| {
        let default = ClientSettings::default();
        let (prompt, terminal) = match aside {
            Some(own) => own,
            None if separate => own,
            None => (prompt(&default), shared_terminal(s)),
        };
        (s.font_family_composer, s.font_size_prompt) = prompt;
        (s.font_family_terminal, s.font_size_terminal) = terminal;
    });
}

/// Changes the code font, and the terminal's with it while they share one.
pub(crate) fn change_code(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut ClientSettings)) {
    let separate = are_separate(app);
    // Without this the answer would be read back out of the changed settings.
    ui_state::set(app, SEPARATE, &separate);
    client::update(app, tx, |s| {
        change(s);
        if !separate {
            (s.font_family_terminal, s.font_size_terminal) = shared_terminal(s);
        }
    });
}
