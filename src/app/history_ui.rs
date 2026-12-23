// SPDX-License-Identifier: GPL-3.0-or-later
//! The History tab: what to record, the recorded series, and a chart (or
//! use per day / month), table and CSV export of one series over a chosen
//! time span.

use super::*;
use crate::history::{self, Pending, Point, Series, TopicInfo};
use crate::jsonview::JsonDoc;
use crate::dashboard::round_step as nice_step;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const RANGES: [(&str, f64); 6] = [("1 hour", 3600.0), ("6 hours", 21600.0), ("24 hours", 86400.0), ("7 days", 7.0 * 86400.0), ("30 days", 30.0 * 86400.0), ("1 year", 365.0 * 86400.0)];
/// The shown span is fetched again this often while it ends "now".
const REFRESH_S: f64 = 15.0;
/// Energy meters: readings are kept this long, at most one every this often.

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Chart,
    Days,
    Months,
}

type Days = BTreeMap<String, (f64, f64)>;

pub struct HistUi {
    pub topic: String,
    range: usize,
    view: View,
    series: Option<Series>,
    pending: Option<Pending<Result<Series, String>>>,
    /// (topic, range) of the last request, and when it was made.
    asked: Option<(String, Option<String>, usize, f64)>,
    /// A JSON field plotted out of a series of whole messages: (series, field).
    field: Option<(String, String)>,
    /// Day readings of the shown series, for the use per day / month.
    days: Option<(String, Days)>,
    days_pending: Option<Pending<(String, Days)>>,
    days_at: f64,
    topics: Vec<TopicInfo>,
    topics_pending: Option<Pending<Vec<TopicInfo>>>,
    topics_at: f64,
    new_filter: String,
    note: String,
    confirm_delete: Option<String>,
    size: u64,
    size_at: f64,
    busy: Option<Pending<String>>,
    /// The value picked in the table, shown in the record viewer.
    row: Option<(f64, JsonDoc)>,
    /// JSON fields seen in the last message of a filter's topics: (when, paths).
    field_cache: HashMap<String, (f64, Vec<String>)>,
    /// Charts waiting for their recorded values: widget id -> answer.
    pub charts: HashMap<u64, Pending<Vec<(String, Vec<(f64, f64)>)>>>,
    /// Energy meters waiting for their day readings: widget id -> (old file
    /// moved in, readings).
    meters: HashMap<u64, Pending<(bool, Days)>>,
    /// The chosen topic may be recorded only as fields: once the list is
    /// read, show its first field instead.
    find_field: bool,
    /// The background recorder (recorder.rs): its status, when it was
    /// looked at, whether its service file is there / starts at login.
    rec: crate::recorder::Status,
    rec_at: f64,
    /// The service as systemd sees it, asked off the window's thread.
    svc: crate::recorder::Service,
    svc_at: f64,
    svc_pending: Option<Arc<Mutex<Option<crate::recorder::Service>>>>,
    svc_refreshed: bool,
    rec_job: Option<Arc<Mutex<Option<Result<String, String>>>>>,
    rec_log: Option<String>,
}

impl Default for HistUi {
    fn default() -> Self {
        HistUi {
            topic: String::new(),
            range: 2,
            view: View::Chart,
            series: None,
            pending: None,
            asked: None,
            field: None,
            days: None,
            days_pending: None,
            days_at: f64::NEG_INFINITY,
            topics: Vec::new(),
            topics_pending: None,
            topics_at: f64::NEG_INFINITY,
            new_filter: String::new(),
            note: String::new(),
            confirm_delete: None,
            size: 0,
            size_at: f64::NEG_INFINITY,
            busy: None,
            row: None,
            field_cache: HashMap::new(),
            charts: HashMap::new(),
            meters: HashMap::new(),
            find_field: false,
            rec: Default::default(),
            rec_at: f64::NEG_INFINITY,
            svc: Default::default(),
            svc_at: f64::NEG_INFINITY,
            svc_pending: None,
            svc_refreshed: false,
            rec_job: None,
            rec_log: None,
        }
    }
}

pub(super) use crate::history::{all_records, METER_DAYS, METER_INTERVAL};

impl App {
    /// Look whether the background recorder runs (every few seconds, when
    /// the window is drawn anyway): while it does, this window doesn't record.
    pub(super) fn poll_recorder(&mut self) {
        let t = now();
        if t - self.hist_ui.rec_at >= 3.0 {
            self.hist_ui.rec_at = t;
            let s = crate::recorder::status();
            self.watch.recorder_runs.store(s.running, std::sync::atomic::Ordering::Relaxed);
            self.hist_ui.rec = s;
        }
    }

