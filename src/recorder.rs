// SPDX-License-Identifier: GPL-3.0-or-later
//! The background recorder: `mqtt-explorer --recorder`, a program without a
//! window that records the History tab's topics (and the energy meters'
//! readings) to the history database, run as a systemd user service so
//! nothing is missed while the window is closed.
//!
//! It holds a lock on `recorder.lock` next to the database while it runs;
//! the window sees the lock and stops recording on its own (watch.rs), so
//! each value is saved once. The lock file also carries the recorder's
//! status for the History tab. The settings file is read again when it
//! changes, so lines added in the window are picked up within seconds.

use crate::config::{self, Config};
use crate::history::{self, History, RecordCfg, Req, Sampler};
use crate::mqtt::{ConnectParams, LinkState, Link, NetEvent};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

pub const UNIT: &str = "mqtt-explorer-recorder.service";

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

pub fn lock_path() -> PathBuf {
    history::db_path().with_file_name("recorder.lock")
}

fn open_lock() -> std::io::Result<File> {
    if let Some(dir) = lock_path().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock_path())
}

/// What the History tab shows about the recorder.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Status {
    pub running: bool,
    /// From the lock file: pid, state, values recorded, … ("key=value" lines).
    pub info: BTreeMap<String, String>,
}

/// Is the background recorder running? (It holds the lock.)
pub fn status() -> Status {
    let Ok(mut f) = open_lock() else { return Status::default() };
    let running = match f.try_lock_shared() {
        Ok(()) => {
            let _ = f.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(_) => false,
    };
    let mut info = BTreeMap::new();
    if running {
        let mut text = String::new();
        let _ = f.read_to_string(&mut text);
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                info.insert(k.to_string(), v.to_string());
            }
        }
    }
    Status { running, info }
}

/// The settings, read without touching the file (the window owns it).
fn read_settings() -> Result<Config, String> {
    let text = std::fs::read_to_string(config::config_path()).map_err(|e| format!("can't read {}: {e}", config::config_path().display()))?;
    let mut c: Config = serde_json::from_str(&text).map_err(|e| format!("the settings file is unreadable: {e}"))?;
    c.records.iter_mut().for_each(RecordCfg::upgrade);
    Ok(c)
}

fn stamp() -> Option<SystemTime> {
    std::fs::metadata(config::config_path()).and_then(|m| m.modified()).ok()
}

fn params(c: &Config) -> ConnectParams {
    // A client id of its own: the broker drops the older of two clients
    // with the same id.
    let id = c.client_id.trim();
    ConnectParams {
        host: c.host.trim().to_string(),
        port: c.port,
        client_id: if id.is_empty() { config::random_client_id() } else { format!("{id}-recorder") },
        username: c.username.clone(),
        password: c.password.clone(),
        tls: c.tls,
        tls_accept_any: c.tls_accept_any,
    }
}

fn same_broker(a: &Config, b: &Config) -> bool {
    (a.host.trim(), a.port, a.client_id.trim(), &a.username, &a.password, a.tls, a.tls_accept_any)
        == (b.host.trim(), b.port, b.client_id.trim(), &b.username, &b.password, b.tls, b.tls_accept_any)
}

fn filters(records: &[RecordCfg]) -> BTreeMap<String, u8> {
    records
        .iter()
        .filter(|r| r.enabled && crate::util::valid_filter(r.filter.trim()))
        .map(|r| (r.filter.trim().to_string(), 0))
        .collect()
}

fn log(msg: &str) {
    // The journal adds the time.
    eprintln!("{msg}");
}

struct State {
    lock: File,
    started: String,
    state: String,
    values: u64,
    topics: usize,
}

impl State {
    fn write(&mut self) {
        let text = format!(
            "pid={}\nstarted={}\nstate={}\nvalues={}\nlines={}\nupdated={}\n",
            std::process::id(),
            self.started,
            self.state,
            self.values,
            self.topics,
            crate::util::fmt_datetime(crate::util::now())
        );
        let _ = self.lock.set_len(0);
        let _ = self.lock.rewind();
        let _ = self.lock.write_all(text.as_bytes());
    }
}

