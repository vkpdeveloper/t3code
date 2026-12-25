//! The device toolbar: which screen the page thinks it is on.

use rune::{El, TextEdit, Tx, el, row, text};
use t3_core::App;
use t3_prefs::client::BrowserViewport;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, MenuItem, font, input};

use crate::state::{browser, browser_mut, resize};

const LEAST: f64 = 240.0;
const MOST: f64 = 3840.0;
const MOST_AREA: f64 = 3840.0 * 2160.0;
const RESPONSIVE: &str = "responsive";

struct Preset {
    id: &'static str,
    name: &'static str,
    width: f64,
    height: f64,
}

const fn preset(id: &'static str, name: &'static str, width: f64, height: f64) -> Preset {
    Preset { id, name, width, height }
}

/// `packages/contracts/src/preview.ts` keeps the same list.
const PRESETS: [Preset; 17] = [
    preset("iphone-se", "iPhone SE", 375.0, 667.0),
    preset("iphone-xr", "iPhone XR", 414.0, 896.0),
    preset("iphone-12-pro", "iPhone 12 Pro", 390.0, 844.0),
    preset("iphone-14-pro-max", "iPhone 14 Pro Max", 430.0, 932.0),
    preset("pixel-7", "Pixel 7", 412.0, 915.0),
    preset("samsung-galaxy-s8-plus", "Samsung Galaxy S8+", 360.0, 740.0),
    preset("samsung-galaxy-s20-ultra", "Samsung Galaxy S20 Ultra", 412.0, 915.0),
    preset("ipad-mini", "iPad Mini", 768.0, 1024.0),
    preset("ipad-air", "iPad Air", 820.0, 1180.0),
    preset("ipad-pro", "iPad Pro", 1024.0, 1366.0),
    preset("surface-pro-7", "Surface Pro 7", 912.0, 1368.0),
    preset("surface-duo", "Surface Duo", 540.0, 720.0),
    preset("galaxy-z-fold-5", "Galaxy Z Fold 5", 344.0, 882.0),
    preset("asus-zenbook-fold", "Asus Zenbook Fold", 853.0, 1280.0),
    preset("samsung-galaxy-a51-71", "Samsung Galaxy A51/71", 412.0, 914.0),
    preset("nest-hub", "Nest Hub", 1024.0, 600.0),
    preset("nest-hub-max", "Nest Hub Max", 1280.0, 800.0),
];

/// What the size fields hold while someone types, and the shape they are locked to.
#[derive(Default)]
pub struct DeviceFields {
    width: TextEdit,
    height: TextEdit,
    ratio: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Width,
    Height,
}

/// The chosen size, unless the page fills the panel.
pub fn size(viewport: &BrowserViewport) -> Option<[f64; 2]> {
    match *viewport {
        BrowserViewport::Fill => None,
        BrowserViewport::Freeform { width, height }
        | BrowserViewport::Preset { width, height, .. } => Some([width, height]),
    }
}

fn is_valid([width, height]: [f64; 2]) -> bool {
    let range = LEAST..=MOST;
    range.contains(&width) && range.contains(&height) && width * height <= MOST_AREA
}

pub fn is_shown(app: &App) -> bool {
    browser(app).tab().is_some_and(|tab| tab.viewport != BrowserViewport::Fill)
}

pub fn toggle(app: &mut App, _: &mut Tx) {
    if is_shown(app) {
        return apply(app, BrowserViewport::Fill, None);
    }
    let [width, height] = browser(app).room.map(|side| f64::from(side).round());
    let size = |side: f64| side.clamp(LEAST, MOST);
    apply(app, BrowserViewport::Freeform { width: size(width), height: size(height) }, None);
}

fn apply(app: &mut App, viewport: BrowserViewport, ratio: Option<f64>) {
    browser_mut(app).device.ratio = ratio;
    resize(app, &viewport);
}

/// Shows the size in use, unless someone is typing another.
pub fn sync_fields(app: &mut App) {
    let size = browser(app).tab().and_then(|tab| size(&tab.viewport));
    let device = &mut browser_mut(app).device;
    let Some([width, height]) = size else {
        device.ratio = None;
        return;
    };
    for (field, side) in [(&mut device.width, width), (&mut device.height, height)] {
        let shown = side.to_string();
        if !field.focused && field.text != shown {
            *field = TextEdit::new(shown);
        }
    }
}

fn commit(app: &mut App, side: Side) {
    let Some(tab) = browser(app).tab() else {
        return;
    };
    let current = size(&tab.viewport);
    let device = &browser(app).device;
    let read = |field: &TextEdit| field.text.trim().parse::<f64>().map(f64::round);
    let (Ok(width), Ok(height)) = (read(&device.width), read(&device.height)) else {
        return;
    };
    let size = match (device.ratio, side) {
        (Some(ratio), Side::Width) => [width, (width / ratio).round()],
        (Some(ratio), Side::Height) => [(height * ratio).round(), height],
        (None, _) => [width, height],
    };
    if is_valid(size) && Some(size) != current {
        let ratio = device.ratio;
        apply(app, BrowserViewport::Freeform { width: size[0], height: size[1] }, ratio);
    }
}

fn leave(app: &mut App, _: &mut Tx) {
    let device = &mut browser_mut(app).device;
    (device.width.focused, device.height.focused) = (false, false);
    sync_fields(app);
}

fn choose(app: &mut App, id: &str) {
    let device = PRESETS.iter().find(|preset| preset.id == id);
    let (viewport, ratio) = match device {
        Some(&Preset { width, height, .. }) => {
            let locked = browser(app).device.ratio.map(|_| width / height);
            (BrowserViewport::Preset { width, height, preset_id: id.into() }, locked)
        }
        None => {
            let Some([width, height]) = browser(app).tab().and_then(|tab| size(&tab.viewport))
            else {
                return;
            };
            (BrowserViewport::Freeform { width, height }, browser(app).device.ratio)
        }
    };
    apply(app, viewport, ratio);
}

