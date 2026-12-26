//! The composer on screen.

use std::ops::Range;
use std::time::{Duration, Instant};

use rune::{
    Block, ClipboardContent, Color, Cx, El, Family, KeyEvent, Live, Mark, PillStyle, PointerPress,
    RichStyle, Spring, TextEdit, TextStyle, Transition, Tx, auto_grow, col, el, row, text,
    text_input,
};
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::client::{self, ChatWidth};
use t3_prefs::{keys, now_ms, t, tr};
use t3_store::Store;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, motion, separator};

use crate::send::{self, How, Primary};
use crate::stop::{self, Stop};
use crate::tokens::{self, Kind};
use crate::{
    Composer, EditorMotion, EditorPlace, balance, clones, current, dictation, input, limits,
    secrets, suggestion, welcome,
};

/// The box, which `composerFocus` asks about.
pub(crate) const BOX: &str = "composer";
const MIN_LINES: usize = 2;
const MAX_LINES: usize = 9;
const RADIUS: f32 = 16.0;
/// Quick, so a new line is not held back from who types it.
const GROW: Spring = Spring::new(0.16, 0.0);
/// The send button coming alive: a touch past its size, then still.
const READY: Spring = Spring::new(0.28, 0.35);

pub(crate) fn field_key(thread: &ThreadRef) -> String {
    format!("composer-input-{}-{}", thread.environment, thread.thread)
}

pub(crate) fn composer(app: &App, cx: &mut Cx<App>) -> El {
    let Some(thread) = current(app) else { return el() };
    for_thread(app, cx, &thread, false)
}

pub fn embedded(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    for_thread(app, cx, thread, true)
}

pub fn drop_target(app: &App, thread: &ThreadRef, content: El) -> El {
    if crate::read_only(app, thread) {
        content
    } else {
        t3_attachments::drop_target(app, thread, content)
    }
}

fn for_thread(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, embedded: bool) -> El {
    let width = match client::settings(app).chat_width {
        ChatWidth::Comfortable => 736.0,
        ChatWidth::Wide => 1152.0,
        ChatWidth::Full => f32::INFINITY,
    };
    if let Some(it) = crate::provider_agent(app, thread) {
        return base_frame(thread).child(limited(width).child(read_only(app, cx, thread, it)));
    }
    let is_home = !embedded && app.route == Route::Home;
    // The list hangs over the page, so opening it moves nothing. On the home page the room is
    // under the box and the heading over it.
    let menu = t3_composer_menus::menu(app, cx, thread);
    let (top, bottom) = if is_home { (Some(8.0), None) } else { (None, Some(8.0)) };
    let menu = el().key("menu").w_full().h(0.0).child(menu.pin(Some(0.0), top, Some(0.0), bottom));
    let surface = surface(app, cx, thread);
    let boxed = col().w_full();
    let boxed =
        if is_home { boxed.child(surface).child(menu) } else { boxed.child(menu).child(surface) };
    let place = limited(width)
        .children((!embedded).then(|| balance::watch(app, thread)).flatten())
        .children(is_home.then(|| welcome::heading(app)))
        .child(t3_queue::stash(app, cx, thread))
        .children(t3_machines::handoff_notice(app, thread))
        .children(dictation::notice(app, thread))
        .child(boxed);
    // Dropped files land on the page around it, which is one target for the whole thread.
    let frame = frame(thread).child(place);
    // A share of the page rather than its middle: the box grows down and its top stays put.
    if is_home { frame.h(0.0).grow(welcome::SHARE) } else { frame }
}

fn base_frame(thread: &ThreadRef) -> El {
    let left = thread.clone();
    col()
        .key(format!("composer-{}-{}", thread.environment, thread.thread))
        .w_full()
        .px(16.0)
        .pb(12.0)
        .on_unmount(move |app: &mut App, tx: &mut Tx| {
            let motion = app.get_mut::<EditorMotion>();
            motion.places.get_mut().remove(&left);
            motion.rooms.get_mut().remove(&left);
            tx.live_only();
        })
}

