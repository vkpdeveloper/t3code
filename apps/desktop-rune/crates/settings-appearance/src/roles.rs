//! The colour roles a theme sets, and a full set of them.

use std::ops::{Index, IndexMut};

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{Map, Value};

use crate::color::Oklch;

macro_rules! roles {
    ($($role:ident $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Role { $($role,)* }

        impl Role {
            pub const ALL: &'static [Role] = &[$(Role::$role,)*];

            /// The name in theme files.
            pub fn name(self) -> &'static str {
                match self { $(Role::$role => $name,)* }
            }
        }
    };
}

roles! {
    Canvas "canvas",
    Chrome "chrome",
    Toolbar "toolbar",
    ToolbarForeground "toolbarForeground",
    ToolbarBorder "toolbarBorder",
    ToolbarControl "toolbarControl",
    ToolbarControlForeground "toolbarControlForeground",
    ToolbarControlHover "toolbarControlHover",
    Surface "surface",
    SurfaceRaised "surfaceRaised",
    SurfaceOverlay "surfaceOverlay",
    Text "text",
    TextMuted "textMuted",
    Border "border",
    Input "input",
    Focus "focus",
    Accent "accent",
    AccentForeground "accentForeground",
    Secondary "secondary",
    SecondaryForeground "secondaryForeground",
    Muted "muted",
    MutedForeground "mutedForeground",
    Placeholder "placeholder",
    SecondaryLabel "secondaryLabel",
    IconMuted "iconMuted",
    Error "error",
    ErrorForeground "errorForeground",
    ErrorSurface "errorSurface",
    Warning "warning",
    WarningForeground "warningForeground",
    WarningSurface "warningSurface",
    Update "update",
    UpdateForeground "updateForeground",
    UpdateSurface "updateSurface",
    AccentSurface "accentSurface",
    AccentSurfaceForeground "accentSurfaceForeground",
    MessageSurface "messageSurface",
    MessageForeground "messageForeground",
    MessageAction "messageAction",
    MessageActionForeground "messageActionForeground",
    MessageActionHover "messageActionHover",
    CodeBackground "codeBackground",
    CodeForeground "codeForeground",
    SearchMatchBackground "searchMatchBackground",
    SearchMatchForeground "searchMatchForeground",
    SearchMatchActiveBackground "searchMatchActiveBackground",
    SearchMatchActiveForeground "searchMatchActiveForeground",
    Sidebar "sidebar",
    SidebarForeground "sidebarForeground",
    SidebarMutedForeground "sidebarMutedForeground",
    SidebarControlSurface "sidebarControlSurface",
    SidebarRowHover "sidebarRowHover",
    SidebarRowActive "sidebarRowActive",
    SidebarRowSelected "sidebarRowSelected",
    SidebarBorder "sidebarBorder",
    TerminalBackground "terminalBackground",
    TerminalForeground "terminalForeground",
    TerminalCursor "terminalCursor",
    TerminalSelection "terminalSelection",
    TerminalScrollbar "terminalScrollbar",
    TerminalScrollbarHover "terminalScrollbarHover",
}

impl Role {
    pub fn from_name(name: &str) -> Option<Role> {
        Role::ALL.iter().copied().find(|role| role.name() == name)
    }
}

/// A colour for every [`Role`].
#[derive(Clone, Debug, PartialEq)]
pub struct Palette(Vec<Oklch>);

impl Palette {
    /// Every role from `colors`; `None` when one is missing or is no colour.
    pub fn complete(colors: &Map<String, Value>) -> Option<Self> {
        let all = Role::ALL.iter().map(|role| Oklch::parse(colors.get(role.name())?.as_str()?));
        all.collect::<Option<Vec<_>>>().map(Self)
    }

    /// These colours with the ones in `overrides` that are known roles and real colours.
    pub fn with_valid(mut self, overrides: &Map<String, Value>) -> Self {
        for (name, value) in overrides {
            let color = value.as_str().and_then(Oklch::parse);
            if let (Some(role), Some(color)) = (Role::from_name(name), color) {
                self[role] = color;
            }
        }
        self
    }

    pub fn set(mut self, roles: &[Role], color: Oklch) -> Self {
        for role in roles {
            self[*role] = color;
        }
        self
    }
}

impl Index<Role> for Palette {
    type Output = Oklch;

    fn index(&self, role: Role) -> &Oklch {
        &self.0[role as usize]
    }
}

impl IndexMut<Role> for Palette {
    fn index_mut(&mut self, role: Role) -> &mut Oklch {
        &mut self.0[role as usize]
    }
}

impl Serialize for Palette {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(Role::ALL.len()))?;
        for role in Role::ALL {
            map.serialize_entry(role.name(), &self[*role])?;
        }
        map.end()
    }
}
