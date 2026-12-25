//! Times whole frames without a window: while a reply streams in, and while the thread scrolls.

use std::time::{Duration, Instant};

use rune::{AppSpec, Cx, El, Env, Runtime};
use t3_core::App;

const FRAMES: usize = 400;

pub fn run(size: (f32, f32), setup: fn(&mut App), view: fn(&App, &mut Cx<App>) -> El) {
    let app = rune::App::new(AppSpec::new("Timeline", size, App::default, view));
    let handle = app.handle();
    let app = app.init(move || {
        let mut app = App::default();
        app.handle = Some(handle);
        setup(&mut app);
        app
    });
    let mut runtime = app.headless_runtime(size, Env::new(true, 1.0));
    // The thread arrives over a socket, then has to settle.
    for _ in 0..120 {
        runtime.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(16));
    }
    println!("{} nodes on screen", runtime.stats.layout_nodes);
    measure("streaming", &mut runtime, |_, _| {});
    let middle = (size.0 / 2.0, size.1 / 2.0);
    measure("scrolling", &mut runtime, |runtime, at| {
        let up = at % 200 < 140;
        runtime.wheel(middle.0, middle.1, if up { 90.0 } else { -90.0 });
    });
}

fn measure(
    what: &str,
    runtime: &mut Runtime<App>,
    mut before: impl FnMut(&mut Runtime<App>, usize),
) {
    let mut times = Vec::with_capacity(FRAMES);
    for at in 0..FRAMES {
        let start = Instant::now();
        before(runtime, at);
        runtime.frame(1.0 / 60.0);
        let took = start.elapsed();
        times.push(took.as_secs_f64() * 1000.0);
        std::thread::sleep(Duration::from_millis(16).saturating_sub(took));
    }
    times.sort_unstable_by(f64::total_cmp);
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
    println!("{what}: p50 {:.2} ms, p95 {:.2} ms, worst {:.2} ms", at(0.5), at(0.95), at(1.0));
}
