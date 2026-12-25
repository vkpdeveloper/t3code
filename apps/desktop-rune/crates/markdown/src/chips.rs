//! Icons in front of links, and pictures inside table cells.

use rune::{Color, El, InlineAlign, InlineBox, SurfaceFit, el, icon};
use rune_kit::{InlineBoxItem, InlineDecorations, InlineTextCtx};
use t3_ui::Icon;

use crate::links::{self, Target};
use crate::media::{icon_key, picture_key};
use crate::open::place;
use crate::view::Look;

const SIZE: f32 = 14.0;
const SPACE: f32 = 3.5;
const THUMB: [f32; 2] = [180.0, 96.0];

pub fn decorate(look: &Look, ctx: &InlineTextCtx<'_>, text: &str) -> InlineDecorations {
    let mut out = InlineDecorations::new();
    if ctx.heading_level().is_some() {
        let mark = el().key(place(&look.key, &slug(text))).size(1.0, 1.0);
        out.push_box_at(0, InlineBox::new(0.0, 1.0), mark);
    }
    for (start, end, href) in ctx.links() {
        if start >= end {
            continue;
        }
        let lead = match links::target(href) {
            Target::File(file) | Target::NamedFile(file) => t3_ui::file_icon(&file.path, SIZE),
            Target::Thread(_) => mark(Icon::MessageSquare, look.colors.text_muted),
            Target::Web(url) => match site(look, &url) {
                Some(lead) => lead,
                None => continue,
            },
            Target::Image(source) => {
                if let Some((slot, picture)) = thumbnail(look, &source) {
                    let item = InlineBoxItem::replace(*start..*end, slot, picture);
                    out.push_inline_box(item.copy_replaced(false));
                }
                continue;
            }
            Target::Fragment(_) => continue,
        };
        let slot = InlineBox::new(SIZE + SPACE, SIZE).align(InlineAlign::TextCenter);
        out.push_box_at(
            *start,
            slot.keep_with_next(true),
            el().size(SIZE + SPACE, SIZE).child(lead),
        );
    }
    out
}

fn mark(which: Icon, color: Color) -> El {
    t3_ui::icon(which, SIZE).color(color)
}

/// The mark of a code host, else the site's own icon, else a globe.
fn site(look: &Look, url: &str) -> Option<El> {
    let host = links::web_host(url)?;
    if let Some(brand) = links::code_host(host).and_then(t3_ui::host_mark) {
        let tint = brand.tint(look.colors.is_dark()).map_or(look.colors.text, t3_ui::rgb);
        return Some(icon(brand.glyph(), SIZE).color(tint).a11y_hidden());
    }
    Some(match look.media.get(&icon_key(host)) {
        Some(image) => {
            let picture = el().size(SIZE, SIZE).pixels_fit(image.pixels(), SurfaceFit::Fit);
            picture.radius(2.0).a11y_hidden()
        }
        None => mark(Icon::Globe, look.colors.text_muted),
    })
}

fn thumbnail(look: &Look, source: &str) -> Option<(InlineBox, El)> {
    let image = look.media.get(&picture_key(source, look.thread.as_ref()))?;
    let [w, h] = image.size()?.map(|side| side.max(1) as f32);
    let scale = (THUMB[0] / w).min(THUMB[1] / h).min(1.0);
    let (w, h) = (w * scale, h * scale);
    let picture = el().size(w, h).pixels(image.pixels()).radius(4.0);
    Some((InlineBox::new(w, h).align(InlineAlign::TextCenter), picture))
}

/// A heading's name in links, as GitHub makes it.
fn slug(heading: &str) -> String {
    let heading = heading.trim().to_lowercase();
    let kept = heading.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    kept.map(|c| if c == ' ' { '-' } else { c }).collect()
}
