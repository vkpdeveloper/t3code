//! A command with its output, exit code and how long it took.

use rune::{El, TextStyle, col, row, text};
use rune_kit::{AnsiPalette, LogView};
use t3_core::App;
use t3_prefs::t;
use t3_store::{CommandExecution, Item};
use t3_ui::{ButtonSize, copy_button, copy_marked, font, is_copied, motion, text_button};
use t3_ui::{SplitAxis, SplitHandle};

use super::Open;
use crate::look;
use crate::state::{self, Work};

const OUTPUT_HEIGHT: f32 = 320.0;
const PAD_Y: f32 = 8.0;
const SMALLEST: f32 = 48.0;
const LARGEST: f32 = 640.0;
/// Lines of the command shown at first.
const COMMAND_LINES: usize = 4;

pub fn draw(app: &App, open: &Open, item: &Item, body: &CommandExecution) -> El {
    let panel = look::panel(app)
        .key(format!("{}-panel", open.key))
        .hover_group()
        .child(header(app, open, item, body))
        .children(output(app, open, item, body));
    // The panel clips to its corners, which would cut the edge's grip off.
    let has_output = !app.get::<Work>().log(open.key).is_empty();
    let edge = has_output
        .then(|| col().pin(Some(8.0), None, Some(8.0), Some(0.0)).child(resize_edge(app, open)));
    col().w_full().child(panel).children(edge)
}

fn header(app: &App, open: &Open, item: &Item, body: &CommandExecution) -> El {
    let c = &app.colors;
    let style = look::code_font(app);
    let command = body.input.trim_end();
    let is_long = command.lines().count() > COMMAND_LINES || command.len() > 480;
    let whole = open.row.whole_command || !is_long;
    let words = rune::memo(
        format!("{}-command", open.key),
        (item.revision, whole, style.size.to_bits()),
        || {
            let spans = look::syntax(app, Some("bash"), command);
            let words = rune::rich(command.to_owned(), spans)
                .font(style)
                .color(c.text)
                .wrap_anywhere()
                .selectable(true)
                .w_full();
            if whole { words } else { words.max_lines(COMMAND_LINES) }
        },
    );
    let mut side = row().h(style.line_height).items_center().gap(10.0);
    let input = body.input.clone();
    let copy = copy_button(
        app,
        &format!("{}-copy", open.key),
        &t(app, "Copy command", &[]),
        ButtonSize::Tiny,
        move |_| input.clone(),
    );
    side = side.child(motion::reveal_on_hover(copy, format!("{}-panel", open.key)));
    if let Some(code) = body.exit_code.filter(|code| *code != 0) {
        let code = code.to_string();
        let exit = t(app, "exit {code}", &[("code", code.into())]);
        side = side.child(text(exit).font(small_mono()).color(c.error));
    }
    if let (Some(from), Some(to), false) =
        (item.started_at, item.completed_at, item.status.is_active())
    {
        let took = t3_prefs::tr(app).duration((to.0 - from.0).max(0));
        side = side.child(text(took).font(font::SMALL.features("'tnum' 1")).color(c.text_faint));
    }
    let target = open.key.to_owned();
    let toggle = is_long.then(|| {
        let label = if whole { "Show less" } else { "Show more" };
        text_button(app, format!("{}-whole", open.key), t(app, label, &[]), move |app, tx| {
            state::change(app, tx, &target, |row| row.whole_command = !row.whole_command);
        })
    });
    row()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .items_start()
        .fill(c.raised)
        .child(text("$").font(style).color(c.text_faint).selectable(false))
        .child(col().grow(1.0).w(0.0).gap(4.0).items_start().child(words).children(toggle))
        .child(side)
}

fn small_mono() -> TextStyle {
    TextStyle::new(11.5, 400.0).lh(17.0).mono()
}

