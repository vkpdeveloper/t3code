//! Looking inside an archive.

use rune::{Cx, El, GrowthSpec, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{CodeEditor, ImageZoom};
use t3_core::App;
use t3_prefs::{now_ms, t, tr};
use t3_settings_appearance::library::syntax_theme;
use t3_ui::{Button, ButtonSize, FieldSize, Icon, file_icon, folder_icon, font, input};

use crate::archive::{Error, Row};
use crate::asset;
use crate::header::tool;
use crate::kind::Kind;
use crate::load::images;
use crate::state::{ArchiveView, FileKey, Files, Member, MemberContent};
use crate::text::{self as contents};
use crate::{editor, picture, states};

const ROW: f32 = 34.0;
/// Longer texts inside an archive show their start.
const SHOWN: usize = 1024 * 1024;

/// What a member turned out to be, worked out away from the UI thread.
enum Opened {
    Text(String, bool),
    Image(Vec<u8>),
    Failed(Error),
}

fn open(app: &mut App, key: &FileKey, entry: usize) {
    let Some(view) = app.get_mut::<Files>().archive_mut(key) else { return };
    let archive = view.archive.clone();
    let Some(path) = archive.entries.get(entry).map(|entry| entry.path.clone()) else { return };
    let password = view.unlocked.clone();
    view.member = Some(Member { entry, path: path.clone(), content: MemberContent::Loading });
    let is_image = Kind::of(&path) == Kind::Image;
    let work = move || match archive.read(entry, password.as_deref()) {
        Err(error) => Opened::Failed(error),
        Ok(bytes) if is_image => Opened::Image(bytes),
        Ok(bytes) => match contents::decode(&bytes) {
            Ok(mut whole) => {
                let cut = whole.len() > SHOWN;
                if cut {
                    whole.truncate(whole.floor_char_boundary(SHOWN));
                }
                Opened::Text(contents::uniform(&whole), cut)
            }
            Err(_) => Opened::Failed(Error::Message(
                "Only UTF-8 text and images can be opened inside an archive.",
            )),
        },
    };
    let key = key.clone();
    asset::run(app, work, move |app, tx, opened| {
        let content = match opened {
            Opened::Text(text, truncated) => {
                MemberContent::Text { edit: TextEdit::new(text), truncated }
            }
            Opened::Image(bytes) => {
                let image = images(app).load(std::sync::Arc::<[u8]>::from(bytes));
                MemberContent::Image { image, zoom: ImageZoom::new() }
            }
            Opened::Failed(Error::Password(wrong)) => {
                tx.focus_when_shown(password_key(&key), false);
                MemberContent::Password(wrong)
            }
            Opened::Failed(Error::Message(message)) => MemberContent::Failed(t(app, message, &[])),
        };
        let Some(view) = app.get_mut::<Files>().archive_mut(&key) else { return };
        // The person may have gone back, or on to another one, meanwhile.
        if let Some(member) = view.member.as_mut().filter(|member| member.entry == entry) {
            member.content = content;
        }
    });
}

fn password_key(key: &FileKey) -> String {
    format!("{}:password", key.id())
}

fn unlock(app: &mut App, key: &FileKey) {
    let Some(view) = app.get_mut::<Files>().archive_mut(key) else { return };
    let Some(entry) = view.member.as_ref().map(|member| member.entry) else { return };
    if view.password.text.is_empty() {
        return;
    }
    view.unlocked = Some(view.password.text.clone());
    open(app, key, entry);
}

fn go(view: &mut ArchiveView, folder: String) {
    view.rows = view.archive.rows(&folder);
    view.folder = folder;
}

fn back(app: &mut App, key: &FileKey) {
    let Some(view) = app.get_mut::<Files>().archive_mut(key) else { return };
    if view.member.take().is_none() {
        let folder = view.folder.trim_end_matches('/');
        let parent = folder.rfind('/').map_or("", |at| &folder[..=at]).to_owned();
        go(view, parent);
    }
}

pub fn view(app: &App, cx: &mut Cx<App>, key: &FileKey, view: &ArchiveView) -> El {
    let c = &app.colors;
    let label = if view.member.is_some() { "Back to archive" } else { "Parent folder" };
    let of = key.clone();
    let back = tool("back", Icon::ChevronLeft, t(app, label, &[]))
        .disabled(view.member.is_none() && view.folder.is_empty())
        .on_press(move |app, _| back(app, &of));
    let heading = match &view.member {
        Some(member) => member.path.clone(),
        None if view.folder.is_empty() => t(app, "Archive contents", &[]),
        None => view.folder.clone(),
    };
    let count = view.archive.entries.len() as i64;
    let entries = t!(
        app,
        "{count, plural, one {{formatted} entry} other {{formatted} entries}}",
        count = count,
        formatted = tr(app).count(count)
    );
    let size = format!("{entries} · {}", tr(app).bytes(view.bytes));
    let bar = row()
        .w_full()
        .h(39.0)
        .gap(8.0)
        .px(12.0)
        .items_center()
        .child(back.build(app))
        .child(text(heading).font(font::SMALL).color(c.text).truncate().grow(1.0).shrink())
        .child(text(size).font(font::SMALL).color(c.text_muted));
    let line = el().w_full().h(1.0).fill(c.hairline);
    let page = col().w_full().grow(1.0).min_h(0.0).child(bar).child(line);
    match &view.member {
        None => page.children(listing(app, key, view)),
        Some(member) => page.child(inside(app, cx, key, view, member)),
    }
}

fn cells(name: El, size: El, modified: El) -> El {
    row()
        .w_full()
        .items_center()
        .child(row().grow(1.0).shrink().gap(8.0).px(12.0).items_center().child(name))
        .child(row().w(88.0).px(12.0).justify_end().child(size))
        .child(row().w(116.0).px(12.0).justify_end().child(modified))
}

fn listing(app: &App, key: &FileKey, view: &ArchiveView) -> Vec<El> {
    let c = &app.colors;
    let title = |label| text(t(app, label, &[])).font(font::SMALL).color(c.text_muted);
    let head = cells(title("Name"), title("Size"), title("Modified")).h(30.0);
    if view.rows.is_empty() {
        let empty = title("This folder is empty.");
        return vec![head, el().padding(24.0).child(empty)];
    }
    let of = key.clone();
    let names: std::rc::Rc<[Row]> = view.rows.clone().into();
    let rows = names.clone();
    let list = col()
        .role("list")
        .label(t(app, "Archive entries", &[]))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            ROW,
            move |_: &App, at| names[at].name.clone().into(),
            move |app: &App, at| entry(app, &of, &rows[at]),
        );
    let scroll = el().key(format!("{}:in:{}", key.id(), view.folder)).w_full().grow(1.0);
    vec![head, scroll.min_h(0.0).scroll(ScrollSpec::default()).child(list)]
}

