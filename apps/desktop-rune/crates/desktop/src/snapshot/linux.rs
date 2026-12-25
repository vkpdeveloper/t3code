//! Asks the desktop portal for the window in front. A desktop that cannot pick it on its own shows
//! its own screenshot dialog instead.

use std::time::Duration;

use rune_dbus::{Connection, MatchRule, ObjectPath, Value, VarDict};
use rune_url::Url;

use super::Picture;

const BUS: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SCREENSHOT: &str = "org.freedesktop.portal.Screenshot";
const REQUEST: &str = "org.freedesktop.portal.Request";
const ACTIVE_WINDOW: u32 = 8;
const CALL: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(120);

pub fn available() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || std::env::var_os("XDG_RUNTIME_DIR").is_some()
}

pub fn capture() -> Result<Picture, String> {
    let bus = Connection::session().map_err(|_| "Try the capture again.")?;
    let property = |name: &str| bus.get_property::<u32>(BUS, PATH, SCREENSHOT, name, CALL);
    let picks_window = property("version").unwrap_or(0) >= 3
        && property("AvailableTargets").unwrap_or(0) & ACTIVE_WINDOW != 0;

    // The answer can come before the call returns, so listen first.
    let rule = MatchRule::signal()
        .interface(REQUEST)
        .member("Response")
        .path_namespace("/org/freedesktop/portal/desktop/request");
    let answers = bus.subscribe(rule, CALL).map_err(|error| error.to_string())?;
    let token = format!("t3code_{}_{}", std::process::id(), t3_store::Timestamp::now().0);
    let mut options = VarDict::new();
    options.insert("handle_token".into(), Value::Str(token));
    options.insert("interactive".into(), Value::Bool(!picks_window));
    options.insert("modal".into(), Value::Bool(false));
    if picks_window {
        options.insert("target".into(), Value::U32(ACTIVE_WINDOW));
    }
    let reply = bus
        .call_message_with_options(
            Some(BUS),
            PATH,
            Some(SCREENSHOT),
            "Screenshot",
            &("", options),
            CALL,
            None,
            false,
        )
        .map_err(|_| "Your desktop did not allow the snapshot.")?;
    let portal = reply.header.sender.clone();
    let request: ObjectPath = reply.decode_body().map_err(|error| error.to_string())?;
    loop {
        let answer =
            bus.wait_signal(answers, Some(ANSWER), None).map_err(|_| "Try the capture again.")?;
        // Any program on the bus can send a signal with this path.
        let ours = answer.header.sender == portal
            && answer.header.path.as_ref().map(|path| path.as_str()) == Some(request.as_str());
        if !ours {
            continue;
        }
        let (status, results): (u32, VarDict) =
            answer.decode_body().map_err(|error| error.to_string())?;
        return match status {
            0 => read(&results),
            1 => Err("Snapshot was cancelled.".into()),
            _ => Err("Your desktop did not allow the snapshot.".into()),
        };
    }
}

fn read(results: &VarDict) -> Result<Picture, String> {
    let link = results.get("uri").map(Value::unwrap_variants).and_then(Value::as_str);
    let path = link
        .and_then(|link| Url::parse(link).ok())
        .and_then(|link| link.to_file_path().ok())
        .ok_or("Try the capture again.")?;
    let png = std::fs::read(path).map_err(|_| "Try the capture again.")?;
    Ok(Picture { png, name: "Window".into() })
}