fn frame(thread: &ThreadRef) -> El {
    let shown = thread.clone();
    base_frame(thread).on_mount(move |app: &mut App, tx: &mut Tx| crate::focus(app, tx, &shown))
}

fn limited(width: f32) -> El {
    let place = col().w_full().self_center().gap(8.0);
    if width.is_finite() { place.max_w(width) } else { place }
}

/// The one box of the page's end: what waits or needs an answer on top, the editor under it.
fn surface(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let c = &app.colors;
    let failed = app.get::<Composer>().drafts.get(thread).is_some_and(|it| it.error.is_some());
    let queued = t3_queue::queued(app, cx, thread);
    let edge = if failed { c.error.alpha(0.5) } else { c.composer_border };
    col()
        .key("composer-surface")
        .w_full()
        .radius(RADIUS)
        .fill(c.composer)
        .border(1.0, edge)
        .focus_within_ring(1.0, -1.0, c.text.alpha(0.14))
        .child(part(
            app,
            cx,
            thread,
            "server-update",
            t3_server_updates::banner(app, &thread.environment),
        ))
        .child(part(app, cx, thread, "limits", limits::banner(app, thread)))
        .child(part(app, cx, thread, "clone", clones::banner(app, thread)))
        .child(part(app, cx, thread, "queued", queued))
        .child(part(app, cx, thread, "notice", notice(app, thread)))
        .children(answer_or_editor(app, cx, thread))
}

