//! WKWebView, held in the empty view Rune keeps in place.

mod delegate;
mod panels;
mod view;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSView,
};
use objc2_foundation::{
    NSArray, NSDate, NSDictionary, NSError, NSKeyValueObservingOptions,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSSet, NSString, NSURL, NSURLRequest,
    NSUUID, ns_string,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKContentWorld, WKFindConfiguration, WKFindResult,
    WKSnapshotConfiguration, WKUserScript, WKUserScriptInjectionTime, WKWebViewConfiguration,
    WKWebsiteDataStore, WKWebsiteDataTypeCookies, WKWebsiteDataTypeDiskCache,
    WKWebsiteDataTypeFetchCache, WKWebsiteDataTypeIndexedDBDatabases,
    WKWebsiteDataTypeLocalStorage, WKWebsiteDataTypeMemoryCache,
    WKWebsiteDataTypeOfflineWebApplicationCache, WKWebsiteDataTypeServiceWorkerRegistrations,
};
use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rune::{El, NativeView};

use crate::{Content, Emit, Event, Framed, Profile, Stored, WantsKey, origin, rules};
use delegate::Delegate;
use view::PageView;

/// The name our scripts post to, in the world only they run in.
const NOTES: &str = "t3";
/// What the address bar and the tab show, watched for changes the page makes by itself.
const WATCHED: [&str; 5] = ["URL", "title", "loading", "canGoBack", "canGoForward"];
/// Sites that turn away browsers they do not know look for this at the end of the name.
const BROWSER_NAME: &str = "Version/18.0 Safari/605.1.15";

pub fn supported() -> bool {
    MainThreadMarker::new().is_some()
}

/// What the page's callbacks share with it.
struct Shared {
    emit: Emit,
    framed: bool,
    last_used: Cell<Option<Instant>>,
    /// Whether what is under the pointer scrolls or zooms with the wheel.
    takes_wheel: Cell<bool>,
    wants_key: RefCell<Option<WantsKey>>,
}

impl Shared {
    fn tell(&self, event: Event) {
        (self.emit)(event);
    }
}

pub struct Page {
    view: Retained<PageView>,
    delegate: Retained<Delegate>,
    shared: Rc<Shared>,
    dark: Cell<Option<bool>>,
}

