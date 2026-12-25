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
    let app_ = &mut app;
    t3_store::register(app_);
    t3_prefs::register_in(app_, &std::env::temp_dir().join(format!("composer-answered-{}-{n}", std::process::id())));
    t3_ui::register(app_);
    t3_machines::register(app_);
    t3_branch::register(app_);
    t3_composer_menus::register(app_);
    t3_model_picker::register(app_);
    t3_attachments::register(app_);
    t3_queue::register(app_);
    t3_requests::register(app_);
    t3_composer::register(app_);
    let thread = fixtures::fill(app_).asking;
    app.route = Route::Thread(thread.clone());
    let mut rt = Runtime::new(app, view, (900.0, 900.0), Env::new(true, 2.0));
    rt.set_system_reduced_motion(false);
    for _ in 0..60 { rt.frame(1.0 / 60.0); }
    (rt, thread)
}
fn h(rt: &Runtime<App>, k: &str) -> f32 { rt.elements().iter().find(|e| e.key.as_deref() == Some(k)).map_or(-1.0, |e| e.rect[3]) }
fn dump(rt: &Runtime<App>) { for e in rt.elements() { if let Some(k) = &e.key { if e.rect[3] > 20.0 { println!("   {k}: {:?}", e.rect); } } } }

#[test]
fn fuzz() {
    let mut seed = 7u64;
    let mut next = |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
    let mut seen = std::collections::BTreeMap::<String, (u32, Vec<String>)>::new();
    let t0 = std::time::Instant::now();
    let mut n = 0;
    while t0.elapsed().as_secs() < 45 {
        n += 1;
        let (mut rt, thread) = start(n);
        let before = h(&rt, "composer-surface");
        let mut log = vec![format!("before {before:.0}")];
        let ops = 2 + next(7);
        for i in 0..ops {
            let mode = next(3);
            let what = match i { 0 => 0, 1 => 1, _ => 2 };
            let t = thread.clone();
            rt.update(move |app: &mut App, tx: &mut Tx| {
                match mode { 0 => {} 1 => tx.animated(), _ => tx.instant() }
                match what { 0 => fixtures::resolve(app, tx, &t, "approval"), 1 => fixtures::resolve(app, tx, &t, "questions"), _ => fixtures::resolve(app, tx, &t, "none") }
            });
            log.push(format!("{}/{}", ["approval", "questions", "news"][what], ["plain", "animated", "instant"][mode as usize]));
            for _ in 0..[0, 1, 3, 40][next(4) as usize] { rt.frame(1.0 / 120.0); log.push(".".into()); }
        }
        for _ in 0..200 { rt.frame(1.0 / 60.0); }
        let key = format!("{:.0}", h(&rt, "composer-surface"));
        if !seen.contains_key(&key) { println!("== {key}"); dump(&rt); }
        let e = seen.entry(key).or_insert((0, log.clone()));
        e.0 += 1; if e.1.len() > log.len() { e.1 = log; }
    }
    println!("{n} runs\n{seen:#?}");
}