/// The box goes straight from the height of one to the height of the other: a question starts as
/// tall as the editor it replaces, and the editor opens while the answered question closes.
fn answer_or_editor(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> [El; 2] {
    /// Long enough for the way back. After it the editor takes its own height again, so the box
    /// follows typing at once.
    const BACK: Duration = Duration::from_millis(700);
    let key = format!("composer-editor-{}-{}", thread.environment, thread.thread);
    let content = format!("{key}-content");
    let editor = (!t3_requests::waiting(app, thread)).then(|| editor_box(app, cx, thread));
    let mut places = app.get::<EditorMotion>().places.borrow_mut();
    let place = places.entry(thread.clone()).or_insert_with(|| EditorPlace {
        height: Live::new(0.0),
        left: 0.0,
        away: false,
        back: None,
    });
    let moves = editor.is_none() != place.away || place.back.is_some();
    let measured = if moves { cx.layout_size(&content).map(|[_, height]| height) } else { None };
    if editor.is_none() {
        if !place.away {
            // Nothing measured: the thread opened with the question, so nothing was replaced.
            place.left = measured.unwrap_or(0.0);
            place.height.snap(0.0);
        }
        (place.away, place.back) = (true, None);
    } else {
        if place.away {
            (place.away, place.back) = (false, Some(Instant::now()));
        }
        // Nothing measured: the thread was closed meanwhile, so the editor is simply there.
        place.back = place.back.filter(|since| measured.is_some() && since.elapsed() < BACK);
        if let (Some(_), Some(height)) = (place.back, measured) {
            place.height.set(height);
        }
    }
    let content = col().key(content).w_full().shrink_by(0.0).children(editor);
    let room = col().key(key).w_full().child(content);
    let room = if place.away || place.back.is_some() {
        room.justify_end().live_height(place.height.smooth(motion::LAYOUT)).clip_y()
    } else {
        room
    };
    let least = if place.away { place.left } else { 0.0 };
    [t3_requests::docked(app, cx, thread, least), room]
}

/// A part of the box over the editor. It opens and closes by its own height.
fn part(app: &App, cx: &Cx<App>, thread: &ThreadRef, key: &str, content: Option<El>) -> El {
    let open = content.is_some();
    let content = content.map(|content| {
        let part = col().key("part").w_full().child(content).child(separator(app));
        part.transition(Transition::opacity())
    });
    let key = format!("composer-{key}-{}-{}", thread.environment, thread.thread);
    motion::opening(app, cx, key, open, content)
}

fn editor_box(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let c = &app.colors;
    let composer = app.get::<Composer>();
    let draft = composer.drafts.get(thread);
    let error = draft.and_then(|draft| draft.error.clone());
    let held = composer.held.contains_key(thread)
        || composer.finding.contains_key(thread)
        || t3_queue::is_saving_edit(app, thread);
    let strip = t3_attachments::strip(app, cx, thread);
    let strip = col().w_full().px(12.0).pt(12.0).child(strip);
    let files = format!("composer-files-{}-{}", thread.environment, thread.thread);
    let has_files = t3_attachments::count(app, thread) > 0;
    let field = editor(app, thread, draft.map_or(&composer.blank, |draft| &draft.edit));
    let pressed = thread.clone();
    col()
        .key(BOX)
        .on_background_press(move |app: &mut App, tx: &mut Tx| crate::focus(app, tx, &pressed))
        .on_key_up(|app: &mut App, _: &KeyEvent, _: &mut Tx| {
            dictation::released(app);
            false
        })
        .w_full()
        .transition(Transition::opacity())
        .child(motion::opening(app, cx, files, has_files, [strip]))
        .child(
            col()
                .w_full()
                .pb(8.0)
                .opacity(if held { 0.65 } else { 1.0 })
                .child(grown(app, cx, thread, field)),
        )
        .children(error.map(|error| {
            col()
                .key("error")
                .w_full()
                .px(16.0)
                .pb(8.0)
                .transition(motion::rise())
                .child(text(error).font(font::SMALL).color(c.error).wrap().selectable(true))
        }))
        .child(t3_requests::pasted::row_of_keys(app, &secrets::Message(thread.clone())))
        .child(footer(app, cx, thread))
}

/// Lets the box follow the text to its next height instead of jumping a line. The text stands on
/// the bottom meanwhile, so a new line shows at once and only the space above it catches up.
///
/// `El::animated_height` would stay a line short: it forgets a new height when a second commit
/// lands in the same frame, as quick typing makes happen.
fn grown(app: &App, cx: &Cx<App>, thread: &ThreadRef, text: El) -> El {
    const TOP: f32 = 14.0;
    // Around the field, which itself knows nothing of its least and most lines.
    let key = format!("{}-room", field_key(thread));
    let height = cx.layout_size(&key).map(|[_, height]| height + TOP);
    // The field would unroll a new line by itself, and hide what is typed into it meanwhile.
    let field = col().key(key.clone()).w_full().shrink_by(0.0).instant_changes();
    let field = field.child(text.shrink_by(0.0));
    let holder = col().key(format!("{key}-grown")).w_full().px(16.0).pt(TOP).justify_end();
    let Some(height) = height else { return holder.child(field) };
    let mut rooms = app.get::<EditorMotion>().rooms.borrow_mut();
    let room = rooms.entry(thread.clone()).or_insert_with(|| Live::new(height));
    room.set(height);
    holder.live_height(room.smooth(GROW)).clip_y().child(field)
}

fn editor(app: &App, thread: &ThreadRef, edit: &TextEdit) -> El {
    let c = &app.colors;
    let settings = client::settings(app);
    let size = settings.font_size_prompt as f32;
    let family = settings.font_family_composer.trim();
    let style = TextStyle::new(size, 400.0).lh((size * 1.6).round());
    let style = if family.is_empty() { style } else { style.family(Family::intern(family)) };
    let title = app.get::<Store>().thread(thread).map(|it| it.title.clone());
    let label = match &title {
        Some(title) => t(app, "Message {title}", &[("title", title.as_str().into())]),
        None => t(app, "Message", &[]),
    };
    let rich = RichStyle {
        code_fg: Some(c.inline_code),
        code_bg: c.raised,
        code_block_bg: c.code_background,
        link: c.link,
        quote_bar: c.border,
        marker: Some(c.text_muted),
    };
    let (fill, line, ink, strong) = (c.raised, c.border, c.text, c.link);
    let pill = move |source: &str| {
        let kind = tokens::describe(source).map(|token| token.kind);
        let glyph = match kind {
            Some(Kind::File) if source.ends_with("/)") => Icon::Folder,
            Some(Kind::File) => Icon::File,
            Some(Kind::Skill) => Icon::Zap,
            Some(Kind::Tool) => Icon::Globe,
            Some(Kind::Secret) => Icon::Lock,
            Some(Kind::Context) | None => Icon::AtSign,
        };
        let ink = if kind == Some(Kind::Skill) { strong } else { ink };
        PillStyle::new().bg(fill).fg(ink).ring(line, 1.0).radius(5.0).icon(glyph.glyph())
    };
    let suggested = suggestion::view(app, thread, style);
    // Still there for a screen reader while the suggestion is drawn over it.
    let (placeholder, ink_of_placeholder) = match suggestion::offered(app, thread) {
        Some(words) => (words.to_owned(), Color::TRANSPARENT),
        None => (t(app, "Ask anything. @ files, $ skills, / commands", &[]), c.text_faint),
    };
    let [of, on_change, on_caret, on_key, on_paste, on_chip] =
        std::array::from_fn(|_| thread.clone());
    let field = text_input(edit, style)
        .key(field_key(thread))
        .w_full()
        .label(label)
        .color(c.text)
        .caret(c.text, c.selection)
        .placeholder(placeholder, ink_of_placeholder)
        .spellcheck(true)
        .spellcheck_skip(code_ranges(edit))
        .read_only(t3_queue::is_saving_edit(app, thread) || dictation::is_sending(app, thread))
        .rich_style(rich)
        .pill_style(pill)
        .pill_copy_text(|source| Some(source.to_owned()))
        .on_edit(move |app: &mut App| &mut app.get_mut::<Composer>().draft_mut(&of).edit)
        .on_input_change(move |app: &mut App, tx: &mut Tx| input::edited(app, tx, &on_change))
        .on_input_selection(move |app: &mut App, tx: &mut Tx| {
            input::caret_moved(app, tx, &on_caret)
        })
        .on_input_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            input::key(app, tx, &on_key, event)
        })
        .on_input_paste(move |app: &mut App, content: &ClipboardContent, tx: &mut Tx| {
            input::paste(app, tx, &on_paste, content)
        })
        .on_pill_press(move |app: &mut App, source: &str, _: PointerPress, tx: &mut Tx| {
            tx.mods().cmd && input::open_chip(app, tx, &on_chip, source)
        });
    let field = auto_grow(field, MIN_LINES, MAX_LINES);
    el().w_full().child(field.key(field_key(thread))).children(suggested)
}

