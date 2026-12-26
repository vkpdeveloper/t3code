//! Context inside a message: mentions, skills, threads, terminal lines, review comments, elements
//! and annotations, each an icon and a name in the line of text.

use rune::{Color, Cursor, El, InlineAlign, InlineBox, ScrollSpec, TextStyle, Tx, col, row, text};
use serde_json::Value;
use t3_core::intent::{Navigate, OpenPanel, Panel};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{Arg, t};
use t3_store::{Store, saved_secrets};
use t3_ui::{Icon, Popover, file_icon, font, icon, open_link, pull_request_mark, toggle};

use crate::note::{Note, kind};
use crate::preview::open_file;
use crate::text::{FileKind, Reference, fenced, field, replace_references};
use crate::viewer::{Media, open_media, thumbnail};

/// The address a chip has inside the markdown, followed by its number.
pub(crate) const SCHEME: &str = "t3-chip:";
const WIDEST: f32 = 280.0;

#[derive(Clone)]
pub(crate) struct Chip {
    pub key: String,
    pub label: String,
    glyph: Glyph,
    help: Option<String>,
    press: Press,
}

#[derive(Clone)]
enum Glyph {
    Icon(Icon, Option<Color>),
    File(String),
}

#[derive(Clone)]
enum Press {
    Nothing,
    /// Opens the popover named like the chip.
    Details,
    File(String, Option<u32>),
    Attachment(t3_store::Attachment),
    Thread(ThreadRef),
    View(Vec<Media>, usize),
    PullRequest(String),
}

impl Chip {
    /// Its place in the line, and what goes there. Needs no app state, so markdown can draw it.
    pub fn draw(&self, thread: &ThreadRef, font: TextStyle, ink: Color) -> (InlineBox, El) {
        let font = TextStyle { weight: 500.0, ..font };
        let (words, height) = rune::text::measure(&self.label, &[], font, None);
        let width = (words.ceil() + 18.0).min(WIDEST);
        let glyph = match &self.glyph {
            Glyph::Icon(glyph, tint) => icon(*glyph, 14.0).color(tint.unwrap_or(ink.alpha(0.7))),
            Glyph::File(path) => file_icon(path, 14.0),
        };
        let label = text(self.label.clone()).font(font).color(ink).truncate().shrink();
        let mut chip = row().key(self.key.clone()).w(width).h(height).gap(4.0).items_center();
        if let Some(help) = &self.help {
            chip = chip.help(help.clone());
        }
        let chip = match &self.press {
            Press::Nothing => chip.child(glyph).child(label),
            press => {
                let (key, press, thread) = (self.key.clone(), press.clone(), thread.clone());
                chip.role("button")
                    .label(self.label.clone())
                    .radius(4.0)
                    .cursor(Cursor::Pointer)
                    .focusable(true)
                    .hover_group()
                    .on_press(move |app: &mut App, tx: &mut Tx| run(app, tx, &key, &thread, &press))
                    .child(glyph)
                    .child(label.group_color(ink.mix(Color::WHITE, 0.5)))
            }
        };
        (InlineBox::new(width, height).align(InlineAlign::TextCenter), chip)
    }
}

fn run(app: &mut App, tx: &mut Tx, key: &str, thread: &ThreadRef, press: &Press) {
    let mut panel = |panel| app.emit(tx, OpenPanel { thread: thread.clone(), panel });
    match press.clone() {
        Press::Nothing => {}
        Press::Details => toggle(app, tx, key),
        Press::File(path, line) => panel(Panel::File { path, line }),
        Press::PullRequest(url) => {
            panel(Panel::PullRequest { environment: thread.environment.clone(), url });
        }
        Press::Attachment(file) => open_file(app, tx, thread, &file),
        Press::Thread(target) => app.emit(tx, Navigate(Route::Thread(target))),
        Press::View(items, index) => open_media(app, tx, items, index, Some(thread.clone())),
    }
}

/// Opens a link in a message: a file in the panel, anything else outside the app.
pub(crate) fn follow(app: &mut App, tx: &mut Tx, thread: &ThreadRef, url: &str) {
    match crate::text::file_link(url) {
        Some((path, line)) => run(app, tx, "", thread, &Press::File(path, line)),
        None => open_link(app, tx, url),
    }
}

