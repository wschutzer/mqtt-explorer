// SPDX-License-Identifier: GPL-3.0-or-later
//! The watcher: a thread that sees a copy of every incoming message, runs
//! the alert rules on it, carries out their actions (notification, MQTT
//! message, shell command) and hands recorded topics to the history
//! database. It works whether or not the window is drawn, so alerts and
//! recording go on while the window is minimised.

use crate::history::{self, AlertRow, RecordCfg};
use crate::rules::{self, Cond, Kind, Rule};
use std::collections::{HashMap, VecDeque};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A command still running after this long is stopped.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
/// Firings of one rule per minute that get their actions carried out.
const MAX_ACTIONS_PER_MIN: usize = 20;
const MAX_ALERTS: usize = 200;
/// Messages waiting for the watcher; beyond this they are dropped (counted).
const MAX_QUEUE: usize = 20_000;

/// What the watcher hears about.
pub enum Tap {
    Msg { topic: String, payload: Vec<u8>, retain: bool, ts: f64 },
    /// The broker connection is up / down.
    Up(bool),
    /// Carry out a rule's actions once, as a test.
    Test(Rule),
    /// The rules or the recording list changed.
    Config,
}

/// Lets the watcher publish without the window.
#[derive(Default)]
pub struct Outbox {
    pub client: Mutex<Option<rumqttc::Client>>,
    pub up: AtomicBool,
}

impl Outbox {
    pub fn publish(&self, topic: &str, payload: &[u8], qos: u8, retain: bool) -> Result<(), String> {
        if !self.up.load(Ordering::Relaxed) {
            return Err("not connected".into());
        }
        match &*self.client.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(c) => c.try_publish(topic, crate::mqtt::qos_of(qos), retain, payload.to_vec()).map_err(|e| e.to_string()),
            None => Err("not connected".into()),
        }
    }
}

#[derive(Default, Clone)]
pub struct WatchCfg {
    pub rules: Vec<Rule>,
    pub records: Vec<RecordCfg>,
}

/// An alert on show.
#[derive(Clone, Debug)]
pub struct Alert {
    pub rule: u64,
    pub rule_name: String,
    pub topic: String,
    pub value: String,
    pub message: String,
    pub since: f64,
    /// Fired by a message, with nothing to clear it ("any message", "changes").
    pub momentary: bool,
    pub test: bool,
    /// Momentary alerts: how often it fired since it was acknowledged.
    pub count: u32,
    pub acknowledged: bool,
    /// The condition is over (when).
    pub cleared: Option<f64>,
}

impl Alert {
    /// Still asks for attention.
    pub fn open(&self) -> bool {
        !self.acknowledged
    }
}

/// What the window shows: alerts, and how each rule is doing.
#[derive(Default)]
pub struct Board {
    pub alerts: Vec<Alert>,
    pub status: HashMap<u64, rules::Status>,
    /// Bumped whenever `alerts` changes.
    pub version: u64,
    /// Bumped when the alert log in the database got a new entry.
    pub log_version: u64,
    /// Messages the watcher could not keep up with.
    pub dropped: u64,
}

impl Board {
    pub fn unacknowledged(&self) -> usize {
        self.alerts.iter().filter(|a| a.open()).count()
    }

    /// Alerts whose condition still holds stay listed, marked as seen;
    /// the others go away.
    pub fn acknowledge(&mut self, i: usize) {
        if let Some(a) = self.alerts.get_mut(i) {
            if a.momentary || a.test || a.cleared.is_some() {
                self.alerts.remove(i);
            } else {
                a.acknowledged = true;
            }
            self.version += 1;
        }
    }

    /// Acknowledge the alert with this identity (the list may have changed
    /// since it was drawn).
    pub fn acknowledge_alert(&mut self, a: &Alert) {
        if let Some(i) = self.alerts.iter().position(|o| o.rule == a.rule && o.topic == a.topic && o.test == a.test && o.since == a.since) {
            self.acknowledge(i);
        }
    }

    pub fn acknowledge_all(&mut self) {
        for i in (0..self.alerts.len()).rev() {
            if self.alerts[i].open() {
                self.acknowledge(i);
            }
        }
    }

