use std::rc::Rc;

use rune::{Color, El, PointerPress, Tx, row, text};
use rune_kit::{MenuEntry, MenuState, Placement};
use t3_core::App;

use crate::badge::split_keys;
use crate::button::Handler;
use crate::icons::{Brand, Icon, brand};
use crate::state::{Ui, gather, show};
use crate::{font, motion};

/// One thing a menu can do.
#[must_use]
pub struct MenuItem {
    label: String,
    key: Option<String>,
    icon: Option<Icon>,
    brand: Option<Brand>,
    lead: Option<El>,
    detail: Option<String>,
    shortcut: Option<String>,
    danger: bool,
    checked: Option<bool>,
    radio: Option<bool>,
    disabled: Option<Option<String>>,
    keep_open: bool,
    submenu: Option<Menu>,
    select: Option<Handler>,
}

impl MenuItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            key: None,
            icon: None,
            brand: None,
            lead: None,
            detail: None,
            shortcut: None,
            danger: false,
            checked: None,
            radio: None,
            disabled: None,
            keep_open: false,
            submenu: None,
            select: None,
        }
    }

    /// Needed only when two items share a label.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn brand(mut self, mark: Brand) -> Self {
        self.brand = Some(mark);
        self
    }

    /// Any 16 point element in the icon's place, such as a project icon.
    pub fn lead(mut self, lead: El) -> Self {
        self.lead = Some(lead);
        self
    }

    /// Muted words at the end of the row.
    pub fn detail(mut self, text: impl Into<String>) -> Self {
        self.detail = Some(text.into());
        self
    }

    /// Keycaps at the end, as in `"mod+shift+k"`. This only shows them.
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }

    /// Red, for what cannot be undone.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Makes it an option that turns on and off, with a check while on.
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }

    /// Makes it one of several exclusive options.
    pub fn radio(mut self, on: bool) -> Self {
        self.radio = Some(on);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled.then_some(None);
        self
    }

    /// Turns it off and says why when hovered.
    pub fn disabled_because(mut self, reason: impl Into<String>) -> Self {
        self.disabled = Some(Some(reason.into()));
        self
    }

    /// Leaves the menu open after a pick, for several toggles in a row.
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }

    /// Opens another menu beside this one.
    pub fn submenu(mut self, fill: impl FnOnce(Menu) -> Menu) -> Self {
        self.submenu = Some(fill(Menu::default()));
        self
    }

    pub fn on_select(mut self, select: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.select = Some(Rc::new(select));
        self
    }

    fn build(self, app: &App) -> rune_kit::MenuItem {
        let mut item = rune_kit::MenuItem::new(self.label).danger(self.danger);
        if let Some(key) = self.key {
            item = item.key(key);
        }
        if let Some(icon) = self.icon {
            item = item.icon(icon.glyph());
        }
        if let Some(lead) = self.lead.or_else(|| self.brand.map(|mark| brand(app, mark, 16.0))) {
            item = item.lead(lead);
        }
        let glue = if cfg!(target_os = "macos") { "" } else { "+" };
        let keys = self.shortcut.map(|keys| split_keys(&keys).join(glue));
        // The kit boxes a badge, so plain muted words go where it writes the keys.
        let trailing: Vec<String> = self.detail.into_iter().chain(keys).collect();
        if !trailing.is_empty() {
            item = item.shortcut(trailing.join("   "));
        }
        if let Some(on) = self.checked {
            item = item.checked(on);
        }
        if let Some(on) = self.radio {
            item = item.radio(on);
        }
        match self.disabled {
            Some(Some(reason)) => item = item.aria_disabled(true).help(reason),
            Some(None) => item = item.disabled(true),
            None => {}
        }
        if self.keep_open {
            item = item.close_on_select(false);
        }
        if let Some(menu) = self.submenu {
            item = item.submenu_min_width(160.0).submenu_entries(menu.entries(app));
        }
        if let Some(select) = self.select {
            item = item.on_select_tx(move |app: &mut App, tx: &mut Tx| select(app, tx));
        }
        item
    }
}

enum Entry {
    Item(MenuItem),
    Separator,
    Label(String),
    Custom(El),
}

/// What [`menu`] and [`context_menu`] hand their closure to fill.
#[must_use]
pub struct Menu {
    entries: Vec<Entry>,
    placement: Placement,
    min_width: f32,
    max_width: f32,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            placement: Placement::BottomStart,
            min_width: 160.0,
            max_width: 360.0,
        }
    }
}