/// Lines the person quoted from a file without saying anything about them.
pub(crate) struct Quote {
    path: String,
    label: String,
    diff: String,
    first: u32,
    lines: Vec<String>,
}

/// The message as markdown with its chips as links to [`SCHEME`], the chips by number, and the
/// quotes to draw below it. Popovers that are open are drawn on the way.
pub(crate) fn prepare(note: &Note, gallery: &[Media]) -> (String, Vec<Chip>, Vec<Quote>) {
    let (mut chips, mut quotes) = (Vec::new(), Vec::new());
    let mut add = |mut chip: Chip| {
        chip.key = format!("{}-chip-{}", note.key, chips.len());
        let label = escaped(&chip.label);
        chips.push(chip);
        format!("[{label}]({SCHEME}{})", chips.len() - 1)
    };
    let mut records = Vec::new();
    let markdown = replace_references(&note.text, |reference| {
        let record = note.record(&reference.id);
        if let Some(quote) = record.and_then(quote) {
            quotes.push(quote);
            return String::new();
        }
        records.push(record);
        add(chip(note, reference, record, gallery))
    });
    let mut other = |found| {
        records.push(None);
        add(found)
    };
    let markdown = with_secrets(note.app, markdown, &mut other);
    let markdown = with_skills(note, markdown, other);
    for (chip, record) in chips.iter().zip(records) {
        if matches!(chip.press, Press::Details) {
            Popover::new(&chip.key).label(&chip.label).width(400.0).build_beside(
                note.app,
                &chip.key,
                || details(note, chip, record),
            );
        }
    }
    (markdown, chips, quotes)
}

fn escaped(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for letter in label.chars() {
        if letter.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}

/// Turns each key the person had stored into a chip with its name.
fn with_secrets(app: &App, markdown: String, mut add: impl FnMut(Chip) -> String) -> String {
    let secrets = saved_secrets(&markdown);
    if secrets.is_empty() {
        return markdown;
    }
    let fences = fenced(&markdown);
    let help = "Kept out of chat, in a private file this agent's commands can read for 24 hours";
    let mut out = String::with_capacity(markdown.len());
    let mut from = 0;
    for secret in secrets {
        if fences.iter().any(|fence| fence.contains(&secret.range.start)) {
            continue;
        }
        let glyph = Glyph::Icon(Icon::Lock, Some(app.colors.success));
        out.push_str(&markdown[from..secret.range.start]);
        out.push_str(&add(Chip {
            help: Some(t(app, help, &[])),
            ..plain(glyph, &secret.name, Press::Nothing)
        }));
        from = secret.range.end;
    }
    out.push_str(&markdown[from..]);
    out
}

/// Turns `$name` into a chip wherever the thread's provider has a skill of that name.
fn with_skills(note: &Note, markdown: String, mut add: impl FnMut(Chip) -> String) -> String {
    if !markdown.contains('$') {
        return markdown;
    }
    let named = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.');
    let mut out = String::with_capacity(markdown.len());
    let mut code = false;
    let mut before = ' ';
    let mut rest = &*markdown;
    while let Some(letter) = rest.chars().next() {
        code ^= letter == '`';
        let start = before.is_whitespace() || before == '(';
        let after = &rest[letter.len_utf8()..];
        if letter == '$' && start && !code {
            let name = &after[..after.find(|c| !named(c)).unwrap_or(after.len())];
            let name = name.trim_end_matches(['.', ':']);
            if !name.is_empty() && skill(note, name).is_some() {
                out.push_str(&add(skill_chip(note, name, name)));
                rest = &after[name.len()..];
                before = '$';
                continue;
            }
        }
        out.push(letter);
        before = letter;
        rest = after;
    }
    out
}

fn skill<'a>(note: &Note<'a>, name: &str) -> Option<&'a t3_prefs::server::Skill> {
    let thread = note.app.try_get::<Store>()?.thread(note.thread)?;
    let environment = &note.thread.environment;
    let provider = t3_prefs::server::provider(note.app, environment, &thread.provider_instance_id);
    provider?.skills.iter().find(|skill| skill.name == name)
}