    fn fired(&mut self, a: Alert) {
        if let Some(old) = self.alerts.iter_mut().find(|o| o.rule == a.rule && o.topic == a.topic && o.test == a.test) {
            let count = if old.momentary && !old.acknowledged { old.count + 1 } else { 1 };
            *old = Alert { count, ..a };
        } else {
            self.alerts.push(a);
        }
        // Newest first.
        self.alerts.sort_by(|x, y| y.since.total_cmp(&x.since));
        while self.alerts.len() > MAX_ALERTS {
            let drop = self.alerts.iter().rposition(|a| !a.open()).unwrap_or(self.alerts.len() - 1);
            self.alerts.remove(drop);
        }
        self.version += 1;
    }

    fn cleared(&mut self, rule: u64, topic: &str, ts: f64) {
        if let Some(i) = self.alerts.iter().position(|a| a.rule == rule && a.topic == topic && !a.test) {
            if self.alerts[i].acknowledged {
                self.alerts.remove(i);
            } else {
                self.alerts[i].cleared = Some(ts);
            }
            self.version += 1;
        }
    }

    fn withdraw(&mut self, rule: u64) {
        let before = self.alerts.len();
        self.alerts.retain(|a| a.rule != rule || a.test);
        if self.alerts.len() != before {
            self.version += 1;
        }
    }
}

/// The window's handle on the watcher.
pub struct Watch {
    pub tx: SyncSender<Tap>,
    cfg: Arc<Mutex<WatchCfg>>,
    pub board: Arc<Mutex<Board>>,
    pub outbox: Arc<Outbox>,
    /// Anything to watch at all? (The network thread skips the copy if not.)
    pub wanted: Arc<AtomicBool>,
}

impl Watch {
    pub fn start(ctx: egui::Context, history: std::sync::mpsc::Sender<history::Req>) -> Self {
        let (tx, rx) = sync_channel(MAX_QUEUE);
        let w = Watch { tx, cfg: Arc::default(), board: Arc::default(), outbox: Arc::default(), wanted: Arc::default() };
        let worker = Worker {
            ctx,
            history,
            cfg: w.cfg.clone(),
            board: w.board.clone(),
            outbox: w.outbox.clone(),
            engine: rules::Engine::default(),
            records: Vec::new(),
            last_sample: HashMap::new(),
            recent: HashMap::new(),
            muted: HashMap::new(),
        };
        let _ = std::thread::Builder::new().name("watch".into()).spawn(move || worker.run(rx));
        w
    }

    pub fn configure(&self, rules: &[Rule], records: &[RecordCfg]) {
        let usable = rules.iter().any(|r| r.enabled && r.problem().is_none()) || records.iter().any(|r| r.enabled && !r.filter.trim().is_empty());
        *self.cfg.lock().unwrap_or_else(|e| e.into_inner()) = WatchCfg { rules: rules.to_vec(), records: records.to_vec() };
        self.wanted.store(usable, Ordering::Relaxed);
        let _ = self.tx.send(Tap::Config);
    }

    pub fn test(&self, rule: &Rule) {
        let _ = self.tx.send(Tap::Test(rule.clone()));
    }

    /// From the network thread: never blocks; a full queue drops and counts.
    pub fn offer(tx: &SyncSender<Tap>, board: &Mutex<Board>, tap: Tap) {
        if let Err(std::sync::mpsc::TrySendError::Full(_)) = tx.try_send(tap) {
            board.lock().unwrap_or_else(|e| e.into_inner()).dropped += 1;
        }
    }
}

struct Worker {
    ctx: egui::Context,
    history: std::sync::mpsc::Sender<history::Req>,
    cfg: Arc<Mutex<WatchCfg>>,
    board: Arc<Mutex<Board>>,
    outbox: Arc<Outbox>,
    engine: rules::Engine,
    records: Vec<RecordCfg>,
    last_sample: HashMap<String, f64>,
    /// Recent firings per rule, for the rate limit.
    recent: HashMap<u64, VecDeque<f64>>,
    /// Rules whose actions are paused by the rate limit (until when).
    muted: HashMap<u64, f64>,
}