/// Code is not prose, so its words are not marked as misspelled.
fn code_ranges(edit: &TextEdit) -> Vec<Range<usize>> {
    let marked = edit.marks().iter().filter(|it| it.mark == Mark::Code).map(|it| it.range());
    let mut marked = marked.peekable();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut add = |range: Range<usize>| {
        if let Some(last) = ranges.last_mut().filter(|last| last.end >= range.start) {
            last.end = last.end.max(range.end);
        } else {
            ranges.push(range);
        }
    };
    // Marks are sorted by byte. Walk the text once alongside them, including newlines in fences.
    let mut start = 0;
    for (block, line) in edit.blocks().iter().zip(edit.text.split_inclusive('\n')) {
        if *block == Block::Code {
            while let Some(range) = marked.next_if(|range| range.start < start) {
                add(range);
            }
            add(start..start + line.len());
        }
        start += line.len();
    }
    marked.for_each(add);
    ranges
}

fn footer(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let embedded = t3_core::ChatPane::Side.thread(app) == Some(thread);
    let key = format!("composer-footer-{}-{}", thread.environment, thread.thread);
    let narrow = cx.layout_size(&key).map_or(embedded, |[w, _]| w < 500.0);
    let branch = (!embedded).then(|| t3_branch::toolbar(app, cx, thread));
    let picker = t3_model_picker::control(app, cx, thread);
    let base = col().key(key).w_full().pl(10.0).pr(8.0).pb(8.0);
    let mut controls = row()
        .w_full()
        .gap(2.0)
        .items_center()
        .child(t3_attachments::attach_button(app, thread))
        .child(row().grow(1.0).shrink().min_w(0.0).clip_x().children(branch));
    let base = if narrow {
        base.child(col().w_full().child(picker))
    } else {
        controls = controls.child(row().shrink().min_w(0.0).child(picker));
        base
    };
    base.child(
        controls
            .children(dictation::button(app, thread))
            .child(row().pl(6.0).gap(6.0).children(actions(app, thread))),
    )
}

