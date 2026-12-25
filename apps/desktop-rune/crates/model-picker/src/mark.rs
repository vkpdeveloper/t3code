//! A provider's icon, with the initials and colour that tell two accounts of it apart.

use rune::{Color, El, Icon, el, row, text};
use t3_core::App;
use t3_ui::{agent_icon, font, rgb};

use crate::provider::{Entry, badge};

#[derive(Clone)]
pub struct Mark {
    driver: String,
    initials: Option<String>,
    accent: Option<u32>,
}

impl Mark {
    pub fn of(all: &[Entry], entry: &Entry) -> Self {
        Self {
            driver: entry.driver().to_owned(),
            initials: badge(all, entry).filter(|it| !it.is_empty()),
            accent: entry.accent(),
        }
    }

    pub fn view(&self, app: &App, size: f32) -> El {
        let c = &app.colors;
        let icon = agent_icon(app, &self.driver, size);
        let Some(initials) = &self.initials else { return icon };
        let fill = self.accent.map_or(c.border, rgb);
        let badge = row()
            .h(12.0)
            .min_w(12.0)
            .px(2.0)
            .center()
            .radius(4.0)
            .fill(fill)
            .border(1.0, c.canvas)
            .child(text(initials.clone()).font(font::MICRO).color(readable_on(fill)));
        // Wide initials grow over the icon, not past the button around it.
        let corner = row().absolute(0.0, size - 8.0).w(size + 5.0).justify_end().child(badge);
        el().size(size, size).child(icon).child(corner)
    }
}

/// Black or white, whichever stands out more.
fn readable_on(fill: Color) -> Color {
    let luminance = 0.2126 * fill.r + 0.7152 * fill.g + 0.0722 * fill.b;
    if luminance < 0.18 { Color::WHITE } else { Color::BLACK }
}

/// The star of `t3_ui`, filled in.
static STAR: Icon = Icon::svg(
    "star-filled",
    r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M12.7972 2.90494C13.2554 3.57043 13.9479 4.70769 14.6514 6.04507C15.1942 7.07701 15.4657 7.59298 15.8551 7.86959C16.2444 8.14621 16.812 8.2313 17.9472 8.40149C19.5204 8.63736 20.6806 8.89214 21.3467 9.05516C21.735 9.15017 21.9976 9.50036 21.9976 9.9001C21.9976 10.1262 21.9127 10.344 21.7606 10.5113C21.0637 11.2777 20.3487 12.0836 19.4701 12.961C18.605 13.8249 18.1724 14.2569 18.0253 14.7261C17.8781 15.1954 17.9834 15.7792 18.1939 16.9469C18.3735 17.9433 18.5569 19.1306 18.6921 20.4219C18.7528 21.0024 18.2921 21.5 17.7085 21.5C17.6522 21.5 17.5967 21.4962 17.542 21.4824C17.0502 21.3578 15.919 20.7845 14.1246 19.7243C13.0722 19.1025 12.5461 18.7917 11.9993 18.7917C11.4526 18.7917 10.9265 19.1026 9.87427 19.7244C8.08025 20.7845 6.94977 21.3578 6.45797 21.4824C6.40334 21.4962 6.34784 21.5 6.29148 21.5C5.70788 21.5 5.24716 21.0024 5.30793 20.4219C5.44314 19.1306 5.6265 17.9433 5.80612 16.9469C6.01661 15.7792 6.12186 15.1954 5.97471 14.7261C5.82756 14.2569 5.395 13.8249 4.52987 12.961C3.65132 12.0836 2.93633 11.2777 2.23944 10.5113C2.08729 10.344 2.00244 10.1262 2.00244 9.9001C2.00244 9.50036 2.265 9.15017 2.65328 9.05516C3.31945 8.89214 4.4796 8.63736 6.05284 8.40149C7.18801 8.2313 7.75559 8.14621 8.14498 7.86958C8.53437 7.59295 8.80577 7.07698 9.34859 6.04505C10.0521 4.70768 10.7445 3.57044 11.2026 2.90495C11.3825 2.64364 11.6827 2.5 11.9999 2.5C12.3171 2.5 12.6173 2.64364 12.7972 2.90494Z"/></svg>"#,
);

pub fn filled_star(size: f32) -> El {
    rune::icon(&STAR, size).a11y_hidden()
}
