//! What the bot made, as it lies in its folder.

use rune::{El, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{Arg, t, tr};
use t3_timeline_user::{Media, Source};
use t3_ui::{ButtonKind, Icon, font, icon};

use super::{Part, details, listed, opens, row_actions, row_button, small};
use crate::data::{BotRef, thread_of};
use crate::model::{Bot, FileEntry};
use crate::{events, files};

const IMAGES: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "avif", "svg"];

pub fn view(app: &App, at: &BotRef, bot: &Bot) -> El {
    listed(app, Part::Files, &details(app).files, |list| {
        if list.entries.is_empty() {
            return small(app, t(app, "Nothing here yet. Files the bot makes show up here.", &[]));
        }
        let thread = thread_of(at, bot);
        let rows = list.entries.iter().map(|entry| file(app, &thread, entry));
        let more = list.truncated.then(|| small(app, t(app, "More files are in the folder.", &[])));
        col().w_full().children(rows).children(more)
    })
}

fn file(app: &App, thread: &ThreadRef, entry: &FileEntry) -> El {
    let c = &app.colors;
    let depth = entry.path.matches('/').count() as f32;
    let name = entry.path.rsplit('/').next().unwrap_or(&entry.path).to_owned();
    let line = row()
        .key(format!("file-{}", entry.path))
        .w_full()
        .h(28.0)
        .hover_group()
        .gap(6.0)
        .items_center()
        .pl(depth * 12.0);
    if &*entry.kind == "directory" {
        return line
            .child(icon(Icon::Folder, 14.0).color(c.text_muted))
            .child(text(name).font(font::SMALL).color(c.text_muted).truncate());
    }
    let source = Source::media_file(thread, &entry.absolute_path);
    let ending = name.rsplit('.').next().unwrap_or("").to_lowercase();
    let is_image = IMAGES.contains(&&*ending);
    let mark = if is_image {
        let media = Media::image(entry.path.clone(), source.clone(), name.clone());
        t3_timeline_user::thumbnail(app, &media, [24.0, 24.0], 4.0)
    } else {
        icon(Icon::File, 14.0).color(c.text_muted)
    };
    let (shown, path, kept) = (thread.clone(), entry.absolute_path.clone(), name.clone());
    let media = is_image.then(|| Media::image(entry.path.clone(), source.clone(), name.clone()));
    let label = t(app, "Download {name}", &[("name", Arg::from(&*name))]);
    let download = row_button("download", Icon::Download, label, ButtonKind::GhostMuted)
        .on_press(move |app: &mut App, tx: &mut Tx| files::save(app, tx, source.clone(), &kept));
    let when = entry.modified_at.map(|at| {
        let ago = tr(app).ago_short(at.0, t3_prefs::now_ms());
        text(ago).font(font::SMALL).color(c.text_muted)
    });
    line.child(mark)
        .child(opens(app, name, font::SMALL, c.text, move |app, tx| match &media {
            Some(media) => {
                let media = vec![media.clone()];
                t3_timeline_user::open_media(app, tx, media, 0, Some(shown.clone()));
            }
            None => events::open_file(app, tx, &shown, &path),
        }))
        .child(el().grow(1.0))
        .children(when)
        .child(row_actions(&format!("file-{}", entry.path), vec![download.build(app)]))
}
