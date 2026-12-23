// SPDX-License-Identifier: GPL-3.0-or-later
//! History database: the topics the user chose, recorded to SQLite at
//! `~/.local/share/mqtt-explorer/history.db`, plus the alert log.
//!
//! One thread owns the database. Messages arrive already matched against
//! the recording list (see watch.rs); they are buffered and written in one
//! transaction every few seconds, which keeps SD-card writes low. Queries
//! are closures run on that thread, after pending rows are written, with
//! the answer handed back through a [`Pending`] slot.

use crate::util::{json_extract, parse_number, topic_matches};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Pending rows are written at least this often.
const FLUSH_EVERY: Duration = Duration::from_secs(5);
const FLUSH_ROWS: usize = 2000;
/// Old rows are deleted this often.
const PURGE_EVERY: Duration = Duration::from_secs(3600);
/// Longest text value kept per sample.
const MAX_TEXT: usize = 2000;
/// Alert log entries are kept this long.
const ALERT_DAYS: f64 = 180.0;

/// One line of the recording list.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct RecordCfg {
    /// Topic or filter with + and # wildcards.
    pub filter: String,
    /// JSON fields to record, each as a series of its own ("topic#field").
    /// None = the whole payload.
    pub fields: Vec<String>,
    /// Older settings: a single field (moved to `fields` on loading).
    #[serde(skip_serializing)]
    pub json_path: String,
    /// Delete samples older than this (0 = keep forever).
    pub keep_days: u32,
    /// Save at most one sample per series this often (seconds; 0 = all).
    pub min_interval: f64,
    pub enabled: bool,
    /// Made by the program for an energy meter (its title); not saved.
    #[serde(skip)]
    pub meter: Option<String>,
}

impl Default for RecordCfg {
    fn default() -> Self {
        RecordCfg { filter: String::new(), fields: Vec::new(), json_path: String::new(), keep_days: 30, min_interval: 0.0, enabled: true, meter: None }
    }
}

impl RecordCfg {
    /// Move an older single `json_path` into `fields`.
    pub fn upgrade(&mut self) {
        let p = std::mem::take(&mut self.json_path);
        if !p.trim().is_empty() && self.fields.is_empty() {
            self.fields.push(p.trim().to_string());
        }
    }

    /// The fields recorded; "" stands for the whole payload.
    pub fn field_list(&self) -> Vec<&str> {
        let v: Vec<&str> = self.fields.iter().map(|f| f.trim()).filter(|f| !f.is_empty()).collect();
        if v.is_empty() {
            vec![""]
        } else {
            v
        }
    }

    fn covers(&self, topic: &str) -> bool {
        !self.filter.trim().is_empty() && topic_matches(self.filter.trim(), topic)
    }
}

/// Name of a recorded series: the topic, plus "#field" for a JSON field.
/// ('#' can't be part of a topic name, so the two can be told apart.)
pub fn series_name(topic: &str, field: &str) -> String {
    if field.is_empty() {
        topic.to_string()
    } else {
        format!("{topic}#{field}")
    }
}

/// A series name split into its topic and JSON field.
pub fn split_series(name: &str) -> (&str, Option<&str>) {
    match name.split_once('#') {
        Some((t, f)) => (t, Some(f)),
        None => (name, None),
    }
}

/// A series name as shown: "topic › field".
pub fn series_label(name: &str) -> String {
    match split_series(name) {
        (t, Some(f)) => format!("{t} \u{203a} {f}"),
        (t, None) => t.to_string(),
    }
}

/// The first enabled entry that records `topic` (any of its fields).
pub fn recorder_for<'a>(list: &'a [RecordCfg], topic: &str) -> Option<&'a RecordCfg> {
    list.iter().find(|r| r.enabled && r.covers(topic))
}

/// What a message on `topic` is saved as: (series name, JSON field, line).
/// A series two lines would both record is saved once, by the first.
pub fn recorders<'a>(list: &'a [RecordCfg], topic: &str) -> Vec<(String, &'a str, &'a RecordCfg)> {
    let mut out: Vec<(String, &str, &RecordCfg)> = Vec::new();
    for r in list.iter().filter(|r| r.enabled && r.covers(topic)) {
        for f in r.field_list() {
            let name = series_name(topic, f);
            if !out.iter().any(|o| o.0 == name) {
                out.push((name, f, r));
            }
        }
    }
    out
}

/// The line whose retention applies to a recorded series: the enabled line
/// that records it, else a paused one that would, else the first line that
/// covers its topic. None: no line covers it, and it is kept.
pub fn retention_for<'a>(list: &'a [RecordCfg], name: &str) -> Option<&'a RecordCfg> {
    let (topic, field) = split_series(name);
    let field = field.unwrap_or("");
    let makes = |r: &&RecordCfg| r.covers(topic) && r.field_list().contains(&field);
    list.iter().filter(|r| r.enabled).find(makes).or_else(|| list.iter().find(makes)).or_else(|| list.iter().find(|r| r.covers(topic)))
}