    fn recorder_section(&mut self, ui: &mut egui::Ui) {
        use crate::recorder;
        let h = &mut self.hist_ui;
        let t = now();
        // systemd's view: every 10 s while shown, at once after an action.
        if let Some(p) = &h.svc_pending {
            let got = p.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(s) = got {
                h.svc = s;
                h.svc_pending = None;
            }
        }
        if h.svc_pending.is_none() && h.rec_job.is_none() && t - h.svc_at >= 10.0 {
            h.svc_at = t;
            let refresh = !std::mem::replace(&mut h.svc_refreshed, true);
            let slot: Arc<Mutex<Option<recorder::Service>>> = Arc::default();
            let s = slot.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                if refresh {
                    recorder::refresh_unit();
                }
                *s.lock().unwrap_or_else(|e| e.into_inner()) = Some(recorder::service());
                ctx.request_repaint();
            });
            h.svc_pending = Some(slot);
        }
        let done = h.rec_job.as_ref().and_then(|job| job.lock().unwrap_or_else(|e| e.into_inner()).take());
        if let Some(res) = done {
            h.note = res.unwrap_or_else(|e| format!("The background recorder: {e}"));
            h.rec_job = None;
            h.rec_at = f64::NEG_INFINITY;
            h.svc_at = f64::NEG_INFINITY;
            if h.rec_log.is_some() {
                h.rec_log = Some(recorder::journal());
            }
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.heading("Background recorder");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("?").on_hover_text("About the background recorder (Help tab)").clicked() {
                    crate::help::request(ui.ctx(), "history.md#the-background-recorder");
                }
            });
        });
        let svc = h.svc.clone();
        let info = |k: &str| h.rec.info.get(k).cloned().unwrap_or_default();
        let green = Color32::from_rgb(80, 190, 110);
        if h.rec.running {
            ui.label(RichText::new("\u{25cf} Recording, also with this window closed").color(green));
            ui.label(RichText::new(format!("{}\n{} values since {}", info("state"), info("values"), info("started"))).weak().small());
        } else if svc.active == "failed" || svc.active == "activating" {
            ui.label(RichText::new(format!("\u{26a0} Not running ({}): see the log", if svc.result.is_empty() { &svc.active } else { &svc.result })).color(ui.visuals().warn_fg_color));
        } else {
            ui.label(RichText::new("\u{25cb} Stopped: values are recorded only while this window is open.").weak());
        }
        if !svc.available && h.svc_at.is_finite() && h.svc_pending.is_none() {
            ui.label(RichText::new("systemd isn't available here: run \u{201c}mqtt-explorer --recorder\u{201d} some other way to record without the window.").weak().small());
            return;
        }
        let busy = h.rec_job.is_some();
        let mut job: Option<Box<dyn FnOnce() -> Result<String, String> + Send>> = None;
        let mut auto = svc.enabled;
        let tip = "Start the recorder when the computer starts, before anyone logs in, and keep it running until stopped";
        if ui.add_enabled(!busy, egui::Checkbox::new(&mut auto, "Start with the system")).on_hover_text(tip).changed() {
            job = Some(Box::new(move || recorder::set_autostart(auto)));
        }
        if svc.enabled && !svc.linger {
            ui.label(RichText::new("Starts at login only: lingering is off (loginctl enable-linger).").weak().small());
        }
        ui.horizontal_wrapped(|ui| {
            let running = h.rec.running || svc.active == "active";
            if !running && ui.add_enabled(!busy, egui::Button::new("Start")).on_hover_text("Start it now; it keeps running, restarting by itself if it fails, until stopped").clicked() {
                job = Some(Box::new(recorder::start));
            }
            if running {
                let stop_tip = if svc.enabled { "Stop it now (it starts again with the system unless \u{201c}Start with the system\u{201d} is off)" } else { "Stop it now" };
                if ui.add_enabled(!busy, egui::Button::new("Stop")).on_hover_text(stop_tip).clicked() {
                    job = Some(Box::new(recorder::stop));
                }
                if ui.add_enabled(!busy, egui::Button::new("Restart")).on_hover_text("Stop and start it again (with this version of the program)").clicked() {
                    job = Some(Box::new(recorder::restart));
                }
            }
            if (running || svc.file) && ui.selectable_label(h.rec_log.is_some(), "Log").on_hover_text("Its last messages (journalctl)").clicked() {
                h.rec_log = if h.rec_log.is_some() { None } else { Some(recorder::journal()) };
            }
            if busy || h.svc_pending.is_some() && !h.svc_at.is_finite() {
                ui.spinner();
            }
        });
        if let Some(f) = job {
            let slot: Arc<Mutex<Option<Result<String, String>>>> = Arc::default();
            let s = slot.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let r = f();
                *s.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                ctx.request_repaint();
            });
            h.rec_job = Some(slot);
        }
        if let Some(text) = &h.rec_log {
            egui::ScrollArea::both().id_salt("rec-log").max_height(160.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(text).monospace().small()).extend());
            });
        }
    }

    /// Charts set to start with recorded values, and energy meters: ask the
    /// database once, and put the answer in front of the live values.
    pub(super) fn chart_prefill(&mut self) {
        let t = now();
        let mut asks = Vec::new();
        for w in all_widgets(&self.cfg.dashboards, &self.popups) {
            if let Some(st) = self.states.get_mut(&w.id) {
                if let Some(req) = dashboard::db_request(w, st, t) {
                    asks.push((w.id, req));
                }
            }
        }
        for (id, (pick, from)) in asks {
            let p = self.history.ask(move |c| {
                let names: Vec<(String, String)> = history::topics(c).unwrap_or_default().into_iter().filter_map(|t| pick(&t.name).map(|l| (t.name, l))).take(20).collect();
                names
                    .into_iter()
                    .filter_map(|(n, label)| {
                        let s = history::series(c, &n, from, t, dashboard::DB_POINTS).ok()?;
                        Some((label, s.points.iter().map(|q| (q.t, q.avg)).collect()))
                    })
                    .collect()
            });
            self.hist_ui.charts.insert(id, p);
        }
        let done: Vec<u64> = self.hist_ui.charts.keys().copied().collect();
        for id in done {
            let Some(data) = self.hist_ui.charts.get(&id).and_then(|p| p.take()) else { continue };
            self.hist_ui.charts.remove(&id);
            let cfg = all_widgets(&self.cfg.dashboards, &self.popups).find(|w| w.id == id).cloned();
            if let (Some(cfg), Some(st)) = (cfg, self.states.get_mut(&id)) {
                dashboard::db_fill(&cfg, st, data);
            }
        }
        // Energy meters: move an old file of day readings into the database
        // (once), then read the days back.
        let mut meters = Vec::new();
        for w in self.cfg.dashboards.iter().flat_map(|d| d.widgets.iter()) {
            let Some(name) = dashboard::meter_series(w) else { continue };
            let st = self.states.entry(w.id).or_default();
            if !st.energy_db_asked {
                st.energy_db_asked = true;
                dashboard::ensure_history(w, st);
                meters.push((w.id, name, st.energy_days.clone()));
            }
        }
        for (id, name, old) in meters {
            let from = t - 800.0 * 86400.0;
            let p = self.history.ask(move |c| {
                let moved = history::import_days(c, &name, &old).is_ok() && !old.is_empty();
                (moved, history::day_ends(c, &name, from).unwrap_or_default())
            });
            self.hist_ui.meters.insert(id, p);
        }
        let done: Vec<u64> = self.hist_ui.meters.keys().copied().collect();
        for id in done {
            let Some((moved, days)) = self.hist_ui.meters.get(&id).and_then(|p| p.take()) else { continue };
            self.hist_ui.meters.remove(&id);
            if moved {
                dashboard::retire_energy_file(id);
            }
            if let Some(st) = self.states.get_mut(&id) {
                dashboard::merge_energy_days(st, days);
            }
        }
    }

    /// Record `topic` (exactly), or stop recording it.
    pub(super) fn toggle_recording(&mut self, topic: &str) {
        if let Some(i) = self.cfg.records.iter().position(|r| r.filter.trim() == topic) {
            self.cfg.records.remove(i);
            self.info = format!("{topic} is no longer recorded (what was recorded stays in the History tab)");
        } else {
            self.cfg.records.push(RecordCfg { filter: topic.to_string(), ..Default::default() });
            self.info = format!("Recording {topic} \u{2013} see the History tab");
        }
    }

    /// Record one JSON field of `topic`: added to the line for that topic
    /// which already records fields, or a new line.
    pub(super) fn record_field(&mut self, topic: &str, field: &str) {
        match self.cfg.records.iter_mut().find(|r| r.filter.trim() == topic && !r.fields.iter().all(|f| f.trim().is_empty())) {
            Some(r) => {
                if !r.fields.iter().any(|f| f.trim() == field) {
                    r.fields.push(field.to_string());
                }
                r.enabled = true;
            }
            None => self.cfg.records.push(RecordCfg { filter: topic.to_string(), fields: vec![field.to_string()], ..Default::default() }),
        }
        self.info = format!("Recording {} \u{2013} see the History tab", history::series_label(&history::series_name(topic, field)));
    }

    pub(super) fn show_history_of(&mut self, topic: &str) {
        self.hist_ui.topic = topic.to_string();
        self.hist_ui.asked = None;
        self.hist_ui.row = None;
        self.hist_ui.days = None;
        // A topic recorded only as fields: show its first field.
        self.hist_ui.topics_at = f64::NEG_INFINITY;
        self.hist_ui.find_field = true;
        self.tab = Tab::History;
    }

    /// JSON fields of the newest message on a topic the filter covers.
    fn fields_seen(&mut self, filter: &str) -> Vec<String> {
        let t = now();
        if let Some((at, v)) = self.hist_ui.field_cache.get(filter) {
            if t - at < 5.0 {
                return v.clone();
            }
        }
        let f = filter.trim();
        let mut found = Vec::new();
        if valid_filter(f) {
            let newest = self
                .tree
                .nodes
                .iter()
                .chain(&self.others.nodes)
                .filter(|n| n.count > 0 && topic_matches(f, &n.path))
                .filter_map(|n| n.history.back())
                .max_by(|a, b| a.ts.total_cmp(&b.ts));
            if let Some(m) = newest {
                if let Some(v) = JsonDoc::new(decode_payload(&m.payload)).value {
                    found = crate::jsonview::leaf_paths(&v, 80);
                }
            }
        }
        self.hist_ui.field_cache.insert(filter.to_string(), (t, found.clone()));
        found
    }

    pub(super) fn history_tab(&mut self, ui: &mut egui::Ui) {
        let t = now();
        let h = &mut self.hist_ui;
        if let Some(p) = &h.topics_pending {
            if let Some(v) = p.take() {
                h.topics = v;
                h.topics_pending = None;
                if std::mem::take(&mut h.find_field) && !h.topics.iter().any(|t| t.name == h.topic) {
                    if let Some(t) = h.topics.iter().find(|t| history::split_series(&t.name).0 == h.topic) {
                        h.topic = t.name.clone();
                    }
                }
                if h.topic.is_empty() {
                    if let Some(first) = h.topics.first() {
                        h.topic = first.name.clone();
                    }
                }
            }
        }
        if h.topics_pending.is_none() && t - h.topics_at > 30.0 {
            h.topics_at = t;
            h.topics_pending = Some(self.history.ask(|c| history::topics(c).unwrap_or_default()));
        }
        if t - h.size_at > 10.0 {
            h.size_at = t;
            h.size = history::db_size();
        }
        if let Some(p) = &h.busy {
            if let Some(msg) = p.take() {
                h.note = msg;
                h.busy = None;
                h.topics_at = f64::NEG_INFINITY;
                h.asked = None;
                h.days_at = f64::NEG_INFINITY;
            }
        }
        ui.ctx().request_repaint_after(Duration::from_secs(5));

        let width = ui.available_width();
        egui::SidePanel::left("history-side")
            .resizable(true)
            .default_width(340.0)
            .width_range(240.0..=(width * 0.6).max(260.0))
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("history-side").auto_shrink([false; 2]).show(ui, |ui| self.recording_list(ui));
            });
        egui::CentralPanel::default().show_inside(ui, |ui| self.history_view(ui));
        self.history_dialogs(ui.ctx());
    }

    fn recording_list(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("Recording");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("?").on_hover_text("Help on the history").clicked() {
                    crate::help::request(ui.ctx(), "history.md");
                }
            });
        });
        ui.label(RichText::new("Topics or filters (+, #) saved to the history database, whole or only some JSON fields. Retained messages, which the broker sends again on every connection, are not recorded.").weak().small());
        ui.add_space(4.0);
        let mut remove = None;
        let seen: Vec<Vec<String>> = (0..self.cfg.records.len()).map(|i| self.cfg.records[i].filter.clone()).collect::<Vec<_>>().iter().map(|f| self.fields_seen(f)).collect();
        for (i, r) in self.cfg.records.iter_mut().enumerate() {
            // Right to left: the text field takes what is left, so the row
            // never pushes the panel wider.
            ui.horizontal(|ui| {
                ui.checkbox(&mut r.enabled, "").on_hover_text("Recording on");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("\u{2716}").on_hover_text("Stop recording this (what was recorded stays)").clicked() {
                        remove = Some(i);
                    }
                    ui.add(TextEdit::singleline(&mut r.filter).desired_width(ui.available_width()).hint_text("topic or filter"));
                });
            });
            egui::CollapsingHeader::new(RichText::new(record_summary(r)).weak().small()).id_salt(("rec-opts", i)).show(ui, |ui| {
                record_options(ui, i, r, &seen[i]);
            });
        }
        if let Some(i) = remove {
            self.cfg.records.remove(i);
        }
        ui.horizontal(|ui| {
            let h = &mut self.hist_ui;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clicked = ui.button("Add").clicked();
                let resp = ui.add(TextEdit::singleline(&mut h.new_filter).hint_text("home/+/temperature").desired_width(ui.available_width()));
                crate::util::hint_menu(&resp, &mut h.new_filter, "home/+/temperature");
                let add = clicked || (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                let f = h.new_filter.trim().to_string();
                if add && valid_filter(&f) && !self.cfg.records.iter().any(|r| r.filter.trim() == f) {
                    self.cfg.records.push(RecordCfg { filter: f, ..Default::default() });
                    h.new_filter.clear();
                }
            });
        });
        let meters: Vec<RecordCfg> = all_records(&self.cfg).into_iter().filter(|r| r.meter.is_some()).collect();
        if !meters.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Energy meters, recorded for their day and month totals").strong().small());
            for m in &meters {
                let name = history::series_name(m.filter.trim(), m.fields.first().map_or("", |f| f.as_str()));
                ui.horizontal(|ui| {
                    ui.label("\u{26a1}");
                    ui.add(egui::Label::new(RichText::new(history::series_label(&name)).monospace().small()).truncate()).on_hover_text(format!(
                        "{}: one reading every {} minutes at most, kept {} days",
                        m.meter.as_deref().unwrap_or(""),
                        METER_INTERVAL / 60.0,
                        METER_DAYS
                    ));
                });
            }
        }

        ui.add_space(14.0);
        ui.heading("Recorded");
        let h = &mut self.hist_ui;
        if let Some(e) = self.history.error.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
        }
        if h.topics.is_empty() {
            ui.label(RichText::new(if h.topics_pending.is_some() { "Reading\u{2026}" } else { "Nothing recorded yet." }).weak());
        }
        for ti in &h.topics {
            let selected = h.topic == ti.name;
            let meter = meters.iter().any(|m| history::recorders(std::slice::from_ref(m), history::split_series(&ti.name).0).iter().any(|r| r.0 == ti.name));
            let label = format!("{}{}", if meter { "\u{26a1} " } else { "" }, history::series_label(&ti.name));
            if ui.add(egui::Button::selectable(selected, label).truncate()).on_hover_text(format!("Last value saved {}", fmt_datetime(ti.last))).clicked() {
                h.topic = ti.name.clone();
                h.asked = None;
                h.row = None;
                h.days = None;
                h.view = if meter { View::Days } else { View::Chart };
            }
            ui.label(RichText::new(format!("    {} values since {}", ti.count, fmt_local(ti.first, "%Y-%m-%d"))).weak().small());
        }
        ui.add_space(14.0);
        ui.heading("Database");
        ui.label(format!("{} on disk", human_size(h.size)));
        ui.add(egui::Label::new(RichText::new(history::db_path().display().to_string()).monospace().small()).truncate())
            .on_hover_text("The database is a standard SQLite file: other programs (sqlite3, Python, …) can read it.");
        ui.horizontal(|ui| {
            if ui.add_enabled(h.busy.is_none(), egui::Button::new("Compact")).on_hover_text("Give the space of deleted values back to the disk").clicked() {
                h.busy = Some(self.history.ask(|c| match history::vacuum(c) {
                    Ok(()) => "Database compacted".to_string(),
                    Err(e) => format!("Could not compact the database: {e}"),
                }));
            }
            if ui.button("Refresh").clicked() {
                h.topics_at = f64::NEG_INFINITY;
                h.asked = None;
                h.size_at = f64::NEG_INFINITY;
                h.days_at = f64::NEG_INFINITY;
            }
        });
        self.recorder_section(ui);
        let h = &mut self.hist_ui;
        if !h.note.is_empty() {
            ui.label(RichText::new(&h.note).weak());
        }
    }

    fn history_view(&mut self, ui: &mut egui::Ui) {
        let t = now();
        let all = all_records(&self.cfg);
        let h = &mut self.hist_ui;
        if h.topic.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Nothing chosen").size(16.0));
                ui.label(RichText::new("Add topics to the recording list on the left, or select a topic in the Explorer and press \u{201c}Record history\u{201d}.").weak());
            });
            return;
        }
        // Fetch the span when the series or range changes, and regularly while it ends now.
        if let Some(p) = &h.pending {
            if let Some(res) = p.take() {
                h.pending = None;
                match res {
                    Ok(s) => h.series = Some(s),
                    Err(e) => h.note = e,
                }
            }
        }
        let field = h.field.as_ref().filter(|(s, _)| *s == h.topic).map(|(_, f)| f.clone());
        if field.is_some() {
            h.view = View::Chart;
        }
        let stale = match &h.asked {
            Some((topic, f, range, at)) => *topic != h.topic || *f != field || *range != h.range || t - at > REFRESH_S,
            None => true,
        };
        if stale && h.pending.is_none() {
            let (topic, span, f) = (h.topic.clone(), RANGES[h.range].1, field.clone());
            let buckets = (ui.available_width() / 2.0).clamp(50.0, 800.0) as usize;
            h.asked = Some((topic.clone(), field.clone(), h.range, t));
            h.pending = Some(self.history.ask(move |c| history::series_of(c, &topic, f.as_deref(), t - span, t, buckets).map_err(|e| e.to_string())));
        }
        if let Some(p) = &h.days_pending {
            if let Some(d) = p.take() {
                h.days = Some(d);
                h.days_pending = None;
            }
        }
        let days_stale = h.days.as_ref().is_none_or(|(n, _)| *n != h.topic) || t - h.days_at > REFRESH_S * 4.0;
        if h.view != View::Chart && days_stale && h.days_pending.is_none() {
            h.days_at = t;
            let name = h.topic.clone();
            h.days_pending = Some(self.history.ask(move |c| {
                let d = history::day_ends(c, &name, t - 400.0 * 86400.0).unwrap_or_default();
                (name, d)
            }));
        }
        let (topic, _) = history::split_series(&h.topic);
        let recorded = history::recorders(&all, topic).iter().any(|r| r.0 == h.topic);

        ui.horizontal(|ui| {
            let mut name = history::series_label(&h.topic);
            if let Some(f) = &field {
                name = format!("{name} \u{203a} {f}");
            }
            ui.add(egui::Label::new(RichText::new(name).size(16.0).strong()).truncate());
            if field.is_some() {
                if ui.small_button("\u{2716} Whole messages").on_hover_text("Back to the recorded messages themselves").clicked() {
                    h.field = None;
                    h.row = None;
                }
            } else if !recorded {
                ui.label(RichText::new("(not being recorded now)").weak());
            }
        });
        if field.is_some() {
            ui.label(RichText::new("A field read out of the recorded messages. To keep only this field from now on, use \u{201c}Record this field\u{201d}.").weak().small());
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut h.view, View::Chart, "Values");
            if field.is_none() {
                ui.selectable_value(&mut h.view, View::Days, "Use per day").on_hover_text("For counters (energy, water, gas \u{2026}): how much each day added");
                ui.selectable_value(&mut h.view, View::Months, "Use per month");
            }
            ui.separator();
            if h.view == View::Chart {
                for (i, (name, _)) in RANGES.iter().enumerate() {
                    if ui.selectable_label(h.range == i, *name).clicked() {
                        h.range = i;
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Delete\u{2026}").on_hover_text("Delete everything recorded for this series").clicked() {
                    h.confirm_delete = Some(h.topic.clone());
                }
                let can = h.series.as_ref().is_some_and(|s| s.count > 0) && h.busy.is_none();
                if ui.add_enabled(can, egui::Button::new("Export CSV")).on_hover_text("Save the values of the shown time span to a CSV file in your Downloads folder").clicked() {
                    let (topic, span, f) = (h.topic.clone(), RANGES[h.range].1, field.clone());
                    let name = match &f {
                        Some(f) => format!("{topic}-{f}"),
                        None => topic.clone(),
                    };
                    let path = download_dir().join(format!("{}-{}.csv", slug(&name), fmt_local(t, "%Y%m%d-%H%M")));
                    h.busy = Some(self.history.ask(move |c| {
                        let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
                        match history::export_csv(c, &topic, f.as_deref(), t - span, t, &path) {
                            Ok(n) => format!("Saved {n} values to {}", path.display()),
                            Err(e) => format!("Could not export: {e}"),
                        }
                    }));
                }
                if !h.note.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&h.note).weak()).truncate());
                }
            });
        });
        ui.separator();
        if h.view != View::Chart {
            use_bars(ui, h, t);
            return;
        }
        let Some(s) = h.series.as_ref().filter(|s| s.topic == h.topic && s.field == field) else {
            ui.label(RichText::new("Reading\u{2026}").weak());
            return;
        };
        if s.count == 0 {
            ui.label(RichText::new(format!("Nothing recorded in the last {}.", RANGES[h.range].0)).weak());
            return;
        }
        let stats = match (s.min, s.avg, s.max) {
            (Some(lo), Some(avg), Some(hi)) => format!("{} values   min {}   mean {}   max {}", s.count, fmt_num(lo, -1), fmt_num((avg * 1000.0).round() / 1000.0, -1), fmt_num(hi, -1)),
            _ => format!("{} values", s.count),
        };
        // How to plot it, kept per series.
        let key = history::style_key(&h.topic, field.as_deref());
        let mut style = self.cfg.plot_styles.get(&key).copied().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(stats);
            if s.numeric > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = format!("Plot: {}{} \u{23f7}", style.kind.label(), if style.log { ", log" } else { "" });
                    ui.menu_button(label, |ui| {
                        for k in history::PlotKind::ALL {
                            ui.radio_value(&mut style.kind, k, k.label());
                        }
                        ui.separator();
                        ui.checkbox(&mut style.log, "Logarithmic scale").on_hover_text("Each step of the scale is ten times the one below: for values that span several orders of magnitude, like light (lux). Values of zero or less aren't shown.");
                        ui.add_enabled(!style.log, egui::Checkbox::new(&mut style.zero, "Start at zero")).on_hover_text("Show the value axis from zero, not just the range of the values");
                    });
                });
            }
        });
        if style != self.cfg.plot_styles.get(&key).copied().unwrap_or_default() {
            if style == history::PlotStyle::default() {
                self.cfg.plot_styles.remove(&key);
            } else {
                self.cfg.plot_styles.insert(key, style);
            }
            self.dirty = true;
        }
        if s.numeric > 0 {
            let h_chart = (ui.available_height() * 0.5).clamp(120.0, 420.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h_chart), Sense::hover());
            draw_chart(ui, rect, &resp, s, style);
            ui.add_space(6.0);
        }
        // The value picked in the table, in the record viewer (resizable).
        let mut copied = None;
        let mut close = false;
        // From the record viewer: (record it?, field).
        let mut field_act: Option<(bool, String)> = None;
        if let Some((ts, doc)) = &h.row {
            egui::TopBottomPanel::bottom("history-record").resizable(true).default_height(220.0).height_range(80.0..=ui.available_height().max(100.0)).show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("Value of {}", fmt_datetime(*ts)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("\u{2716}").on_hover_text("Close").clicked() {
                            close = true;
                        }
                    });
                });
                egui::ScrollArea::vertical().id_salt("history-record").auto_shrink([false; 2]).show(ui, |ui| {
                    copied = crate::jsonview::show_with(ui, "history-record", doc, |ui, p| {
                        // The path inside the whole message.
                        let full = match &field {
                            Some(f) if p.starts_with('[') => format!("{f}{p}"),
                            Some(f) => format!("{f}.{p}"),
                            None => p.to_string(),
                        };
                        if ui.small_button("\u{1f4c8} Plot this field").on_hover_text("Chart, table and export of this field over time, from the recorded messages").clicked() {
                            field_act = Some((false, full.clone()));
                        }
                        if ui.small_button("Record this field").on_hover_text("From now on, also save this field as a series of its own").clicked() {
                            field_act = Some((true, full));
                        }
                    });
                });
            });
        }
        let title = if s.latest.len() < s.count as usize { format!("Newest {} values", s.latest.len()) } else { "Values".to_string() };
        ui.horizontal(|ui| {
            ui.strong(title);
            ui.label(RichText::new("\u{2013} click one to see it whole; drag the line between the headings to resize").weak().small());
        });
        let mut picked = None;
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 4.0;
        // The value column is as wide as the longest value (first line), so
        // long ones scroll sideways rather than being cut.
        let glyph = ui.fonts(|f| f.glyph_width(&egui::TextStyle::Monospace.resolve(ui.style()), 'M'));
        let longest = s.latest.iter().map(|(_, v)| v.lines().next().unwrap_or("").len()).max().unwrap_or(0);
        let value_w = (longest as f32 * glyph + 16.0).clamp(60.0, 8000.0).max(ui.available_width() - 200.0);
        egui::ScrollArea::horizontal().id_salt(("history-hscroll", &h.topic)).auto_shrink([false; 2]).show(ui, |ui| {
        egui_extras::TableBuilder::new(ui)
            .id_salt(("history-rows", &h.topic))
            .striped(true)
            .resizable(true)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(egui_extras::Column::initial(190.0).at_least(60.0).clip(true))
            .column(egui_extras::Column::initial(value_w).at_least(60.0).clip(true))
            .auto_shrink([false; 2])
            .header(row_h, |mut hd| {
                hd.col(|ui| {
                    ui.strong("Time");
                });
                hd.col(|ui| {
                    ui.strong("Value");
                });
            })
            .body(|body| {
                body.rows(row_h, s.latest.len(), |mut row| {
                    let (ts, v) = &s.latest[row.index()];
                    row.set_selected(h.row.as_ref().is_some_and(|r| r.0 == *ts));
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(fmt_datetime(*ts)).monospace().weak()).selectable(false));
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(v).monospace()).truncate().selectable(false));
                    });
                    if row.response().clicked() {
                        picked = Some((*ts, v.clone()));
                    }
                });
            });
        });
        if let Some((ts, v)) = picked {
            h.row = Some((ts, JsonDoc::new(v)));
        }
        if close {
            h.row = None;
        }
        if let Some(n) = copied {
            h.note = n;
        }
        if let Some((record, f)) = field_act {
            let series = h.topic.clone();
            if record {
                let (topic, inner) = history::split_series(&series);
                let path = match inner {
                    Some(i) if f.starts_with('[') => format!("{i}{f}"),
                    Some(i) => format!("{i}.{f}"),
                    None => f.clone(),
                };
                let topic = topic.to_string();
                self.record_field(&topic, &path);
                self.hist_ui.note = self.info.clone();
                self.hist_ui.topics_at = f64::NEG_INFINITY;
                return;
            } else {
                h.field = Some((series, f));
                h.row = None;
            }
        }
    }

    fn history_dialogs(&mut self, ctx: &egui::Context) {
        let Some(topic) = self.hist_ui.confirm_delete.clone() else { return };
        let mut keep_open = true;
        let mut done = false;
        egui::Window::new("Delete history").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut keep_open).show(ctx, |ui| {
            ui.label(format!("Delete everything recorded for {}?", history::series_label(&topic)));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    let t = topic.clone();
                    self.hist_ui.busy = Some(self.history.ask(move |c| match history::delete_topic(c, &t) {
                        Ok(n) => format!("Deleted {n} values of {}", history::series_label(&t)),
                        Err(e) => format!("Could not delete: {e}"),
                    }));
                    self.hist_ui.series = None;
                    self.hist_ui.days = None;
                    self.hist_ui.row = None;
                    self.hist_ui.topic.clear();
                    done = true;
                }
                if ui.button("Cancel").clicked() {
                    done = true;
                }
            });
        });
        if done || !keep_open {
            self.hist_ui.confirm_delete = None;
        }
    }
}