impl Worker {
    fn run(mut self, rx: Receiver<Tap>) {
        let mut last_tick = Instant::now();
        // Script engine for script conditions, made when first needed (on
        // this thread: it can't move between threads).
        let mut js: Option<Result<crate::script::Engine, String>> = None;
        loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(Tap::Msg { topic, payload, retain, ts }) => {
                    self.record(&topic, &payload, retain, ts);
                    let js = &mut js;
                    let mut script = |code: &str, value: &str, raw: &str, topic: &str| -> Result<bool, String> {
                        let e = js.get_or_insert_with(crate::script::Engine::new).as_ref().map_err(|e| e.clone())?;
                        Ok(e.eval_expr(code, value, raw, topic, true)?.as_deref() == Some("true"))
                    };
                    let events = self.engine.message(&topic, &payload, retain, ts, &mut script);
                    self.handle(events);
                }
                Ok(Tap::Up(up)) => self.engine.connection(up, crate::util::now()),
                Ok(Tap::Test(rule)) => self.test(rule),
                Ok(Tap::Config) => {
                    let cfg = self.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let _ = self.history.send(history::Req::Retention(cfg.records.clone()));
                    self.records = cfg.records;
                    let dropped = self.engine.set_rules(cfg.rules, crate::util::now());
                    if !dropped.is_empty() {
                        let mut b = self.board.lock().unwrap_or_else(|e| e.into_inner());
                        for id in dropped {
                            b.withdraw(id);
                        }
                        drop(b);
                        self.ctx.request_repaint();
                    }
                    self.publish_status();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = Instant::now();
                let events = self.engine.tick(crate::util::now());
                self.handle(events);
                self.publish_status();
            }
        }
    }

    fn publish_status(&self) {
        self.board.lock().unwrap_or_else(|e| e.into_inner()).status = self.engine.status.clone();
    }

    fn record(&mut self, topic: &str, payload: &[u8], retain: bool, ts: f64) {
        // Retained messages are old news, sent again on every connection.
        if retain {
            return;
        }
        let Some(rec) = history::recorder_for(&self.records, topic) else { return };
        if rec.min_interval > 0.0 {
            if let Some(last) = self.last_sample.get(topic) {
                if ts - last < rec.min_interval {
                    return;
                }
            }
        }
        let Some((num, text)) = history::sample_value(rec, payload) else { return };
        if self.last_sample.len() > 50_000 {
            self.last_sample.clear();
        }
        self.last_sample.insert(topic.to_string(), ts);
        let _ = self.history.send(history::Req::Sample { topic: topic.to_string(), ts, num, text });
    }

    fn log(&self, ts: f64, rule: &str, topic: &str, event: &str, message: String) {
        let _ = self.history.send(history::Req::Alert(AlertRow { ts, rule: rule.into(), topic: topic.into(), event: event.into(), message }));
        self.board.lock().unwrap_or_else(|e| e.into_inner()).log_version += 1;
        self.ctx.request_repaint();
    }

    fn handle(&mut self, events: Vec<rules::Event>) {
        for ev in events {
            let Some(rule) = self.engine.rule(ev.rule).cloned() else { continue };
            match ev.kind {
                Kind::Fired => {
                    // A rule firing too often: its alerts still show (counted),
                    // but neither actions nor log entries until it calms down.
                    let allowed = self.allowed(&rule, ev.ts);
                    self.board.lock().unwrap_or_else(|e| e.into_inner()).fired(Alert {
                        rule: rule.id,
                        rule_name: rule.name.clone(),
                        topic: ev.topic.clone(),
                        value: ev.value.clone(),
                        message: ev.message.clone(),
                        since: ev.ts,
                        momentary: rule.cond.momentary(),
                        test: false,
                        count: 1,
                        acknowledged: false,
                        cleared: None,
                    });
                    if allowed {
                        self.log(ev.ts, &rule.name, &ev.topic, "fired", ev.message.clone());
                        self.act(&rule, &ev, "fired");
                    }
                }
                Kind::Cleared => {
                    self.board.lock().unwrap_or_else(|e| e.into_inner()).cleared(rule.id, &ev.topic, ev.ts);
                    if self.muted.get(&rule.id).is_none_or(|until| ev.ts >= *until) {
                        self.log(ev.ts, &rule.name, &ev.topic, "cleared", ev.message.clone());
                        self.act(&rule, &ev, "cleared");
                    }
                }
                Kind::Error => self.log(ev.ts, &rule.name, &ev.topic, "error", ev.message.clone()),
            }
            self.ctx.request_repaint();
        }
    }

    /// The rate limit: a rule that fires too often pauses its actions for a minute.
    fn allowed(&mut self, rule: &Rule, ts: f64) -> bool {
        if self.muted.get(&rule.id).is_some_and(|until| ts < *until) {
            return false;
        }
        let q = self.recent.entry(rule.id).or_default();
        q.push_back(ts);
        while q.front().is_some_and(|t| ts - t > 60.0) {
            q.pop_front();
        }
        if q.len() > MAX_ACTIONS_PER_MIN {
            q.clear();
            self.muted.insert(rule.id, ts + 60.0);
            self.log(ts, &rule.name, "", "error", format!("{} fired more than {MAX_ACTIONS_PER_MIN} times in a minute: its actions and log entries are paused for a minute", rule.name));
            return false;
        }
        true
    }

    fn test(&mut self, rule: Rule) {
        let ts = crate::util::now();
        let st = self.engine.status.get(&rule.id);
        let topic = st.map(|s| s.last_topic.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| rule.topic.trim().to_string());
        let value = st.map(|s| s.last_value.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| "test".into());
        let message = format!("Test: {}", rule.text(&topic, &value, ts, if rule.cond == Cond::Silent { rule.silent_s } else { 0.0 }));
        let ev = rules::Event { kind: Kind::Fired, rule: rule.id, topic: topic.clone(), value: value.clone(), message: message.clone(), ts };
        self.board.lock().unwrap_or_else(|e| e.into_inner()).fired(Alert {
            rule: rule.id,
            rule_name: rule.name.clone(),
            topic: topic.clone(),
            value,
            message: message.clone(),
            since: ts,
            momentary: true,
            test: true,
            count: 1,
            acknowledged: false,
            cleared: None,
        });
        self.log(ts, &rule.name, &topic, "test", message);
        self.act(&rule, &ev, "test");
    }

    /// Carry out a rule's actions for a firing ("fired", "test") or clearing.
    fn act(&self, rule: &Rule, ev: &rules::Event, what: &str) {
        let clearing = what == "cleared";
        if rule.notify && (!clearing || rule.notify_clear) {
            let title = if clearing { format!("{} \u{2013} back to normal", rule.name) } else { rule.name.clone() };
            let log = self.logger(rule, &ev.topic);
            notify(&title, &ev.message, log);
        }
        let payload = if clearing { &rule.pub_clear_payload } else { &rule.pub_payload };
        if !rule.pub_topic.trim().is_empty() && (!clearing || !payload.is_empty()) {
            let topic = rules::fill(rule.pub_topic.trim(), rule, &ev.topic, &ev.value, ev.ts, 0.0);
            let body = rules::fill(payload, rule, &ev.topic, &ev.value, ev.ts, 0.0);
            if !crate::util::valid_topic(&topic) {
                self.log(ev.ts, &rule.name, &ev.topic, "error", format!("Not a valid topic to publish to: {topic}"));
            } else if let Err(e) = self.outbox.publish(&topic, body.as_bytes(), rule.pub_qos, rule.pub_retain) {
                self.log(ev.ts, &rule.name, &ev.topic, "error", format!("Could not publish to {topic}: {e}"));
            }
        }
        if !rule.command.trim().is_empty() && (!clearing || rule.command_clear) {
            let env = vec![
                ("MQTT_RULE", rule.name.clone()),
                ("MQTT_TOPIC", ev.topic.clone()),
                ("MQTT_VALUE", ev.value.clone()),
                ("MQTT_MESSAGE", ev.message.clone()),
                ("MQTT_EVENT", what.to_string()),
            ];
            run_command(rule.command.clone(), env, self.logger(rule, &ev.topic));
        }
    }

    /// Reports action failures to the alert log, from any thread.
    fn logger(&self, rule: &Rule, topic: &str) -> impl Fn(String) + Send + 'static {
        let history = self.history.clone();
        let board = self.board.clone();
        let ctx = self.ctx.clone();
        let (name, topic) = (rule.name.clone(), topic.to_string());
        move |message| {
            let _ = history.send(history::Req::Alert(AlertRow { ts: crate::util::now(), rule: name.clone(), topic: topic.clone(), event: "error".into(), message }));
            board.lock().unwrap_or_else(|e| e.into_inner()).log_version += 1;
            ctx.request_repaint();
        }
    }
}

