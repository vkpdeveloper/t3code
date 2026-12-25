//! A small diff that reads as part of a conversation: no toolbar, no state of its own.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use rune::{Color, El, Span, TextHighlight, TextStyle, col, rich, row, text};
use rune_kit::diff::{FileDiff, Hunk, Line, LineKind};
use rune_kit::syntax::{Highlighter, SyntaxTheme, lang_for_path};
use t3_core::App;
use t3_prefs::client;
use t3_settings_appearance::library::syntax_theme;
use t3_ui::font;

use crate::look::{self, ChangeColors};

/// A parsed patch, ready to draw with [`inline`]. Cheap to clone. Parsing takes time in
/// proportion to the patch, so keep one per tool call and do not parse in a view.
#[derive(Clone)]
pub struct InlineDiff {
    files: Arc<[FileDiff]>,
    id: u64,
    added: usize,
    removed: usize,
}

impl InlineDiff {
    pub fn parse(patch: &str) -> InlineDiff {
        InlineDiff::new(rune_kit::diff::parse(patch))
    }

    /// An edit known only as the text before and after it, as most edit tools report it.
    pub fn between(path: &str, old: &str, new: &str) -> InlineDiff {
        InlineDiff::new(vec![FileDiff::from_texts(path, old, new)])
    }

    pub fn new(files: Vec<FileDiff>) -> InlineDiff {
        let mut hash = DefaultHasher::new();
        for file in &files {
            file.path().hash(&mut hash);
            for line in file.hunks.iter().flat_map(|hunk| &hunk.lines) {
                (line.old, line.new, &line.text).hash(&mut hash);
            }
        }
        InlineDiff {
            added: files.iter().map(FileDiff::additions).sum(),
            removed: files.iter().map(FileDiff::deletions).sum(),
            id: hash.finish(),
            files: files.into(),
        }
    }

    pub fn files(&self) -> &[FileDiff] {
        &self.files
    }

    pub fn additions(&self) -> usize {
        self.added
    }

    pub fn deletions(&self) -> usize {
        self.removed
    }