/// A recording line's settings: fields, retention, rate.
fn record_options(ui: &mut egui::Ui, i: usize, r: &mut RecordCfg, seen: &[String]) {
    ui.label(RichText::new("JSON fields").strong());
    ui.label(RichText::new("None: the whole payload is saved. Each field is saved as a series of its own.").weak().small());
    let mut drop = None;
    for (j, f) in r.fields.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("\u{2716}").on_hover_text("Don't record this field").clicked() {
                    drop = Some(j);
                }
                let r = ui.add(TextEdit::singleline(f).hint_text("e.g. temp or sensor.values[0]").desired_width(ui.available_width()));
                crate::util::hint_menu(&r, f, "e.g. temp or sensor.values[0]");
            });
        });
    }
    if let Some(j) = drop {
        r.fields.remove(j);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("+ Field").clicked() {
            r.fields.push(String::new());
        }
        if !seen.is_empty() {
            ui.menu_button("Pick from the last message \u{23f7}", |ui| {
                ui.set_max_height(320.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for p in seen {
                        let mut on = r.fields.iter().any(|f| f.trim() == p);
                        if ui.checkbox(&mut on, RichText::new(p).monospace()).changed() {
                            if on {
                                r.fields.retain(|f| !f.trim().is_empty());
                                r.fields.push(p.clone());
                            } else {
                                r.fields.retain(|f| f.trim() != p);
                            }
                        }
                    }
                });
            });
        }
    });
    ui.add_space(4.0);
    egui::Grid::new(("rec-grid", i)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label("Keep");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut r.keep_days).range(0..=36500).suffix(" days"));
            ui.label(RichText::new("0 = forever").weak().small());
        });
        ui.end_row();
        ui.label("Save at most");
        ui.horizontal(|ui| {
            ui.label("one value every");
            ui.add(egui::DragValue::new(&mut r.min_interval).range(0.0..=86400.0).speed(1.0).suffix(" s"));
        });
        ui.end_row();
    });
    if !r.filter.trim().is_empty() && !valid_filter(r.filter.trim()) {
        ui.label(RichText::new("\u{26a0} Not a valid topic or filter").color(ui.visuals().warn_fg_color));
    }
}