fn output(app: &App, open: &Open, item: &Item, body: &CommandExecution) -> Vec<El> {
    let running = item.status.is_active();
    let live = open.row.live.as_ref();
    let is_empty = app.get::<Work>().log(open.key).is_empty();
    let error = live.and_then(|live| live.error.as_ref()).filter(|_| is_empty);
    let waiting = live.is_some_and(|live| !live.received);
    let saved = match live {
        Some(live) if live.received => live.saved.clone(),
        _ => body.saved_output_path.clone().map(Some),
    };
    let separator = || t3_ui::separator(app);
    if is_empty && saved.is_none() {
        let words = if let Some(error) = error {
            let words = t(app, "Couldn't load output: {error}", &[("error", error.into())]);
            look::note(app, &words, app.colors.error)
        } else if waiting || open.loading {
            look::aside(app, &t(app, "Loading output…", &[]))
        } else if running {
            return Vec::new();
        } else if body.output_omitted {
            look::aside(app, &t(app, "Output is no longer available.", &[]))
        } else {
            look::aside(app, &t(app, "No output.", &[]))
        };
        return vec![separator(), row().w_full().px(12.0).py(8.0).child(words)];
    }

    let mut parts = vec![separator()];
    if live.is_some_and(|live| live.received && live.truncated) {
        let words = look::aside(app, &t(app, "Earlier output not shown", &[]));
        parts.push(row().w_full().px(12.0).pt(8.0).pb(2.0).child(words));
    }
    if !is_empty {
        let (target, copied) = (open.key.to_owned(), open.key.to_owned());
        let view = LogView::new(move |app: &App| app.get::<Work>().log(&target))
            .style(look::code_font(app))
            .palette(AnsiPalette::from_kit(&app.kit).with_default_fg(app.colors.text_muted))
            .wrap(true)
            .wrap_anywhere(true)
            .stick_bottom(true)
            .plain()
            .pad_x(12.0)
            .pad_y(PAD_Y)
            .scroll_bar()
            .label(t(app, "Output", &[]));
        let view = match open.row.height {
            Some(height) => view.height(height),
            None => view.max_height(OUTPUT_HEIGHT),
        };
        let copy = copy_button(
            app,
            &format!("{}-copy-output", open.key),
            &t(app, "Copy", &[]),
            ButtonSize::Tiny,
            move |app| app.get::<Work>().log(&copied).plain_text().to_string(),
        );
        parts.push(
            col()
                .key(format!("{}-output", open.key))
                .w_full()
                .hover_group()
                .child(view.build(app, &app.kit))
                .child(motion::reveal_on_hover(
                    row().absolute(0.0, 6.0).w_full().pr(10.0).justify_end().child(copy),
                    format!("{}-output", open.key),
                )),
        );
    }
    if let Some(path) = saved {
        parts.push(cut_short(app, open, path));
    }
    parts
}

fn cut_short(app: &App, open: &Open, path: Option<String>) -> El {
    let key = format!("{}-log-path", open.key);
    let line = row()
        .w_full()
        .px(12.0)
        .pb(8.0)
        .gap(8.0)
        .child(look::aside(app, &t(app, "Output truncated", &[])));
    let Some(path) = path else { return line };
    let label = if is_copied(app, &key) { "Copied" } else { "Copy log path" };
    let (help, marked) = (path.clone(), key.clone());
    let button = text_button(app, key, t(app, label, &[]), move |app, tx| {
        copy_marked(app, tx, &marked, path.clone());
    });
    line.child(button.help(help))
}

/// The panel's lower edge, which makes the output taller or shorter.
fn resize_edge(app: &App, open: &Open) -> El {
    let target = open.key.to_owned();
    let lines = app.get::<Work>().log(open.key).line_count() as f32;
    let whole = lines * look::code_font(app).line_height + 2.0 * PAD_Y;
    let height = open.row.height.unwrap_or(whole.clamp(SMALLEST, OUTPUT_HEIGHT));
    SplitHandle::new(format!("{}-edge", open.key), SplitAxis::Vertical, height, SMALLEST..=LARGEST)
        .reset(OUTPUT_HEIGHT)
        .on_resize(move |app, height, _, tx| {
            state::change(app, tx, &target, |row| row.height = Some(height));
        })
        .build(app)
        .label(t(app, "Resize command output", &[]))
}
