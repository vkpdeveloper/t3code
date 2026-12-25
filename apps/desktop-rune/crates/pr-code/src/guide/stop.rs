//! One stop of the tour: what it says, the code it quotes, its notes, files and questions.

use rune::{Cx, El, Tx, col, el, row, text};
use rune_kit::diff::{Annotation, LineRef};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon};

use super::{Card, can_write, finish, go_to, marker, other_files, step, toggle_file};
use crate::act::{self, Place};
use crate::model::{Excerpt, ExcerptSide, Guide, Note, Stop, StopFile};
use crate::state::{Key, PrCode, Review, find, find_mut};
use crate::tab::annotated;
use crate::threads::Bodies;
use crate::{ShowCode, handoff};

/// From here the notes stand beside the stop.
const NOTES_BESIDE: f32 = 1440.0;
const NOTES: f32 = 320.0;
/// Files longer than this scroll inside their own box instead of being drawn whole.
const LONG: usize = 600;

pub struct Around<'a> {
    pub at: usize,
    pub guide: &'a Guide,
    pub width: f32,
    /// The list of stops, where there is no room for it beside the stop.
    pub list: Option<El>,
}

pub fn view(
    app: &App,
    cx: &mut Cx<App>,
    key: &Key,
    review: &Review,
    stop: &Stop,
    around: Around,
) -> El {
    let c = &app.colors;
    let Around { at, guide, width, list } = around;
    let notes_beside = width >= NOTES_BESIDE && !stop.notes.is_empty();
    let has = |words: &str| !words.trim().is_empty();
    let summary = has(&stop.summary)
        .then(|| prose(app, cx, &format!("guide-{at}-summary"), &stop.summary).max_w(760.0));
    let title = col()
        .w_full()
        .gap(8.0)
        .child(text(stop.title.clone()).font(font::TITLE).color(c.text_strong).wrap())
        .children(summary);
    let attention = stop.attention.as_ref().map(|attention| {
        let label = t(app, attention.kind.label(), &[]);
        let ink = c.attention;
        row()
            .w_full()
            .max_w(960.0)
            .px(12.0)
            .py(10.0)
            .gap(10.0)
            .items_start()
            .radius(12.0)
            .fill(c.surface)
            .child(el().pt(2.0).child(icon(Icon::Eye, 14.0).color(ink)))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(4.0)
                    .child(text(label).font(font::BODY_MEDIUM).color(c.text))
                    .child(prose(app, cx, &format!("guide-{at}-attention"), &attention.note)),
            )
    });
    let excerpts: Vec<El> = stop
        .excerpts
        .iter()
        .enumerate()
        .map(|(index, excerpt)| excerpt_box(app, key, review, index, excerpt))
        .collect();
    let notes = (!stop.notes.is_empty()).then(|| notes(app, cx, at, &stop.notes));
    let (below, beside) = if notes_beside { (None, notes) } else { (notes, None) };
    let article = col()
        .key(format!("guide-stop-{at}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(20.0)
        .transition(motion::rise())
        .child(head(app, key, at, guide.stops.len(), list))
        .child(title)
        .children(attention)
        .children((!excerpts.is_empty()).then(|| col().w_full().gap(16.0).children(excerpts)))
        .children(below)
        .children(files(app, key, review, stop))
        .children(questions(app, cx, key, at, stop))
        .children(foot(app, key, review, at, guide));
    row()
        .w_full()
        .gap(32.0)
        .items_start()
        .child(article)
        .children(beside.map(|notes| el().w(NOTES).child(notes)))
}

fn prose(app: &App, cx: &mut Cx<App>, key: &str, words: &str) -> El {
    el().w_full().child(t3_markdown::markdown(app, cx, key, words, false, None))
}

fn head(app: &App, key: &Key, at: usize, count: usize, list: Option<El>) -> El {
    let c = &app.colors;
    let place = [("n", (at + 1).into()), ("m", count.into())];
    let place = t(app, "Stop {n} of {m}", &place);
    let open = find(app, key).is_some_and(|review| review.guide.stops_open);
    let place = match list.is_some() {
        true => {
            let key = key.clone();
            Button::new(place)
                .key("pr-guide-list")
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
                .chevron()
                .expanded(open)
                .on_press(move |app, tx| {
                    if let Some(review) = find_mut(app, &key) {
                        review.guide.stops_open = !open;
                    }
                    tx.motion(motion::LAYOUT);
                })
                .build(app)
        }
        false => text(place).font(font::SMALL.features("'tnum' 1")).color(c.text_muted),
    };
    let arrow = |name: &str, glyph: Icon, label: &str, off: bool, forward: bool| {
        let key = key.clone();
        Button::icon(glyph, t(app, label, &[]))
            .key(name)
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .disabled(off)
            .on_press(move |app, tx| step(app, tx, &key, forward))
            .build(app)
    };
    let line = row()
        .w_full()
        .gap(4.0)
        .items_center()
        .child(place)
        .child(el().grow(1.0))
        .child(arrow("pr-guide-previous", Icon::ChevronUp, "Previous stop", at == 0, false))
        .child(arrow("pr-guide-next", Icon::ChevronDown, "Next stop", at + 1 >= count, true));
    let list = list.map(|list| t3_ui::motion::expand("pr-guide-list-room", open, list.pt(12.0)));
    col().w_full().child(line).children(list)
}

fn quiet(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.text_muted).wrap()
}