/// Use per day or per month, as bars, from the day readings of a counter.
fn use_bars(ui: &mut egui::Ui, h: &mut HistUi, t: f64) {
    let Some((_, days)) = h.days.as_ref().filter(|(n, _)| *n == h.topic) else {
        ui.label(RichText::new("Reading\u{2026}").weak());
        return;
    };
    if days.is_empty() {
        ui.label(RichText::new("No numbers recorded.").weak());
        return;
    }
    let months = h.view == View::Months;
    let mut data = if months { dashboard::monthly_use(days) } else { dashboard::daily_use(days) };
    let keep = if months { 13 } else { 31 };
    let skip = data.len().saturating_sub(keep);
    data.drain(..skip);
    let total: f64 = data.iter().map(|d| d.1).sum();
    let (cur, cur_label) = if months { (fmt_local(t, "%Y-%m"), "this month") } else { (fmt_local(t, "%Y-%m-%d"), "today") };
    let now_v = data.iter().find(|d| d.0 == cur).map_or(0.0, |d| d.1);
    let n = data.iter().filter(|d| d.0 != cur).count().max(1);
    let avg = (total - now_v) / n as f64;
    ui.label(format!(
        "{} so far {}   average {} per {}   total shown {}",
        cur_label,
        fmt_num(round3(now_v), -1),
        fmt_num(round3(avg), -1),
        if months { "month" } else { "day" },
        fmt_num(round3(total), -1)
    ));
    ui.label(RichText::new("Worked out from the first and last reading of each day; a counter that was reset counts from its new value.").weak().small());
    let h_chart = (ui.available_height() - 10.0).clamp(140.0, 460.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h_chart), Sense::hover());
    dashboard::use_plot(ui, rect, &resp, &data, months, &cur, "");
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}