    /// Lines a full drawing takes, changed and unchanged.
    pub fn line_count(&self) -> usize {
        self.files.iter().flat_map(|file| &file.hunks).map(|hunk| hunk.lines.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

struct Paints {
    hues: ChangeColors,
    added: [Color; 3],
    removed: [Color; 3],
    font: TextStyle,
    text: Color,
    faint: Color,
    strong: Color,
    folder: Color,
    gap: Color,
    syntax: SyntaxTheme,
    wrap: bool,
    gutter: f32,
}

/// Draws at most `limit` lines of `diff` and says how many it left out. File names show when
/// there is more than one file. It takes its container's width and its own height.
pub fn inline(app: &App, key: impl Into<String>, diff: &InlineDiff, limit: usize) -> El {
    let key = key.into();
    let wrap = client::settings(app).word_wrap;
    let hues = look::change_colors(app);
    let font = look::code_font(app);
    let left_out = diff.line_count().saturating_sub(limit);
    let more = (left_out > 0).then(|| match left_out {
        1 => t3_prefs::t(app, "{count} more line", &[("count", 1.into())]),
        n => t3_prefs::t(app, "{count} more lines", &[("count", n.into())]),
    });
    let last = diff.files.iter().flat_map(|f| f.hunks.last()).map(last_number).max().unwrap_or(1);
    let mut lines = diff.files.iter().flat_map(|file| &file.hunks).flat_map(|hunk| &hunk.lines);
    let numbered = lines.any(|line| line.new.or(line.old).is_some());
    let digits = last.max(1).ilog10() as f32 + 1.0;
    let ground = app.colors.canvas;
    let paints = Paints {
        hues,
        added: look::tints(app, hues.added, ground),
        removed: look::tints(app, hues.removed, ground),
        font,
        text: app.colors.text_prose,
        faint: app.colors.text_faint,
        strong: app.colors.text,
        folder: app.colors.text_muted,
        gap: app.colors.surface,
        syntax: syntax_theme(app),
        wrap,
        gutter: if numbered { digits * font.size * 0.62 + 20.0 } else { 12.0 },
    };
    let look = (hues, font.size.to_bits(), app.colors.is_dark());
    let version = (diff.id, limit, wrap, look, more.clone());
    let files = diff.files.clone();
    rune::memo(format!("{key}-lines"), version, move || {
        let body = draw(&files, limit, &paints);
        let body = match more {
            Some(label) => body.child(
                row().px(12.0).py(4.0).child(text(label).font(font::SMALL).color(paints.faint)),
            ),
            None => body,
        };
        if wrap { body.w_full() } else { row().key(key).w_full().scroll_x().child(body.grow(1.0)) }
    })
}

fn last_number(hunk: &Hunk) -> u32 {
    (hunk.old_start + hunk.old_count).max(hunk.new_start + hunk.new_count)
}

fn draw(files: &[FileDiff], limit: usize, p: &Paints) -> El {
    let mut body = col();
    let mut left = limit;
    for file in files {
        if left == 0 {
            break;
        }
        if files.len() > 1 {
            body = body.child(file_name(file, p));
        }
        let lang = lang_for_path(file.path());
        for (index, hunk) in file.hunks.iter().enumerate() {
            if left == 0 {
                break;
            }
            if index > 0 {
                body = body.child(row().w_full().h(6.0).fill(p.gap));
            }
            let shown = &hunk.lines[..hunk.lines.len().min(left)];
            left -= shown.len();
            for (line, spans) in shown.iter().zip(line_spans(shown, lang, p)) {
                body = body.child(line_row(line, spans, p));
            }
        }
    }
    body
}

fn file_name(file: &FileDiff, p: &Paints) -> El {
    let path = file.path();
    let split = path.rfind('/').map_or(0, |at| at + 1);
    let spans =
        vec![Span::new(0, split).color(p.folder), Span::new(split, path.len()).color(p.strong)];
    row()
        .w_full()
        .px(12.0)
        .py(5.0)
        .fill(p.gap)
        .child(rich(path.to_owned(), spans).font(font::SMALL))
}

/// Colours a hunk one side at a time, so a string or comment that spans lines keeps its colour.
fn line_spans(lines: &[Line], lang: Option<&str>, p: &Paints) -> Vec<Vec<Span>> {
    let mut out = vec![Vec::new(); lines.len()];
    let Some(lang) = lang else { return out };
    let highlighter = Highlighter::builtin();
    for skipped in [LineKind::Removed, LineKind::Added] {
        let mut code = String::new();
        let mut starts = Vec::new();
        for (index, line) in lines.iter().enumerate().filter(|(_, line)| line.kind != skipped) {
            starts.push((code.len(), index));
            code.push_str(&line.text);
            code.push('\n');
        }
        for (range, paint) in highlighter.highlight(Some(lang), &code).iter() {
            let mut at =
                starts.partition_point(|(start, _)| *start <= range.start).saturating_sub(1);
            while let Some(&(start, index)) = starts.get(at).filter(|(start, _)| *start < range.end)
            {
                let line = &lines[index];
                // Context lines are on both sides and take their colours from the new one.
                if !(skipped == LineKind::Added && line.kind == LineKind::Context)
                    && let Some(part) = overlap(range, start, line.text.len())
                {
                    out[index].push(Span::new(part.start, part.end).color(p.syntax.paint(*paint)));
                }
                at += 1;
            }
        }
    }
    out
}

/// The part of `range` inside a line of `len` bytes that begins at `start`, from the line's start.
fn overlap(range: &Range<usize>, start: usize, len: usize) -> Option<Range<usize>> {
    let from = range.start.max(start) - start;
    let to = range.end.min(start + len).saturating_sub(start);
    (from < to).then_some(from..to)
}

fn line_row(line: &Line, spans: Vec<Span>, p: &Paints) -> El {
    let tint = match line.kind {
        LineKind::Added => Some((p.hues.added, p.added)),
        LineKind::Removed => Some((p.hues.removed, p.removed)),
        _ => None,
    };
    let number = line.new.or(line.old).map_or_else(String::new, |n| n.to_string());
    let code = rich(line.text.clone(), spans).font(p.font).color(p.text).selectable(true);
    let code = match tint {
        Some((_, [.., word])) => code.text_highlights(
            line.changes
                .iter()
                .map(|change| TextHighlight::new(change.clone(), word).pad(0.0).radius(3.0)),
        ),
        None => code,
    };
    let code =
        if p.wrap { code.wrap().wrap_anywhere().grow(1.0).shrink().min_w(0.0) } else { code };
    let number = row().w(p.gutter).pr(10.0).justify_end().child(
        text(number).font(p.font).color(tint.map_or(p.faint, |(hue, _)| hue)).selectable(false),
    );
    let line = row().w_full().pr(12.0).child(number).child(code);
    match tint {
        Some((_, [behind, ..])) => line.fill(behind),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_across_lines_is_cut_at_each_line() {
        // "ab\ncdef\n": the second line begins at byte 3.
        assert_eq!(overlap(&(1..6), 0, 2), Some(1..2));
        assert_eq!(overlap(&(1..6), 3, 4), Some(0..3));
        assert_eq!(overlap(&(1..3), 3, 4), None);
    }
}
