//! The theme being made or changed, and what saving it does to the library.

use std::sync::Arc;

use rune::Tx;
use serde_json::json;
use t3_core::App;

use crate::color::Oklch;
use crate::roles::{Palette, Role};
use crate::theme::{self, Appearance, Problem, Theme, fail};
use crate::{library, vivid};

/// One field of the full editor. Editing `role` moves `roles` with it.
pub(super) struct Family {
    pub label: &'static str,
    pub role: Role,
    pub roles: &'static [Role],
}

pub(super) struct Group {
    pub title: &'static str,
    pub families: &'static [Family],
}

macro_rules! families {
    ($($label:literal $role:ident [$($more:ident)*],)*) => {
        &[$(Family { label: $label, role: Role::$role, roles: &[Role::$role, $(Role::$more,)*] },)*]
    };
}

pub(super) const GROUPS: [Group; 5] = [
    Group {
        title: "Foundation",
        families: families! {
            "Background" Canvas [Chrome Toolbar],
            "Surface" Surface [],
            "Raised surface" SurfaceRaised [],
            "Overlay" SurfaceOverlay [],
            "Text" Text [ToolbarForeground ToolbarControlForeground],
            "Muted text" MutedForeground
                [TextMuted Placeholder SecondaryLabel IconMuted SidebarMutedForeground],
            "Border" Border [ToolbarBorder SidebarBorder],
            "Input" Input [],
        },
    },
    Group {
        title: "Brand & content",
        families: families! {
            "Subtle surface" Secondary [SecondaryForeground Muted ToolbarControl],
            "Highlight surface" AccentSurface [AccentSurfaceForeground ToolbarControlHover],
            "Accent" Accent
                [AccentForeground Focus Update UpdateForeground UpdateSurface TerminalCursor],
            "Action" MessageAction [MessageActionForeground MessageActionHover],
            "Message surface" MessageSurface [MessageForeground],
            "Code surface" CodeBackground [CodeForeground],
        },
    },
    Group {
        title: "Search",
        families: families! {
            "Search matches" SearchMatchBackground [SearchMatchForeground],
            "Current match" SearchMatchActiveBackground [SearchMatchActiveForeground],
        },
    },
    Group {
        title: "Context",
        families: families! {
            "Sidebar background" Sidebar [SidebarForeground],
            "Sidebar controls" SidebarControlSurface [],
            "Sidebar selection" SidebarRowSelected [SidebarRowHover SidebarRowActive],
            "Terminal background" TerminalBackground
                [TerminalForeground TerminalSelection TerminalScrollbar TerminalScrollbarHover],
        },
    },
    Group {
        title: "Status",
        families: families! {
            "Error" Error [ErrorForeground ErrorSurface],
            "Warning" Warning [WarningForeground WarningSurface],
        },
    },
];

#[derive(Clone)]
pub(super) struct Draft {
    pub editing: Option<Arc<Theme>>,
    /// Where the colours came from.
    source: Option<Arc<Theme>>,
    pub appearance: Appearance,
    pub colors: Colors,
    /// The theme of the same name whose free appearance was already switched to.
    switched_for: Option<String>,
}

/// What picking a colour changes, and what cancelling it puts back.
#[derive(Clone)]
pub(super) struct Colors {
    light: Palette,
    dark: Palette,
    pub advanced: bool,
    /// Whether the simple editor has to derive the colours again.
    by_hand: bool,
}

impl Colors {
    pub fn of(&self, appearance: Appearance) -> &Palette {
        if appearance.is_dark() { &self.dark } else { &self.light }
    }

    fn of_mut(&mut self, appearance: Appearance) -> &mut Palette {
        if appearance.is_dark() { &mut self.dark } else { &mut self.light }
    }

    fn derive(&mut self, appearance: Appearance) {
        let colors = self.of_mut(appearance);
        *colors = vivid::generate(appearance, colors[Role::Canvas], colors[Role::Accent]);
    }
}

fn has(theme: &Theme, appearance: Appearance) -> bool {
    theme.colors_for(appearance).is_some()
}

impl Draft {
    pub fn new(
        editing: Option<Arc<Theme>>,
        seed: Option<Arc<Theme>>,
        appearance: Appearance,
    ) -> Self {
        let source = editing.clone().or(seed);
        let by_hand = source.as_ref().is_some_and(|theme| !theme.managed);
        let colors = |of: Appearance| {
            let own = source.as_ref().and_then(|theme| theme.colors_for(of));
            own.unwrap_or_else(|| theme::stock(of)).clone()
        };
        let colors = Colors {
            light: colors(Appearance::Light),
            dark: colors(Appearance::Dark),
            advanced: by_hand,
            by_hand,
        };
        let only = source.as_ref().and_then(|theme| theme.only_appearance());
        Self { editing, source, appearance: only.unwrap_or(appearance), colors, switched_for: None }
    }

