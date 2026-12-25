//! Images with zoom, and font samples.

use rune::{Align, Cx, El, Image, ScrollSpec, SurfaceFit, col, el, row, text};
use rune_kit::{ImageZoom, Preview};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{Icon, font};

use crate::header::tool;
use crate::state::{Content, FileKey, Files, MemberContent};
use crate::states;

/// The zoom of the picture on screen, which may be one inside an archive.
fn zoom_mut<'a>(app: &'a mut App, key: &FileKey) -> Option<&'a mut ImageZoom> {
    match &mut app.get_mut::<Files>().file_mut(key)?.content {
        Content::Image { zoom, .. } => Some(zoom),
        Content::Archive(view) => match &mut view.member.as_mut()?.content {
            MemberContent::Image { zoom, .. } => Some(zoom),
            _ => None,
        },
        _ => None,
    }
}

/// How large the image is beside its own size, in percent. Fitting a big image shows less than 100.
fn percent(zoom: &ImageZoom) -> String {
    format!("{}%", zoom.level())
}

pub fn image(
    app: &App,
    cx: &mut Cx<App>,
    key: &FileKey,
    name: &str,
    image: &Image,
    zoom: &ImageZoom,
) -> El {
    if image.error().is_some() {
        return states::failure(app, key, t(app, "Unable to load image.", &[]), true);
    }
    if zoom.gliding()
        && let Some(handle) = &app.handle
    {
        let of = key.clone();
        handle.update(move |app: &mut App, tx| {
            if let Some(zoom) = zoom_mut(app, &of) {
                zoom.poll(tx.clock(), tx);
            }
        });
    }
    let c = &app.colors;
    let size =
        image.intrinsic_size().or_else(|| image.size().map(|size| size.map(|side| side as f32)));
    let label = match size {
        Some([width, height]) => {
            let format = tr(app);
            format!("{} × {}", format.count(width as i64), format.count(height as i64))
        }
        None => t(app, "Loading image…", &[]),
    };
    // Built before the toolbar, since laying it out is what gives the zoom its level.
    let pane = size.filter(|_| image.is_ready()).map(|size| {
        let picture = el().w_full().h_full().pixels_fit(image.pixels(), SurfaceFit::Fit);
        let of = key.clone();
        let pane = Preview::pane(move |app: &mut App| lens(app, &of), size, picture)
            .key(format!("{}:image", key.id()))
            .padding(16.0)
            .radius(0.0)
            .backdrop_fill(c.canvas)
            .label(name.to_owned())
            .build_auto(zoom, &app.kit, cx.is_reduced_motion());
        el().w_full().grow(1.0).min_h(0.0).child(pane.w_full().h_full())
    });
    let button = |id, mark, label, on: bool, act: fn(&mut ImageZoom, &mut rune::Tx)| {
        let of = key.clone();
        tool(id, mark, t(app, label, &[])).disabled(!on).on_press(move |app, tx| {
            if let Some(zoom) = zoom_mut(app, &of) {
                act(zoom, tx);
            }
        })
    };
    let ready = pane.is_some() && zoom.measured_size().is_some();
    let out = button("out", Icon::Minus, "Zoom out", ready && zoom.can_zoom_out(), |zoom, tx| {
        zoom.zoom_out(tx);
    });
    let closer = button("in", Icon::Plus, "Zoom in", ready && zoom.can_zoom_in(), |zoom, tx| {
        zoom.zoom_in(tx);
    });
    let fit = button("fit", Icon::Scan, "Fit image", ready, |zoom, tx| zoom.fit(tx));
    let actual = button("actual", Icon::Maximize, "Actual image size", ready, |zoom, tx| {
        zoom.actual_size(tx);
    });
    let level = text(if ready { percent(zoom) } else { String::new() })
        .font(font::SMALL)
        .color(c.text_muted)
        .align(Align::Center);
    let tools = row()
        .gap(2.0)
        .items_center()
        .child(out.build(app))
        .child(level.min_w(40.0))
        .child(closer.build(app))
        .child(fit.pressed(!zoom.zoomed()).build(app))
        .child(actual.build(app));
    let label = text(label).font(font::SMALL).color(c.text_muted);
    let bar = row().w_full().h(39.0).px(12.0).items_center();
    let bar = bar.child(label).child(el().grow(1.0)).child(tools);
    let line = el().w_full().h(1.0).fill(c.hairline);
    let page = col().w_full().grow(1.0).min_h(0.0).child(bar).child(line);
    page.child(pane.unwrap_or_else(|| states::loading(app)))
}

/// A gesture can outlive its image by a moment, and then moves a spare zoom nobody sees.
fn lens<'a>(app: &'a mut App, key: &FileKey) -> &'a mut ImageZoom {
    if zoom_mut(app, key).is_none() {
        return &mut app.get_mut::<Files>().spare_zoom;
    }
    zoom_mut(app, key).expect("found just above")
}

const SAMPLE: &str = "The quick brown fox jumps over the lazy dog.";
const LETTERS: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ\nabcdefghijklmnopqrstuvwxyz\n0123456789 !?&@#%(){}[]";

pub fn typeface(app: &App, key: &FileKey, families: &[String]) -> El {
    let c = &app.colors;
    let Some(family) = families.first() else {
        let error = t(app, "The font is damaged or unsupported.", &[]);
        let message = t!(app, "{error} Save it to open in another app.", error = error);
        return states::failure(app, key, message, false);
    };
    let set = |sample: String, size: f32| {
        let all = 0..sample.len();
        let style = rune::TextStyle::new(size, 400.0).lh((size * 1.4).round());
        text(sample).font(style).color(c.text).span_family(all, family.as_str()).wrap()
    };
    let sizes = [12.0, 16.0, 24.0, 40.0, 64.0].map(|size: f32| {
        let label = text(format!("{size} px")).font(font::MONO).color(c.text_muted);
        col().w_full().gap(8.0).child(label).child(set(t(app, SAMPLE, &[]), size))
    });
    let page = col()
        .w_full()
        .gap(24.0)
        .padding(32.0)
        .child(set(t(app, "Font preview", &[]), 40.0))
        .child(set(LETTERS.to_owned(), 24.0))
        .children(sizes);
    let scroll = el().key(format!("{}:font", key.id())).w_full().grow(1.0).min_h(0.0);
    scroll.scroll(ScrollSpec::default()).child(page)
}