fn actions(app: &App, thread: &ThreadRef) -> Vec<El> {
    let primary = send::primary(app, thread);
    let composer = app.get::<Composer>();
    let stop = composer.stops.get(thread).copied();
    // One place for both, so one turns into the other.
    let main = match primary {
        Primary::Stop => stop_button(app, thread, stop),
        _ => send_button(app, thread, primary),
    };
    let mut actions = vec![el().key("main").size(32.0, 32.0).child(main)];
    // A rejected send restores the draft. Keep Stop beside it until the work ends.
    let landing = stop.is_some_and(|stop| stop != Stop::Done);
    let refused = composer.drafts.get(thread).is_some_and(|draft| draft.background_refusal);
    if primary != Primary::Stop
        && (landing || refused || primary == Primary::Send)
        && stop::can_stop(app, thread)
    {
        actions.push(stop_button(app, thread, stop));
    }
    actions
}

fn stop_button(app: &App, thread: &ThreadRef, state: Option<Stop>) -> El {
    let asked = matches!(state, Some(Stop::Asked(_)));
    let label = t(app, if asked { "Stopping" } else { "Stop generation" }, &[]);
    let tip = t(app, if asked { "Stopping\u{2026}" } else { "Interrupt" }, &[]);
    let of = thread.clone();
    let mut button = Button::icon(Icon::Square, label)
        .key("stop")
        .kind(ButtonKind::DangerOutline)
        .size(ButtonSize::Md)
        .pill()
        .disabled(asked)
        .tooltip(tip)
        .on_press(move |app, tx| stop::stop(app, tx, &of));
    if let Some(keys) = keys::label(app, "thread.stop") {
        button = button.shortcut(keys);
    }
    button.build(app).transition(motion::pop())
}

fn send_button(app: &App, thread: &ThreadRef, primary: Primary) -> El {
    let composer = app.get::<Composer>();
    let (glyph, label) = match primary {
        Primary::Steer => (Icon::CornerUpRight, "Steer message"),
        Primary::Queue => (Icon::ListPlus, "Queue message"),
        Primary::Update => (Icon::Check, "Update queued message"),
        Primary::Resume => (Icon::Play, "Resume thread"),
        Primary::Send | Primary::Stop => (Icon::ArrowUp, "Submit message"),
    };
    let label = t(app, label, &[]);
    let empty = crate::is_empty(app, thread)
        && t3_attachments::count(app, thread) == 0
        && !dictation::is_busy(app, thread);
    let held = composer.held.contains_key(thread) || composer.finding.contains_key(thread);
    let saving = t3_queue::is_saving_edit(app, thread);
    let label = if saving { t(app, "Updating queued message", &[]) } else { label };
    let preparing = || t(app, "Preparing voice input", &[]);
    let blocked =
        send::blocked(app, thread).or_else(|| dictation::is_preparing(app, thread).then(preparing));
    let off = blocked.is_some()
        || held
        || saving
        || composer.resuming.contains(thread)
        || empty && primary != Primary::Resume;
    let tip = blocked.unwrap_or_else(|| match primary {
        Primary::Steer => alternate(app, "Click to steer, {keys} to queue", "Click to steer"),
        Primary::Queue => alternate(app, "Click to queue, {keys} to steer", "Click to queue"),
        _ => label.clone(),
    });
    let of = thread.clone();
    Button::icon(glyph, label)
        .key("send")
        .kind(if off { ButtonKind::Secondary } else { ButtonKind::Primary })
        .size(ButtonSize::Md)
        .pill()
        .disabled(off)
        .tooltip(tip)
        .on_press(move |app, tx| {
            if send::primary(app, &of) == Primary::Resume {
                return send::resume(app, tx, &of);
            }
            let how = if tx.mods().cmd { How::Alternate } else { How::Default };
            send::send(app, tx, &of, how);
        })
        .build(app)
        .motion(motion::CONTROL)
        .scale(if off { 0.9 } else { 1.0 })
        .scale_motion(READY)
        .transition(motion::pop())
}