impl Page {
    pub fn new(slot: &NativeView, content: Content, emit: Emit) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let RawWindowHandle::AppKit(handle) = slot.window_handle().ok()?.as_raw() else {
            return None;
        };
        let shared = Rc::new(Shared {
            emit,
            framed: matches!(content, Content::Framed(_)),
            last_used: Cell::new(None),
            takes_wheel: Cell::new(false),
            wants_key: RefCell::new(None),
        });
        let delegate = Delegate::new(mtm, Rc::clone(&shared), &content);
        let config = configuration(mtm, &content, &delegate);
        // SAFETY: Rune keeps the slot's view alive while the slot lives, and this runs on the main
        // thread.
        let host: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let view = PageView::new(mtm, host.bounds(), &config, Rc::clone(&shared));
        // SAFETY: the view holds its delegates weakly, and `Page` keeps them until it lets go.
        unsafe {
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            if !shared.framed {
                for name in WATCHED {
                    view.addObserver_forKeyPath_options_context(
                        &delegate,
                        &NSString::from_str(name),
                        NSKeyValueObservingOptions::empty(),
                        std::ptr::null_mut(),
                    );
                }
                view.setAllowsBackForwardNavigationGestures(true);
                view.setAllowsMagnification(true);
                if view.respondsToSelector(sel!(setInspectable:)) {
                    view.setInspectable(true);
                }
            }
        }
        if shared.framed {
            clear_background(&view);
        }
        host.addSubview(&view);
        let page = Self { view, delegate, shared, dark: Cell::new(None) };
        match content {
            Content::Framed(framed) => page.load_framed(mtm, &framed)?,
            Content::Browser(browser) => page.open(&browser.url),
        }
        Some(page)
    }

    /// The page only loads once the rules about local addresses are in place.
    fn load_framed(&self, mtm: MainThreadMarker, framed: &Framed) -> Option<()> {
        let base = NSURL::URLWithString(&NSString::from_str(&origin(&framed.url)?))?;
        let view = self.view.clone();
        let shared = Rc::clone(&self.shared);
        let page_url = framed.url.clone();
        with_rules(mtm, origin(&framed.url)?, move |rules| {
            let Some(rules) = rules else {
                let message = "The rules for this page could not be set up".to_owned();
                shared.tell(Event::Failed { url: page_url.clone(), message });
                return;
            };
            // SAFETY: plain calls on live objects, on the main thread.
            unsafe {
                view.configuration().userContentController().addContentRuleList(rules);
                view.loadHTMLString_baseURL(&NSString::from_str(crate::SHELL), Some(&base));
            }
        });
        Some(())
    }

    /// Runs a script where the page cannot see it.
    pub fn run(&self, script: &str) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        // SAFETY: plain call on a live object, on the main thread.
        unsafe {
            self.view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(script),
                None,
                &our_world(mtm),
                None,
            );
        }
    }

    pub fn open(&self, url: &str) {
        let Some(address) = NSURL::URLWithString(&NSString::from_str(url)) else {
            let message = "The address is not valid".to_owned();
            self.shared.tell(Event::Failed { url: url.to_owned(), message });
            return;
        };
        self.delegate.opening(url);
        unsafe { self.view.loadRequest(&NSURLRequest::requestWithURL(&address)) };
    }

    pub fn back(&self) {
        unsafe { self.view.goBack() };
    }

    pub fn forward(&self) {
        unsafe { self.view.goForward() };
    }

    pub fn reload(&self, fresh: bool) {
        unsafe {
            // A page that never loaded has no address to load again.
            if self.view.URL().is_none() {
                self.open(&self.delegate.last_opened());
            } else if fresh {
                self.view.reloadFromOrigin();
            } else {
                self.view.reload();
            }
        }
    }

    pub fn stop(&self) {
        unsafe { self.view.stopLoading() };
    }

    pub fn find(&self, text: &str, backwards: bool) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let shared = Rc::clone(&self.shared);
        let done = RcBlock::new(move |result: std::ptr::NonNull<WKFindResult>| {
            // SAFETY: WebKit passes a live result.
            shared.tell(Event::Found(unsafe { result.as_ref().matchFound() }));
        });
        unsafe {
            let how = WKFindConfiguration::new(mtm);
            how.setBackwards(backwards);
            how.setWraps(true);
            let text = NSString::from_str(text);
            self.view.findString_withConfiguration_completionHandler(&text, Some(&how), &done);
        }
    }

    pub fn set_zoom(&self, zoom: f32) {
        unsafe { self.view.setPageZoom(zoom.into()) };
    }

    /// There is no public way to open them, so this asks first whether the private one is there.
    /// The page's own menu has Inspect Element either way.
    pub fn toggle_developer_tools(&self) {
        // SAFETY: each selector is checked before it is sent, and none takes arguments.
        unsafe {
            if !self.view.respondsToSelector(sel!(_inspector)) {
                return;
            }
            let inspector: Option<Retained<AnyObject>> = msg_send![&*self.view, _inspector];
            let Some(inspector) = inspector else { return };
            let knows = |step| -> bool { msg_send![&*inspector, respondsToSelector: step] };
            let is_open = knows(sel!(isVisible)) && msg_send![&*inspector, isVisible];
            // Attached, they would take part of the page's place, which is Rune's to give.
            let steps: &[_] = if is_open { &[sel!(close)] } else { &[sel!(show), sel!(detach)] };
            for step in steps.iter().filter(|step| knows(**step)) {
                let _: *mut AnyObject = msg_send![&*inspector, performSelector: *step];
            }
        }
    }

    pub fn clear(&self, what: Stored) {
        let store = unsafe { self.view.configuration().websiteDataStore() };
        clear(&store, Some(what), || {});
    }

    pub fn take_picture(&self, request: std::sync::Arc<str>) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let shared = Rc::clone(&self.shared);
        let done = RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
            // SAFETY: WebKit passes a live image or null.
            shared.tell(Event::Picture(request.clone(), unsafe { image.as_ref() }.and_then(png)));
        });
        unsafe {
            let how = WKSnapshotConfiguration::new(mtm);
            how.setAfterScreenUpdates(false);
            self.view.takeSnapshotWithConfiguration_completionHandler(Some(&how), &done);
        }
    }

    pub fn focus(&self) {
        if let Some(window) = self.view.window() {
            window.makeFirstResponder(Some(&self.view));
        }
    }

    pub fn is_focused(&self) -> bool {
        let first = self.view.window().and_then(|window| window.firstResponder());
        let first = first.and_then(|responder| responder.downcast::<NSView>().ok());
        first.is_some_and(|first| first.isDescendantOf(&self.view))
    }

    pub fn last_used(&self) -> Option<Instant> {
        self.shared.last_used.get()
    }

    /// What `prefers-color-scheme` and the page's own controls follow.
    pub fn set_dark(&self, dark: bool) {
        if self.dark.replace(Some(dark)) == Some(dark) {
            return;
        }
        // SAFETY: the names are constants of the system's.
        let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
        self.view.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }

    pub fn set_wants_key(&self, wants: WantsKey) {
        *self.shared.wants_key.borrow_mut() = Some(wants);
    }

    pub fn stand_in(&self, host: El) -> El {
        host
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: undoes what `new` did, on the main thread, where `Page` always lives.
        unsafe {
            if !self.shared.framed {
                for name in WATCHED {
                    let name = NSString::from_str(name);
                    self.view.removeObserver_forKeyPath(&self.delegate, &name);
                }
            }
            self.view.setNavigationDelegate(None);
            self.view.setUIDelegate(None);
            self.view.stopLoading();
            // The controller holds the delegate strongly.
            self.view.configuration().userContentController().removeAllScriptMessageHandlers();
        }
        self.view.removeFromSuperview();
    }
}