impl Menu {
    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(Entry::Item(item));
        self
    }

    pub fn items(self, items: impl IntoIterator<Item = MenuItem>) -> Self {
        items.into_iter().fold(self, Menu::item)
    }

    /// Adds the item only when there is one.
    pub fn maybe(self, item: Option<MenuItem>) -> Self {
        self.items(item)
    }

    /// A rule between groups. Leading, trailing and doubled ones are left out.
    pub fn separator(mut self) -> Self {
        if !matches!(self.entries.last(), None | Some(Entry::Separator)) {
            self.entries.push(Entry::Separator);
        }
        self
    }

    /// Small muted words above a group.
    pub fn label(mut self, text: impl Into<String>) -> Self {
        self.entries.push(Entry::Label(text.into()));
        self
    }

    /// Anything else, such as a search field above the items.
    pub fn custom(mut self, content: El) -> Self {
        self.entries.push(Entry::Custom(content));
        self
    }

    /// Below the trigger and lined up with its start unless set.
    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }

    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width;
        self
    }

    fn entries(mut self, app: &App) -> Vec<MenuEntry> {
        if matches!(self.entries.last(), Some(Entry::Separator)) {
            self.entries.pop();
        }
        let entry = |entry| match entry {
            Entry::Item(item) => MenuEntry::item(item.build(app)),
            Entry::Separator => MenuEntry::Separator,
            Entry::Label(label) => MenuEntry::Custom(
                row().px(8.0).py(5.0).child(
                    text(label)
                        .font(font::SMALL_MEDIUM)
                        .color(app.colors.text_faint)
                        .truncate()
                        .shrink(),
                ),
            ),
            Entry::Custom(content) => MenuEntry::Custom(content),
        };
        self.entries.into_iter().map(entry).collect()
    }
}

fn kit_menu(app: &App, key: &str, menu: Menu) -> rune_kit::Menu {
    let (min_width, max_width, placement) = (menu.min_width, menu.max_width, menu.placement);
    menu.entries(app)
        .into_iter()
        .fold(rune_kit::Menu::new(key), |kit, entry| match entry {
            MenuEntry::Separator => kit.separator(),
            MenuEntry::Custom(content) => kit.custom(content),
            MenuEntry::Label(label) => kit.group_label(label),
            MenuEntry::Item(item) => kit.item(*item),
        })
        .placement(placement)
        .gutter(4.0)
        .min_width(min_width)
        .max_width(max_width)
}

/// Turns `trigger` into a menu button. `fill` runs only while the menu is open. Returns the trigger,
/// which answers to the key `"{key}-trigger"`.
pub fn menu(app: &App, key: &str, trigger: El, fill: impl FnOnce(Menu) -> Menu) -> El {
    let closed = MenuState::default();
    let state = app.get::<Ui>().popups.get(key).unwrap_or(&closed);
    let (content, inner) =
        gather(app, || if state.is_open() { fill(Menu::default()) } else { Menu::default() });
    let placement = content.placement;
    let owned = key.to_owned();
    let kit =
        kit_menu(app, key, content).trigger(trigger).open_state(state, move |app: &mut App| {
            app.get_mut::<Ui>().popups.entry(owned.clone()).or_default()
        });
    show(app, inner, |layer| {
        let trigger = kit.build(&app.kit, layer);
        grow_from_trigger(layer, placement);
        trigger
    })
}

/// Opens a menu at the pointer when `area` is right-clicked. `fill` runs only while it is open, so
/// every row of a list can have one. Returns the area.
pub fn context_menu(app: &App, key: &str, area: El, fill: impl FnOnce(Menu) -> Menu) -> El {
    let ui = app.get::<Ui>();
    let open = ui.popups.get(key).filter(|state| state.is_open());
    if let Some((&[x, y], state)) = ui.points.get(key).zip(open) {
        let closing = key.to_owned();
        let owned = key.to_owned();
        let (content, inner) = gather(app, || fill(Menu::default()));
        let kit = kit_menu(app, key, content)
            .at(x, y)
            .open_state(state, move |app: &mut App| {
                app.get_mut::<Ui>().popups.entry(owned.clone()).or_default()
            })
            .on_close_tx(move |app: &mut App, tx: &mut Tx| crate::state::close(app, tx, &closing));
        show(app, inner, |layer| {
            kit.build_overlay(&app.kit, layer);
            grow_from_trigger(layer, Placement::BottomStart);
        });
    }
    let key = key.to_owned();
    area.on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
        open_menu_at(app, tx, &key, [press.x, press.y]);
    })
}

/// Opens the [`context_menu`] under `key` at a window point, for a "more" button or a key press.
pub fn open_menu_at(app: &mut App, tx: &mut Tx, key: &str, point: [f32; 2]) {
    let ui = app.get_mut::<Ui>();
    ui.points.clear();
    ui.points.insert(key.to_owned(), point);
    crate::state::open(app, tx, key);
}

/// The kit shows popups at once; the app's grow out of what opened them.
pub(crate) fn grow_from_trigger(layer: &mut Vec<El>, placement: Placement) {
    let popups = std::mem::take(layer);
    layer.extend(
        popups
            .into_iter()
            .map(|popup| popup.transition(motion::from_trigger(placement)).animated_changes()),
    );
}

/// The fill, border and shadow shared by every popup.
pub(crate) fn surface(app: &App, content: El, radius: f32) -> El {
    let c = &app.colors;
    let shadow = crate::look::popup_shadow();
    content.radius(radius).fill(c.overlay).border(1.0, c.overlay_border).shadow(
        shadow.y,
        shadow.blur,
        Color::BLACK.alpha(0.5),
    )
}