/// Energy meters' readings: kept this many days, at most one every so many seconds.
pub const METER_DAYS: u32 = 400;
pub const METER_INTERVAL: f64 = 300.0;

/// The recording list the recorder works from: the user's lines, then one
/// per energy meter (its readings feed the day and month totals).
pub fn all_records(cfg: &crate::config::Config) -> Vec<RecordCfg> {
    let mut v = cfg.records.clone();
    for w in cfg.dashboards.iter().flat_map(|d| d.widgets.iter()) {
        if let Some(name) = crate::dashboard::meter_series(w) {
            let (topic, field) = split_series(&name);
            v.push(RecordCfg {
                filter: topic.to_string(),
                fields: field.map(|f| vec![f.to_string()]).unwrap_or_default(),
                keep_days: METER_DAYS,
                min_interval: METER_INTERVAL,
                meter: Some(if w.title.trim().is_empty() { "Energy meter".to_string() } else { w.title.trim().to_string() }),
                ..Default::default()
            });
        }
    }
    v
}

/// Turns messages into samples, honouring each line's "save at most every".
#[derive(Default)]
pub struct Sampler {
    last: HashMap<String, f64>,
}

impl Sampler {
    pub fn take(&mut self, records: &[RecordCfg], topic: &str, payload: &[u8], retain: bool, ts: f64) -> Vec<Req> {
        // Retained messages are old news, sent again on every connection.
        if retain {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (name, field, rec) in recorders(records, topic) {
            if rec.min_interval > 0.0 && self.last.get(&name).is_some_and(|last| ts - last < rec.min_interval) {
                continue;
            }
            let Some((num, text)) = sample_value(field, payload) else { continue };
            if self.last.len() > 50_000 {
                self.last.clear();
            }
            self.last.insert(name.clone(), ts);
            out.push(Req::Sample { topic: name, ts, num, text });
        }
        out
    }
}

/// The value to store for a message: a number when it reads as one.
pub fn sample_value(field: &str, payload: &[u8]) -> Option<(Option<f64>, Option<String>)> {
    let text = String::from_utf8_lossy(payload);
    let text = if field.trim().is_empty() {
        text.trim().to_string()
    } else {
        json_extract(&text, field.trim())?
    };
    Some(match parse_number(&text) {
        Some(v) if v.is_finite() => (Some(v), None),
        _ => {
            let mut t = text;
            if t.len() > MAX_TEXT {
                let mut cut = MAX_TEXT;
                while !t.is_char_boundary(cut) {
                    cut -= 1;
                }
                t.truncate(cut);
            }
            (None, Some(t))
        }
    })
}

pub fn db_path() -> PathBuf {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"),
    }
    .join("mqtt-explorer")
    .join("history.db")
}

/// Size of the database on disk, its journal included.
pub fn db_size() -> u64 {
    let p = db_path();
    let wal = p.with_extension("db-wal");
    [p, wal].iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum()
}

pub fn open(path: &std::path::Path) -> rusqlite::Result<Connection> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let c = Connection::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    setup(&c)?;
    Ok(c)
}

fn setup(c: &Connection) -> rusqlite::Result<()> {
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         CREATE TABLE IF NOT EXISTS topics(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE);
         CREATE TABLE IF NOT EXISTS samples(topic INTEGER NOT NULL, ts REAL NOT NULL, num REAL, text TEXT);
         CREATE INDEX IF NOT EXISTS samples_topic_ts ON samples(topic, ts);
         CREATE TABLE IF NOT EXISTS alerts(ts REAL NOT NULL, rule TEXT NOT NULL, topic TEXT NOT NULL,
                                           event TEXT NOT NULL, message TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS alerts_ts ON alerts(ts);
         PRAGMA user_version=1;",
    )
}

/// A row of the alert log.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertRow {
    pub ts: f64,
    pub rule: String,
    pub topic: String,
    /// "fired", "cleared", "test", "error" or "note".
    pub event: String,
    pub message: String,
}

/// What the recorder thread is asked to do.
pub enum Req {
    Sample { topic: String, ts: f64, num: Option<f64>, text: Option<String> },
    Alert(AlertRow),
    /// Retention per filter, for the purge.
    Retention(Vec<RecordCfg>),
    Run(Box<dyn FnOnce(&Connection) + Send>),
    /// Write what is pending and stop; then say so.
    Close(Option<Sender<()>>),
}

/// An answer that is still being computed.
pub struct Pending<T>(Arc<Mutex<Option<T>>>);