    pub fn palette(&self) -> &Palette {
        self.colors.of(self.appearance)
    }

    pub fn set_color(&mut self, role: Role, color: Oklch) {
        let appearance = self.appearance;
        let advanced = self.colors.advanced;
        let colors = self.colors.of_mut(appearance);
        if advanced {
            *colors = vivid::edit(colors, role, color);
            self.colors.by_hand = true;
        } else {
            colors[role] = color;
            self.colors.derive(appearance);
        }
    }

    pub fn set_advanced(&mut self, advanced: bool) {
        self.colors.advanced = advanced;
        if advanced || !std::mem::take(&mut self.colors.by_hand) {
            return;
        }
        let both = self.editing.as_ref().is_some_and(|theme| theme.variant.is_some());
        for appearance in Appearance::BOTH {
            if both || appearance == self.appearance {
                self.colors.derive(appearance);
            }
        }
    }

    /// The other custom theme with this name. Saving adds to it instead of making a second one.
    pub fn namesake(&self, app: &App, name: &str) -> Option<Arc<Theme>> {
        let (id, name) = (theme::id_from_name(name), name.trim().to_lowercase());
        let edited = self.editing.as_ref().map(|theme| theme.id.as_str());
        let same = |theme: &&Arc<Theme>| {
            Some(theme.id.as_str()) != edited
                && (theme.id == id || theme.label.trim().to_lowercase() == name)
        };
        library::custom(app).iter().find(same).filter(|_| !name.is_empty()).cloned()
    }

    /// Why an appearance cannot be chosen.
    pub fn lock(&self, namesake: Option<&Theme>, appearance: Appearance) -> Option<Problem> {
        if let Some(editing) = &self.editing {
            let text = match appearance {
                Appearance::Light => {
                    "“{label}” has no light palette. Create a theme with the same name to add one."
                }
                Appearance::Dark => {
                    "“{label}” has no dark palette. Create a theme with the same name to add one."
                }
            };
            return (!has(editing, appearance))
                .then(|| Problem::new(text).with("label", &*editing.label));
        }
        let text = match appearance {
            Appearance::Light => "“{label}” already has a light palette.",
            Appearance::Dark => "“{label}” already has a dark palette.",
        };
        let taken = namesake.filter(|theme| has(theme, appearance))?;
        Some(Problem::new(text).with("label", &*taken.label))
    }

    /// Once per namesake, moves to the appearance it does not have yet.
    pub fn follow_namesake(&mut self, namesake: Option<&Theme>) {
        if self.editing.is_some() {
            return;
        }
        let key = namesake.map(|theme| format!("{}:{:?}", theme.id, theme.only_appearance()));
        if self.switched_for == key {
            return;
        }
        self.switched_for = key;
        if namesake.and_then(Theme::only_appearance) == Some(self.appearance) {
            self.appearance = self.appearance.other();
        }
    }

    /// What the app is painted with while this is open.
    pub fn shown(&self) -> Theme {
        Theme {
            id: "draft".into(),
            label: String::new(),
            appearance: self.appearance,
            colors: self.palette().clone(),
            variant: None,
            syntax: self.source.as_ref().map(|theme| theme.syntax.clone()).unwrap_or_default(),
            collection: None,
            managed: !self.colors.advanced,
            css: None,
        }
    }

    pub fn save(&self, app: &mut App, tx: &mut Tx, name: &str) -> Result<(), Problem> {
        if name.trim().is_empty() {
            return fail("Name your theme first.");
        }
        let namesake = self.namesake(app, name);
        let css = self.source.as_ref().and_then(|theme| theme.css.as_ref());
        if let Some(theme) = &namesake
            && css.is_some()
            && theme.css.is_some()
            && theme.css.as_ref() != css
        {
            let text = "“{label}” has different custom CSS. Use the same CSS or pick another name.";
            return Err(Problem::new(text).with("label", &*theme.label));
        }
        let managed = !self.colors.advanced;
        match (&self.editing, namesake) {
            (Some(editing), Some(namesake)) => {
                let merged = self.merged(editing, &namesake)?;
                library::update(app, tx, &merged)?;
                library::remove(app, tx, std::slice::from_ref(&editing.id));
                library::set_theme(app, tx, Some(&merged.id));
            }
            (Some(editing), None) => {
                let Some(label) = theme::label(&json!(name)) else {
                    return fail("Theme files need a name (48 characters or fewer).");
                };
                let colors = |of: Appearance| self.colors.of(of).clone();
                let other = editing.appearance.other();
                let saved = Theme {
                    label,
                    colors: colors(editing.appearance),
                    variant: editing.variant.is_some().then(|| colors(other)),
                    managed,
                    ..Theme::clone(editing)
                };
                library::update(app, tx, &saved)?;
            }
            (None, Some(namesake)) => {
                if has(&namesake, self.appearance) {
                    let text = "“{label}” already has light and dark palettes. Pick another name.";
                    return Err(Problem::new(text).with("label", &*namesake.label));
                }
                let merged = self.added_to(&namesake, self.appearance);
                library::update(app, tx, &merged)?;
                library::set_theme(app, tx, Some(&merged.id));
            }
            (None, None) => {
                let mut made = Theme { css: css.cloned(), ..self.shown() }.renamed(name)?;
                made.syntax.retain(|of, _| *of == self.appearance);
                library::install(app, tx, &made)?;
                library::set_theme(app, tx, Some(&made.id));
            }
        }
        Ok(())
    }