fn our_world(mtm: MainThreadMarker) -> Retained<WKContentWorld> {
    unsafe { WKContentWorld::worldWithName(ns_string!("t3"), mtm) }
}

fn configuration(
    mtm: MainThreadMarker,
    content: &Content,
    delegate: &Delegate,
) -> Retained<WKWebViewConfiguration> {
    // SAFETY: plain setters, on the main thread, before the view exists.
    unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        let preferences = config.preferences();
        preferences.setJavaScriptCanOpenWindowsAutomatically(false);
        preferences.setElementFullscreenEnabled(true);
        match content {
            Content::Framed(framed) => {
                config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
                let scripts = config.userContentController();
                let world = our_world(mtm);
                scripts.addScriptMessageHandler_contentWorld_name(
                    ProtocolObject::from_ref(delegate),
                    &world,
                    &NSString::from_str(NOTES),
                );
                let start = WKUserScriptInjectionTime::AtDocumentStart;
                let end = WKUserScriptInjectionTime::AtDocumentEnd;
                let mut activity = include_str!("../activity.js").to_owned();
                if framed.proof.is_none() {
                    activity.push_str(include_str!("../selection.js"));
                }
                let ours = [(activity, start, false), (crate::shell_script(framed), end, true)];
                for (source, when, only_top) in ours {
                    let script =
                        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                            WKUserScript::alloc(mtm),
                            &NSString::from_str(&source),
                            when,
                            only_top,
                            &world,
                        );
                    scripts.addUserScript(&script);
                }
            }
            Content::Browser(browser) => {
                config.setWebsiteDataStore(&data_store(mtm, &browser.profile));
                config.setApplicationNameForUserAgent(Some(&NSString::from_str(BROWSER_NAME)));
                // Adds Inspect Element to the page's menu.
                if preferences.respondsToSelector(sel!(_setDeveloperExtrasEnabled:)) {
                    let _: () = msg_send![&*preferences, _setDeveloperExtrasEnabled: true];
                }
            }
        }
        config
    }
}

fn identifier(profile: &Profile) -> Option<Retained<NSUUID>> {
    let Profile::Named(id) = profile else { return None };
    let class = <WKWebsiteDataStore as objc2::ClassType>::class();
    let knows: bool =
        unsafe { msg_send![class, respondsToSelector: sel!(dataStoreForIdentifier:)] };
    if !knows {
        return None;
    }
    NSUUID::from_string(&NSString::from_str(&uuid_for(id)))
}

fn data_store(mtm: MainThreadMarker, profile: &Profile) -> Retained<WKWebsiteDataStore> {
    if *profile == Profile::Main {
        return unsafe { WKWebsiteDataStore::defaultDataStore(mtm) };
    }
    if let Some(id) = identifier(profile) {
        return unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm) };
    }
    // macOS 13 can only keep named profiles in memory.
    thread_local! {
        static PRIVATE: RefCell<HashMap<Profile, objc2::rc::Weak<WKWebsiteDataStore>>> =
            RefCell::default();
    }
    PRIVATE.with_borrow_mut(|kept| {
        if let Some(store) = kept.get(profile).and_then(objc2::rc::Weak::load) {
            return store;
        }
        kept.retain(|_, store| store.load().is_some());
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        kept.insert(profile.clone(), objc2::rc::Weak::from_retained(&store));
        store
    })
}