fn alternate(app: &App, with: &str, without: &str) -> String {
    match keys::label(app, "composer.sendAlternate") {
        Some(keys) => t(app, with, &[("keys", keys.into())]),
        None => t(app, without, &[]),
    }
}

/// What is about to happen that the box alone does not say.
fn notice(app: &App, thread: &ThreadRef) -> Option<El> {
    let composer = app.get::<Composer>();
    let c = &app.colors;
    let of = thread.clone();
    let line = |key: &str, glyph: Icon, title: String, detail: String, end: El| {
        row()
            .key(key.to_owned())
            .w_full()
            .pl(16.0)
            .pr(8.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .child(icon(glyph, 16.0).color(c.text_muted))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .child(text(title).font(font::ROW).color(c.text).wrap())
                    .child(text(detail).font(font::SMALL).color(c.text_muted).wrap()),
            )
            .child(end)
    };
    if composer.held.contains_key(thread) {
        let cancel = Button::new(t(app, "Cancel", &[]))
            .key("cancel")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| {
                app.get_mut::<Composer>().held.remove(&of);
                tx.animated();
            })
            .build(app);
        let title = t(app, "Sending when the attachments are ready", &[]);
        let detail = t(app, "Edit or press Esc to cancel", &[]);
        return Some(line("held", Icon::Paperclip, title, detail, cancel));
    }
    if composer.drafts.get(thread).is_none_or(|draft| !draft.fresh) {
        let it = t3_model_picker::fallback(app, thread)?;
        let allowance = (it.default.instance_id.clone(), it.resets_at);
        if composer.quiet_fallback.as_ref() == Some(&allowance) {
            return None;
        }
        let title = t!(app, "Using {model}", model = it.model);
        let detail = match it.resets_at {
            Some(at) => t!(
                app,
                "{provider} is out of usage · resets {time}",
                provider = it.provider,
                time = tr(app).upcoming(at, now_ms())
            ),
            None => t!(app, "{provider} is out of usage", provider = it.provider),
        };
        let default = it.default;
        let shown = thread.clone();
        let back = Button::new(t!(app, "Use {model}", model = it.default_model))
            .key("default")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| {
                let (instance, model) = (&default.instance_id, &default.model);
                t3_model_picker::pick_model(app, tx, &of, instance, model, false);
                crate::focus(app, tx, &of);
                tx.animated();
            })
            .build(app);
        let close = Button::icon(Icon::X, t(app, "Dismiss fallback model notice", &[]))
            .key("close")
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| {
                app.get_mut::<Composer>().quiet_fallback = Some(allowance.clone());
                crate::focus(app, tx, &shown);
                tx.animated();
            })
            .build(app);
        let end = row().gap(4.0).items_center().child(back).child(close);
        return Some(line("fallback", Icon::Gauge, title, detail, end));
    }
    let keep = Button::icon(Icon::X, t(app, "Keep the current session", &[]))
        .key("keep")
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| {
            app.get_mut::<Composer>().draft_mut(&of).fresh = false;
            tx.animated();
        })
        .build(app);
    let title = t(app, "Your next message starts a fresh session", &[]);
    let detail = t(app, "The agent won't see earlier messages in this thread.", &[]);
    Some(line("fresh", Icon::Eraser, title, detail, keep))
}