    fn merged(&self, editing: &Theme, namesake: &Theme) -> Result<Theme, Problem> {
        let own = Appearance::BOTH.into_iter().filter(|of| has(editing, *of));
        if let Some(taken) = own.clone().find(|of| has(namesake, *of)) {
            let text = match taken {
                Appearance::Light => "“{label}” already has a light palette. Pick another name.",
                Appearance::Dark => "“{label}” already has a dark palette. Pick another name.",
            };
            return Err(Problem::new(text).with("label", &*namesake.label));
        }
        Ok(own.fold(namesake.clone(), |into, of| self.added_to(&into, of)))
    }

    /// `theme` with this draft's colours for the appearance it does not have.
    fn added_to(&self, theme: &Theme, appearance: Appearance) -> Theme {
        let mut theme = theme.clone();
        theme.variant = Some(self.colors.of(appearance).clone());
        theme.managed &= !self.colors.advanced;
        if let Some(source) = &self.source {
            let syntax = source.syntax.get(&appearance).cloned();
            theme.syntax.extend(syntax.map(|styles| (appearance, styles)));
            theme.css = theme.css.or_else(|| source.css.clone());
        }
        theme
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::default();
        library::register(&mut app);
        app
    }

    fn color(hex: &str) -> Oklch {
        Oklch::parse(hex).unwrap()
    }

    fn made(app: &mut App, name: &str, appearance: Appearance) {
        let mut draft = Draft::new(None, None, appearance);
        draft.set_color(Role::Accent, color("#ff0000"));
        assert!(draft.save(app, &mut Tx::default(), name).is_ok());
    }

    #[test]
    fn the_same_name_adds_the_other_appearance() {
        let mut app = app();
        made(&mut app, "Rosewood", Appearance::Dark);
        let mut second = Draft::new(None, None, Appearance::Dark);
        let namesake = second.namesake(&app, " rosewood ").unwrap();
        second.follow_namesake(Some(&namesake));
        assert_eq!(second.appearance, Appearance::Light);
        assert!(second.lock(Some(&namesake), Appearance::Dark).is_some());
        assert!(second.save(&mut app, &mut Tx::default(), "Rosewood").is_ok());
        let [theme] = library::custom(&app) else { panic!("merged into one") };
        assert!(theme.managed && theme.only_appearance().is_none());
        assert_eq!(library::owner(&app, Appearance::Light).as_deref(), Some("rosewood"));
        assert!(second.save(&mut app, &mut Tx::default(), "Rosewood").is_err());
    }

    #[test]
    fn renaming_onto_another_theme_joins_them() {
        let mut app = app();
        made(&mut app, "Day", Appearance::Light);
        made(&mut app, "Night", Appearance::Dark);
        let night = library::find(&app, "night");
        let draft = Draft::new(night, None, Appearance::Dark);
        assert!(draft.save(&mut app, &mut Tx::default(), "Day").is_ok());
        let ids: Vec<_> = library::custom(&app).iter().map(|theme| theme.id.as_str()).collect();
        assert_eq!(ids, ["day"]);
    }

    #[test]
    fn leaving_the_full_editor_derives_the_colors_again() {
        let mut draft = Draft::new(None, None, Appearance::Dark);
        draft.set_color(Role::Accent, color("#00ff00"));
        let derived = draft.palette().clone();
        draft.set_advanced(true);
        draft.set_color(Role::Sidebar, color("#123456"));
        assert_ne!(*draft.palette(), derived);
        draft.set_advanced(false);
        assert_eq!(draft.palette()[Role::Sidebar], derived[Role::Sidebar]);
    }
}