fn boxed(app: &App) -> El {
    col().w_full().radius(12.0).border(1.0, app.colors.hairline).clip_rounded(12.0)
}

fn is_loading(review: &Review) -> bool {
    review
        .pages
        .get(&None)
        .is_none_or(|pages| pages.error.is_none() && (pages.loading || pages.list.is_empty()))
}

fn open_in_code(app: &mut App, tx: &mut Tx, key: &Key, path: &str) {
    app.emit(tx, ShowCode { environment: key.environment.clone(), url: key.url.to_string() });
    crate::reveal_file(app, tx, &key.environment, &key.url, path);
}

fn card_at<'a>(review: &'a Review, wanted: impl Fn(&Card) -> bool) -> Option<(usize, &'a Card)> {
    review.guide.cards.iter().enumerate().find(|(_, card)| wanted(card))
}

fn excerpt_box(app: &App, key: &Key, review: &Review, index: usize, excerpt: &Excerpt) -> El {
    let c = &app.colors;
    let caption =
        (!excerpt.caption.trim().is_empty()).then(|| quiet(app, excerpt.caption.replace('`', "")));
    let figure = col().key(format!("guide-excerpt-{index}")).w_full().gap(6.0).children(caption);
    if let Some((at, card)) = card_at(review, |card| card.excerpt == Some(index)) {
        let old = excerpt.side == ExcerptSide::Old;
        let words = match (old, card.total) {
            (true, 1) => "removed code, showing {shown} of {total} diff line",
            (true, _) => "removed code, showing {shown} of {total} diff lines",
            (false, 1) => "showing {shown} of {total} diff line",
            (false, _) => "showing {shown} of {total} diff lines",
        };
        let words = t(app, words, &[("shown", card.shown.into()), ("total", card.total.into())]);
        let open = t(app, "Open {path} in Code", &[("path", excerpt.path.clone().into())]);
        let (owner, path) = (key.clone(), excerpt.path.clone());
        let open = Button::icon(Icon::ArrowUpRight, open)
            .key(format!("guide-excerpt-open-{index}"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| open_in_code(app, tx, &owner, &path));
        let head = row()
            .w_full()
            .h(36.0)
            .pl(12.0)
            .pr(6.0)
            .gap(8.0)
            .items_center()
            .fill(c.surface)
            .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
            .child(t3_ui::file_icon(&excerpt.path, 16.0))
            .child(t3_diff::path_label(app, &excerpt.path))
            .child(el().grow(1.0))
            .child(
                text(words)
                    .font(font::SMALL.features("'tnum' 1"))
                    .color(c.text_muted)
                    .truncate()
                    .shrink(),
            )
            .child(open.build(app));
        return figure.child(boxed(app).child(head).child(lines(app, key, at, card)));
    }
    let frame = || row().w_full().px(12.0).py(8.0).gap(12.0).items_center();
    if is_loading(review) {
        let words = t(app, "Loading {path}...", &[("path", excerpt.path.clone().into())]);
        return figure.child(boxed(app).child(frame().child(quiet(app, words))));
    }
    let words = t(
        app,
        "{path} lines {a}-{b} are not in the loaded diff.",
        &[
            ("path", excerpt.path.clone().into()),
            ("a", excerpt.start.into()),
            ("b", excerpt.end.into()),
        ],
    );
    let (owner, path) = (key.clone(), excerpt.path.clone());
    let open = Button::new(t(app, "Open in Code", &[]))
        .key(format!("guide-excerpt-open-{index}"))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| open_in_code(app, tx, &owner, &path));
    let words = quiet(app, words).grow(1.0).shrink().min_w(0.0);
    figure.child(boxed(app).child(frame().child(words).child(open.build(app))))
}