/// A subagent takes its messages from its parent.
fn read_only(app: &App, cx: &Cx<App>, thread: &ThreadRef, it: &t3_store::Thread) -> El {
    let c = &app.colors;
    let parent = it
        .lineage
        .parent_thread_id
        .clone()
        .map(|parent| ThreadRef { environment: thread.environment.clone(), thread: parent });
    let open = parent.map(|parent| {
        Button::new(t(app, "Open parent", &[]))
            .key("parent")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .lead(Icon::ArrowUpLeft)
            .on_press(move |app, tx| {
                if t3_core::ChatPane::Main.thread(app) == Some(&parent) {
                    app.run_command("rightPanel.toggle", tx);
                    crate::focus(app, tx, &parent);
                } else {
                    app.emit(tx, intent::Navigate(Route::Thread(parent.clone())));
                }
            })
            .build(app)
    });
    let key = format!("readonly-{}-{}", thread.environment, thread.thread);
    let narrow = cx
        .layout_size(&key)
        .map_or(t3_core::ChatPane::Side.thread(app) == Some(thread), |[w, _]| w < 600.0);
    let lead = t3_timeline_cards::provider_info(app, thread, it);
    let actions = row()
        .gap(8.0)
        .items_center()
        .child(text(t(app, "Runs on its own", &[])).font(font::SMALL).color(c.text_muted).shrink())
        .child(el().grow(1.0))
        .children(open);
    let body = if narrow {
        col().child(lead).child(actions.w_full())
    } else {
        row().items_center().gap(12.0).child(lead.grow(1.0).min_w(0.0)).child(actions)
    };
    body.key(key)
        .w_full()
        .pl(12.0)
        .pr(8.0)
        .py(8.0)
        .radius(RADIUS)
        .fill(c.composer)
        .border(1.0, c.composer_border)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_one_composer_releases_only_its_motion() {
        let size = (800.0, 600.0);
        let scene = rune::App::new(rune::AppSpec::new(
            "Two composers",
            size,
            App::default,
            |app: &App, _| row().children(app.get::<Vec<ThreadRef>>().iter().map(base_frame)),
        ));
        let mut rt = scene.headless_runtime(size, rune::Env::default());
        let main = ThreadRef { environment: "local".into(), thread: "main".into() };
        let side = ThreadRef { thread: "side".into(), ..main.clone() };
        let threads = vec![main.clone(), side.clone()];
        let mut motion = EditorMotion::default();
        for thread in &threads {
            motion.rooms.get_mut().insert(thread.clone(), Live::new(50.0));
            motion.places.get_mut().insert(
                thread.clone(),
                EditorPlace { height: Live::new(50.0), left: 0.0, away: false, back: None },
            );
        }
        rt.state.insert(motion);
        rt.state.insert(threads);
        rt.frame(0.016);
        rt.update(|app, _| app.insert(vec![main.clone()]));
        rt.frame(0.016);
        let motion = rt.state.get::<EditorMotion>();
        assert!(motion.rooms.borrow().contains_key(&main));
        assert!(motion.places.borrow().contains_key(&main));
        assert!(!motion.rooms.borrow().contains_key(&side));
        assert!(!motion.places.borrow().contains_key(&side));
    }

    #[test]
    fn a_large_fence_is_one_spellcheck_exclusion() {
        let lines = "λ\n".repeat(4096);
        let mut edit = TextEdit::new(format!("{lines}prose")).rich();
        edit.set_blocks(vec![Block::Code; 4096]);
        let ranges = code_ranges(&edit);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 0..lines.len());
    }
}