fn skill_chip(note: &Note, name: &str, label: &str) -> Chip {
    let known = skill(note, name);
    let shown = known.and_then(|skill| skill.display_name.as_deref()).unwrap_or(label);
    let press = if known.is_some() { Press::Details } else { Press::Nothing };
    plain(Glyph::Icon(Icon::Box, None), shown, press)
}

fn plain(glyph: Glyph, label: &str, press: Press) -> Chip {
    Chip { key: String::new(), label: label.to_owned(), glyph, help: None, press }
}

fn chip(note: &Note, reference: &Reference, record: Option<&Value>, gallery: &[Media]) -> Chip {
    let app = note.app;
    let gone = || Chip {
        help: Some(t!(app, "This context is no longer available.")),
        ..plain(Glyph::Icon(Icon::CircleDashed, None), &reference.label, Press::Nothing)
    };
    let Some(record) = record else { return gone() };
    let with = |glyph, press| plain(Glyph::Icon(glyph, None), &reference.label, press);
    let say = |name| field(record, name).unwrap_or_default();
    match field(record, "kind").unwrap_or(&reference.kind) {
        "mention" => {
            let path = say("path").to_owned();
            let press = Press::File(path.clone(), None);
            Chip { help: Some(path.clone()), ..plain(Glyph::File(path), &reference.label, press) }
        }
        "skill" => skill_chip(note, say("name"), &reference.label),
        "thread" => {
            let target = ThreadRef {
                environment: say("environmentId").into(),
                thread: say("threadId").into(),
            };
            // A title can have changed since.
            let now = app.try_get::<Store>().and_then(|store| store.thread(&target));
            let title = now.map_or(&*reference.label, |thread| &thread.title);
            plain(Glyph::Icon(Icon::MessagesSquare, None), title, Press::Thread(target.clone()))
        }
        "environment" => with(Icon::Monitor, Press::Nothing),
        "bot" => with(Icon::Bot, Press::Nothing),
        "response" => with(Icon::Quote, Press::Details),
        "terminal" => with(Icon::Terminal, Press::Details),
        "element" => with(Icon::MousePointer2, Press::Details),
        "preview-annotation" => with(Icon::MousePointerClick, Press::Details),
        "review-comment" => review(app, record),
        "image" | "file" => {
            let Some(file) = note.file(record) else { return gone() };
            match kind(file) {
                FileKind::Image | FileKind::Video => {
                    let media = note.media(file);
                    let at = gallery.iter().position(|item| *item == media);
                    let press = match at {
                        Some(index) => Press::View(gallery.to_vec(), index),
                        None => Press::View(vec![media], 0),
                    };
                    with(Icon::Image, press)
                }
                _ => {
                    let press = Press::Attachment(file.clone());
                    plain(Glyph::File(file.name.clone()), &reference.label, press)
                }
            }
        }
        _ => gone(),
    }
}

fn review(app: &App, record: &Value) -> Chip {
    let say = |name| field(record, name).unwrap_or_default();
    let range = say("rangeLabel");
    if let Some(request) = record.get("pullRequest").filter(|_| say("diff").is_empty()) {
        let state = if request["isDraft"] == true {
            "draft"
        } else {
            field(request, "state").unwrap_or("open")
        };
        let (glyph, tint) = pull_request_mark(app, state);
        let press = Press::PullRequest(field(request, "url").unwrap_or_default().to_owned());
        let title = field(request, "title").map(str::to_owned);
        let label = format!("#{}", request["number"]);
        return Chip { help: title, ..plain(Glyph::Icon(glyph, Some(tint)), &label, press) };
    }
    let path = say("filePath");
    let file = path.rsplit('/').next().unwrap_or(path);
    let request = say("sectionId").strip_prefix("pull-request:");
    let request = request.map(|number| format!("#{number} ")).unwrap_or_default();
    let label = format!("{request}{file} {range}");
    plain(Glyph::Icon(Icon::MessageCircle, None), label.trim_end(), Press::Details)
}