fn rotate(app: &mut App, _: &mut Tx) {
    let Some(tab) = browser(app).tab() else {
        return;
    };
    let viewport = match tab.viewport.clone() {
        BrowserViewport::Fill => return,
        BrowserViewport::Freeform { width, height } => {
            BrowserViewport::Freeform { width: height, height: width }
        }
        BrowserViewport::Preset { width, height, preset_id } => {
            BrowserViewport::Preset { width: height, height: width, preset_id }
        }
    };
    let ratio = browser(app).device.ratio.map(|ratio| 1.0 / ratio);
    apply(app, viewport, ratio);
}

fn toggle_lock(app: &mut App, _: &mut Tx) {
    let size = browser(app).tab().and_then(|tab| size(&tab.viewport));
    let ratio = &mut browser_mut(app).device.ratio;
    *ratio = match *ratio {
        Some(_) => None,
        None => size.map(|[width, height]| width / height),
    };
}

/// A menu, not a select: the names and sizes need more room than the button has.
fn devices(app: &App, chosen: &str, width: f32) -> El {
    let responsive = t(app, "Responsive", &[]);
    let name = PRESETS.iter().find(|preset| preset.id == chosen).map(|preset| preset.name);
    let trigger = Button::new(name.map_or_else(|| responsive.clone(), Into::into))
        .key("browser-device")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Compact)
        .chevron()
        .fill_width()
        .tooltip(t(app, "Device preset", &[]))
        .build(app);
    let menu = t3_ui::menu(app, "browser-devices", trigger, |menu| {
        let choice = |id: &'static str, label: String| {
            MenuItem::new(label).radio(chosen == id).on_select(move |app, _| choose(app, id))
        };
        let presets = PRESETS.iter().map(|preset| {
            choice(preset.id, preset.name.into())
                .detail(format!("{} × {}", preset.width, preset.height))
        });
        menu.min_width(260.0)
            .item(choice(RESPONSIVE, responsive))
            .label(t(app, "Standard", &[]))
            .items(presets)
    });
    el().w(width).child(menu)
}

pub fn view(app: &App, width: f32) -> El {
    let c = &app.colors;
    let Some(tab) = browser(app).tab() else {
        return el();
    };
    let Some(size) = size(&tab.viewport) else {
        return el();
    };
    let locked = browser(app).device.ratio.is_some();
    let chosen = match &tab.viewport {
        BrowserViewport::Preset { preset_id, .. } => preset_id.as_str(),
        _ => RESPONSIVE,
    };
    let device = devices(app, chosen, (width - 236.0).clamp(96.0, 144.0));
    let icon_button = |icon, label: &str, key: &str| {
        Button::icon(icon, label).key(key).kind(ButtonKind::Ghost).size(ButtonSize::Xs)
    };
    let lock_label = t(app, if locked { "Unlock aspect ratio" } else { "Lock aspect ratio" }, &[]);
    let lock = icon_button(
        if locked { Icon::Link2 } else { Icon::Unlink2 },
        &lock_label,
        "browser-device-lock",
    )
    .pressed(locked)
    .on_press(toggle_lock)
    .build(app);
    let turn =
        icon_button(Icon::RotateCw, &t(app, "Rotate viewport", &[]), "browser-device-rotate")
            .on_press(rotate)
            .build(app);
    let close = icon_button(Icon::X, &t(app, "Close device toolbar", &[]), "browser-device-close")
        .on_press(toggle)
        .build(app);
    let heading = (width >= 560.0)
        .then(|| text(t(app, "Dimensions", &[])).font(font::SMALL_MEDIUM).color(c.text_muted));
    row()
        .key("browser-device-toolbar")
        .w_full()
        .h(38.0)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .children(heading)
        .child(device)
        .child(field(app, Side::Width, size))
        .child(text("×").font(font::SMALL).color(c.text_muted))
        .child(field(app, Side::Height, size))
        .child(lock)
        .child(turn)
        .child(el().grow(1.0))
        .child(close)
}

fn field(app: &App, side: Side, [width, height]: [f64; 2]) -> El {
    let device = &browser(app).device;
    let (edit, label, key) = match side {
        Side::Width => (&device.width, "Viewport width", "browser-device-width"),
        Side::Height => (&device.height, "Viewport height", "browser-device-height"),
    };
    let typed = edit.text.trim().parse::<f64>().unwrap_or_default();
    let valid = match (device.ratio, side) {
        (Some(_), _) => (LEAST..=MOST).contains(&typed),
        (None, Side::Width) => is_valid([typed, height]),
        (None, Side::Height) => is_valid([width, typed]),
    };
    let field = input(edit, t(app, label, &[]), FieldSize::Compact)
        .width(Some(52.0))
        .invalid(!valid)
        .on_edit(move |app: &mut App| {
            let device = &mut browser_mut(app).device;
            if side == Side::Width { &mut device.width } else { &mut device.height }
        })
        .on_submit(move |app: &mut App, _: &mut Tx| commit(app, side))
        .on_blur(move |app: &mut App, tx: &mut Tx| {
            commit(app, side);
            leave(app, tx);
        })
        .build(&app.kit);
    el().key(key).child(field)
}

#[cfg(test)]
mod tests {
    use super::is_valid;

    #[test]
    fn sizes_outside_what_the_server_takes_are_refused() {
        assert!(is_valid([240.0, 3840.0]));
        assert!(!is_valid([239.0, 800.0]));
        assert!(!is_valid([3840.0, 2161.0]));
        assert!(!is_valid([f64::NAN, 800.0]));
    }
}