fn record_summary(r: &RecordCfg) -> String {
    let mut s = if r.keep_days == 0 { "kept forever".to_string() } else { format!("kept {} days", r.keep_days) };
    if r.min_interval > 0.0 {
        s.push_str(&format!(", every {} s at most", fmt_num(r.min_interval, -1)));
    }
    let fields: Vec<&str> = r.fields.iter().map(|f| f.trim()).filter(|f| !f.is_empty()).collect();
    match fields.len() {
        0 => {}
        1 => s.push_str(&format!(", field {}", fields[0])),
        n => s.push_str(&format!(", {n} fields")),
    }
    s
}

fn human_size(b: u64) -> String {
    match b {
        0..=1023 => format!("{b} bytes"),
        1024..=1_048_575 => format!("{:.0} KB", b as f64 / 1024.0),
        _ => format!("{:.1} MB", b as f64 / 1_048_576.0),
    }
}

/// `$XDG_DOWNLOAD_DIR` from user-dirs.dirs, or ~/Downloads.
fn download_dir() -> std::path::PathBuf {
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let conf = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| home.join(".config"));
    if let Ok(text) = std::fs::read_to_string(conf.join("user-dirs.dirs")) {
        for line in text.lines() {
            if let Some(v) = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=") {
                let v = v.trim().trim_matches('"').replace("$HOME", &home.to_string_lossy());
                if !v.is_empty() {
                    return v.into();
                }
            }
        }
    }
    home.join("Downloads")
}

