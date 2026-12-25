//! What the server says about device hosts and devices, and what follows from it.

use std::cmp::Reverse;
use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;
use t3_core::App;
use t3_prefs::t;
use t3_rpc::RpcError;

/// A host's id and a device's id on it.
pub type DeviceKey = (String, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Ios,
    Android,
}

impl Platform {
    pub const ALL: [Self; 2] = [Self::Ios, Self::Android];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ios => "iOS",
            Self::Android => "Android",
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostStatus {
    Disabled,
    #[default]
    Idle,
    Installing,
    Starting,
    Ready,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    #[default]
    Local,
    Ssh,
    Eas,
    Simlock,
}

impl HostKind {
    /// Settings and tools run commands on the device's own machine, which the pools do not allow.
    pub fn runs_commands(self) -> bool {
        matches!(self, Self::Local | Self::Ssh)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostState {
    pub status: HostStatus,
    pub detail: Option<String>,
    pub android_discovery_incomplete: bool,
    pub incomplete_platforms: Vec<Platform>,
}

impl HostState {
    /// Platforms whose latest list from this host may be missing devices.
    pub fn incomplete(&self) -> impl Iterator<Item = Platform> {
        Platform::ALL.into_iter().filter(|platform| {
            self.status == HostStatus::Ready
                && (self.incomplete_platforms.contains(platform)
                    || (*platform == Platform::Android && self.android_discovery_incomplete))
        })
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Availability {
    pub platform: Platform,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    pub id: String,
    pub label: String,
    pub kind: HostKind,
    #[serde(default)]
    pub platforms: Vec<Availability>,
    #[serde(default)]
    pub agent_device_installed: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub host_id: String,
    pub id: String,
    pub platform: Platform,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub booted: bool,
    #[serde(default)]
    pub physical: bool,
}

impl Device {
    pub fn key(&self) -> DeviceKey {
        (self.host_id.clone(), self.id.clone())
    }

    pub fn is(&self, key: &DeviceKey) -> bool {
        self.host_id == key.0 && self.id == key.1
    }

    pub fn stoppable(&self) -> bool {
        self.booted && !self.physical
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub thread_id: String,
    pub host_id: String,
    pub device_id: String,
    pub opened_at: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Booting {
    pub thread_id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServiceState {
    pub supports_host_retry: bool,
    pub host_status: HostStatus,
    pub host_status_detail: Option<String>,
    pub host_statuses: HashMap<String, HostState>,
    pub devices: Vec<Device>,
    pub sessions: Vec<Session>,
    pub booting_devices: Vec<Booting>,
    pub onboarding_completed: bool,
    pub agent_access_enabled: bool,
    pub hub_base_path: String,
    pub hosts: Vec<Host>,
    eas_hosts: Vec<Host>,
    simlock_hosts: Vec<Host>,
}

/// A ready host's word about how finding its devices went.
#[derive(Debug, PartialEq)]
pub struct Diagnostic {
    pub host_id: String,
    pub label: String,
    pub detail: String,
    pub incomplete: Vec<Platform>,
}

impl ServiceState {
    pub fn read(value: Value) -> Result<Self, serde_json::Error> {
        let mut state: Self = serde_json::from_value(value)?;
        state.hosts.append(&mut state.eas_hosts);
        state.hosts.append(&mut state.simlock_hosts);
        Ok(state)
    }

    pub fn host(&self, id: &str) -> Option<&Host> {
        self.hosts.iter().find(|host| host.id == id)
    }

    fn statuses(&self) -> impl Iterator<Item = HostStatus> {
        std::iter::once(self.host_status).chain(self.host_statuses.values().map(|h| h.status))
    }

    /// `host_status` is only about the server's own machine, so remote hosts count too.
    pub fn ready(&self) -> bool {
        self.statuses().any(|status| status == HostStatus::Ready)
    }

    pub fn busy(&self) -> bool {
        !self.ready()
            && self.statuses().any(|s| matches!(s, HostStatus::Installing | HostStatus::Starting))
    }

    pub fn android_uncertain(&self) -> bool {
        self.host_statuses.values().any(|h| h.incomplete().any(|p| p == Platform::Android))
    }

    /// Running devices first, then by name.
    pub fn devices_on(&self, platform: Platform) -> Vec<&Device> {
        let mut devices: Vec<&Device> =
            self.devices.iter().filter(|device| device.platform == platform).collect();
        devices.sort_by_cached_key(|device| (Reverse(device.booted), device.name.to_lowercase()));
        devices
    }

    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let read = |host: &Host| {
            let status = self.host_statuses.get(&host.id);
            let own = if host.kind == HostKind::Local { &self.host_status_detail } else { &None };
            let detail = status.and_then(|status| status.detail.as_ref()).or(own.as_ref())?;
            let ready =
                status.map_or(self.host_status, |status| status.status) == HostStatus::Ready;
            ready.then(|| Diagnostic {
                host_id: host.id.clone(),
                label: host.label.clone(),
                detail: detail.clone(),
                incomplete: status.map_or_else(Vec::new, |status| status.incomplete().collect()),
            })
        };
        self.hosts.iter().filter_map(read).collect()
    }

    /// Whether setup finds `platform` usable, and what to tell the person about it.
    pub fn platform_setup(&self, app: &App, platform: Platform) -> (bool, String) {
        let listed = self.devices.iter().any(|device| device.platform == platform);
        if platform == Platform::Android && !listed && self.android_uncertain() {
            let text =
                "The Android device list may be incomplete. Check the device host and try again.";
            return (false, t(app, text, &[]));
        }
        let offers = || {
            self.hosts.iter().flat_map(move |host| {
                host.platforms
                    .iter()
                    .filter(move |p| p.platform == platform)
                    .map(move |p| (host, p))
            })
        };
        let hosts: Vec<&Host> =
            offers().filter(|(_, p)| p.available).map(|(host, _)| host).collect();
        let Some(first) = hosts.first() else {
            let reason = offers().next().and_then(|(_, offer)| offer.reason.clone());
            return (
                false,
                reason.unwrap_or_else(|| {
                    t!(app, "{platform} support was not detected.", platform = platform.name())
                }),
            );
        };
        let status = |host: &Host| self.host_statuses.get(&host.id);
        let ready: Vec<&&Host> = hosts
            .iter()
            .filter(|host| {
                status(host).is_some_and(|status| status.status == HostStatus::Ready)
                    || (host.kind == HostKind::Local && self.host_status == HostStatus::Ready)
            })
            .collect();
        if !ready.is_empty() && !listed {
            let incomplete = |host: &&&Host| {
                status(host).is_some_and(|status| status.incomplete_platforms.contains(&platform))
            };
            let text = match platform {
                _ if ready.iter().any(incomplete) => {
                    "No {platform} devices were listed because device discovery reported a problem."
                }
                Platform::Ios => {
                    "Xcode is installed, but no iOS Simulator is available. Install a runtime in Xcode Settings → Components."
                }
                Platform::Android => {
                    "The Android SDK is installed, but no Android device was found. Connect a phone with USB debugging on, or create a virtual device in Android Studio → Device Manager."
                }
            };
            return (false, t!(app, text, platform = platform.name()));
        }
        let remote = hosts.iter().all(|host| host.kind != HostKind::Local);
        let text = match (platform, remote, first.kind) {
            (Platform::Ios, true, HostKind::Eas) => {
                "{host} starts iOS Simulators in the cloud with Expo Simulators."
            }
            (Platform::Android, true, HostKind::Eas) => {
                "{host} starts Android emulators in the cloud with Expo Simulators."
            }
            (Platform::Ios, true, _) => "Xcode and iOS Simulator are available on {host}.",
            (Platform::Ios, false, _) => "Xcode and iOS Simulator are available.",
            (Platform::Android, true, _) => "The Android SDK and Emulator are available on {host}.",
            (Platform::Android, false, _) => "The Android SDK is available.",
        };
        (true, t!(app, text, host = first.label.as_str()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub appearance: Option<String>,
    pub text_size: Option<String>,
    pub reduce_motion: Option<bool>,
    pub increase_contrast: Option<bool>,
    pub reduce_transparency: Option<bool>,
    pub show_borders: Option<bool>,
    pub voice_over: Option<bool>,
    pub liquid_glass: Option<String>,
    pub color_filter: Option<String>,
    pub network_enabled: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Foreground {
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    pub settings: Settings,
    pub foreground_app: Option<Foreground>,
}

/// An element the device's accessibility tree reports, placed from 0 to 1 on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub rect: [f32; 4],
    pub label: String,
}

const MAX_ELEMENTS: usize = 500;

/// `None` for an answer that is not a tree, so the last frames stay up.
pub fn read_elements(platform: Platform, answer: &Value) -> Option<Vec<Element>> {
    match platform {
        Platform::Ios => ios_elements(answer),
        Platform::Android => android_elements(answer),
    }
}

fn ios_elements(answer: &Value) -> Option<Vec<Element>> {
    fn rect(node: &Value) -> Option<[f32; 4]> {
        let side = |name: &str| node["frame"][name].as_f64().map(|v| v as f32);
        Some([side("x")?, side("y")?, side("width")?, side("height")?])
    }
    let roots = answer.as_array()?;
    let [_, _, width, height] = roots.iter().find_map(rect)?;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let mut waiting: Vec<&Value> = roots.iter().rev().collect();
    let mut found = Vec::new();
    while let Some(node) = waiting.pop()
        && found.len() < MAX_ELEMENTS
    {
        if let Some([x, y, w, h]) = rect(node) {
            let whole = (w - width).abs() < 0.5 && (h - height).abs() < 0.5;
            if w > 0.0 && h > 0.0 && !whole {
                let label = node["AXLabel"].as_str().filter(|label| !label.is_empty());
                found.push(Element {
                    rect: [x / width, y / height, w / width, h / height],
                    label: label.or(node["type"].as_str()).unwrap_or_default().to_owned(),
                });
            }
        }
        waiting.extend(node["children"].as_array().into_iter().flatten().rev());
    }
    Some(found)
}

fn android_elements(answer: &Value) -> Option<Vec<Element>> {
    let nodes = answer["nodes"].as_array()?;
    let bounds = |node: &Value| {
        let side = |name: &str| node["bounds"][name].as_f64().map(|v| v as f32);
        Some([side("left")?, side("top")?, side("right")?, side("bottom")?])
    };
    let [_, _, width, height] = nodes.first().and_then(bounds)?;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let read = |node: &Value| {
        let [left, top, right, bottom] = bounds(node)?;
        let rect = [left / width, top / height, (right - left) / width, (bottom - top) / height];
        let whole = rect[2] >= 0.95 && rect[3] >= 0.9;
        let word = |name: &str| node[name].as_str().filter(|text| !text.is_empty());
        let label = word("text").or(word("contentDescription"));
        let useful = label.is_some() || node["clickable"] == true;
        (rect[2] > 0.0 && rect[3] > 0.0 && !whole && useful)
            .then(|| Element { rect, label: label.unwrap_or_default().to_owned() })
    };
    Some(nodes.iter().filter_map(read).take(MAX_ELEMENTS).collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogEntry {
    pub id: String,
    pub time: String,
    pub summary: String,
}

/// Takes one message of the simulator's event log. `events` starts the list again, `event` adds to
/// it, and only the newest hundred are kept.
pub fn read_log(log: &mut Vec<LogEntry>, message: &Value) {
    let entry = |event: &Value| {
        let text = |name: &str| event[name].as_str().map(str::to_owned);
        Some(LogEntry {
            id: event["id"].as_str().map_or_else(|| event["id"].to_string(), str::to_owned),
            time: text("timestamp")?.get(11..19)?.to_owned(),
            summary: text("summary").or_else(|| text("msg")).or_else(|| text("kind"))?,
        })
    };
    if let Some(events) = message["events"].as_array() {
        *log = events.iter().filter_map(entry).collect();
    } else if let Some(event) = entry(&message["event"]) {
        log.push(event);
    }
    log.drain(..log.len().saturating_sub(100));
}

/// The sentence for a failed device call. The server sends its parts, not the text.
pub fn error_text(error: &RpcError) -> String {
    let RpcError::Failed(value) = error else { return error.to_string() };
    let word = |name: &str| value[name].as_str().unwrap_or_default();
    let (host, device, operation) = (word("hostId"), word("deviceId"), word("operation"));
    match word("_tag") {
        "DeviceHostUnavailableError" => {
            let label = value["hostLabel"].as_str();
            let label = label.map_or_else(|| format!("Device host {host}"), str::to_owned);
            format!("{label} is unavailable: {}", word("reason"))
        }
        "DevicePlatformUnavailableError" => format!(
            "{} devices are unavailable on host {host}: {}",
            word("platform"),
            word("reason")
        ),
        "DeviceNotFoundError" => format!("Device {device} was not found on host {host}."),
        "DeviceBootError" => {
            let why = match word("reason") {
                "disk_space" => "There is not enough free disk space on its device host.",
                "timeout" => "The device did not become ready in time.",
                _ => "The simulator or emulator could not start.",
            };
            let more = match word("diagnostics") {
                "" => " The device host sent no details. Try again or open another device; if it keeps failing, check the device on that host.".into(),
                details => format!("\n\n{details}"),
            };
            format!("Device {device} failed to boot: {why}{more}")
        }
        "DeviceOperationError" => {
            let why = match (word("reason"), value["exitCode"].as_i64()) {
                ("command_failed", Some(code)) => {
                    &format!("The device command failed (exit code {code}).")
                }
                ("command_failed", None) => "The device command failed.",
                ("request_failed", _) => {
                    "Could not communicate with device support. Try refreshing devices."
                }
                ("invalid_payload", _) => "The device request could not be encoded.",
                ("settings_failed", _) => "Could not read or save device settings.",
                ("package_manager_missing", _) => {
                    "Device support needs npm, which is not on the T3 server's PATH. Install npm (it comes with Node.js from nodejs.org), restart T3 Code, then retry."
                }
                _ => "The device hub could not complete the request.",
            };
            format!("Device {operation} failed: {why}")
        }
        "DeviceActionUnavailableError" if word("reason") == "helper_missing" => format!(
            "Device {operation} requires a helper missing from this install. Set up device support again."
        ),
        "DeviceActionUnavailableError" => {
            format!("Device {operation} is not supported on {}.", word("platform"))
        }
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(value: Value) -> ServiceState {
        ServiceState::read(value).unwrap()
    }

    #[test]
    fn a_remote_host_makes_a_machine_without_simulators_usable() {
        let read = |local: &str, remote: &str| {
            state(json!({ "hostStatus": local, "hostStatuses": { "mac": { "status": remote } } }))
        };
        assert!(read("failed", "ready").ready());
        assert!(!read("installing", "ready").busy(), "one ready host is enough to go on");
        assert!(read("idle", "starting").busy());
        assert!(!read("failed", "failed").busy());
    }

    #[test]
    fn devices_list_running_ones_first() {
        let device = |name: &str, booted| json!({ "hostId": "local", "id": name, "name": name, "platform": "ios", "booted": booted });
        let state = state(
            json!({ "devices": [device("b", false), device("a", false), device("Z", true)] }),
        );
        let names: Vec<&str> =
            state.devices_on(Platform::Ios).iter().map(|device| device.name.as_str()).collect();
        assert_eq!(names, ["Z", "a", "b"]);
    }

    #[test]
    fn setup_explains_each_platform() {
        let app = App::default();
        let host = |kind: &str, available: bool| {
            json!({ "id": "h", "label": "Studio", "kind": kind, "platforms": [
                { "platform": "ios", "available": available, "reason": "Needs a Mac." },
            ] })
        };
        let ios = |value: Value| state(value).platform_setup(&app, Platform::Ios);
        assert_eq!(ios(json!({ "hosts": [host("local", false)] })), (false, "Needs a Mac.".into()));
        assert_eq!(ios(json!({})), (false, "iOS support was not detected.".into()));
        assert_eq!(
            ios(json!({ "easHosts": [host("eas", true)] })),
            (true, "Studio starts iOS Simulators in the cloud with Expo Simulators.".into())
        );
        let (ready, message) =
            ios(json!({ "hostStatus": "ready", "hosts": [host("local", true)] }));
        assert!(!ready && message.starts_with("Xcode is installed, but no iOS Simulator"));
        let uncertain = state(json!({
            "hostStatuses": { "h": { "status": "ready", "androidDiscoveryIncomplete": true } }
        }));
        assert!(uncertain.platform_setup(&app, Platform::Android).1.contains("may be incomplete"));
    }

    #[test]
    fn accessibility_frames_leave_out_the_screen_itself() {
        let frame = |x, y, w, h| json!({ "x": x, "y": y, "width": w, "height": h });
        let ios = json!([{ "frame": frame(0, 0, 100, 200), "type": "Application", "children": [
            { "frame": frame(10, 20, 50, 20), "type": "Button", "AXLabel": "Go" },
            { "frame": frame(10, 60, 50, 20), "type": "Image" },
        ]}]);
        let found = read_elements(Platform::Ios, &ios).unwrap();
        assert_eq!(found[0], Element { rect: [0.1, 0.1, 0.5, 0.1], label: "Go".into() });
        assert_eq!((found.len(), found[1].label.as_str()), (2, "Image"));

        let bounds = |l, t, r, b| json!({ "left": l, "top": t, "right": r, "bottom": b });
        let android = json!({ "nodes": [
            { "bounds": bounds(0, 0, 100, 200), "clickable": true },
            { "bounds": bounds(0, 0, 50, 20), "text": "Go" },
            { "bounds": bounds(0, 0, 50, 20) },
        ]});
        let found = read_elements(Platform::Android, &android).unwrap();
        assert_eq!(found, [Element { rect: [0.0, 0.0, 0.5, 0.1], label: "Go".into() }]);
        assert_eq!(read_elements(Platform::Android, &json!({ "error": "busy" })), None);
    }

    #[test]
    fn the_event_log_keeps_the_newest_hundred() {
        let event = |n: usize| json!({ "id": n, "timestamp": "2026-12-25T09:41:00.000Z", "msg": n.to_string() });
        let mut log = Vec::new();
        read_log(&mut log, &json!({ "event": event(500) }));
        read_log(&mut log, &json!({ "events": (0..100).map(event).collect::<Vec<_>>() }));
        read_log(&mut log, &json!({ "event": event(100) }));
        assert_eq!(
            (log.len(), log[0].summary.as_str(), log[99].time.as_str()),
            (100, "1", "09:41:00")
        );
    }
}