/// The diff of a card, with note letters, unsent comments and the composer under its lines.
fn lines(app: &App, key: &Key, at: usize, card: &Card) -> El {
    let place = Place::Excerpt(at);
    let (get, get_mut, marks, select, ask) =
        (key.clone(), key.clone(), key.clone(), key.clone(), key.clone());
    let long = card.total > LONG && card.excerpt.is_none();
    let mut view = t3_diff::view(
        app,
        card.id,
        move |app| {
            let card = find(app, &get).and_then(|review| review.guide.card(at));
            card.map_or(&app.get::<PrCode>().blank, |card| &card.state)
        },
        move |app| {
            let all = app.get_mut::<PrCode>();
            let card = all.reviews.get_mut(&get_mut).and_then(|it| it.guide.card_mut(at));
            card.map_or(&mut all.blank, |card| &mut card.state)
        },
    )
    .key(format!("guide-card-{at}-{}", card.path))
    .header_height(0.0)
    .sticky_headers(false)
    .whole(!long)
    .annotation(move |app, note| mark(app, &marks, at, note));
    if can_write(app, key, place) {
        view = view
            .on_select(move |app, range, tx| {
                if let Some(range) = range {
                    act::start_comment(app, tx, &select, place, range);
                }
            })
            .on_comment(move |app, range, tx| act::start_comment(app, tx, &ask, place, range));
    }
    let view = view.build(app, &app.kit);
    if long { el().w_full().h(480.0).min_h(0.0).child(view) } else { view }
}

fn mark(app: &App, key: &Key, card: usize, note: &Annotation) -> El {
    if note.id != "letters" {
        return annotated(app, key, note, &Bodies::default());
    }
    let card = find(app, key).and_then(|review| review.guide.card(card));
    let here = |line: LineRef| line.side == note.at.side && line.line == note.at.line;
    let letters = card
        .into_iter()
        .flat_map(|card| &card.letters)
        .filter(|(line, _)| here(*line))
        .flat_map(|(_, notes)| notes);
    row().w_full().px(12.0).py(6.0).flex_wrap().gaps(4.0, 12.0).items_center().children(
        letters.map(|(letter, title)| {
            row()
                .gap(6.0)
                .items_center()
                .child(bullet(app, letter))
                .child(text(title.clone()).font(font::SMALL).color(app.colors.text))
        }),
    )
}

fn bullet(app: &App, letter: &str) -> El {
    let ink = app.colors.link;
    row()
        .size(18.0, 18.0)
        .center()
        .radius(9.0)
        .fill(ink.alpha(0.16))
        .child(text(letter.to_owned()).font(font::MICRO).color(ink))
}

