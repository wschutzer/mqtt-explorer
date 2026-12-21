// SPDX-License-Identifier: GPL-3.0-or-later
//! The History tab: what to record, the recorded topics, and a chart, table
//! and CSV export of one topic over a chosen time span.

use super::*;
use crate::history::{self, Pending, Point, Series, TopicInfo};

const RANGES: [(&str, f64); 6] = [("1 hour", 3600.0), ("6 hours", 21600.0), ("24 hours", 86400.0), ("7 days", 7.0 * 86400.0), ("30 days", 30.0 * 86400.0), ("1 year", 365.0 * 86400.0)];
/// The shown span is fetched again this often while it ends "now".
const REFRESH_S: f64 = 15.0;

pub struct HistUi {
    pub topic: String,
    range: usize,
    series: Option<Series>,
    pending: Option<Pending<Result<Series, String>>>,
    /// (topic, range) of the last request, and when it was made.
    asked: Option<(String, usize, f64)>,
    topics: Vec<TopicInfo>,
    topics_pending: Option<Pending<Vec<TopicInfo>>>,
    topics_at: f64,
    new_filter: String,
    note: String,
    confirm_delete: Option<String>,
    size: u64,
    size_at: f64,
    busy: Option<Pending<String>>,
    /// Charts waiting for their recorded values: widget id -> answer.
    pub charts: HashMap<u64, Pending<Vec<(String, Vec<(f64, f64)>)>>>,
}

impl Default for HistUi {
    fn default() -> Self {
        HistUi {
            topic: String::new(),
            range: 2,
            series: None,
            pending: None,
            asked: None,
            topics: Vec::new(),
            topics_pending: None,
            topics_at: f64::NEG_INFINITY,
            new_filter: String::new(),
            note: String::new(),
            confirm_delete: None,
            size: 0,
            size_at: f64::NEG_INFINITY,
            busy: None,
            charts: HashMap::new(),
        }
    }
}

impl App {
    /// Charts set to start with recorded values: ask the database once, and
    /// put the answer in front of the live points.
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
        for (id, (filter, from)) in asks {
            let p = self.history.ask(move |c| {
                let names: Vec<String> = history::topics(c).unwrap_or_default().into_iter().map(|t| t.name).filter(|n| topic_matches(&filter, n)).take(20).collect();
                names
                    .into_iter()
                    .filter_map(|n| {
                        let s = history::series(c, &n, from, t, dashboard::DB_POINTS).ok()?;
                        Some((n, s.points.iter().map(|q| (q.t, q.avg)).collect()))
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

    pub(super) fn show_history_of(&mut self, topic: &str) {
        self.hist_ui.topic = topic.to_string();
        self.hist_ui.asked = None;
        self.tab = Tab::History;
    }

    pub(super) fn history_tab(&mut self, ui: &mut egui::Ui) {
        let t = now();
        let h = &mut self.hist_ui;
        if let Some(p) = &h.topics_pending {
            if let Some(v) = p.take() {
                h.topics = v;
                h.topics_pending = None;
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
            }
        }
        ui.ctx().request_repaint_after(Duration::from_secs(5));

        egui::SidePanel::left("history-side").resizable(true).default_width(340.0).width_range(240.0..=560.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("history-side").auto_shrink([false; 2]).show(ui, |ui| self.recording_list(ui));
        });
        egui::CentralPanel::default().show_inside(ui, |ui| self.history_view(ui));
        self.history_dialogs(ui.ctx());
    }

    fn recording_list(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.heading("Recording");
        ui.label(RichText::new("Topics or filters (+, #) saved to the history database. Retained messages, which the broker sends again on every connection, are not recorded.").weak().small());
        ui.add_space(4.0);
        let mut remove = None;
        for (i, r) in self.cfg.records.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut r.enabled, "").on_hover_text("Recording on");
                if ui.small_button("\u{2716}").on_hover_text("Stop recording this (what was recorded stays)").clicked() {
                    remove = Some(i);
                }
                ui.add(TextEdit::singleline(&mut r.filter).desired_width(ui.available_width()).hint_text("topic or filter"));
            });
            egui::CollapsingHeader::new(RichText::new(record_summary(r)).weak().small()).id_salt(("rec-opts", i)).show(ui, |ui| {
                egui::Grid::new(("rec-grid", i)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                    ui.label("JSON field");
                    ui.add(TextEdit::singleline(&mut r.json_path).hint_text("optional").desired_width(150.0));
                    ui.end_row();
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
            });
        }
        if let Some(i) = remove {
            self.cfg.records.remove(i);
        }
        ui.horizontal(|ui| {
            let h = &mut self.hist_ui;
            let resp = ui.add(TextEdit::singleline(&mut h.new_filter).hint_text("home/+/temperature").desired_width(ui.available_width() - 50.0));
            let add = ui.button("Add").clicked() || (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
            let f = h.new_filter.trim().to_string();
            if add && valid_filter(&f) && !self.cfg.records.iter().any(|r| r.filter.trim() == f) {
                self.cfg.records.push(RecordCfg { filter: f, ..Default::default() });
                self.hist_ui.new_filter.clear();
            }
        });

        ui.add_space(14.0);
        ui.heading("Recorded topics");
        let h = &mut self.hist_ui;
        if let Some(e) = self.history.error.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
        }
        if h.topics.is_empty() {
            ui.label(RichText::new(if h.topics_pending.is_some() { "Reading\u{2026}" } else { "Nothing recorded yet." }).weak());
        }
        for ti in &h.topics {
            let selected = h.topic == ti.name;
            if ui.add(egui::Button::selectable(selected, &ti.name).truncate()).on_hover_text(format!("Last value saved {}", fmt_datetime(ti.last))).clicked() {
                h.topic = ti.name.clone();
                h.asked = None;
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
            }
        });
        if !h.note.is_empty() {
            ui.label(RichText::new(&h.note).weak());
        }
    }

