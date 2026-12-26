//! The frames around code, diffs and diagrams: what they are, and what can be done with them.

use std::rc::Rc;

use rune::{El, Tx, col, el, row, text};
use rune_kit::markdown::{CodeFrame, DiagramFrame, DiffFrame};
use t3_core::App;
use t3_core::motion::swap;
use t3_core::theme::Colors;
use t3_ui::{Icon, font, motion};

use crate::open::enlarge_diagram;
use crate::picture::{self, Shot};
use crate::state::{Block, Mark, choose, copied};
use crate::style::{CODE_FONT, CODE_PAD, RADIUS, code_fill};
use crate::view::Look;

pub const HEADER: f32 = 32.0;

pub fn code(look: &Look, piece: usize, title: Option<&str>, card: El, frame: &CodeFrame) -> El {
    let block = (piece, frame.index);
    let language = frame.language.filter(|language| !language.is_empty());
    let lead = lead(&look.colors, title, language);
    let wrapped = frame.wrapped;
    let words = &look.words;
    let label = if wrapped { &words.unwrap } else { &words.wrap };
    let wrap = tool(look, "wrap", Icon::WrapText, label, wrapped, move |app, key, _| {
        choose(app, key, |choices| {
            choices.wrap.insert(block, !wrapped);
        });
    });
    let source = frame.source.to_owned();
    let shot = Shot::Code {
        code: source.clone(),
        language: language.map(str::to_owned),
        title: title.map(str::to_owned),
    };
    let picture = take_picture(look, (Mark::CodePicture, block), shot);
    let tools = [wrap, picture, copy(look, (Mark::Code, block), source)];
    boxed(look, (Mark::Code, block), lead, tools, card)
}

pub fn diff(look: &Look, piece: usize, card: El, frame: &DiffFrame) -> El {
    let block = (piece, frame.index);
    let source = frame.source.to_owned();
    let lead = lead(&look.colors, None, Some("diff"));
    let shot = Shot::Code { code: source.clone(), language: Some("diff".to_owned()), title: None };
    let picture = take_picture(look, (Mark::DiffPicture, block), shot);
    let tools = [picture, copy(look, (Mark::Diff, block), source)];
    boxed(look, (Mark::Diff, block), lead, tools, card)
}

pub fn diagram(look: &Look, piece: usize, card: El, frame: &DiagramFrame) -> El {
    let block = (piece, frame.index);
    let shown = look.choices.source.contains(&block);
    let source: Rc<str> = frame.source.into();
    let label = if shown { &look.words.diagram } else { &look.words.code };
    let which = if shown { Icon::Workflow } else { Icon::Code };
    let flip = tool(look, "source", which, label, shown, move |app, key, _| {
        choose(app, key, |choices| {
            if !choices.source.remove(&block) {
                choices.source.insert(block);
            }
        });
    });
    let content = if shown {
        let words = text(frame.source.trim_end().to_owned()).font(CODE_FONT);
        let words = words.color(look.colors.text_prose).selectable(true).wrap();
        col().key("source").w_full().px(14.0).py(6.0).child(words)
    } else {
        let source = source.clone();
        col()
            .key("drawing")
            .w_full()
            .px(12.0)
            .pb(6.0)
            .role("button")
            .label(look.words.enlarge.clone())
            .cursor(rune::Cursor::ZoomIn)
            .on_press(move |app: &mut App, _: &mut Tx| enlarge_diagram(app, source.to_string()))
            .child(card)
    };
    let tools = [flip, copy(look, (Mark::Code, block), source.trim_end().to_owned())];
    boxed(look, (Mark::Code, block), lead(&look.colors, None, Some("mermaid")), tools, content)
}

/// The file a block names, else its language.
pub fn lead(c: &Colors, title: Option<&str>, language: Option<&str>) -> El {
    let (name, file) = match (title, language) {
        (Some(title), _) => (title, Some(title.to_owned())),
        (None, Some(language)) => (language, extension(language).map(|end| format!("a.{end}"))),
        (None, None) => ("text", None),
    };
    let label = text(name.to_owned()).font(font::SMALL).color(c.text_faint).max_lines(1);
    let mut lead = row().gap(7.0).items_center().grow(1.0).min_w(0.0);
    if let Some(file) = file {
        lead = lead.child(t3_ui::file_icon(&file, 14.0));
    }
    lead.child(label.shrink())
}