fn notes(app: &App, cx: &mut Cx<App>, at: usize, notes: &[Note]) -> El {
    let c = &app.colors;
    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(text(t(app, "Notes on this stop", &[])).font(font::SMALL_MEDIUM).color(c.text))
        .child(el().grow(1.0))
        .child(quiet(app, crate::counted(app, "{count} note", "{count} notes", notes.len())));
    let list: Vec<El> = notes
        .iter()
        .enumerate()
        .map(|(index, note)| {
            let file = note.path.rsplit('/').next().unwrap_or(&note.path);
            let body = (!note.body.trim().is_empty())
                .then(|| prose(app, cx, &format!("guide-{at}-note-{index}"), &note.body));
            let line = row()
                .w_full()
                .flex_wrap()
                .gaps(0.0, 8.0)
                .items_center()
                .child(text(note.title.clone()).font(font::SMALL_MEDIUM).color(c.text).wrap())
                .child(
                    text(format!("{file}:{}", note.line))
                        .font(font::MONO)
                        .color(c.text_muted)
                        .truncate()
                        .help(note.path.clone()),
                );
            row()
                .key(format!("guide-note-{index}"))
                .w_full()
                .gap(8.0)
                .items_start()
                .child(bullet(app, &marker(index)))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .max_w(760.0)
                        .gap(2.0)
                        .child(line)
                        .children(body),
                )
        })
        .collect();
    col().key("guide-notes").w_full().gap(10.0).child(head).children(list)
}

fn section(app: &App, name: &str) -> El {
    text(t(app, name, &[])).font(font::SMALL_MEDIUM).color(app.colors.text_muted)
}

/// Files of the stop it quotes nothing from, each opening onto its whole diff.
fn files(app: &App, key: &Key, review: &Review, stop: &Stop) -> Option<El> {
    let others: Vec<&StopFile> = other_files(stop)
        .filter_map(|path| stop.files.iter().find(|file| file.path == path))
        .collect();
    if others.is_empty() {
        return None;
    }
    let name = if stop.excerpts.is_empty() { "Files in this stop" } else { "Also in this stop" };
    let rows = others.into_iter().enumerate().map(|(index, file)| {
        let line = (index > 0).then(|| el().w_full().h(1.0).fill(app.colors.hairline));
        col().w_full().children(line).child(file_row(app, key, review, file))
    });
    Some(col().w_full().gap(6.0).child(section(app, name)).child(boxed(app).children(rows)))
}

fn file_row(app: &App, key: &Key, review: &Review, file: &StopFile) -> El {
    let c = &app.colors;
    let path = file.path.as_str();
    let open = review.guide.open_files.contains(path);
    let found = review.pages.get(&None).and_then(|pages| pages.files().find(|f| f.path() == path));
    let stat = found.map(|f| t3_diff::stat(app, f.diff.additions(), f.diff.deletions()));
    let note = file.note.as_deref().map(str::trim).filter(|note| !note.is_empty());
    let note = note.map(|note| note.replace('`', ""));
    let (owner, pressed) = (key.clone(), path.to_owned());
    let head = row()
        .key(format!("guide-file-{path}"))
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .hover_fill(c.hover())
        .role("button")
        .label(path.to_owned())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            toggle_file(app, &owner, &pressed);
            tx.motion(motion::LAYOUT);
        })
        .child(t3_ui::disclosure_chevron(app, open, 14.0))
        .child(t3_ui::file_icon(path, 16.0))
        .child(t3_diff::path_label(app, path))
        .child(el().grow(1.0))
        .children(note.clone().filter(|_| !open).map(|note| {
            text(note).font(font::SMALL).color(c.text_muted).truncate().min_w(0.0).shrink()
        }))
        .children(stat);
    let whole_note = note
        .filter(|_| open)
        .map(|note| el().w_full().pl(34.0).pr(12.0).pb(8.0).child(quiet(app, note).max_w(760.0)));
    let content = open.then(|| {
        let card = card_at(review, |card| card.excerpt.is_none() && card.path == path);
        if let Some((at, card)) = card {
            return lines(app, key, at, card);
        }
        let words = match (is_loading(review), found.is_some()) {
            (true, false) => "Loading the diff...",
            (_, true) => "No text diff for this file.",
            _ => "This file is not in the loaded diff.",
        };
        el().w_full().px(12.0).pb(8.0).child(quiet(app, t(app, words, &[])))
    });
    col().w_full().child(head).children(whole_note).children(content)
}

