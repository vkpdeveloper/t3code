//! The code editor: colours, line numbers, wrapping, find marks, and lines brought into view.

use rune::{Cx, El, Key, KeyEvent, LineFill, TextStyle, Tx, el};
use rune_kit::{CodeEditor, GutterEvent, GutterPhase};
use t3_core::App;
use t3_prefs::{client, t};
use t3_settings_appearance::library::syntax_theme;

use crate::state::{Content, FileKey, Files, OpenFile, TextFile};
use crate::{find, large, selection, text, write};

pub const CODE: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0).mono();

pub fn editor_key(key: &FileKey) -> String {
    format!("{}:editor", key.id())
}

/// Where Rune puts the editor's own scroller: inside the one that holds its scroll bar.
fn scroll_key(key: &FileKey) -> String {
    format!("{}/scroll-scroll-area/scroll", editor_key(key))
}

pub fn wraps(app: &App, file: &OpenFile) -> bool {
    file.wrap.unwrap_or(client::settings(app).word_wrap)
}

/// The name syntax colouring and the agent know this file's language by.
pub fn language(key: &FileKey) -> Option<&'static str> {
    rune_kit::syntax::lang_for_path(&key.path)
}

pub fn can_edit(app: &App, key: &FileKey, text: &TextFile) -> bool {
    !text.read_only && app.get::<Files>().can_write(key)
}

pub fn view(app: &App, cx: &mut Cx<App>, key: &FileKey, file: &OpenFile, text: &TextFile) -> El {
    let c = &app.colors;
    let mut editor = CodeEditor::new(&text.edit)
        .key(editor_key(key))
        .label(t(app, "File contents", &[]))
        .language_opt(language(key).map(str::to_owned))
        .style(CODE)
        .line_numbers(true)
        .wrap_anywhere(wraps(app, file))
        .plain()
        .padding(12.0, 8.0)
        .scroll_bar(true)
        .highlight_active_line(false)
        .spellcheck(false)
        .selection_color(c.selection)
        .syntax_theme(syntax_theme(app))
        .read_only(!can_edit(app, key, text))
        .layout_handle(&text.layout)
        .text_highlights(
            app.get::<Files>()
                .find
                .near(key)
                .into_iter()
                .map(|(range, active)| find::highlight(app, range, active)),
        );
    if let Some(size) = cx.layout(&body_key(key)) {
        editor = editor.width(Some(size[2])).height(size[3]);
    }
    let marked = file.marked.map(|line| (line, line));
    let marked = marked.or(text.commenting.as_ref().map(|it| it.lines));
    if let Some((start, end)) = marked {
        let bytes = text::line_bytes(&text.edit.text, start, end);
        let fill = LineFill::new(bytes.start, bytes.end).bg(c.row_selected).radius(0.0);
        editor = editor.line_fill(fill).line_fills_include_gutter(true);
    }
    let editor = wire(editor, key).build(&app.kit);
    let of = key.clone();
    el().key(body_key(key))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_wheel(move |app: &mut App, _, _| {
            selection::scrolled(app, &of);
            false
        })
        .child(editor)
        .children(find::bar(app, key))
        .children(selection::overlay(app, cx, key, text))
}

/// The box the editor fills.
pub fn body_key(key: &FileKey) -> String {
    format!("{}:body", key.id())
}

fn wire(editor: CodeEditor, key: &FileKey) -> CodeEditor {
    let lens = key.clone();
    let changed = key.clone();
    let selected = key.clone();
    let keys = key.clone();
    let left = key.clone();
    let gutter = key.clone();
    editor
        .on_edit_opt(move |app: &mut App| {
            app.get_mut::<Files>().text_mut(&lens).map(|text| &mut text.edit)
        })
        .on_change(move |app: &mut App, tx| write::edited(app, tx, &changed))
        .on_input_selection(move |app: &mut App, _| selection::changed(app, &selected))
        .on_key(move |app: &mut App, event, tx| on_key(app, tx, &keys, event))
        .on_blur(move |app: &mut App, _| write::flush(app, &left))
        .on_gutter_press(move |app: &mut App, event: GutterEvent, tx| {
            match event.phase {
                GutterPhase::Down | GutterPhase::Move => {
                    selection::select_lines(app, &gutter, event.anchor_line, event.line);
                }
                GutterPhase::Up => selection::comment(app, tx, &gutter),
                GutterPhase::Cancel => {
                    selection::dismiss(app, tx, &gutter);
                }
            }
            true
        })
}

/// Keys shared by the editor and the views without one.
pub fn on_key(app: &mut App, tx: &mut Tx, key: &FileKey, event: &KeyEvent) -> bool {
    match &event.key {
        Key::Command('f') if !event.mods.shift && !event.mods.alt => find::open(app, tx, key),
        // Saving is automatic; the shortcut only skips the wait.
        Key::Command('s') if !event.mods.shift && !event.mods.alt => write::flush(app, key),
        Key::Escape => return selection::dismiss(app, tx, key),
        _ => return false,
    }
    true
}

/// Scrolls so that the text at `byte` sits in the middle.
pub fn center(tx: &mut Tx, key: &FileKey, byte: usize) {
    let (scroll, key) = (scroll_key(key), key.clone());
    tx.read_layout(scroll.clone(), move |app: &mut App, rect: Option<[f32; 4]>, tx: &mut Tx| {
        let Some([.., height]) = rect else { return };
        let Some(text) = app.get::<Files>().text(&key) else { return };
        if let Some(y) = text.layout.y_for_byte(byte) {
            tx.scroll_to_instant(scroll, 0.0, (y - height / 2.0).max(0.0));
        }
    });
}

/// Brings the asked-for line into view once the text has been laid out.
pub fn settle_reveal(app: &App, cx: &mut Cx<App>, key: &FileKey, file: &OpenFile) {
    if file.reveal.is_none() || file.loading {
        return;
    }
    let scroll = match &file.content {
        Content::Text(_) => Some(scroll_key(key)),
        Content::Large(_) => Some(large::scroll_key(key)),
        _ => None,
    };
    if scroll.is_some_and(|scroll| cx.layout(&scroll).is_none()) {
        return;
    }
    let Some(handle) = &app.handle else { return };
    let key = key.clone();
    handle.update(move |app: &mut App, tx: &mut Tx| {
        let Some(file) = app.get_mut::<Files>().file_mut(&key) else { return };
        let Some(line) = file.reveal else { return };
        match &mut file.content {
            Content::Text(text) => {
                // The next frame asks again.
                if text.layout.snapshot().is_none() || !text.layout.is_wrap_settled() {
                    return;
                }
                let last = text.edit.text.bytes().filter(|byte| *byte == b'\n').count() as u32 + 1;
                let line = line.clamp(1, last);
                let start = text::line_bytes(&text.edit.text, line, line).start;
                text.edit.set_caret(start);
                (file.reveal, file.marked) = (None, Some(line));
                center(tx, &key, start);
            }
            Content::Large(text) => {
                let line = line.clamp(1, text.lines() as u32);
                (file.reveal, file.marked) = (None, Some(line));
                large::center(tx, &key, line as usize - 1);
            }
            _ => file.reveal = None,
        }
    });
}