/// `mqtt-explorer --recorder`. Returns the exit code.
pub fn run() -> i32 {
    let Ok(lock) = open_lock() else {
        log(&format!("can't open {}", lock_path().display()));
        return 1;
    };
    // The window checks the lock now and then (a moment's shared lock):
    // try for a few seconds before deciding another recorder runs.
    let mut locked = false;
    for _ in 0..50 {
        match lock.try_lock() {
            Ok(()) => {
                locked = true;
                break;
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(100)),
            Err(TryLockError::Error(e)) => {
                log(&format!("can't lock {}: {e}", lock_path().display()));
                return 1;
            }
        }
    }
    if !locked {
        log("another recorder is already running; this one stops");
        return 0;
    }
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
    }
    let mut cfg = match read_settings() {
        Ok(c) => c,
        Err(e) => {
            log(&format!("mqtt-explorer recorder: {e}"));
            return 1;
        }
    };
    let mut st = State { lock, started: crate::util::fmt_datetime(crate::util::now()), state: "Starting".into(), values: 0, topics: 0 };
    let ctx = egui::Context::default();
    let history = History::start(ctx.clone(), history::db_path());
    let mut records = history::all_records(&cfg);
    st.topics = records.iter().filter(|r| r.enabled).count();
    history.send(Req::Retention(records.clone()));
    let (mut link, rx) = Link::new(ctx);
    let connect = |link: &mut Link, cfg: &Config| {
        if !cfg.username.is_empty() && cfg.password.is_empty() {
            log("note: no password is saved in the settings (\u{201c}Remember password\u{201d} is off); the broker may refuse the recorder");
        }
        log(&format!("connecting to {}:{}", cfg.host.trim(), cfg.port));
        if let Err(e) = link.connect(params(cfg)) {
            log(&format!("can't connect: {e}"));
        }
    };
    connect(&mut link, &cfg);
    link.set_subscriptions(filters(&records));
    log(&format!("recording {} lines to {}", st.topics, history::db_path().display()));
    st.write();
    let mut sampler = Sampler::default();
    let mut seen = stamp();
    let mut last_check = Instant::now();
    let mut last_write = Instant::now();
    let mut last_report = Instant::now();
    let mut reported = 0u64;
    while !STOP.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(NetEvent::Msg { gen, topic, payload, retain, ts, .. }) if link.is_current(gen) => {
                for req in sampler.take(&records, &topic, &payload, retain, ts) {
                    history.send(req);
                    st.values += 1;
                }
            }
            Ok(NetEvent::Status { gen, state, text }) if link.is_current(gen) => {
                link.connected = state == LinkState::Connected;
                if text != st.state {
                    log(&text);
                    st.state = text;
                    st.write();
                }
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if last_check.elapsed() >= Duration::from_secs(3) {
            last_check = Instant::now();
            let now = stamp();
            if now != seen {
                seen = now;
                match read_settings() {
                    Ok(new) => {
                        let reconnect = !same_broker(&cfg, &new);
                        cfg = new;
                        records = history::all_records(&cfg);
                        st.topics = records.iter().filter(|r| r.enabled).count();
                        history.send(Req::Retention(records.clone()));
                        if reconnect {
                            log("broker settings changed");
                            connect(&mut link, &cfg);
                        }
                        link.set_subscriptions(filters(&records));
                        log(&format!("settings read again: recording {} lines", st.topics));
                        st.write();
                    }
                    // Half-written, or broken: keep going with what we have.
                    Err(e) => log(&format!("settings not read again: {e}")),
                }
            }
        }
        if last_write.elapsed() >= Duration::from_secs(30) {
            last_write = Instant::now();
            st.write();
        }
        if last_report.elapsed() >= Duration::from_secs(3600) {
            last_report = Instant::now();
            log(&format!("{} values recorded in the last hour", st.values - reported));
            reported = st.values;
        }
    }
    log("stopping");
    link.disconnect();
    history.close();
    let _ = st.lock.set_len(0);
    0
}

/// The service file for systemd, for this program.
pub fn unit_text(exe: &std::path::Path) -> String {
    format!(
        "[Unit]\n\
         Description=MQTT Explorer background recorder (History tab)\n\
         Documentation=https://github.com/wschutzer/mqtt-explorer/blob/main/docs/history.md\n\
         \n\
         [Service]\n\
         ExecStart=\"{}\" --recorder\n\
         Restart=on-failure\n\
         RestartSec=10\n\
         Nice=5\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        exe.display()
    )
}

pub fn unit_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("systemd/user").join(UNIT))
}

/// Is the service file there, and set to start at login?
pub fn installed() -> (bool, bool) {
    let file = unit_path().is_some_and(|p| p.exists());
    let enabled = file
        && std::process::Command::new("systemctl")
            .args(["--user", "is-enabled", "--quiet", UNIT])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    (file, enabled)
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new("systemctl").arg("--user").args(args).output().map_err(|e| format!("systemctl: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Write the service file and start it, now and at every login.
pub fn turn_on() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = unit_path().ok_or("no home folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, unit_text(&exe)).map_err(|e| format!("{}: {e}", path.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", UNIT])?;
    // A recorder already running with an older program file: restart it.
    systemctl(&["try-restart", UNIT])?;
    Ok("The background recorder is on: it starts at every login and keeps recording with this window closed.".into())
}

/// Stop it and don't start it at login any more (the file stays).
pub fn turn_off() -> Result<String, String> {
    systemctl(&["disable", "--now", UNIT])?;
    Ok("The background recorder is off: this window records while it is open.".into())
}

/// Its last lines in the journal.
pub fn journal() -> String {
    match std::process::Command::new("journalctl").args(["--user", "-u", UNIT, "-n", "30", "--no-pager", "-o", "short-iso"]).output() {
        Ok(o) => {
            let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if t.is_empty() {
                String::from_utf8_lossy(&o.stderr).trim().to_string()
            } else {
                t
            }
        }
        Err(e) => format!("journalctl: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_file() {
        let u = unit_text(std::path::Path::new("/home/me/.local/bin/mqtt-explorer"));
        assert!(u.contains("ExecStart=\"/home/me/.local/bin/mqtt-explorer\" --recorder\n"));
        assert!(u.contains("WantedBy=default.target"));
    }

    #[test]
    fn same_broker_ignores_other_settings() {
        let a = Config::default();
        let mut b = a.clone();
        b.records.push(RecordCfg { filter: "x".into(), ..Default::default() });
        b.zoom = 2.0;
        assert!(same_broker(&a, &b));
        b.port = 1;
        assert!(!same_broker(&a, &b));
    }

    #[test]
    fn filters_of_enabled_lines() {
        let r = vec![
            RecordCfg { filter: "a/#".into(), ..Default::default() },
            RecordCfg { filter: "b".into(), enabled: false, ..Default::default() },
            RecordCfg { filter: "bad/#/x".into(), ..Default::default() },
        ];
        assert_eq!(filters(&r).keys().cloned().collect::<Vec<_>>(), ["a/#"]);
    }
}