impl<T> Pending<T> {
    pub fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// The UI's handle on the recorder thread.
#[derive(Clone)]
pub struct History {
    tx: Sender<Req>,
    ctx: egui::Context,
    /// Why the database could not be opened.
    pub error: Arc<Mutex<Option<String>>>,
}

impl History {
    pub fn start(ctx: egui::Context, path: PathBuf) -> Self {
        let (tx, rx) = channel();
        let error: Arc<Mutex<Option<String>>> = Arc::default();
        let err = error.clone();
        let c2 = ctx.clone();
        let _ = std::thread::Builder::new().name("history".into()).spawn(move || {
            let conn = match open(&path) {
                Ok(c) => c,
                Err(e) => {
                    *err.lock().unwrap() = Some(format!("Can't open the history database {}: {e}. Nothing is kept after the program closes.", path.display()));
                    c2.request_repaint();
                    // Carry on in memory, so recording, the alert log and queries still work.
                    match Connection::open_in_memory().and_then(|c| setup(&c).map(|_| c)) {
                        Ok(c) => c,
                        Err(_) => return,
                    }
                }
            };
            Recorder::new(conn).run(rx);
        });
        History { tx, ctx, error }
    }

    pub fn send(&self, req: Req) {
        let _ = self.tx.send(req);
    }

    pub fn sender(&self) -> Sender<Req> {
        self.tx.clone()
    }

    /// Write what is pending and stop the thread (waits up to two seconds).
    pub fn close(&self) {
        let (tx, rx) = channel();
        self.send(Req::Close(Some(tx)));
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }

    /// Run `f` on the database thread; the answer shows up in the returned slot.
    pub fn ask<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> T + Send + 'static) -> Pending<T> {
        let slot: Arc<Mutex<Option<T>>> = Arc::default();
        let s = slot.clone();
        let ctx = self.ctx.clone();
        self.send(Req::Run(Box::new(move |c| {
            let v = f(c);
            *s.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
            ctx.request_repaint();
        })));
        Pending(slot)
    }
}

struct Recorder {
    conn: Connection,
    ids: HashMap<String, i64>,
    rows: Vec<(String, f64, Option<f64>, Option<String>)>,
    alerts: Vec<AlertRow>,
    retention: Vec<RecordCfg>,
    last_flush: Instant,
    last_purge: Option<Instant>,
}

impl Recorder {
    fn new(conn: Connection) -> Self {
        Recorder { conn, ids: HashMap::new(), rows: Vec::new(), alerts: Vec::new(), retention: Vec::new(), last_flush: Instant::now(), last_purge: None }
    }

    fn run(mut self, rx: Receiver<Req>) {
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(Req::Sample { topic, ts, num, text }) => self.rows.push((topic, ts, num, text)),
                Ok(Req::Alert(a)) => self.alerts.push(a),
                Ok(Req::Retention(r)) => {
                    let first = self.retention.is_empty() && self.last_purge.is_none();
                    self.retention = r;
                    if first {
                        // Startup: tidy up soon, but not in the middle of connecting.
                        self.last_purge = Some(Instant::now() - PURGE_EVERY + Duration::from_secs(60));
                    }
                }
                Ok(Req::Run(f)) => {
                    self.flush();
                    f(&self.conn);
                    // It may have deleted topics: look their ids up afresh.
                    self.ids.clear();
                }
                Ok(Req::Close(done)) => {
                    self.flush();
                    let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
                    if let Some(d) = done {
                        let _ = d.send(());
                    }
                    return;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.flush();
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            // Alerts are worth keeping soon (within a second, in one batch).
            let due = if self.alerts.is_empty() { FLUSH_EVERY } else { Duration::from_secs(1) };
            if self.rows.len() >= FLUSH_ROWS || ((!self.rows.is_empty() || !self.alerts.is_empty()) && self.last_flush.elapsed() >= due) {
                self.flush();
            }
            if self.last_purge.is_some_and(|t| t.elapsed() >= PURGE_EVERY) {
                self.flush();
                let _ = purge(&self.conn, &self.retention, crate::util::now());
                self.ids.clear();
                self.last_purge = Some(Instant::now());
            }
        }
    }

    fn flush(&mut self) {
        self.last_flush = Instant::now();
        if self.rows.is_empty() && self.alerts.is_empty() {
            return;
        }
        let rows = std::mem::take(&mut self.rows);
        let alerts = std::mem::take(&mut self.alerts);
        let res: rusqlite::Result<()> = (|| {
            let tx = self.conn.transaction()?;
            for (topic, ts, num, text) in &rows {
                let id = match self.ids.get(topic) {
                    Some(id) => *id,
                    None => {
                        let id = topic_id(&tx, topic)?;
                        self.ids.insert(topic.clone(), id);
                        id
                    }
                };
                tx.prepare_cached("INSERT INTO samples(topic, ts, num, text) VALUES (?1, ?2, ?3, ?4)")?
                    .execute(params![id, ts, num, text])?;
            }
            for a in &alerts {
                tx.prepare_cached("INSERT INTO alerts(ts, rule, topic, event, message) VALUES (?1, ?2, ?3, ?4, ?5)")?
                    .execute(params![a.ts, a.rule, a.topic, a.event, a.message])?;
            }
            tx.commit()
        })();
        if res.is_err() {
            // Busy, a full disk…: look ids up afresh and try again with the
            // next batch, keeping a limited backlog.
            self.ids.clear();
            let mut rows = rows;
            rows.append(&mut self.rows);
            let excess = rows.len().saturating_sub(FLUSH_ROWS * 10);
            rows.drain(..excess);
            self.rows = rows;
            let mut alerts = alerts;
            alerts.append(&mut self.alerts);
            let excess = alerts.len().saturating_sub(1000);
            alerts.drain(..excess);
            self.alerts = alerts;
        }
    }
}