fn clear(store: &WKWebsiteDataStore, what: Option<Stored>, done: impl Fn() + 'static) {
    // Match the storage types in desktop's BrowserSession.clearCookies.
    unsafe {
        let cookies = [
            WKWebsiteDataTypeCookies,
            WKWebsiteDataTypeLocalStorage,
            WKWebsiteDataTypeIndexedDBDatabases,
            WKWebsiteDataTypeServiceWorkerRegistrations,
            WKWebsiteDataTypeFetchCache,
        ];
        let cache = [
            WKWebsiteDataTypeDiskCache,
            WKWebsiteDataTypeMemoryCache,
            WKWebsiteDataTypeOfflineWebApplicationCache,
        ];
        let names = match what {
            Some(Stored::Cookies) => NSSet::from_slice(&cookies),
            Some(Stored::Cache) => NSSet::from_slice(&cache),
            None => NSSet::from_slice(&[cookies.as_slice(), cache.as_slice()].concat()),
        };
        store.removeDataOfTypes_modifiedSince_completionHandler(
            &names,
            &NSDate::distantPast(),
            &RcBlock::new(done),
        );
    }
}

pub fn clear_profile(profile: &Profile, remove: bool, done: impl Fn(bool) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return done(false) };
    if remove && let Some(id) = identifier(profile) {
        let removed = RcBlock::new(move |error: *mut NSError| done(error.is_null()));
        // A profile which has never run has no store to delete.
        let found = RcBlock::new(move |ids: std::ptr::NonNull<NSArray<NSUUID>>| unsafe {
            if ids.as_ref().containsObject(&id) {
                WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
                    &id, &removed, mtm,
                );
            } else {
                removed.call((std::ptr::null_mut(),));
            }
        });
        unsafe { WKWebsiteDataStore::fetchAllDataStoreIdentifiers(&found, mtm) };
    } else {
        clear(&data_store(mtm, profile), None, move || done(true));
    }
}

/// A profile's id is a UUID already, or a word that always gives the same one.
fn uuid_for(id: &str) -> String {
    if NSUUID::from_string(&NSString::from_str(id)).is_some() {
        return id.to_owned();
    }
    // FNV-1a, twice with different starts.
    let hash = |start: u64| {
        id.bytes().fold(start, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
    };
    let (high, low) = (hash(0xcbf2_9ce4_8422_2325), hash(0x8422_2325_cbf2_9ce4));
    let hex = format!("{high:016x}{low:016x}");
    [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-")
}

/// Lets what the window draws behind the page show until the page paints.
fn clear_background(view: &PageView) {
    if view.respondsToSelector(sel!(_setDrawsBackground:)) {
        let _: () = unsafe { msg_send![view, _setDrawsBackground: false] };
    }
}

type Rules = Retained<WKContentRuleList>;

/// The rules for pages of one server, made once and kept while the app runs.
fn with_rules(
    mtm: MainThreadMarker,
    server: String,
    then: impl Fn(Option<&WKContentRuleList>) + 'static,
) {
    thread_local! {
        static READY: RefCell<HashMap<String, Rules>> = RefCell::default();
    }
    if let Some(rules) = READY.with_borrow(|ready| ready.get(&server).cloned()) {
        then(Some(&rules));
        return;
    }
    let source = rules::local_addresses(&format!("{server}api/assets/"));
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
        then(None);
        return;
    };
    let name = format!("t3-pages-{}", uuid_for(&server));
    let done = RcBlock::new(move |rules: *mut WKContentRuleList, _: *mut NSError| {
        // SAFETY: WebKit passes a live list or null.
        let rules = unsafe { Retained::retain(rules) };
        if let Some(rules) = &rules {
            READY.with_borrow_mut(|ready| ready.insert(server.clone(), rules.clone()));
        }
        then(rules.as_deref());
    });
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str(&name)),
            Some(&NSString::from_str(&source)),
            Some(&done),
        );
    }
}

fn png(image: &NSImage) -> Option<Vec<u8>> {
    let bitmap = NSBitmapImageRep::imageRepWithData(&*image.TIFFRepresentation()?)?;
    let options = NSDictionary::new();
    // SAFETY: no options, so none of a wrong type.
    let data =
        unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &options)? };
    Some(data.to_vec())
}
