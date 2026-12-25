//! What the page asks of the app: where it may go, what it may use, and what it tells us.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::NSEventModifierFlags;
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSHTTPURLResponse, NSKeyValueChangeKey, NSObject,
    NSObjectProtocol, NSString, NSURL, NSURLResponse, ns_string,
};
use objc2_web_kit::{
    WKDownload, WKDownloadDelegate, WKFrameInfo, WKMediaCaptureType, WKNavigation,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters, WKPermissionDecision,
    WKScriptMessage, WKScriptMessageHandler, WKSecurityOrigin, WKUIDelegate,
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWindowFeatures,
};

use super::{Shared, panels};
use crate::{Content, Event, Gone, Permissions, State, read_note};

pub struct Ivars {
    shared: Rc<Shared>,
    /// The one page a frame may show, without its fragment. Empty in the browser.
    page: String,
    permissions: Permissions,
    /// Our own document around the page loads once and never again.
    shell_loaded: Cell<bool>,
    last_opened: RefCell<String>,
    downloads: RefCell<Vec<(Retained<WKDownload>, PathBuf)>>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this type has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "T3PageDelegate"]
    pub struct Delegate;

    impl Delegate {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            _: Option<&NSString>,
            object: Option<&AnyObject>,
            _: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _: *mut std::ffi::c_void,
        ) {
            if let Some(view) = object.and_then(|object| object.downcast_ref::<WKWebView>()) {
                self.tell_state(view);
            }
        }
    }

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKScriptMessageHandler for Delegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive_message(&self, _: &WKUserContentController, message: &WKScriptMessage) {
            let body = unsafe { message.body() };
            let Ok(body) = body.downcast::<NSString>() else { return };
            let is_top = unsafe { message.frameInfo().isMainFrame() };
            self.heard(&body.to_string(), is_top);
        }
    }

    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(
            &self,
            _: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let policy = if self.ivars().shared.framed {
                self.framed_policy(action)
            } else {
                self.browser_policy(action)
            };
            decide.call((policy,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _: &WKWebView,
            answer: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let shows = unsafe { answer.canShowMIMEType() };
            let response = unsafe { answer.response() };
            let framed = self.ivars().shared.framed;
            let policy = if framed && !shows {
                WKNavigationResponsePolicy::Cancel
            } else if !framed && (!shows || is_attachment(&response)) {
                WKNavigationResponsePolicy::Download
            } else {
                WKNavigationResponsePolicy::Allow
            };
            decide.call((policy,));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_to_start(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn did_crash(&self, _: &WKWebView) {
            self.ivars().shared.tell(Event::Crashed);
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(
            &self,
            _: &WKWebView,
            _: &WKNavigationAction,
            download: &WKDownload,
        ) {
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(
            &self,
            _: &WKWebView,
            _: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }
    }

    unsafe impl WKUIDelegate for Delegate {
        /// A second window becomes a tab, which the app opens. The page gets no handle to it.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_window(
            &self,
            _: &WKWebView,
            _: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let shared = &self.ivars().shared;
            if let Some(url) = address(action).filter(|_| !shared.framed) {
                shared.tell(Event::OpenElsewhere(url));
            }
            None
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(
            &self,
            view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn()>,
        ) {
            panels::alert(view, message, frame, done);
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(
            &self,
            view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(Bool)>,
        ) {
            panels::confirm(view, message, frame, done);
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(
            &self,
            view: &WKWebView,
            message: &NSString,
            typed: Option<&NSString>,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            panels::prompt(view, message, typed, frame, done);
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn decide_capture(
            &self,
            _: &WKWebView,
            _: &WKSecurityOrigin,
            _: &WKFrameInfo,
            kind: WKMediaCaptureType,
            decide: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let Permissions { camera, microphone, .. } = self.ivars().permissions;
            let declared = match kind {
                WKMediaCaptureType::Camera => camera,
                WKMediaCaptureType::Microphone => microphone,
                _ => camera && microphone,
            };
            let asks = declared || !self.ivars().shared.framed;
            decide.call((if asks {
                WKPermissionDecision::Prompt
            } else {
                WKPermissionDecision::Deny
            },));
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            view: &WKWebView,
            wanted: &WKOpenPanelParameters,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            panels::choose_files(view, wanted, done);
        }
    }

    unsafe impl WKDownloadDelegate for Delegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn choose_place(
            &self,
            download: &WKDownload,
            _: &NSURLResponse,
            name: &NSString,
            done: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let Some(path) = free_path(&name.to_string()) else {
                self.ivars().shared.tell(Event::DownloadFailed(name.to_string()));
                done.call((std::ptr::null_mut(),));
                return;
            };
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            self.ivars().downloads.borrow_mut().push((download.retain(), path));
            done.call((Retained::as_ptr(&url).cast_mut(),));
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_finished(&self, download: &WKDownload) {
            if let Some(path) = self.end_download(download) {
                self.ivars().shared.tell(Event::Downloaded(path));
            }
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(
            &self,
            download: &WKDownload,
            _: &NSError,
            _: Option<&objc2_foundation::NSData>,
        ) {
            if let Some(path) = self.end_download(download) {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.ivars().shared.tell(Event::DownloadFailed(name));
            }
        }
    }
);

impl Delegate {
    pub fn new(mtm: MainThreadMarker, shared: Rc<Shared>, content: &Content) -> Retained<Self> {
        let (page, permissions) = match content {
            Content::Framed(framed) => (without_fragment(&framed.url), framed.permissions),
            Content::Browser(_) => (String::new(), Permissions::default()),
        };
        let ivars = Ivars {
            shared,
            page,
            permissions,
            shell_loaded: Cell::new(false),
            last_opened: RefCell::default(),
            downloads: RefCell::default(),
        };
        let this = Self::alloc(mtm).set_ivars(ivars);
        unsafe { msg_send![super(this), init] }
    }

    pub fn opening(&self, url: &str) {
        url.clone_into(&mut self.ivars().last_opened.borrow_mut());
    }

    pub fn last_opened(&self) -> String {
        self.ivars().last_opened.borrow().clone()
    }

    fn heard(&self, note: &str, is_top: bool) {
        let shared = &self.ivars().shared;
        let Some((kind, data)) = read_note(note) else { return };
        // Only our own document speaks for the page. What the frames in it say is about input.
        let event = match (kind.as_str(), is_top) {
            ("active", _) => {
                shared.last_used.set(Some(Instant::now()));
                return;
            }
            ("wheel", _) => {
                shared.takes_wheel.set(data == true);
                return;
            }
            ("escape", _) => Event::Escape,
            ("message", true) => Event::Message(data.to_string()),
            ("loaded", true) => Event::Loaded,
            ("gone", true) if data == "navigated" => Event::Gone(Gone::Navigated),
            ("gone", true) => Event::Gone(Gone::Missing),
            _ => return,
        };
        shared.tell(event);
    }

    /// The frame around the page loads once, and the page never goes anywhere else.
    fn framed_policy(&self, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        let state = self.ivars();
        let allow = |yes: bool| {
            if yes { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel }
        };
        let Some(target) = (unsafe { action.targetFrame() }) else { return allow(false) };
        if unsafe { target.isMainFrame() } {
            return allow(!state.shell_loaded.replace(true));
        }
        let shown = unsafe { target.request() }.URL().and_then(|url| url.absoluteString());
        let is_page = shown.is_some_and(|url| without_fragment(&url.to_string()) == state.page);
        let stays = address(action).is_some_and(|url| without_fragment(&url) == state.page);
        allow(!is_page || stays)
    }

    fn browser_policy(&self, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        let state = self.ivars();
        if unsafe { action.shouldPerformDownload() } {
            return WKNavigationActionPolicy::Download;
        }
        let Some(url) = address(action) else { return WKNavigationActionPolicy::Cancel };
        let is_link = unsafe { action.navigationType() } == WKNavigationType::LinkActivated;
        let scheme = url.split(':').next().unwrap_or_default().to_ascii_lowercase();
        let shows = ["http", "https", "about", "blob", "data", "javascript"];
        let new_tab =
            unsafe { action.modifierFlags() }.contains(NSEventModifierFlags::Command) && is_link;
        if shows.contains(&scheme.as_str()) && !new_tab {
            let is_top =
                unsafe { action.targetFrame() }.is_some_and(|frame| unsafe { frame.isMainFrame() });
            if is_top {
                self.opening(&url);
            }
            return WKNavigationActionPolicy::Allow;
        }
        // Mail, phone and other apps' links, only when the person pressed one.
        if is_link && scheme != "file" {
            state.shared.tell(Event::OpenElsewhere(url));
        }
        WKNavigationActionPolicy::Cancel
    }

    fn failed(&self, error: &NSError) {
        const CANCELLED: isize = -999;
        // A load that turned into a download, or that a rule of ours stopped.
        const INTERRUPTED: isize = 102;
        if matches!(error.code(), CANCELLED | INTERRUPTED) {
            return;
        }
        let failing = error.userInfo().objectForKey(ns_string!("NSErrorFailingURLStringKey"));
        let url = failing.and_then(|url| url.downcast::<NSString>().ok());
        let url = url.map_or_else(|| self.last_opened(), |url| url.to_string());
        let message = error.localizedDescription().to_string();
        self.ivars().shared.tell(Event::Failed { url, message });
    }

    fn tell_state(&self, view: &WKWebView) {
        // SAFETY: plain getters, on the main thread.
        let state = unsafe {
            State {
                url: view
                    .URL()
                    .and_then(|url| url.absoluteString())
                    .map_or_else(|| self.last_opened(), |url| url.to_string()),
                title: view.title().map(|title| title.to_string()).unwrap_or_default(),
                loading: view.isLoading(),
                can_go_back: view.canGoBack(),
                can_go_forward: view.canGoForward(),
            }
        };
        self.ivars().shared.tell(Event::State(state));
    }

    fn end_download(&self, download: &WKDownload) -> Option<PathBuf> {
        let mut downloads = self.ivars().downloads.borrow_mut();
        let at = downloads.iter().position(|(known, _)| std::ptr::eq(&**known, download))?;
        Some(downloads.swap_remove(at).1)
    }
}

fn address(action: &WKNavigationAction) -> Option<String> {
    let url = unsafe { action.request() }.URL()?;
    Some(url.absoluteString()?.to_string())
}

fn without_fragment(url: &str) -> String {
    url.split('#').next().unwrap_or_default().to_owned()
}

fn is_attachment(response: &NSURLResponse) -> bool {
    let Some(response) = response.downcast_ref::<NSHTTPURLResponse>() else { return false };
    let field = response.valueForHTTPHeaderField(ns_string!("Content-Disposition"));
    field.is_some_and(|value| {
        value.to_string().trim_start().to_ascii_lowercase().starts_with("attachment")
    })
}

/// A name in the Downloads folder nothing has yet: `report.pdf`, then `report 2.pdf`.
fn free_path(name: &str) -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("HOME")?).join("Downloads");
    let name = Path::new(name).file_name()?.to_string_lossy().into_owned();
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() => (stem.to_owned(), format!(".{ending}")),
        _ => (name.clone(), String::new()),
    };
    let numbered = (2..1000).map(|count| folder.join(format!("{stem} {count}{ending}")));
    std::iter::once(folder.join(&name)).chain(numbered).find(|path| !path.exists())
}
