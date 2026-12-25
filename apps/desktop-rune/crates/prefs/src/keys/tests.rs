use super::*;

#[cfg(not(target_os = "macos"))]
fn app() -> App {
    let mut app = App::default();
    register(&mut app);
    app
}

/// Ctrl held as this platform's build reports it.
#[cfg(not(target_os = "macos"))]
fn ctrl(key: Key, shift: bool) -> KeyEvent {
    use rune::Mods;

    KeyEvent { key, mods: Mods { cmd: true, ctrl: true, shift, ..Mods::NONE } }
}

#[cfg(not(target_os = "macos"))]
fn command(app: &App, event: &KeyEvent) -> Option<String> {
    command_for(app, event, &Tx::default()).map(|command| command.to_string())
}

#[test]
#[cfg(not(target_os = "macos"))]
fn conditions_pick_between_rules_on_the_same_keys() {
    let mut app = app();
    let new = ctrl(Key::Command('n'), false);
    assert_eq!(command(&app, &new).as_deref(), Some("chat.new"));
    when(&mut app, "terminalFocus", |_, _| true);
    assert_eq!(command(&app, &new).as_deref(), Some("terminal.new"));
    assert_eq!(command(&app, &ctrl(Key::Command('b'), false)), None);
}

#[test]
#[cfg(not(target_os = "macos"))]
fn mod_enter_needs_shift_where_it_is_the_send_key() {
    let mut app = app();
    when(&mut app, "composerFocus", |_, _| true);
    when(&mut app, "turnRunning", |_, _| true);
    let (plain, shifted) = (ctrl(Key::Enter, false), ctrl(Key::Enter, true));
    assert_eq!(command(&app, &plain).as_deref(), Some("composer.sendAlternate"));
    when(&mut app, "composerRequiresModifier", |_, _| true);
    assert_eq!(command(&app, &plain), None);
    assert_eq!(command(&app, &shifted).as_deref(), Some("composer.sendAlternate"));
}

#[test]
#[cfg(not(target_os = "macos"))]
fn guards_and_suspension_leave_the_key_alone() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let mut app = app();
    app.command("commandPalette.toggle", |_, _| {
        RUNS.fetch_add(1, Ordering::Relaxed);
    });
    let palette = ctrl(Key::Command('k'), false);
    assert!(on_key(&mut app, &palette, &mut Tx::default()));
    only_when(&mut app, "commandPalette.toggle", |_, _| false);
    assert!(!on_key(&mut app, &palette, &mut Tx::default()));
    only_when(&mut app, "commandPalette.toggle", |_, _| true);
    suspend(&mut app, |_, _| true);
    assert!(!on_key(&mut app, &palette, &mut Tx::default()));
    assert_eq!(RUNS.load(Ordering::Relaxed), 1);
}

#[test]
fn a_label_is_the_rule_that_can_apply_on_the_platform() {
    let on = |command, platform| {
        chord_in(&defaults(), command, platform).map(|chord| chord.label_on(platform))
    };
    assert_eq!(on("commandPalette.toggle", KeyPlatform::Mac).as_deref(), Some("⌘K"));
    assert_eq!(on("commandPalette.toggle", KeyPlatform::Linux).as_deref(), Some("Ctrl+K"));
    assert_ne!(on("terminal.next", KeyPlatform::Mac), on("terminal.next", KeyPlatform::Linux));
    assert_eq!(on("rightPanel.new", KeyPlatform::Linux).as_deref(), Some("Ctrl+T"));
    assert_eq!(on("chat.citeSelection", KeyPlatform::Linux), None);
}

#[test]
fn a_later_rule_takes_the_keys_from_an_earlier_label() {
    let rule = |keys, command: &str| Binding {
        command: command.into(),
        chord: Chord::parse(keys).unwrap(),
        when: None,
    };
    let rules = [rule("mod+k", "a"), rule("mod+l", "a"), rule("ctrl+l", "b")];
    let find = |platform| chord_in(&rules, "a", platform).and_then(|chord| wire_text(&chord));
    assert_eq!(find(KeyPlatform::Linux).as_deref(), Some("mod+k"));
    assert_eq!(find(KeyPlatform::Mac).as_deref(), Some("mod+l"));
}

#[test]
fn server_rules_read_except_unreadable_ones_and_escape_to_stop() {
    let shortcut = |key: &str| {
        json!({"key": key, "metaKey": false, "ctrlKey": false, "shiftKey": true,
            "altKey": false, "modKey": true})
    };
    let rules = json!([
        {"command": "a", "shortcut": shortcut("arrowup")},
        {"command": "b", "shortcut": shortcut("+")},
        {"command": "c", "shortcut": shortcut("k"), "whenAst": {"type": "from-the-future"}},
        {"command": "d", "shortcut": shortcut(" ")},
        {"command": "thread.stop", "shortcut": shortcut("escape")},
    ]);
    let texts: Vec<_> = bindings_from_wire(Some(&rules))
        .iter()
        .map(|rule| (rule.command.to_string(), wire_text(&rule.chord).unwrap()))
        .collect();
    let expected = [("a", "mod+shift+arrowup"), ("b", "mod+shift++"), ("d", "mod+shift+space")];
    assert_eq!(texts, expected.map(|(command, keys)| (command.to_owned(), keys.to_owned())));
}

#[test]
#[cfg(not(target_os = "macos"))]
fn a_recorded_key_is_the_shortcut_that_matches_it() {
    let tx = Tx::default();
    let event = ctrl(Key::Command('k'), true);
    let chord = recorded(&event, &tx).unwrap();
    assert_eq!(wire_text(&chord).as_deref(), Some("mod+shift+k"));
    assert!(chord.matches_tx(&event, &tx));
}