fn topic_id(c: &Connection, name: &str) -> rusqlite::Result<i64> {
    c.execute("INSERT OR IGNORE INTO topics(name) VALUES (?1)", [name])?;
    c.query_row("SELECT id FROM topics WHERE name = ?1", [name], |r| r.get(0))
}

/// Delete samples past each filter's retention, and old alert log entries.
pub fn purge(c: &Connection, retention: &[RecordCfg], now: f64) -> rusqlite::Result<usize> {
    let mut deleted = 0;
    let topics: Vec<(i64, String)> = c.prepare("SELECT id, name FROM topics")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, name) in topics {
        let Some(rec) = retention_for(retention, &name) else { continue };
        if rec.keep_days > 0 {
            let cut = now - rec.keep_days as f64 * 86400.0;
            deleted += c.execute("DELETE FROM samples WHERE topic = ?1 AND ts < ?2", params![id, cut])?;
        }
    }
    c.execute("DELETE FROM alerts WHERE ts < ?1", [now - ALERT_DAYS * 86400.0])?;
    c.execute("DELETE FROM topics WHERE NOT EXISTS (SELECT 1 FROM samples WHERE samples.topic = topics.id)", [])?;
    Ok(deleted)
}

// ---- queries --------------------------------------------------------------

/// A recorded topic.
#[derive(Clone, Debug)]
pub struct TopicInfo {
    pub name: String,
    pub count: u64,
    pub first: f64,
    pub last: f64,
}

pub fn topics(c: &Connection) -> rusqlite::Result<Vec<TopicInfo>> {
    let mut st = c.prepare(
        "SELECT t.name, COUNT(*), MIN(s.ts), MAX(s.ts) FROM samples s JOIN topics t ON t.id = s.topic GROUP BY s.topic ORDER BY t.name",
    )?;
    let rows = st.query_map([], |r| Ok(TopicInfo { name: r.get(0)?, count: r.get::<_, i64>(1)? as u64, first: r.get(2)?, last: r.get(3)? }))?;
    rows.collect()
}

/// One point of a chart: a time and the min, mean and max of its bucket.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub t: f64,
    pub min: f64,
    pub avg: f64,
    pub max: f64,
}

/// How the History tab draws a series (kept per series in the settings).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
#[serde(default)]
pub struct PlotStyle {
    pub kind: PlotKind,
    /// Logarithmic value axis (light, sound, particle counts …).
    pub log: bool,
    /// The value axis starts at zero (linear scale).
    pub zero: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum PlotKind {
    #[default]
    Line,
    Steps,
    Points,
    Bars,
    Area,
}

impl PlotKind {
    pub const ALL: [PlotKind; 5] = [PlotKind::Line, PlotKind::Steps, PlotKind::Points, PlotKind::Bars, PlotKind::Area];
    pub fn label(self) -> &'static str {
        match self {
            PlotKind::Line => "Line",
            PlotKind::Steps => "Steps",
            PlotKind::Points => "Points",
            PlotKind::Bars => "Bars",
            PlotKind::Area => "Area",
        }
    }
}

/// The settings key of a series' plot style ("topic", "topic#field", "topic › path").
pub fn style_key(series: &str, field: Option<&str>) -> String {
    match field {
        Some(f) => format!("{series} \u{203a} {f}"),
        None => series.to_string(),
    }
}

/// Samples of a topic between two times, for a chart and its table.
#[derive(Clone, Debug, Default)]
pub struct Series {
    pub topic: String,
    /// A JSON field inside the recorded messages, if that is what is shown.
    pub field: Option<String>,
    pub from: f64,
    pub to: f64,
    /// Numeric samples, averaged into buckets when there are many.
    pub points: Vec<Point>,
    pub bucketed: bool,
    /// Samples in the range.
    pub count: u64,
    pub numeric: u64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub avg: Option<f64>,
    /// The newest samples, newest first: (time, value).
    pub latest: Vec<(f64, String)>,
}

pub fn series(c: &Connection, topic: &str, from: f64, to: f64, buckets: usize) -> rusqlite::Result<Series> {
    series_of(c, topic, None, from, to, buckets)
}

/// A JSON path of the viewer ("a.list[1].x") as SQLite writes it
/// ("$.\"a\".\"list\"[1].\"x\""), keys quoted so any name works.
pub fn sqlite_path(path: &str) -> String {
    let mut out = String::from("$");
    let mut rest = path;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']').unwrap_or(r.len());
            out.push_str(&format!("[{}]", &r[..end]));
            rest = r.get(end + 1..).unwrap_or("");
        } else {
            let r = rest.strip_prefix('.').unwrap_or(rest);
            let end = r.find(['.', '[']).unwrap_or(r.len());
            out.push_str(&format!(".\"{}\"", r[..end].replace('"', "")));
            rest = &r[end..];
        }
    }
    out
}

