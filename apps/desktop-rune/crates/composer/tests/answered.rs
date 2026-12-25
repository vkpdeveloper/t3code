use rune::{Cx, El, Env, Runtime, Tx, col, el};
use t3_core::{App, Route, Slot, ThreadRef};
use t3_store::fixtures;

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let composer = app.slot(&Slot::Composer, cx).unwrap_or_else(el);
    let page = col().w_full().h_full().child(el().grow(1.0)).child(composer);
    app.compose(page, cx)
}

fn start(n: u32) -> (Runtime<App>, ThreadRef) {
    let mut app = App::default();
    t3_store::register(&mut app);
    t3_prefs::register_in(
        &mut app,
        &std::env::temp_dir().join(format!("composer-answered-{}-{n}", std::process::id())),
    );
    t3_ui::register(&mut app);
    t3_machines::register(&mut app);
    t3_branch::register(&mut app);
    t3_composer_menus::register(&mut app);
    t3_model_picker::register(&mut app);
    t3_attachments::register(&mut app);
    t3_queue::register(&mut app);
    t3_requests::register(&mut app);
    t3_composer::register(&mut app);
    let thread = fixtures::fill(&mut app).asking;
    app.route = Route::Thread(thread.clone());
    let mut rt = Runtime::new(app, view, (900.0, 900.0), Env::new(true, 2.0));
    rt.set_system_reduced_motion(false);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    (rt, thread)
}

fn height(rt: &Runtime<App>, key: &str) -> f32 {
    rt.elements().iter().find(|it| it.key.as_deref() == Some(key)).map_or(-1.0, |it| it.rect[3])
}

/// Runs some frames, in which the box may only get lower.
fn settle(rt: &mut Runtime<App>, frames: u32) {
    let mut before = height(rt, "composer-surface");
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
        let now = height(rt, "composer-surface");
        assert!(now <= before + 0.5, "the box grew from {before} to {now}");
        before = now;
    }
}

#[test]
fn the_box_closes_over_answered_questions() {
    // Both at once, then one after the other.
    for apart in [0, 40] {
        let (mut rt, thread) = start(apart);
        let card = format!("requests-{}-{}", thread.environment, thread.thread);
        assert!(height(&rt, &card) > 100.0);
        for request in ["approval", "questions"] {
            let thread = thread.clone();
            rt.update(move |app: &mut App, tx: &mut Tx| {
                fixtures::resolve(app, tx, &thread, request);
            });
            settle(&mut rt, apart);
        }
        settle(&mut rt, 60);
        assert_eq!(height(&rt, &card), 0.0);
        assert_eq!(rt.live_only_warnings(), [] as [String; 0]);
    }
}