/// Round step of about `span / n`.

/// Value-axis ticks on a log scale: decades, with 2 and 5 (or more) in
/// between when there are few decades. In log10 units.
fn log_ticks(lo: f64, hi: f64) -> Vec<f64> {
    let (d0, d1) = (lo.floor() as i32, hi.ceil() as i32);
    let decades = (d1 - d0).max(1);
    let mults: &[f64] = if decades <= 1 { &[1.0, 2.0, 3.0, 5.0, 7.0] } else if decades <= 3 { &[1.0, 2.0, 5.0] } else { &[1.0] };
    let every = ((decades as f64 / 6.0).ceil() as i32).max(1);
    let mut out = Vec::new();
    for d in d0..=d1 {
        if (d - d0) % every != 0 {
            continue;
        }
        for m in mults {
            let t = d as f64 + m.log10();
            if t >= lo - 1e-9 && t <= hi + 1e-9 {
                out.push(t);
            }
        }
    }
    out
}

/// A series with axes and a hover read-out, drawn the chosen way: a line
/// (over a band from min to max when values are averaged), steps, points,
/// bars or an area, on a linear or logarithmic scale.
fn draw_chart(ui: &egui::Ui, rect: Rect, resp: &egui::Response, s: &Series, style: history::PlotStyle) {
    use history::PlotKind;
    let vis = ui.visuals();
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, vis.extreme_bg_color);
    let weak = vis.weak_text_color();
    let font = FontId::proportional(10.5);
    let accent = vis.hyperlink_color;
    let log = style.log;
    // Values as drawn: log10 on a log scale (nothing for values <= 0).
    let tv = |v: f64| -> Option<f64> {
        if !v.is_finite() {
            None
        } else if log {
            (v > 0.0).then(|| v.log10())
        } else {
            Some(v)
        }
    };
    let (mut lo, mut hi) = s.points.iter().flat_map(|q| [tv(q.min), tv(q.avg), tv(q.max)]).flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
    if !lo.is_finite() {
        let msg = if log { "Nothing above zero to show on a logarithmic scale" } else { "Nothing to plot" };
        p.text(rect.center(), Align2::CENTER_CENTER, msg, font, weak);
        return;
    }
    if hi - lo < 1e-9 {
        let d = if log { 0.5 } else { 1.0 };
        lo -= d;
        hi += d;
    }
    let pad = (hi - lo) * 0.06;
    let (mut lo, mut hi) = (lo - pad, hi + pad);
    if style.zero && !log {
        if lo > 0.0 {
            lo = 0.0;
        }
        if hi < 0.0 {
            hi = 0.0;
        }
    }
    // Ticks (in drawn units) and their labels.
    let ticks: Vec<(f64, String)> = if log {
        log_ticks(lo, hi).into_iter().map(|t| (t, fmt_num(10f64.powf(t), -1))).collect()
    } else {
        let step = nice_step(hi - lo, 5.0);
        let mut v = (lo / step).ceil() * step;
        let mut out = Vec::new();
        while v <= hi {
            out.push((v, fmt_num((v / step).round() * step, -1)));
            v += step;
        }
        out
    };
    let label_w = ticks.iter().map(|(_, l)| p.layout_no_wrap(l.clone(), font.clone(), weak).size().x).fold(0.0f32, f32::max) + 10.0;
    let plot = Rect::from_min_max(rect.min + vec2(label_w, 8.0), rect.max - vec2(10.0, 20.0));
    if plot.width() < 40.0 || plot.height() < 30.0 {
        return;
    }
    let x_of = |t: f64| plot.left() + ((t - s.from) / (s.to - s.from).max(1e-9)) as f32 * plot.width();
    let y_of = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let grid = Stroke::new(1.0_f32, vis.faint_bg_color.gamma_multiply(1.6));
    for (v, label) in &ticks {
        let y = y_of(*v);
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
        p.text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, label, font.clone(), weak);
    }
    // Time ticks on round hours/days.
    let span = s.to - s.from;
    let tick = [60.0, 300.0, 900.0, 1800.0, 3600.0, 3.0 * 3600.0, 6.0 * 3600.0, 12.0 * 3600.0, 86400.0, 2.0 * 86400.0, 7.0 * 86400.0, 30.0 * 86400.0]
        .into_iter()
        .find(|t| span / t <= (plot.width() / 90.0) as f64)
        .unwrap_or(90.0 * 86400.0);
    let fmt = if span <= 86400.0 { "%H:%M" } else if span <= 8.0 * 86400.0 { "%a %H:%M" } else { "%d %b" };
    // Ticks fall on local round times: shift by the UTC offset.
    let offset = chrono::Local::now().offset().local_minus_utc() as f64;
    let mut t = ((s.from + offset) / tick).ceil() * tick - offset;
    while t <= s.to {
        let x = x_of(t);
        p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
        p.text(pos2(x, plot.bottom() + 3.0), Align2::CENTER_TOP, fmt_local(t, fmt), font.clone(), weak);
        t += tick;
    }
    // Where bars and areas start from: zero, or the bottom when zero isn't shown.
    let base_y = if log { plot.bottom() } else { y_of(0f64.clamp(lo, hi)) };
    // The band from min to max of averaged values.
    if s.bucketed && style.kind != PlotKind::Bars {
        let band = accent.gamma_multiply(0.35);
        let w = (plot.width() / s.points.len().max(1) as f32).max(1.0);
        for q in &s.points {
            if let (Some(a), Some(b)) = (tv(q.min).or(tv(q.avg)), tv(q.max)) {
                let x = x_of(q.t);
                p.line_segment([pos2(x, y_of(a)), pos2(x, y_of(b))], Stroke::new(w, band));
            }
        }
    }
    // The points as drawn; None breaks the line (log scale, value <= 0).
    let pts: Vec<Option<egui::Pos2>> = s.points.iter().map(|q| tv(q.avg).map(|v| pos2(x_of(q.t), y_of(v)))).collect();
    let runs: Vec<Vec<egui::Pos2>> = pts.split(|q| q.is_none()).map(|r| r.iter().flatten().copied().collect::<Vec<_>>()).filter(|r: &Vec<egui::Pos2>| !r.is_empty()).collect();
    let line = Stroke::new(1.8_f32, accent);
    let shown = pts.iter().flatten().count();
    match style.kind {
        PlotKind::Line => {
            for r in &runs {
                p.add(egui::Shape::line(r.clone(), line));
            }
            if shown <= 80 {
                for q in pts.iter().flatten() {
                    p.circle_filled(*q, 2.5, accent);
                }
            }
        }
        PlotKind::Steps => {
            // Each value holds until the next one.
            for r in &runs {
                let mut st = Vec::with_capacity(r.len() * 2);
                for (i, q) in r.iter().enumerate() {
                    if i > 0 {
                        st.push(pos2(q.x, r[i - 1].y));
                    }
                    st.push(*q);
                }
                if let Some(last) = r.last() {
                    if s.to >= now() - 1.0 {
                        st.push(pos2(x_of(s.to).max(last.x), last.y));
                    }
                }
                p.add(egui::Shape::line(st, line));
            }
        }
        PlotKind::Points => {
            let r = if shown > 400 { 1.5 } else { 2.5 };
            for q in pts.iter().flatten() {
                p.circle_filled(*q, r, accent);
            }
        }
        PlotKind::Bars => {
            let w = (plot.width() / s.points.len().max(1) as f32 * 0.75).clamp(1.0, 40.0);
            for q in pts.iter().flatten() {
                let bar = Rect::from_min_max(pos2(q.x - w / 2.0, q.y.min(base_y)), pos2(q.x + w / 2.0, q.y.max(base_y)));
                p.rect_filled(bar, 1.0, accent.gamma_multiply(0.85));
            }
        }
        PlotKind::Area => {
            let fill = accent.gamma_multiply(0.3);
            for r in &runs {
                let mut mesh = egui::Mesh::default();
                for (i, q) in r.iter().enumerate() {
                    mesh.colored_vertex(*q, fill);
                    mesh.colored_vertex(pos2(q.x, base_y), fill);
                    if i > 0 {
                        let k = (i * 2) as u32;
                        mesh.add_triangle(k - 2, k - 1, k);
                        mesh.add_triangle(k - 1, k, k + 1);
                    }
                }
                p.add(mesh);
                p.add(egui::Shape::line(r.clone(), line));
            }
        }
    }
    // Hover: the nearest point.
    if let Some(m) = resp.hover_pos().filter(|m| plot.expand(4.0).contains(*m)) {
        let near = s.points.iter().min_by(|a, b| (x_of(a.t) - m.x).abs().total_cmp(&(x_of(b.t) - m.x).abs()));
        if let Some(q) = near {
            let x = x_of(q.t);
            p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0_f32, weak));
            if let Some(v) = tv(q.avg) {
                p.circle_filled(pos2(x, y_of(v)), 4.0, accent);
            }
            let text = point_text(q, s.bucketed);
            let g = p.layout_no_wrap(text, font.clone(), vis.strong_text_color());
            let mut at = pos2(x + 8.0, plot.top() + 4.0);
            if at.x + g.size().x + 8.0 > plot.right() {
                at.x = x - 8.0 - g.size().x;
            }
            let bg = Rect::from_min_size(at - vec2(4.0, 2.0), g.size() + vec2(8.0, 4.0));
            p.rect_filled(bg, 3.0, vis.window_fill.gamma_multiply(0.95));
            p.galley(at, g, vis.strong_text_color());
        }
    }
}