fn boxed<const N: usize>(
    look: &Look,
    id: (Mark, Block),
    lead: El,
    tools: [El; N],
    content: El,
) -> El {
    let c = &look.colors;
    let (piece, index) = id.1;
    let group = format!("{}-frame-{:?}-{piece}-{index}", look.key, id.0);
    let open = !look.choices.folded.contains(&id);
    let (which, label) = if open {
        (Icon::ChevronsDownUp, &look.words.fold)
    } else {
        (Icon::ChevronsUpDown, &look.words.unfold)
    };
    let fold = tool(look, "fold", which, label, false, move |app, key, _| {
        choose(app, key, |choices| {
            if !choices.folded.remove(&id) {
                choices.folded.insert(id);
            }
        });
    });
    let tools = tools.into_iter().chain([fold]).fold(row().gap(2.0).items_center(), El::child);
    let header = row()
        .w_full()
        .h(HEADER)
        .pl(CODE_PAD)
        .pr(6.0)
        .pt(4.0)
        .gap(8.0)
        .items_center()
        .child(lead)
        .child(motion::reveal_on_hover(tools, group.clone()));
    col()
        .key(group)
        .w_full()
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .fill(code_fill(c))
        .hover_group()
        .child(header)
        .child(motion::expand("content", open, col().w_full().pb(8.0).child(content)))
}

fn copy(look: &Look, id: (Mark, Block), source: String) -> El {
    let done = look.choices.copied == Some(id);
    let (which, label) =
        if done { (Icon::Check, &look.words.copied) } else { (Icon::Copy, &look.words.copy) };
    tool(look, "copy", which, label, done, move |app, key, tx| {
        t3_ui::copy(tx, source.strip_suffix('\n').unwrap_or(&source));
        copied(app, key, id);
    })
}

fn take_picture(look: &Look, id: (Mark, Block), shot: Shot) -> El {
    let done = look.choices.copied == Some(id);
    let (which, label) =
        if done { (Icon::Check, &look.words.copied) } else { (Icon::Image, &look.words.picture) };
    tool(look, "picture", which, label, done, move |app, key, tx| {
        picture::copy(app, tx, key, id, shot.clone());
    })
}

/// A small icon button. The shared one needs the whole app, which cached frames cannot hold.
pub fn tool(
    look: &Look,
    id: &str,
    which: Icon,
    label: &str,
    on: bool,
    press: impl Fn(&mut App, &str, &mut Tx) + 'static,
) -> El {
    let c = &look.colors;
    let key = look.key.clone();
    let ink = if on { c.text } else { c.text_muted };
    let glyph = t3_ui::icon(which, 13.0).color(ink).group_color(c.text).key(format!("{which:?}"));
    row()
        .key(id)
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .hover_group()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .focusable(true)
        .press_on_return()
        .hover_fill(c.row_highlight)
        .press_scale(0.97)
        .focus_ring(1.5, -1.5, c.focus)
        .child(el().child(glyph.transition(swap())))
        .on_press(move |app: &mut App, tx: &mut Tx| press(app, &key, tx))
}

/// The ending of a language's files, for its icon.
fn extension(language: &str) -> Option<String> {
    let language = language.to_ascii_lowercase();
    let ending = match &*language {
        "text" | "txt" | "plain" | "plaintext" => return None,
        "javascript" => "js",
        "typescript" => "ts",
        "python" => "py",
        "rust" => "rs",
        "ruby" => "rb",
        "bash" | "shell" | "zsh" | "console" | "shellscript" => "sh",
        "markdown" => "md",
        "golang" => "go",
        "kotlin" => "kt",
        "csharp" | "c#" => "cs",
        "c++" => "cpp",
        "yaml" => "yml",
        "powershell" => "ps1",
        "elixir" => "ex",
        "haskell" => "hs",
        "jsonc" | "json5" => "json",
        "patch" => "diff",
        "mermaid" => "mmd",
        _ => return Some(language),
    };
    Some(ending.to_owned())
}
