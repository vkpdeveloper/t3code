//! A menu over a dialog must get the pointer, whichever of them has the lower memory slots.

use rune::{Cx, El, Env, Runtime, Tx, col, el};
use t3_core::{App, Slot};
use t3_ui::{MenuItem, context_menu, is_open, open_menu_at, register};

#[derive(Default)]
struct Scene {
    rows: usize,
    dialog: bool,
    picked: Option<&'static str>,
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let rows = (0..app.get::<Scene>().rows).map(|n| el().key(format!("row-{n}")).size(10.0, 10.0));
    app.compose(col().w_full().h_full().children(rows), cx)
}

fn dialog(app: &App, _: &mut Cx<App>) -> El {
    if !app.get::<Scene>().dialog {
        return el();
    }
    let page = el().key("dialog").absolute(0.0, 0.0).size(600.0, 400.0).role("dialog");
    let page = page.modal_tx(false, |_: &mut App, _: &mut Tx| {});
    context_menu(app, "menu", page, |menu| {
        ["First", "Second"].into_iter().fold(menu, |menu, name| {
            let pick = move |app: &mut App, _: &mut Tx| app.get_mut::<Scene>().picked = Some(name);
            menu.item(MenuItem::new(name).on_select(pick))
        })
    })
}

#[test]
fn a_menu_over_a_dialog_gets_the_click() {
    let mut app = App::default();
    register(&mut app);
    app.insert(Scene { rows: 80, ..Scene::default() });
    app.fill(Slot::Overlay("dialog"), dialog);
    let mut runtime = Runtime::new(app, view, (600.0, 400.0), Env::new(true, 1.0));
    runtime.frame(0.0);
    // The menu takes the low slots these rows leave behind.
    runtime.update(|app, _| app.get_mut::<Scene>().dialog = true);
    runtime.frame(0.0);
    runtime.update(|app, _| app.get_mut::<Scene>().rows = 40);
    runtime.frame(0.0);
    runtime.update(|app, tx| open_menu_at(app, tx, "menu", [100.0, 100.0]));
    runtime.settle_all();
    runtime.frame(0.0);

    let items = runtime.elements().into_iter().filter(|e| e.role.starts_with("menuitem"));
    let [x, y, w, h] = items.max_by(|a, b| a.rect[1].total_cmp(&b.rect[1])).unwrap().rect;
    runtime.pointer_move(x + w / 2.0, y + h - 2.0);
    runtime.pointer_down(x + w / 2.0, y + h - 2.0);
    runtime.pointer_up(x + w / 2.0, y + h - 2.0);
    runtime.frame(0.0);
    assert_eq!(runtime.state.get::<Scene>().picked, Some("Second"));
    assert!(!is_open(&runtime.state, "menu"));
}
