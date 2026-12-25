//! What a browser page asks the person: a notice, a yes or no, a line of text, files. Each answer
//! must be given exactly once, also when there is no window to ask in.

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSTextField,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string};
use objc2_web_kit::{WKFrameInfo, WKOpenPanelParameters, WKWebView};

/// Named after the site, so a page cannot pass its words off as the app's.
fn panel(mtm: MainThreadMarker, message: &NSString, frame: &WKFrameInfo) -> Retained<NSAlert> {
    let alert = NSAlert::new(mtm);
    let site = unsafe { frame.securityOrigin().host() };
    alert.setMessageText(&site);
    alert.setInformativeText(message);
    alert.addButtonWithTitle(ns_string!("OK"));
    alert
}

pub fn alert(view: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
    let Some(window) = view.window() else {
        done.call(());
        return;
    };
    let done = done.copy();
    let answered = RcBlock::new(move |_: NSModalResponse| done.call(()));
    let alert = panel(view.mtm(), message, frame);
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&answered));
}

pub fn confirm(
    view: &WKWebView,
    message: &NSString,
    frame: &WKFrameInfo,
    done: &DynBlock<dyn Fn(Bool)>,
) {
    let Some(window) = view.window() else {
        done.call((Bool::NO,));
        return;
    };
    let done = done.copy();
    let answered = RcBlock::new(move |answer: NSModalResponse| {
        done.call((Bool::new(answer == NSAlertFirstButtonReturn),));
    });
    let alert = panel(view.mtm(), message, frame);
    alert.addButtonWithTitle(ns_string!("Cancel"));
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&answered));
}

pub fn prompt(
    view: &WKWebView,
    message: &NSString,
    typed: Option<&NSString>,
    frame: &WKFrameInfo,
    done: &DynBlock<dyn Fn(*mut NSString)>,
) {
    let Some(window) = view.window() else {
        done.call((std::ptr::null_mut(),));
        return;
    };
    let alert = panel(view.mtm(), message, frame);
    alert.addButtonWithTitle(ns_string!("Cancel"));
    let size = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(260.0, 24.0));
    let field = NSTextField::initWithFrame(NSTextField::alloc(view.mtm()), size);
    if let Some(typed) = typed {
        field.setStringValue(typed);
    }
    alert.setAccessoryView(Some(&field));
    let done = done.copy();
    let answered = RcBlock::new(move |answer: NSModalResponse| {
        let text = field.stringValue();
        let text = (answer == NSAlertFirstButtonReturn).then(|| Retained::as_ptr(&text));
        done.call((text.map_or(std::ptr::null_mut(), <*const NSString>::cast_mut),));
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&answered));
}

pub fn choose_files(
    view: &WKWebView,
    wanted: &WKOpenPanelParameters,
    done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
) {
    let Some(window) = view.window() else {
        done.call((std::ptr::null_mut(),));
        return;
    };
    let panel = NSOpenPanel::openPanel(view.mtm());
    // SAFETY: plain getters on a live object, on the main thread.
    unsafe {
        panel.setAllowsMultipleSelection(wanted.allowsMultipleSelection());
        panel.setCanChooseDirectories(wanted.allowsDirectories());
    }
    let (done, chosen) = (done.copy(), panel.clone());
    let answered = RcBlock::new(move |answer: NSModalResponse| {
        let files = chosen.URLs();
        let files = (answer == NSModalResponseOK).then(|| Retained::as_ptr(&files));
        done.call((files.map_or(std::ptr::null_mut(), <*const NSArray<NSURL>>::cast_mut),));
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &answered);
}