/// Desktop notification through the session bus (`busctl`, part of systemd).
fn notify(title: &str, body: &str, log: impl Fn(String) + Send + 'static) {
    // Notification servers may read the body as markup.
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut cmd = Command::new("busctl");
    cmd.args(["--user", "--", "call", "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications", "Notify", "susssasa{sv}i"])
        .args(["MQTT Explorer", "0", "mqtt-explorer", title, &body, "0", "0", "-1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    finish(cmd, Duration::from_secs(10), "Desktop notification", log);
}

/// A rule's shell command, with the alert in MQTT_* environment variables.
/// Values never become part of the command line itself.
fn run_command(command: String, env: Vec<(&'static str, String)>, log: impl Fn(String) + Send + 'static) {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(&command).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    // Its own process group, so a timeout stops what it started too.
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    for (k, v) in env {
        cmd.env(k, v.replace('\0', ""));
    }
    finish(cmd, COMMAND_TIMEOUT, "Command", log);
}

/// Start `cmd` and, without waiting for it, report failure or a timeout.
fn finish(mut cmd: Command, limit: Duration, what: &'static str, log: impl Fn(String) + Send + 'static) {
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return log(format!("{what} could not start: {e}")),
    };
    let _ = std::thread::Builder::new().name("rule-action".into()).spawn(move || {
        let err = child.stderr.take();
        let (etx, erx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new().name("rule-stderr".into()).spawn(move || {
            let mut s = String::new();
            if let Some(mut e) = err {
                use std::io::Read;
                let _ = (&mut e).take(64 * 1024).read_to_string(&mut s);
            }
            let _ = etx.send(s);
        });
        let t0 = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if t0.elapsed() < limit => std::thread::sleep(Duration::from_millis(100)),
                _ => {
                    // The whole group (the command's own children too), when it has one.
                    let pid = child.id() as i32;
                    unsafe {
                        if libc::getpgid(pid) == pid {
                            libc::kill(-pid, libc::SIGKILL);
                        }
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        // Something it left running in the background may keep stderr open: don't wait for it.
        let stderr = erx.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
        let last = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        match status {
            None => log(format!("{what} was stopped after {} s", limit.as_secs())),
            Some(s) if !s.success() => {
                let code = s.code().map_or_else(|| "a signal".to_string(), |c| format!("exit code {c}"));
                log(if last.is_empty() { format!("{what} failed ({code})") } else { format!("{what} failed ({code}): {last}") })
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board() {
        let a = |rule, topic: &str, since, momentary| Alert {
            rule,
            rule_name: "r".into(),
            topic: topic.into(),
            value: String::new(),
            message: String::new(),
            since,
            momentary,
            test: false,
            count: 1,
            acknowledged: false,
            cleared: None,
        };
        let mut b = Board::default();
        b.fired(a(1, "x", 1.0, false));
        b.fired(a(2, "y", 2.0, true));
        b.fired(a(2, "y", 3.0, true));
        assert_eq!((b.alerts.len(), b.alerts[0].count), (2, 2));
        assert_eq!(b.unacknowledged(), 2);
        b.acknowledge(1); // rule 1, still holds: stays, seen
        assert_eq!((b.alerts.len(), b.unacknowledged()), (2, 1));
        b.cleared(1, "x", 4.0); // seen and over: gone
        assert_eq!(b.alerts.len(), 1);
        b.fired(a(3, "z", 5.0, false));
        b.cleared(3, "z", 6.0); // over but not seen: stays
        assert_eq!(b.alerts[0].cleared, Some(6.0));
        b.acknowledge_all();
        assert!(b.alerts.is_empty());
    }

    #[test]
    fn commands() {
        let (tx, rx) = std::sync::mpsc::channel();
        let log = move |m: String| tx.send(m).unwrap();
        let env = vec![("MQTT_VALUE", "a b; rm -rf /".to_string())];
        // The value arrives as data, not as part of the command.
        run_command("test \"$MQTT_VALUE\" = 'a b; rm -rf /' || exit 3".into(), env, log.clone());
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_err(), "succeeds quietly");
        run_command("echo boom >&2; exit 4".into(), vec![], log.clone());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "Command failed (exit code 4): boom");
        // A timeout stops the command's children too.
        let mark = std::env::temp_dir().join(format!("mqtt-explorer-grandchild-{}", std::process::id()));
        let _ = std::fs::remove_file(&mark);
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(format!("(sleep 1.5; touch '{}') & sleep 5", mark.display())).stderr(Stdio::piped());
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        finish(cmd, Duration::from_millis(300), "Command", log);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "Command was stopped after 0 s");
        std::thread::sleep(Duration::from_secs(2));
        assert!(!mark.exists(), "the background child was stopped");
    }
}