fn entry(app: &App, key: &FileKey, item: &Row) -> El {
    let c = &app.colors;
    let quiet = |label: String| text(label).font(font::SMALL).color(c.text_muted);
    let size = if item.directory { "-".to_owned() } else { tr(app).bytes(item.size) };
    let modified = item.modified.map(|at| tr(app).short_date(at, now_ms()));
    let lead = if item.directory { folder_icon(app, 16.0) } else { file_icon(&item.name, 16.0) };
    let name = text(item.name.clone()).font(font::SMALL).color(c.text).truncate().shrink();
    let name = row().gap(8.0).items_center().shrink().child(lead).child(name);
    let (of, folder, name_of, at) = (key.clone(), item.directory, item.name.clone(), item.entry);
    cells(name, quiet(size), quiet(modified.unwrap_or_else(|| "-".to_owned())))
        .h(ROW)
        .role("button")
        .label(item.name.clone())
        .focusable(true)
        .press_on_return()
        .hover_fill(c.row_hover)
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, _: &mut Tx| {
            if !folder {
                return open(app, &of, at);
            }
            if let Some(view) = app.get_mut::<Files>().archive_mut(&of) {
                let inner = format!("{}{name_of}/", view.folder);
                go(view, inner);
            }
        })
}

fn inside(app: &App, cx: &mut Cx<App>, key: &FileKey, view: &ArchiveView, member: &Member) -> El {
    match &member.content {
        MemberContent::Loading => states::loading(app),
        MemberContent::Failed(message) => states::failure(app, key, message.clone(), false),
        MemberContent::Password(wrong) => password(app, key, view, *wrong),
        MemberContent::Image { image, zoom } => {
            picture::image(app, cx, key, crate::kind::file_name(&member.path), image, zoom)
        }
        MemberContent::Text { edit, truncated } => {
            let of = key.clone();
            let mut code = CodeEditor::new(edit)
                .key(format!("{}:member", key.id()))
                .label(member.path.clone())
                .language_opt(rune_kit::syntax::lang_for_path(&member.path).map(str::to_owned))
                .style(editor::CODE)
                .line_numbers(true)
                .plain()
                .padding(12.0, 8.0)
                .scroll_bar(true)
                .highlight_active_line(false)
                .selection_color(app.colors.selection)
                .syntax_theme(syntax_theme(app))
                .read_only(true)
                .on_edit_opt(move |app: &mut App| {
                    let view = app.get_mut::<Files>().archive_mut(&of)?;
                    match &mut view.member.as_mut()?.content {
                        MemberContent::Text { edit, .. } => Some(edit),
                        _ => None,
                    }
                });
            let body = format!("{}:member-body", key.id());
            if let Some([.., width, height]) = cx.layout(&body) {
                code = code.width(Some(width)).height(height);
            }
            let limit = truncated
                .then(|| states::notice(app, t(app, "Preview limited to the first 1 MB.", &[])));
            let body = el().key(body).w_full().grow(1.0).min_h(0.0).child(code.build(&app.kit));
            col().w_full().grow(1.0).min_h(0.0).children(limit).child(body)
        }
    }
}

fn password(app: &App, key: &FileKey, view: &ArchiveView, wrong: bool) -> El {
    let (lens, enter, press) = (key.clone(), key.clone(), key.clone());
    let message =
        if wrong { "Incorrect password. Try again." } else { "This file requires a password." };
    let message = text(t(app, message, &[])).font(font::BODY).color(app.colors.text);
    let field = input(&view.password, t(app, "File password", &[]), FieldSize::Md)
        .secure()
        .on_edit_opt(move |app: &mut App| {
            Some(&mut app.get_mut::<Files>().archive_mut(&lens)?.password)
        })
        .on_key_preview(move |app: &mut App, event: &KeyEvent, _: &mut Tx| {
            let enters = event.key == Key::Enter;
            if enters {
                unlock(app, &enter);
            }
            enters
        })
        .build(&app.kit)
        .key(password_key(key));
    let unlock = Button::new(t(app, "Unlock", &[]))
        .key("unlock")
        .size(ButtonSize::Md)
        .disabled(view.password.text.is_empty())
        .on_press(move |app, _| unlock(app, &press));
    let form = row().w_full().max_w(320.0).gap(8.0).items_center();
    let form = form.child(el().grow(1.0).shrink().child(field)).child(unlock.build(app));
    col()
        .w_full()
        .grow(1.0)
        .gap(12.0)
        .padding(16.0)
        .items_center()
        .justify_center()
        .child(message.role(if wrong { "alert" } else { "status" }))
        .child(form)
}