fn quote(record: &Value) -> Option<Quote> {
    let is_quote = field(record, "kind") == Some("review-comment")
        && field(record, "text")?.trim().is_empty()
        && field(record, "sectionId")?.starts_with("file:");
    let diff = field(record, "diff").filter(|diff| is_quote && !diff.is_empty())?;
    let range = field(record, "rangeLabel").unwrap_or_default().trim_start_matches('L');
    let named = range.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok();
    let first = named.unwrap_or(record["startIndex"].as_u64()? as u32 + 1);
    let lines = diff.lines().take(2).map(str::to_owned);
    let path = field(record, "filePath")?.to_owned();
    let file = path.rsplit('/').next().unwrap_or(&path);
    let label = format!("{file} {}", field(record, "rangeLabel").unwrap_or_default());
    Some(Quote { label, diff: diff.to_owned(), path, first, lines: lines.collect() })
}

pub(crate) fn quote_card(note: &Note, index: usize, quote: &Quote) -> El {
    let c = &note.app.colors;
    let lines = quote.lines.iter().enumerate().map(|(offset, line)| {
        let number = (quote.first as usize + offset).to_string();
        row()
            .gap(12.0)
            .child(text(number).font(font::MONO).color(c.text_faint))
            .child(text(line.clone()).font(font::MONO).color(c.text).truncate().shrink())
    });
    let card = col()
        .role("button")
        .label(quote.label.clone())
        .w_full()
        .gap(4.0)
        .px(10.0)
        .py(8.0)
        .radius(8.0)
        .fill(c.hover())
        .cursor(Cursor::Pointer)
        .focusable(true)
        .child(
            row().gap(6.0).items_center().child(file_icon(&quote.path, 14.0)).child(
                text(quote.label.clone())
                    .font(font::SMALL_MEDIUM)
                    .color(c.text_muted)
                    .truncate()
                    .shrink(),
            ),
        )
        .children(lines);
    let popover = Popover::new(format!("{}-quote-{index}", note.key)).label(&quote.label);
    popover.width(480.0).padding(12.0).build(note.app, card, || code(note.app, &quote.diff, false))
}

fn details(note: &Note, chip: &Chip, record: Option<&Value>) -> El {
    let (app, c) = (note.app, &note.app.colors);
    let heading = |line: &str| text(line).font(font::BODY_MEDIUM).color(c.text_strong).wrap();
    let muted = |line: String| text(line).font(font::SMALL).color(c.text_muted).wrap();
    let panel = || col().w_full().gap(8.0);
    let Some(record) = record.filter(|record| field(record, "kind") != Some("skill")) else {
        let known = skill_of(note, chip, record);
        let about = known.and_then(|it| it.short_description.as_ref().or(it.description.as_ref()));
        return panel()
            .child(heading(&chip.label))
            .children(about.map(|about| muted(about.clone())));
    };
    let say = |name| field(record, name).unwrap_or_default();
    let some = |name| field(record, name).filter(|value| !value.is_empty());
    match say("kind") {
        "terminal" => {
            let line = |name: &str| record[name].as_i64().unwrap_or_default();
            let (from, to) = (line("lineStart"), line("lineEnd"));
            let range = if from == to {
                t!(app, "Line {line}", line = from)
            } else {
                t!(app, "Lines {from}–{to}", from = from, to = to)
            };
            panel().child(heading(say("terminalLabel"))).child(muted(range)).child(code(
                app,
                say("text"),
                false,
            ))
        }
        "element" => {
            let source = record.get("source");
            let place = source.and_then(|source| {
                let file = field(source, "fileName")?;
                let line = source["lineNumber"].as_i64();
                Some(line.map_or(file.to_owned(), |line| format!("{file}:{line}")))
            });
            panel()
                .child(heading(some("componentName").unwrap_or(say("tagName"))))
                .children(place.map(muted))
                .child(muted(some("pageTitle").unwrap_or(say("pageUrl")).to_owned()))
                .children(some("selector").map(|selector| muted(selector.to_owned())))
                .children(some("htmlPreview").map(|html| code(app, html, false)))
        }
        "review-comment" => panel()
            .child(heading(&chip.label))
            .children(some("text").map(|line| {
                text(line.to_owned()).font(font::BODY).color(c.text).selectable(true).wrap()
            }))
            .children(some("diff").map(|diff| code(app, diff, true))),
        "response" => {
            let words = record.get("citation").and_then(|citation| field(citation, "text"));
            let words = words.or(some("excerpt")).unwrap_or_default().to_owned();
            panel()
                .child(heading(some("author").unwrap_or(&chip.label)))
                .child(text(words).font(font::BODY).color(c.text).selectable(true).wrap())
        }
        _ => annotation(note, record, panel(), muted),
    }
}

