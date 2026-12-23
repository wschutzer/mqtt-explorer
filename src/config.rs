// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings file: ~/.config/mqtt-explorer/config.json

use crate::dashboard::Dashboard;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    pub username: String,
    /// Only written to disk when `remember_password` is set.
    pub password: String,
    pub remember_password: bool,
    pub auto_connect: bool,
    pub tls: bool,
    /// Accept self-signed / unverifiable server certificates.
    pub tls_accept_any: bool,
    pub publish_topic: String,
    pub publish_qos: u8,
    pub publish_retain: bool,
    pub subscriptions: BTreeMap<String, u8>,
    pub dashboards: Vec<Dashboard>,
    pub current_dashboard: usize,
    pub zoom: f32,
    pub split: f32,
    /// Tab shown at start: "explorer" or "dashboard".
    pub last_tab: String,
    /// "smooth", "economy" or "off".
    pub animations: String,
    /// Pop-ups (widget editor, dialogs, …) as desktop windows of their own.
    pub separate_windows: bool,
    /// Sent after every (re)connection: `topic=payload` lines.
    pub on_connect: String,
    pub on_connect_retain: bool,
    /// Alert rules (Rules tab).
    pub rules: Vec<crate::rules::Rule>,
    /// Topics recorded to the history database (History tab).
    pub records: Vec<crate::history::RecordCfg>,
    /// How the History tab plots each series (only those changed).
    pub plot_styles: BTreeMap<String, crate::history::PlotStyle>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            host: "localhost".into(),
            port: 1883,
            client_id: random_client_id(),
            username: String::new(),
            password: String::new(),
            remember_password: false,
            auto_connect: false,
            tls: false,
            tls_accept_any: false,
            publish_topic: String::new(),
            publish_qos: 0,
            publish_retain: false,
            subscriptions: BTreeMap::new(),
            dashboards: vec![Dashboard::default()],
            current_dashboard: 0,
            zoom: 1.0,
            split: 0.55,
            last_tab: "explorer".into(),
            animations: "economy".into(),
            separate_windows: true,
            on_connect: String::new(),
            on_connect_retain: false,
            rules: Vec::new(),
            records: Vec::new(),
            plot_styles: BTreeMap::new(),
        }
    }
}

pub fn random_client_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("rs-explorer-{:04x}", (nanos ^ std::process::id()) & 0xffff)
}

fn config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"),
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("mqtt-explorer").join("config.json")
}

pub fn load() -> (Config, Option<String>) {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Config>(&text) {
            Ok(mut c) => {
                if c.dashboards.is_empty() {
                    c.dashboards.push(Dashboard::default());
                }
                // This file worked: keep it as the last known good one.
                write_private(&last_good_path(), &text).ok();
                (c, None)
            }
            Err(e) => {
                // Keep the broken file around instead of overwriting it silently.
                let backup = path.with_extension("json.broken");
                let _ = std::fs::rename(&path, &backup);
                let good = std::fs::read_to_string(last_good_path()).ok().and_then(|t| serde_json::from_str::<Config>(&t).ok());
                match good {
                    Some(c) => (
                        c,
                        Some(format!("Settings file was unreadable ({e}); saved as {} and the last good settings were loaded", backup.display())),
                    ),
                    None => (
                        Config::default(),
                        Some(format!("Settings file was unreadable ({e}); saved as {}", backup.display())),
                    ),
                }
            }
        },
        Err(_) => (import_legacy(), None),
    }
}

/// First start: take over the settings of the old Python explorer, if any.
fn import_legacy() -> Config {
    let mut c = Config::default();
    let Ok(text) = std::fs::read_to_string(config_dir().join("mqtt_explorer.json")) else {
        return c;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return c;
    };
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    if let Some(h) = s("host") {
        c.host = h;
    }
    let port = v.get("port").and_then(|p| p.as_u64().or_else(|| p.as_str()?.trim().parse().ok()));
    if let Some(p) = port.and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0) {
        c.port = p;
    }
    if let Some(id) = s("client_id").filter(|x| !x.is_empty()) {
        c.client_id = id;
    }
    c.username = s("username").unwrap_or_default();
    c.tls = v.get("tls").and_then(|x| x.as_bool()).unwrap_or(false);
    c.publish_topic = s("publish_topic").unwrap_or_default();
    if let Some(subs) = v.get("subscriptions").and_then(|x| x.as_object()) {
        for (f, q) in subs {
            if let Some(q) = q.as_u64().filter(|q| *q <= 2) {
                if crate::util::valid_filter(f) {
                    c.subscriptions.insert(f.clone(), q as u8);
                }
            }
        }
    }
    c
}

fn last_good_path() -> PathBuf {
    config_path().with_extension("last-good.json")
}

/// Write a file readable only by the user.
fn write_private(path: &std::path::Path, text: &str) -> Result<(), String> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

/// Write atomically, readable only by the user (it may hold a password).
pub fn save(cfg: &Config) -> Result<(), String> {
    let mut c = cfg.clone();
    if !c.remember_password {
        c.password.clear();
    }
    let path = config_path();
    let dir = path.parent().expect("config path has a parent");
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&c).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().ok();
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}
