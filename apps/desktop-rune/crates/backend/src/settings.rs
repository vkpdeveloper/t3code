//! `desktop-settings.json`: how the local server runs. The Electron app reads the same file, so
//! keys this app does not know stay as they are.

use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::paths::{Home, write_private};

#[derive(Clone, Debug, PartialEq)]
pub struct DesktopSettings {
    /// "local-only" or "network-accessible".
    pub server_exposure_mode: String,
    pub tailscale_serve_enabled: bool,
    pub tailscale_serve_port: u16,
    pub local_environment_enabled: bool,
    pub wsl_backend_enabled: bool,
    pub wsl_only: bool,
    pub wsl_distro: Option<String>,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            server_exposure_mode: "local-only".into(),
            tailscale_serve_enabled: false,
            tailscale_serve_port: 443,
            local_environment_enabled: true,
            wsl_backend_enabled: false,
            wsl_only: false,
            wsl_distro: None,
        }
    }
}

impl DesktopSettings {
    /// Whether other devices on the network can reach the local server.
    pub fn is_on_network(&self) -> bool {
        self.server_exposure_mode == "network-accessible"
    }

    pub fn load(home: &Home) -> Self {
        let file = read(home);
        let default = Self::default();
        let flag = |key: &str, or: bool| file.get(key).and_then(Value::as_bool).unwrap_or(or);
        let text = |key: &str| file.get(key).and_then(Value::as_str).map(str::to_owned);
        let port = file.get("tailscaleServePort").and_then(Value::as_u64);
        Self {
            server_exposure_mode: text("serverExposureMode")
                .filter(|mode| mode == "network-accessible")
                .unwrap_or(default.server_exposure_mode),
            tailscale_serve_enabled: flag("tailscaleServeEnabled", false),
            tailscale_serve_port: port
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port > 0)
                .unwrap_or(default.tailscale_serve_port),
            local_environment_enabled: flag("localEnvironmentEnabled", true),
            wsl_backend_enabled: flag("wslBackendEnabled", false),
            wsl_only: flag("wslOnly", false),
            wsl_distro: text("wslDistro").filter(|name| !name.is_empty()),
        }
    }

    pub fn save(&self, home: &Home) -> std::io::Result<()> {
        let mut file = read(home);
        let values = [
            ("serverExposureMode", Value::from(self.server_exposure_mode.as_str())),
            ("tailscaleServeEnabled", self.tailscale_serve_enabled.into()),
            ("tailscaleServePort", self.tailscale_serve_port.into()),
            ("localEnvironmentEnabled", self.local_environment_enabled.into()),
            ("wslBackendEnabled", self.wsl_backend_enabled.into()),
            ("wslOnly", self.wsl_only.into()),
            ("wslDistro", self.wsl_distro.clone().into()),
        ];
        file.extend(values.map(|(key, value)| (key.to_owned(), value)));
        write_private(&path(home), &serde_json::to_vec_pretty(&file)?)
    }
}

fn path(home: &Home) -> PathBuf {
    home.state.join("desktop-settings.json")
}

fn read(home: &Home) -> Map<String, Value> {
    let text = std::fs::read(path(home)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}