fn skill_of<'a>(
    note: &Note<'a>,
    chip: &Chip,
    record: Option<&Value>,
) -> Option<&'a t3_prefs::server::Skill> {
    match record.and_then(|record| field(record, "name")) {
        Some(name) => skill(note, name),
        None => skill(note, &chip.label).or_else(|| {
            let thread = note.app.get::<Store>().thread(note.thread)?;
            let environment = &note.thread.environment;
            let instance = &thread.provider_instance_id;
            let provider = t3_prefs::server::provider(note.app, environment, instance)?;
            let named =
                |it: &&t3_prefs::server::Skill| it.display_name.as_ref() == Some(&chip.label);
            provider.skills.iter().find(named)
        }),
    }
}

fn annotation(note: &Note, record: &Value, panel: El, muted: impl Fn(String) -> El) -> El {
    let (app, c) = (note.app, &note.app.colors);
    let some = |name| field(record, name).filter(|value| !value.is_empty());
    let shot = some("screenshotContextId").map(|id| {
        let file = note.record(id).and_then(|record| note.file(record));
        let Some(file) = file else { return muted(t!(app, "Screenshot unavailable")) };
        let (media, thread) = (note.media(file), note.thread.clone());
        thumbnail(app, &media, [368.0, 207.0], 8.0).on_press(move |app: &mut App, tx: &mut Tx| {
            open_media(app, tx, vec![media.clone()], 0, Some(thread.clone()));
        })
    });
    let count = |name: &str, list: &str| {
        let listed = record.get(list).and_then(Value::as_array).map(Vec::len);
        record[name].as_u64().or(listed.map(|n| n as u64)).unwrap_or_default()
    };
    let counted = [
        (count("elementCount", "elements"), "selected element", "selected elements"),
        (count("regionCount", ""), "marked region", "marked regions"),
        (count("strokeCount", ""), "drawing", "drawings"),
    ];
    let counted: Vec<String> = counted
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, one, many)| {
            let line =
                if count == 1 { format!("{{count}} {one}") } else { format!("{{count}} {many}") };
            t3_prefs::t(app, &line, &[("count", Arg::from(count))])
        })
        .collect();
    let changes = record.get("styleChanges").and_then(Value::as_array);
    let changes = changes.into_iter().flatten().filter_map(Value::as_str);
    panel
        .children(shot)
        .children(some("comment").map(|line| {
            text(line.to_owned()).font(font::BODY).color(c.text).selectable(true).wrap()
        }))
        .child(muted(some("pageTitle").or(some("pageUrl")).unwrap_or_default().to_owned()))
        .children((!counted.is_empty()).then(|| muted(counted.join(", "))))
        .children(changes.map(|change| muted(change.to_owned())))
}

/// Lines in a box of their own that scrolls. A diff has its lines coloured.
fn code(app: &App, words: &str, diff: bool) -> El {
    let c = &app.colors;
    let ink = |line: &str| match line.as_bytes().first() {
        Some(b'+') if diff => c.added,
        Some(b'-') if diff => c.removed,
        Some(b'@') if diff => c.text_faint,
        _ => c.text,
    };
    let lines = if diff {
        words
            .lines()
            .map(|line| text(line.to_owned()).font(font::MONO).color(ink(line)).wrap())
            .collect()
    } else {
        vec![text(words.to_owned()).font(font::MONO).color(c.text).selectable(true).wrap()]
    };
    col()
        .key("code")
        .w_full()
        .max_h(320.0)
        .padding(10.0)
        .radius(8.0)
        .fill(c.hover())
        .scroll(ScrollSpec::default())
        .children(lines)
}