/// The samples of a series (`field`: None) or of one JSON field inside its
/// recorded messages, as rows (ts, num, text): numbers and true/false
/// (1/0) are plotted, the rest is text.
fn source(field: Option<&str>) -> &'static str {
    match field {
        None => "WITH v AS (SELECT ts, num, text FROM samples WHERE topic = ?1 AND ts >= ?2 AND ts <= ?3)",
        Some(_) => {
            "WITH j AS (SELECT ts, text, CASE WHEN json_valid(text) THEN json_type(text, ?5) END AS jt
                        FROM samples WHERE topic = ?1 AND ts >= ?2 AND ts <= ?3 AND text IS NOT NULL),
                  v AS (SELECT ts,
                        CASE WHEN jt IN ('integer', 'real') THEN json_extract(text, ?5) WHEN jt = 'true' THEN 1.0 WHEN jt = 'false' THEN 0.0 END AS num,
                        CASE WHEN jt IN ('integer', 'real', 'true', 'false') THEN NULL ELSE json_extract(text, ?5) END AS text
                        FROM j WHERE jt IS NOT NULL AND jt != 'null')"
        }
    }
}

/// Bind the parameters a statement uses, out of (topic id, from, to, bucket width, path).
fn bind(st: &mut rusqlite::Statement, vals: &[&dyn rusqlite::ToSql]) -> rusqlite::Result<()> {
    for i in 1..=st.parameter_count() {
        st.raw_bind_parameter(i, vals[i - 1])?;
    }
    Ok(())
}

pub fn series_of(c: &Connection, topic: &str, field: Option<&str>, from: f64, to: f64, buckets: usize) -> rusqlite::Result<Series> {
    let mut s = Series { topic: topic.to_string(), field: field.map(str::to_string), from, to, ..Default::default() };
    let Some(id) = c.query_row("SELECT id FROM topics WHERE name = ?1", [topic], |r| r.get::<_, i64>(0)).optional()? else {
        return Ok(s);
    };
    let src = source(field);
    let path = field.map(sqlite_path).unwrap_or_default();
    let buckets = buckets.max(10);
    let w = ((to - from) / buckets as f64).max(1e-3);
    let vals: [&dyn rusqlite::ToSql; 5] = [&id, &from, &to, &w, &path];
    {
        let mut st = c.prepare_cached(&format!("{src} SELECT COUNT(*), COUNT(num), MIN(num), MAX(num), AVG(num) FROM v"))?;
        bind(&mut st, &vals)?;
        let mut rows = st.raw_query();
        if let Some(r) = rows.next()? {
            let (count, numeric): (i64, i64) = (r.get(0)?, r.get(1)?);
            (s.count, s.numeric, s.min, s.max, s.avg) = (count as u64, numeric as u64, r.get(2)?, r.get(3)?, r.get(4)?);
        }
    }
    let q = if s.numeric as usize <= buckets * 2 {
        format!("{src} SELECT ts, num, num, num FROM v WHERE num IS NOT NULL ORDER BY ts")
    } else {
        s.bucketed = true;
        format!("{src} SELECT AVG(ts), MIN(num), AVG(num), MAX(num) FROM v WHERE num IS NOT NULL GROUP BY CAST((ts - ?2) / ?4 AS INTEGER) ORDER BY 1")
    };
    {
        let mut st = c.prepare_cached(&q)?;
        bind(&mut st, &vals)?;
        let mut rows = st.raw_query();
        while let Some(r) = rows.next()? {
            s.points.push(Point { t: r.get(0)?, min: r.get(1)?, avg: r.get(2)?, max: r.get(3)? });
        }
    }
    let mut st = c.prepare_cached(&format!("{src} SELECT ts, num, text FROM v ORDER BY ts DESC LIMIT 200"))?;
    bind(&mut st, &vals)?;
    let mut rows = st.raw_query();
    while let Some(r) = rows.next()? {
        s.latest.push((r.get::<_, f64>(0)?, value_text(r.get(1)?, r.get(2)?)));
    }
    Ok(s)
}

fn value_text(num: Option<f64>, text: Option<String>) -> String {
    match num {
        Some(v) => crate::util::fmt_num(v, -1),
        None => text.unwrap_or_default(),
    }
}