fn point_text(q: &Point, bucketed: bool) -> String {
    let when = fmt_datetime(q.t);
    if bucketed && q.max > q.min {
        format!("{when}\nmean {}   ({} \u{2026} {})", fmt_num((q.avg * 1000.0).round() / 1000.0, -1), fmt_num(q.min, -1), fmt_num(q.max, -1))
    } else {
        format!("{when}\n{}", fmt_num(q.avg, -1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_scale_ticks() {
        // 1 lux to 10 000 lux: four decades, one tick each.
        let t: Vec<f64> = log_ticks(0.0, 4.0).iter().map(|t| 10f64.powf(*t).round()).collect();
        assert_eq!(t, [1.0, 10.0, 100.0, 1000.0, 10000.0]);
        // Within one decade: 1, 2, 3, 5, 7 times.
        let t: Vec<f64> = log_ticks(1.0, 1.99).iter().map(|t| 10f64.powf(*t).round()).collect();
        assert_eq!(t, [10.0, 20.0, 30.0, 50.0, 70.0]);
        // Many decades: not every one.
        assert!(log_ticks(-6.0, 12.0).len() <= 10);
    }

    #[test]
    fn every_style_draws() {
        let mut s = Series { topic: "t".into(), from: 0.0, to: 100.0, count: 6, numeric: 6, ..Default::default() };
        for (i, v) in [0.0, 5.0, 50.0, 500.0, -2.0, 20000.0].into_iter().enumerate() {
            s.points.push(Point { t: i as f64 * 20.0, min: v, avg: v, max: v });
        }
        let ctx = egui::Context::default();
        for kind in history::PlotKind::ALL {
            for log in [false, true] {
                for zero in [false, true] {
                    for bucketed in [false, true] {
                        s.bucketed = bucketed;
                        let style = history::PlotStyle { kind, log, zero };
                        let _ = ctx.run(egui::RawInput::default(), |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                let (rect, resp) = ui.allocate_exact_size(vec2(500.0, 250.0), Sense::hover());
                                draw_chart(ui, rect, &resp, &s, style);
                            });
                        });
                    }
                }
            }
        }
        // Nothing above zero on a log scale: a note instead of a chart.
        let neg = Series { points: vec![Point { t: 1.0, min: -1.0, avg: -1.0, max: -1.0 }], from: 0.0, to: 2.0, ..Default::default() };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(vec2(300.0, 200.0), Sense::hover());
                draw_chart(ui, rect, &resp, &neg, history::PlotStyle { log: true, ..Default::default() });
            });
        });
    }
}
