//! WKWebView with a say in which wheel turns and keys it takes.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventPhase, NSMenu,
    NSUserInterfaceItemIdentification,
};
use objc2_foundation::NSRect;
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use rune::{Key, KeyEvent, Mods};

use super::Shared;
use crate::Event;

pub struct Ivars {
    shared: Rc<Shared>,
    /// Who the scroll under way belongs to, so it does not change hands halfway.
    gesture_is_ours: Cell<bool>,
}

define_class!(
    // SAFETY: WKWebView may be subclassed, and every override falls back to it.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "T3PageView"]
    pub struct PageView;

    impl PageView {
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            if self.page_takes(event) {
                let _: () = unsafe { msg_send![super(self), scrollWheel: event] };
            } else if let Some(next) = unsafe { self.nextResponder() } {
                next.scrollWheel(event);
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.takes_key(event)
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.note_use();
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.note_use();
            let _: () = unsafe { msg_send![super(self), keyDown: event] };
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), mouseEntered: event] };
            self.ivars().shared.tell(Event::Hovered(true));
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), mouseExited: event] };
            self.ivars().shared.tell(Event::Hovered(false));
        }

        /// A page in the chat has nowhere else to go, so its menu does not offer it.
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), willOpenMenu: menu, withEvent: event] };
            if !self.ivars().shared.framed {
                return;
            }
            for item in menu.itemArray().to_vec() {
                let name = item.identifier().map(|name| name.to_string());
                if name.is_some_and(|name| LEAVES.contains(&name.as_str())) {
                    menu.removeItem(&item);
                }
            }
        }
    }
);

const LEAVES: [&str; 9] = [
    "WKMenuItemIdentifierReload",
    "WKMenuItemIdentifierGoBack",
    "WKMenuItemIdentifierGoForward",
    "WKMenuItemIdentifierOpenLink",
    "WKMenuItemIdentifierOpenLinkInNewWindow",
    "WKMenuItemIdentifierOpenImageInNewWindow",
    "WKMenuItemIdentifierOpenFrameInNewWindow",
    "WKMenuItemIdentifierDownloadLinkedFile",
    "WKMenuItemIdentifierDownloadImage",
];

impl PageView {
    pub fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        config: &WKWebViewConfiguration,
        shared: Rc<Shared>,
    ) -> Retained<Self> {
        let ivars = Ivars { shared, gesture_is_ours: Cell::new(true) };
        let this = Self::alloc(mtm).set_ivars(ivars);
        unsafe { msg_send![super(this), initWithFrame: frame, configuration: config] }
    }

    fn takes_key(&self, event: &NSEvent) -> bool {
        if !self.has_focus() {
            return false;
        }
        let shared = &self.ivars().shared;
        if let Some(key) = key_event(event) {
            let wants = shared.wants_key.borrow().clone();
            if wants.is_some_and(|wants| wants(&key)) {
                shared.tell(Event::Key(key));
                return true;
            }
        }
        if unsafe { msg_send![super(self), performKeyEquivalent: event] } {
            return true;
        }
        // WebKit sends a key back here once the page had no use for it.
        let Some(action) = editing(event) else { return false };
        let app = NSApplication::sharedApplication(self.mtm());
        unsafe { app.sendAction_to_from(action, None, Some(self)) }
    }

    /// A framed page has a script of ours that tells, and leaves out Escape.
    fn note_use(&self) {
        let shared = &self.ivars().shared;
        if !shared.framed {
            shared.last_used.set(Some(Instant::now()));
        }
    }

    fn has_focus(&self) -> bool {
        let first = self.window().and_then(|window| window.firstResponder());
        first.is_some_and(|first| std::ptr::addr_eq(&*first, self))
    }

    /// A page in the chat gives the wheel to the conversation, except sideways or over something
    /// of its own that scrolls.
    fn page_takes(&self, event: &NSEvent) -> bool {
        let state = self.ivars();
        if !state.shared.framed {
            return true;
        }
        let no_phase = event.phase().is_empty() && event.momentumPhase().is_empty();
        let starts = no_phase || event.phase().contains(NSEventPhase::Began);
        if starts {
            let sideways = event.scrollingDeltaX().abs() > event.scrollingDeltaY().abs();
            state.gesture_is_ours.set(sideways || state.shared.takes_wheel.get());
        }
        state.gesture_is_ours.get()
    }
}

/// The editing keys, which the app's menu bar would otherwise have to carry.
fn editing(event: &NSEvent) -> Option<Sel> {
    let mods = event.modifierFlags();
    if !mods.contains(NSEventModifierFlags::Command)
        || mods.intersects(NSEventModifierFlags::Control | NSEventModifierFlags::Option)
    {
        return None;
    }
    let shift = mods.contains(NSEventModifierFlags::Shift);
    let letter = event.charactersIgnoringModifiers()?.to_string().to_lowercase();
    Some(match (letter.as_str(), shift) {
        ("c", false) => sel!(copy:),
        ("x", false) => sel!(cut:),
        ("v", false) => sel!(paste:),
        ("v", true) => sel!(pasteAsPlainText:),
        ("a", false) => sel!(selectAll:),
        ("z", false) => sel!(undo:),
        ("z", true) => sel!(redo:),
        _ => return None,
    })
}

fn key_event(event: &NSEvent) -> Option<KeyEvent> {
    let flags = event.modifierFlags();
    let command = flags.contains(NSEventModifierFlags::Command);
    let mods = Mods {
        shift: flags.contains(NSEventModifierFlags::Shift),
        cmd: command,
        alt: flags.contains(NSEventModifierFlags::Option),
        ctrl: flags.contains(NSEventModifierFlags::Control),
        logo: command,
    };
    let key = match event.keyCode() {
        36 | 76 => Key::Enter,
        48 => Key::Tab,
        51 => Key::Backspace,
        53 => Key::Escape,
        117 => Key::Delete,
        123 => Key::Left,
        124 => Key::Right,
        125 => Key::Down,
        126 => Key::Up,
        _ => {
            let typed = event.charactersIgnoringModifiers()?.to_string().to_lowercase();
            let letter = typed.chars().next()?;
            // The function keys come as letters from a private range.
            if ('\u{f700}'..='\u{f8ff}').contains(&letter) {
                return None;
            }
            if command { Key::Command(letter) } else { Key::Text(typed) }
        }
    };
    Some(KeyEvent { key, mods })
}