/// Write a topic's samples between two times as CSV (time, unix time, value).
pub fn export_csv(c: &Connection, topic: &str, field: Option<&str>, from: f64, to: f64, path: &std::path::Path) -> Result<u64, String> {
    use std::io::Write;
    let id: Option<i64> = c.query_row("SELECT id FROM topics WHERE name = ?1", [topic], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?);
    writeln!(f, "time,unix_time,value").map_err(|e| e.to_string())?;
    let mut n = 0;
    if let Some(id) = id {
        let mut st = c.prepare(&format!("{} SELECT ts, num, text FROM v ORDER BY ts", source(field))).map_err(|e| e.to_string())?;
        let path = field.map(sqlite_path).unwrap_or_default();
        let w = 1.0f64;
        bind(&mut st, &[&id, &from, &to, &w, &path]).map_err(|e| e.to_string())?;
        let mut rows = st.raw_query();
        while let Some(r) = rows.next().map_err(|e| e.to_string())? {
            let ts: f64 = r.get(0).map_err(|e| e.to_string())?;
            let v = value_text(r.get(1).map_err(|e| e.to_string())?, r.get(2).map_err(|e| e.to_string())?);
            writeln!(f, "{},{ts:.3},{}", crate::util::fmt_datetime(ts), csv_field(&v)).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    f.flush().map_err(|e| e.to_string())?;
    Ok(n)
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn delete_topic(c: &Connection, topic: &str) -> rusqlite::Result<usize> {
    let Some(id) = c.query_row("SELECT id FROM topics WHERE name = ?1", [topic], |r| r.get::<_, i64>(0)).optional()? else {
        return Ok(0);
    };
    let n = c.execute("DELETE FROM samples WHERE topic = ?1", [id])?;
    c.execute("DELETE FROM topics WHERE id = ?1", [id])?;
    Ok(n)
}

/// First and last reading of each local day, from `from` on: what an
/// energy meter's day and month totals are worked out from.
pub fn day_ends(c: &Connection, name: &str, from: f64) -> rusqlite::Result<std::collections::BTreeMap<String, (f64, f64)>> {
    let mut out = std::collections::BTreeMap::new();
    let Some(id) = c.query_row("SELECT id FROM topics WHERE name = ?1", [name], |r| r.get::<_, i64>(0)).optional()? else {
        return Ok(out);
    };
    // SQLite gives the other columns of the row holding the MIN()/MAX().
    for (agg, first) in [("MIN", true), ("MAX", false)] {
        let sql = format!(
            "SELECT date(ts, 'unixepoch', 'localtime') AS d, num, {agg}(ts) FROM samples
             WHERE topic = ?1 AND ts >= ?2 AND num IS NOT NULL GROUP BY d"
        );
        let mut st = c.prepare(&sql)?;
        let rows = st.query_map(params![id, from], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?;
        for row in rows {
            let (d, v) = row?;
            let e = out.entry(d).or_insert((v, v));
            if first {
                e.0 = v;
            } else {
                e.1 = v;
            }
        }
    }
    Ok(out)
}

/// Bring in day readings kept elsewhere (an energy meter's old file): two
/// samples, near the start and end of each day the database lacks.
pub fn import_days(c: &Connection, name: &str, days: &std::collections::BTreeMap<String, (f64, f64)>) -> rusqlite::Result<usize> {
    use chrono::{Local, NaiveDate, TimeZone};
    if days.is_empty() {
        return Ok(0);
    }
    let have = day_ends(c, name, 0.0)?;
    let id = topic_id(c, name)?;
    let mut n = 0;
    let tx = c.unchecked_transaction()?;
    for (d, (first, last)) in days {
        if have.contains_key(d) {
            continue;
        }
        let Ok(date) = NaiveDate::parse_from_str(d, "%Y-%m-%d") else { continue };
        let Some(start) = date.and_hms_opt(0, 1, 0).and_then(|t| Local.from_local_datetime(&t).earliest()) else { continue };
        let Some(end) = date.and_hms_opt(23, 59, 0).and_then(|t| Local.from_local_datetime(&t).earliest()) else { continue };
        for (ts, v) in [(start.timestamp(), first), (end.timestamp(), last)] {
            tx.execute("INSERT INTO samples(topic, ts, num, text) VALUES (?1, ?2, ?3, NULL)", params![id, ts as f64, v])?;
            n += 1;
        }
    }
    tx.commit()?;
    Ok(n)
}

pub fn alert_log(c: &Connection, limit: usize) -> rusqlite::Result<Vec<AlertRow>> {
    let mut st = c.prepare_cached("SELECT ts, rule, topic, event, message FROM alerts ORDER BY ts DESC LIMIT ?1")?;
    let rows = st.query_map([limit as i64], |r| Ok(AlertRow { ts: r.get(0)?, rule: r.get(1)?, topic: r.get(2)?, event: r.get(3)?, message: r.get(4)? }))?;
    rows.collect()
}

pub fn clear_alert_log(c: &Connection) -> rusqlite::Result<usize> {
    c.execute("DELETE FROM alerts", [])
}

/// Give the space of deleted rows back to the file system.
pub fn vacuum(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        setup(&c).unwrap();
        c
    }

    fn add(c: &Connection, topic: &str, ts: f64, num: Option<f64>, text: Option<&str>) {
        let id = topic_id(c, topic).unwrap();
        c.execute("INSERT INTO samples(topic, ts, num, text) VALUES (?1, ?2, ?3, ?4)", params![id, ts, num, text]).unwrap();
    }

    #[test]
    fn values() {
        assert_eq!(sample_value("", b" 21.5 "), Some((Some(21.5), None)));
        assert_eq!(sample_value("", b"on"), Some((None, Some("on".into()))));
        assert_eq!(sample_value("temp", br#"{"temp": 19}"#), Some((Some(19.0), None)));
        assert_eq!(sample_value("temp", br#"{"hum": 50}"#), None);
        let list = vec![
            RecordCfg { filter: "a/b".into(), enabled: false, ..Default::default() },
            RecordCfg { filter: "a/+".into(), keep_days: 7, ..Default::default() },
        ];
        assert_eq!(recorder_for(&list, "a/b").unwrap().keep_days, 7);
        assert!(recorder_for(&list, "b/c").is_none());
    }

    #[test]
    fn fields_and_series() {
        let mut old: RecordCfg = serde_json::from_str(r#"{"filter":"p/+","json_path":"energy"}"#).unwrap();
        old.upgrade();
        assert_eq!(old.fields, ["energy"]);
        assert!(!serde_json::to_string(&old).unwrap().contains("json_path"));
        let list = vec![
            RecordCfg { filter: "p/+".into(), fields: vec!["energy".into(), " power ".into()], keep_days: 7, ..Default::default() },
            RecordCfg { filter: "p/1".into(), fields: vec![" ".into()], keep_days: 99, ..Default::default() },
        ];
        let names: Vec<String> = recorders(&list, "p/1").into_iter().map(|r| r.0).collect();
        assert_eq!(names, ["p/1#energy", "p/1#power", "p/1"]);
        assert_eq!(retention_for(&list, "p/1#energy").unwrap().keep_days, 7);
        assert_eq!(retention_for(&list, "p/1").unwrap().keep_days, 99);
        assert_eq!(split_series("p/1#a.b[0]"), ("p/1", Some("a.b[0]")));
        assert_eq!(series_label("p/1"), "p/1");
    }

    #[test]
    fn days_and_import() {
        use chrono::{Local, TimeZone};
        let c = mem();
        let at = |d: u32, h: u32| Local.with_ymd_and_hms(2026, 11, d, h, 0, 0).unwrap().timestamp() as f64;
        add(&c, "m#e", at(1, 6), Some(10.0), None);
        add(&c, "m#e", at(1, 12), Some(11.0), None);
        add(&c, "m#e", at(1, 20), Some(12.5), None);
        add(&c, "m#e", at(2, 9), Some(13.0), None);
        let d = day_ends(&c, "m#e", 0.0).unwrap();
        assert_eq!(d.get("2026-11-01"), Some(&(10.0, 12.5)));
        assert_eq!(d.get("2026-11-02"), Some(&(13.0, 13.0)));
        let mut old = std::collections::BTreeMap::new();
        old.insert("2026-10-31".to_string(), (8.0, 9.5));
        old.insert("2026-11-01".to_string(), (0.0, 0.0)); // already there: left alone
        assert_eq!(import_days(&c, "m#e", &old).unwrap(), 2);
        let d = day_ends(&c, "m#e", 0.0).unwrap();
        assert_eq!(d.get("2026-10-31"), Some(&(8.0, 9.5)));
        assert_eq!(d.get("2026-11-01"), Some(&(10.0, 12.5)));
    }

    #[test]
    fn series_and_buckets() {
        let c = mem();
        for i in 0..1000 {
            add(&c, "t", i as f64, Some((i % 10) as f64), None);
        }
        add(&c, "t", 500.5, None, Some("glitch"));
        // 100 buckets of exactly 10 s: each holds the values 0 to 9.
        let s = series(&c, "t", 0.0, 1000.0, 100).unwrap();
        assert_eq!((s.count, s.numeric), (1001, 1000));
        assert!(s.bucketed && s.points.len() <= 101, "{}", s.points.len());
        assert_eq!((s.min, s.max), (Some(0.0), Some(9.0)));
        assert!(s.points.iter().all(|p| p.min == 0.0 && p.max == 9.0));
        assert_eq!(s.latest[0].1, "9");
        let s = series(&c, "t", 0.0, 99.0, 100).unwrap();
        assert!(!s.bucketed && s.points.len() == 100);
        assert_eq!(series(&c, "none", 0.0, 1.0, 10).unwrap().count, 0);
    }

    #[test]
    fn fields_inside_messages() {
        assert_eq!(sqlite_path("a.list[1].x"), "$.\"a\".\"list\"[1].\"x\"");
        assert_eq!(sqlite_path("[0]"), "$[0]");
        assert_eq!(sqlite_path("odd key"), "$.\"odd key\"");
        let c = mem();
        add(&c, "p", 1.0, None, Some(r#"{"power": 10, "on": true, "name": "a", "sub": {"t": 2.5}}"#));
        add(&c, "p", 2.0, None, Some(r#"{"power": 30.5, "on": false, "name": "b"}"#));
        add(&c, "p", 3.0, None, Some("not json"));
        add(&c, "p", 4.0, Some(7.0), None);
        let s = series_of(&c, "p", Some("power"), 0.0, 10.0, 10).unwrap();
        assert_eq!((s.count, s.numeric, s.min, s.max), (2, 2, Some(10.0), Some(30.5)));
        assert_eq!(s.points.len(), 2);
        assert_eq!(s.latest[0], (2.0, "30.5".to_string()));
        let s = series_of(&c, "p", Some("on"), 0.0, 10.0, 10).unwrap();
        assert_eq!(s.points.iter().map(|p| p.avg).collect::<Vec<_>>(), [1.0, 0.0]);
        let s = series_of(&c, "p", Some("name"), 0.0, 10.0, 10).unwrap();
        assert_eq!((s.count, s.numeric), (2, 0));
        assert_eq!(s.latest[0].1, "b");
        let s = series_of(&c, "p", Some("sub.t"), 0.0, 10.0, 10).unwrap();
        assert_eq!((s.count, s.avg), (1, Some(2.5)));
        // The whole series is unchanged: four values, one a number.
        let s = series(&c, "p", 0.0, 10.0, 10).unwrap();
        assert_eq!((s.count, s.numeric), (4, 1));
    }

    #[test]
    fn purge_and_delete() {
        let c = mem();
        let day = 86400.0;
        add(&c, "keep/x", 0.0, Some(1.0), None);
        add(&c, "short/x", 0.0, Some(1.0), None);
        add(&c, "short/x", 9.5 * day, Some(2.0), None);
        add(&c, "gone/x", 0.0, Some(1.0), None);
        let ret = vec![
            RecordCfg { filter: "short/#".into(), keep_days: 1, ..Default::default() },
            RecordCfg { filter: "gone/#".into(), keep_days: 2, enabled: false, ..Default::default() },
            RecordCfg { filter: "keep/#".into(), keep_days: 0, ..Default::default() },
        ];
        assert_eq!(purge(&c, &ret, 10.0 * day).unwrap(), 2);
        let names: Vec<String> = topics(&c).unwrap().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["keep/x", "short/x"]);
        assert_eq!(delete_topic(&c, "short/x").unwrap(), 1);
        assert_eq!(topics(&c).unwrap().len(), 1);
        // The line that records a topic sets its retention, not a disabled one above it.
        add(&c, "home/kitchen/t", 0.0, Some(1.0), None);
        let ret = vec![
            RecordCfg { filter: "home/kitchen/t".into(), keep_days: 1, enabled: false, ..Default::default() },
            RecordCfg { filter: "home/#".into(), keep_days: 365, ..Default::default() },
        ];
        assert_eq!(purge(&c, &ret, 10.0 * day).unwrap(), 0);
    }

    #[test]
    fn deleted_topic_keeps_recording() {
        let dir = std::env::temp_dir().join(format!("mqtt-explorer-test-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let h = History::start(egui::Context::default(), dir.join("h.db"));
        let wait = |p: Pending<u64>| {
            let t0 = Instant::now();
            loop {
                if let Some(v) = p.take() {
                    return v;
                }
                assert!(t0.elapsed() < Duration::from_secs(10), "no answer");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        h.send(Req::Sample { topic: "a/x".into(), ts: 1.0, num: Some(1.0), text: None });
        assert_eq!(wait(h.ask(|c| delete_topic(c, "a/x").unwrap() as u64)), 1);
        h.send(Req::Sample { topic: "b/y".into(), ts: 2.0, num: Some(2.0), text: None });
        h.send(Req::Sample { topic: "a/x".into(), ts: 3.0, num: Some(3.0), text: None });
        // Both are listed, each with its own value.
        assert_eq!(wait(h.ask(|c| topics(c).unwrap().iter().map(|t| t.count).sum::<u64>())), 2);
        assert_eq!(wait(h.ask(|c| series(c, "a/x", 0.0, 10.0, 10).unwrap().points.len() as u64)), 1);
        h.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recorder_thread_and_csv() {
        let dir = std::env::temp_dir().join(format!("mqtt-explorer-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let h = History::start(egui::Context::default(), dir.join("h.db"));
        h.send(Req::Sample { topic: "a/b".into(), ts: 100.0, num: Some(1.5), text: None });
        h.send(Req::Sample { topic: "a/b".into(), ts: 101.0, num: None, text: Some("x,\"y\"".into()) });
        h.send(Req::Alert(AlertRow { ts: 102.0, rule: "r".into(), topic: "a/b".into(), event: "fired".into(), message: "m".into() }));
        let csv = dir.join("out.csv");
        let c2 = csv.clone();
        let p = h.ask(move |c| (series(c, "a/b", 0.0, 200.0, 10).unwrap().count, export_csv(c, "a/b", None, 0.0, 200.0, &c2).unwrap(), alert_log(c, 10).unwrap().len()));
        let t0 = Instant::now();
        let got = loop {
            if let Some(v) = p.take() {
                break v;
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "no answer");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(got, (2, 2, 1));
        let text = std::fs::read_to_string(&csv).unwrap();
        assert!(text.lines().nth(2).unwrap().ends_with(",101.000,\"x,\"\"y\"\"\""), "{text}");
        h.close();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