    fn history_view(&mut self, ui: &mut egui::Ui) {
        let t = now();
        let h = &mut self.hist_ui;
        if h.topic.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("No topic chosen").size(16.0));
                ui.label(RichText::new("Add topics to the recording list on the left, or select a topic in the Explorer and press \u{201c}Record history\u{201d}.").weak());
            });
            return;
        }
        // Fetch the span when the topic or range changes, and regularly while it ends now.
        if let Some(p) = &h.pending {
            if let Some(res) = p.take() {
                h.pending = None;
                match res {
                    Ok(s) => h.series = Some(s),
                    Err(e) => h.note = e,
                }
            }
        }
        let stale = match &h.asked {
            Some((topic, range, at)) => *topic != h.topic || *range != h.range || t - at > REFRESH_S,
            None => true,
        };
        if stale && h.pending.is_none() {
            let (topic, span) = (h.topic.clone(), RANGES[h.range].1);
            let buckets = (ui.available_width() / 2.0).clamp(50.0, 800.0) as usize;
            h.asked = Some((topic.clone(), h.range, t));
            h.pending = Some(self.history.ask(move |c| history::series(c, &topic, t - span, t, buckets).map_err(|e| e.to_string())));
        }
        let recorded = crate::history::recorder_for(&self.cfg.records, &h.topic).is_some();

        ui.horizontal(|ui| {
            ui.label(RichText::new(&h.topic).size(16.0).strong());
            if !recorded {
                ui.label(RichText::new("(not being recorded now)").weak());
            }
        });
        ui.horizontal(|ui| {
            for (i, (name, _)) in RANGES.iter().enumerate() {
                if ui.selectable_label(h.range == i, *name).clicked() {
                    h.range = i;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Delete\u{2026}").on_hover_text("Delete everything recorded for this topic").clicked() {
                    h.confirm_delete = Some(h.topic.clone());
                }
                let can = h.series.as_ref().is_some_and(|s| s.count > 0) && h.busy.is_none();
                if ui.add_enabled(can, egui::Button::new("Export CSV")).on_hover_text("Save the values of the shown time span to a CSV file in your Downloads folder").clicked() {
                    let (topic, span) = (h.topic.clone(), RANGES[h.range].1);
                    let path = download_dir().join(format!("{}-{}.csv", slug(&topic), fmt_local(t, "%Y%m%d-%H%M")));
                    h.busy = Some(self.history.ask(move |c| {
                        let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
                        match history::export_csv(c, &topic, t - span, t, &path) {
                            Ok(n) => format!("Saved {n} values to {}", path.display()),
                            Err(e) => format!("Could not export: {e}"),
                        }
                    }));
                }
            });
        });
        if !h.note.is_empty() {
            ui.label(RichText::new(&h.note).weak());
        }
        ui.separator();
        let Some(s) = h.series.as_ref().filter(|s| s.topic == h.topic) else {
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
        ui.label(stats);
        if s.numeric > 0 {
            let h_chart = (ui.available_height() * 0.6).clamp(140.0, 420.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h_chart), Sense::hover());
            draw_chart(ui, rect, &resp, s);
            ui.add_space(6.0);
        }
        ui.strong(if s.latest.len() < s.count as usize { format!("Newest {} values", s.latest.len()) } else { "Values".to_string() });
        egui::ScrollArea::vertical().id_salt("history-rows").auto_shrink([false; 2]).show(ui, |ui| {
            egui::Grid::new("history-rows-grid").num_columns(2).spacing([16.0, 2.0]).striped(true).show(ui, |ui| {
                for (ts, v) in &s.latest {
                    ui.label(RichText::new(fmt_datetime(*ts)).monospace().weak());
                    ui.add(egui::Label::new(RichText::new(v).monospace()).truncate());
                    ui.end_row();
                }
            });
        });
    }

    fn history_dialogs(&mut self, ctx: &egui::Context) {
        let Some(topic) = self.hist_ui.confirm_delete.clone() else { return };
        let mut keep_open = true;
        let mut done = false;
        egui::Window::new("Delete history").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut keep_open).show(ctx, |ui| {
            ui.label(format!("Delete everything recorded for {topic}?"));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    let t = topic.clone();
                    self.hist_ui.busy = Some(self.history.ask(move |c| match history::delete_topic(c, &t) {
                        Ok(n) => format!("Deleted {n} values of {t}"),
                        Err(e) => format!("Could not delete: {e}"),
                    }));
                    self.hist_ui.series = None;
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

fn record_summary(r: &RecordCfg) -> String {
    let mut s = if r.keep_days == 0 { "kept forever".to_string() } else { format!("kept {} days", r.keep_days) };
    if r.min_interval > 0.0 {
        s.push_str(&format!(", every {} s at most", fmt_num(r.min_interval, -1)));
    }
    if !r.json_path.trim().is_empty() {
        s.push_str(&format!(", field {}", r.json_path.trim()));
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
fn nice_step(span: f64, n: f64) -> f64 {
    let raw = (span / n).max(1e-12);
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    mag * if f < 1.5 { 1.0 } else if f < 3.0 { 2.0 } else if f < 7.0 { 5.0 } else { 10.0 }
}

/// Mean line over a band from min to max, with axes and a hover read-out.
fn draw_chart(ui: &egui::Ui, rect: Rect, resp: &egui::Response, s: &Series) {
    let vis = ui.visuals();
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, vis.extreme_bg_color);
    let weak = vis.weak_text_color();
    let font = FontId::proportional(10.5);
    let accent = vis.hyperlink_color;
    let (mut lo, mut hi) = s.points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), q| (a.min(q.min), b.max(q.max)));
    if !lo.is_finite() {
        return;
    }
    if hi - lo < 1e-9 {
        lo -= 1.0;
        hi += 1.0;
    }
    let pad = (hi - lo) * 0.06;
    let (lo, hi) = (lo - pad, hi + pad);
    let step = nice_step(hi - lo, 5.0);
    // Room for the y labels.
    let label_w = [lo, hi].iter().map(|v| p.layout_no_wrap(fmt_num((v / step).round() * step, -1), font.clone(), weak).size().x).fold(0.0f32, f32::max) + 10.0;
    let plot = Rect::from_min_max(rect.min + vec2(label_w, 8.0), rect.max - vec2(10.0, 20.0));
    if plot.width() < 40.0 || plot.height() < 30.0 {
        return;
    }
    let x_of = |t: f64| plot.left() + ((t - s.from) / (s.to - s.from).max(1e-9)) as f32 * plot.width();
    let y_of = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let grid = Stroke::new(1.0_f32, vis.faint_bg_color.gamma_multiply(1.6));
    let mut v = (lo / step).ceil() * step;
    while v <= hi {
        let y = y_of(v);
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
        p.text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, fmt_num((v / step).round() * step, -1), font.clone(), weak);
        v += step;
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
    // Band and mean.
    if s.bucketed {
        let band = accent.gamma_multiply(0.35);
        let w = (plot.width() / s.points.len().max(1) as f32).max(1.0);
        for q in &s.points {
            let x = x_of(q.t);
            p.line_segment([pos2(x, y_of(q.min)), pos2(x, y_of(q.max))], Stroke::new(w, band));
        }
    }
    let line: Vec<egui::Pos2> = s.points.iter().map(|q| pos2(x_of(q.t), y_of(q.avg))).collect();
    p.add(egui::Shape::line(line.clone(), Stroke::new(1.8_f32, accent)));
    if line.len() <= 80 {
        for q in &line {
            p.circle_filled(*q, 2.5, accent);
        }
    }
    // Hover: the nearest point.
    if let Some(m) = resp.hover_pos().filter(|m| plot.expand(4.0).contains(*m)) {
        let near = s.points.iter().min_by(|a, b| (x_of(a.t) - m.x).abs().total_cmp(&(x_of(b.t) - m.x).abs()));
        if let Some(q) = near {
            let x = x_of(q.t);
            p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0_f32, weak));
            p.circle_filled(pos2(x, y_of(q.avg)), 4.0, accent);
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