fn ask(app: &mut App, tx: &mut Tx, key: &Key, at: usize, question: String) {
    let stop = find(app, key).and_then(|review| review.guide.guide()?.stops.get(at)).cloned();
    if let Some(stop) = stop {
        handoff::ask_about_stop(app, tx, key, at, &stop, question);
    }
}

fn questions(app: &App, cx: &mut Cx<App>, key: &Key, at: usize, stop: &Stop) -> Option<El> {
    let c = &app.colors;
    let agent = handoff::is_available(app, key);
    if stop.questions.is_empty() && !agent {
        return None;
    }
    let heading = (!stop.questions.is_empty()).then(|| section(app, "Questions to consider"));
    let list: Vec<El> = stop
        .questions
        .iter()
        .enumerate()
        .map(|(index, question)| {
            if !agent {
                return prose(app, cx, &format!("guide-{at}-question-{index}"), question)
                    .max_w(760.0);
            }
            let (owner, asked) = (key.clone(), question.clone());
            row()
                .key(format!("guide-question-{index}"))
                .w_full()
                .px(8.0)
                .py(6.0)
                .gap(8.0)
                .items_start()
                .radius(8.0)
                .hover_fill(c.hover())
                .press_scale(0.99)
                .role("button")
                .label(t(app, "Ask an agent: ", &[]) + question)
                .focusable(true)
                .press_on_return()
                .focus_ring(1.5, 1.0, c.focus)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    ask(app, tx, &owner, at, asked.clone());
                })
                .child(
                    el().pt(2.0).child(icon(Icon::MessageCircleQuestion, 14.0).color(c.text_muted)),
                )
                .child(
                    text(question.replace('`', ""))
                        .font(font::BODY)
                        .color(c.text)
                        .wrap()
                        .shrink()
                        .min_w(0.0),
                )
        })
        .collect();
    let open = agent.then(|| {
        let owner = key.clone();
        Button::new(t(app, "Ask about this stop", &[]))
            .key("guide-ask")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .lead(Icon::MessageCircleQuestion)
            .on_press(move |app, tx| ask(app, tx, &owner, at, String::new()))
            .build(app)
    });
    let section = col().w_full().gap(6.0).items_start().children(heading);
    let list = match (agent, list.is_empty()) {
        (_, true) => None,
        // One quiet group, as each question can be pressed.
        (true, _) => {
            let group = col().w_full().max_w(760.0).padding(4.0).radius(12.0).fill(c.surface);
            Some(group.children(list))
        }
        (false, _) => Some(col().w_full().gap(6.0).children(list)),
    };
    Some(section.children(list).children(open))
}

fn foot(app: &App, key: &Key, review: &Review, at: usize, guide: &Guide) -> Option<El> {
    let owner = key.clone();
    let button = match guide.stops.get(at + 1) {
        Some(next) => Button::new(t(app, "Next: {title}", &[("title", next.title.clone().into())]))
            .key("guide-foot-next")
            .trail(Icon::ArrowRight)
            .on_press(move |app, tx| go_to(app, tx, &owner, at + 1)),
        None if review.can_comment() || !review.verdicts().is_empty() => {
            Button::new(t(app, "Finish review", &[]))
                .key("guide-foot-finish")
                .lead(Icon::MessageSquare)
                .on_press(move |app, tx| finish(app, tx, &owner))
        }
        None => return None,
    };
    Some(
        row()
            .w_full()
            .pt(16.0)
            .justify_end()
            .border_sides([1.0, 0.0, 0.0, 0.0], app.colors.hairline)
            .child(button.primary().size(ButtonSize::Md).build(app)),
    )
}
