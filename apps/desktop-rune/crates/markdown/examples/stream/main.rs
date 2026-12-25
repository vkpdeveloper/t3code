//! Times a frame while a reply grows, with `T3_LINES` (2000 unless set) of it already there.
//! Headless, so without the GPU's part. Build it with `--release`.

use std::time::Instant;

use rune::{Cx, El, Env, Runtime, ScrollSpec, col};
use t3_core::App;

const SECTION: &str = include_str!("../markdown-scene/sample.md");
const FRAMES: usize = 600;

struct Reply {
    text: String,
    shown: usize,
}

fn main() {
    let lines = std::env::var("T3_LINES").ok().and_then(|n| n.parse().ok()).unwrap_or(2000);
    let mut text = String::new();
    while text.lines().count() < lines {
        text.push_str(SECTION);
        text.push('\n');
    }
    let shown = text.len();
    while text.len() < shown + FRAMES * 9 {
        text.push_str(SECTION);
        text.push('\n');
    }
    let mut app = App::default();
    t3_ui::register(&mut app);
    t3_prefs::register_in(&mut app, &std::env::temp_dir().join("t3-markdown-stream"));
    t3_store::register(&mut app);
    t3_markdown::register(&mut app);
    println!(
        "{} lines, {} KB before the first timed frame",
        text[..shown].lines().count(),
        shown / 1024
    );
    app.insert(Reply { text, shown });

    let mut runtime = Runtime::new(app, view, (900.0, 700.0), Env::new(true, 1.0));
    let start = Instant::now();
    runtime.frame(0.0);
    println!("first frame {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    runtime.update(|_, tx| tx.scroll_to_bottom("page"));
    for _ in 0..60 {
        runtime.frame(1.0 / 60.0);
    }

    let mut times = Vec::with_capacity(FRAMES);
    let (mut shaped, mut nodes) = (0, 0);
    for _ in 0..FRAMES {
        let start = Instant::now();
        runtime.update(|app, _| {
            let reply = app.get_mut::<Reply>();
            reply.shown = reply.text.ceil_char_boundary(reply.shown + 9);
        });
        runtime.frame(1.0 / 60.0);
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        shaped += runtime.stats.shaped;
        nodes = runtime.stats.layout_nodes;
    }
    times.sort_unstable_by(f64::total_cmp);
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
    println!(
        "streaming frame p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms; {:.1} texts shaped a frame, {nodes} nodes",
        at(0.5),
        at(0.95),
        at(1.0),
        f64::from(shaped) / FRAMES as f64,
    );
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let reply = app.get::<Reply>();
    let message = t3_markdown::markdown(app, cx, "reply", &reply.text[..reply.shown], true, None);
    let page = col().w_full().max_w(840.0).self_center().px(20.0).child(message);
    col().key("page").w_full().h_full().scroll(ScrollSpec { stick_bottom: true }).child(page)
}
