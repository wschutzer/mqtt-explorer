// SPDX-License-Identifier: GPL-3.0-or-later
//! Charts (line, area, bars over time, latest bars, pie; several series),
//! history kept on disk, and the energy meter's day/month bars.

use super::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(super) const CHART_TYPES: [(&str, &str); 5] = [
    ("line", "Line"),
    ("area", "Area"),
    ("bars", "Bars over time"),
    ("latest", "Bars: latest value of each series"),
    ("pie", "Pie: latest value of each series"),
];

#[derive(Default, Clone)]
pub struct SeriesData {
    pub name: String,
    pub pts: VecDeque<(f64, f64)>,
}

/// One configured series: label, JSON path, optional color.
fn series_cfg(text: &str) -> Vec<(String, String, Option<Color32>)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut parts = l.splitn(3, '=');
            let a = parts.next().unwrap_or("").trim().to_string();
            match (parts.next(), parts.next()) {
                (Some(path), color) => (a, path.trim().to_string(), color.and_then(named_color)),
                (None, _) => (a.clone(), a, None),
            }
        })
        .collect()
}

fn palette(i: usize, accent: Color32) -> Color32 {
    const P: [[u8; 3]; 7] = [
        [0xf0, 0x8a, 0x24],
        [0x3c, 0xc0, 0x5a],
        [0xa0, 0x6c, 0xe0],
        [0xe0, 0x3b, 0x2f],
        [0x1f, 0xb5, 0xc9],
        [0xf2, 0xc0, 0x1e],
        [0xe0, 0x6c, 0xb0],
    ];
    if i == 0 {
        accent
    } else {
        let [r, g, b] = P[(i - 1) % P.len()];
        Color32::from_rgb(r, g, b)
    }
}

impl WState {
    fn series_mut(&mut self, name: &str) -> &mut SeriesData {
        if let Some(i) = self.chart.iter().position(|s| s.name == name) {
            return &mut self.chart[i];
        }
        self.chart.push(SeriesData { name: name.to_string(), pts: VecDeque::new() });
        self.chart.last_mut().unwrap()
    }

    fn push_point(&mut self, name: &str, ts: f64, v: f64, keep: usize) {
        let s = self.series_mut(name);
        // Points arrive in order; a replayed (older) one is skipped.
        if s.pts.back().is_some_and(|&(t, _)| ts <= t) {
            return;
        }
        s.pts.push_back((ts, v));
        while s.pts.len() > keep {
            s.pts.pop_front();
        }
        self.hist_dirty = true;
    }

    /// A message for a chart: one or several numbers.
    pub(super) fn chart_message(&mut self, cfg: &WidgetCfg, topic: &str, raw: &str, val: &str, ts: f64) {
        let keep = keep_of(cfg);
        let configured = series_cfg(&cfg.series);
        if !configured.is_empty() {
            for (label, path, _) in configured {
                if let Some(v) = json_extract(raw, &path).as_deref().and_then(parse_number) {
                    self.push_point(&label, ts, v, keep);
                }
            }
            return;
        }
        if cfg.sub_topic.contains(['#', '+']) {
            if let Some(v) = parse_number(val) {
                let name = series_name_for_topic(&cfg.sub_topic, topic);
                self.push_point(&name, ts, v, keep);
            }
            return;
        }
        if let Some(v) = parse_number(val) {
            let name = if cfg.title.is_empty() { "value".to_string() } else { cfg.title.clone() };
            self.push_point(&name, ts, v, keep);
            return;
        }
        // A flat JSON object: one series per numeric field.
        if let Ok(serde_json::Value::Object(o)) = serde_json::from_str::<serde_json::Value>(val.trim()) {
            for (k, v) in o {
                if let Some(n) = v.as_f64() {
                    self.push_point(&k, ts, n, keep);
                }
            }
        }
    }
}

/// Points kept per series. Charts filled from the database keep at least
/// enough for what it returns.
fn keep_of(cfg: &WidgetCfg) -> usize {
    let k = cfg.history.clamp(2, 100_000) as usize;
    if cfg.from_db { k.max(DB_POINTS * 2) } else { k }
}

/// Points asked from the database per series.
pub const DB_POINTS: usize = 400;

/// Which recorded series a chart wants, and the name each gets on the
/// chart: recorded series name -> chart series name (None = not wanted).
pub type DbPick = Box<dyn Fn(&str) -> Option<String> + Send>;

/// A chart that starts with recorded values: what to ask the history
/// database for (which series, from when), once.
pub fn db_request(cfg: &WidgetCfg, st: &mut WState, now: f64) -> Option<(DbPick, f64)> {
    if cfg.kind != Kind::Chart || !cfg.from_db || st.db_asked {
        return None;
    }
    let t = cfg.sub_topic.trim().to_string();
    if !valid_filter(&t) {
        return None;
    }
    st.db_asked = true;
    let span = if cfg.span_min > 0 { cfg.span_min as f64 * 60.0 } else { 86400.0 };
    let jp = cfg.json_path.trim().to_string();
    let configured: Vec<(String, String)> = series_cfg(&cfg.series).into_iter().map(|(l, p, _)| (l, p)).collect();
    let title = if cfg.title.is_empty() { "value".to_string() } else { cfg.title.clone() };
    let pick: DbPick = Box::new(move |name: &str| {
        let (topic, field) = crate::history::split_series(name);
        let field = field.unwrap_or("");
        if !configured.is_empty() {
            // Label=path lines: the fields recorded of this one topic.
            return (topic == t).then(|| configured.iter().find(|(_, p)| p == field).map(|(l, _)| l.clone())).flatten();
        }
        if t.contains(['#', '+']) {
            return (field == jp && topic_matches(&t, topic)).then(|| series_name_for_topic(&t, topic));
        }
        if topic != t {
            return None;
        }
        if field == jp {
            Some(title.clone())
        } else if jp.is_empty() {
            // A JSON message without a path: one series per recorded field.
            Some(field.to_string())
        } else {
            None
        }
    });
    Some((pick, now - span))
}

/// Recorded values (per chart series) in front of the live ones.
pub fn db_fill(cfg: &WidgetCfg, st: &mut WState, data: Vec<(String, Vec<(f64, f64)>)>) {
    // The chart's own history file first, or it would replace these later.
    ensure_loaded(cfg, st);
    let keep = keep_of(cfg);
    for (name, pts) in data {
        let s = st.series_mut(&name);
        let first = s.pts.front().map_or(f64::INFINITY, |p| p.0);
        for p in pts.into_iter().rev().filter(|p| p.0 < first) {
            s.pts.push_front(p);
        }
        while s.pts.len() > keep {
            s.pts.pop_front();
        }
    }
}

/// The part of the topic the wildcards matched, e.g. "home/+/temp" and
/// "home/kitchen/temp" -> "kitchen".
fn series_name_for_topic(filter: &str, topic: &str) -> String {
    let f: Vec<&str> = filter.split('/').collect();
    let t: Vec<&str> = topic.split('/').collect();
    let mut out = Vec::new();
    for (i, seg) in t.iter().enumerate() {
        match f.get(i) {
            Some(&"#") => {
                out.extend(t[i..].iter().copied());
                break;
            }
            Some(&"+") => out.push(*seg),
            Some(_) => {}
            None => out.push(*seg),
        }
    }
    if out.is_empty() {
        topic.to_string()
    } else {
        out.join("/")
    }
}

/// A round step giving about `n` divisions of `range`.
pub(super) fn nice_step(range: f64, n: f64) -> f64 {
    let raw = (range / n).max(1e-12);
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let nice = if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 2.5 {
        2.5
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * mag
}

fn fmt_time_label(t: f64, span: f64) -> String {
    use chrono::TimeZone;
    let Some(d) = chrono::Local.timestamp_opt(t as i64, 0).single() else { return String::new() };
    if span > 2.0 * 86400.0 {
        d.format("%d %b").to_string()
    } else if span > 600.0 {
        d.format("%H:%M").to_string()
    } else {
        d.format("%H:%M:%S").to_string()
    }
}

fn rotated_text(p: &Painter, pos: Pos2, text: &str, font: FontId, color: Color32) {
    let g = p.layout_no_wrap(text.to_string(), font, color);
    let w = g.size().x;
    let shape = egui::epaint::TextShape::new(pos + vec2(0.0, w / 2.0), g, color).with_angle(-std::f32::consts::FRAC_PI_2);
    p.add(shape);
}

pub(super) fn draw(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, accent: Color32) {
    let (r, resp) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(r);
    let vis = ui.visuals();
    let small = FontId::proportional(10.0);
    let weak = vis.weak_text_color();
    let colors: Vec<Color32> = {
        let conf = series_cfg(&cfg.series);
        st.chart
            .iter()
            .enumerate()
            .map(|(i, s)| conf.iter().find(|c| c.0 == s.name).and_then(|c| c.2).unwrap_or(palette(i, accent)))
            .collect()
    };
    // Only the time window asked for.
    let t_end = st.chart.iter().filter_map(|s| s.pts.back().map(|p| p.0)).fold(f64::MIN, f64::max);
    let t_from = if cfg.span_min > 0 { t_end - cfg.span_min as f64 * 60.0 } else { f64::MIN };
    let visible: Vec<Vec<(f64, f64)>> = st.chart.iter().map(|s| s.pts.iter().copied().filter(|p| p.0 >= t_from).collect()).collect();
    let n_series = st.chart.len();
    let kind = cfg.chart_type.as_str();

    // Legend (with the latest values) along the top.
    let mut top = r.top();
    let show_legend = cfg.legend && (n_series > 1 || kind == "pie");
    if n_series == 1 && kind != "pie" {
        if let Some(&(_, v)) = visible[0].last() {
            p.text(r.right_top(), Align2::RIGHT_TOP, cfg.present(&fmt_num(v, cfg.decimals)), FontId::proportional(16.0), accent);
            top += 20.0;
        }
    } else if show_legend {
        let total: f64 = st.chart.iter().filter_map(|s| s.pts.back().map(|p| p.1.max(0.0))).sum();
        let mut x = r.left();
        let mut y = r.top();
        for (i, s) in st.chart.iter().enumerate() {
            let last = s.pts.back().map(|p| p.1);
            let val = match (kind, last) {
                ("pie", Some(v)) if total > 0.0 => format!(" {}%", fmt_num(v.max(0.0) / total * 100.0, 0)),
                (_, Some(v)) => format!(" {}", fmt_num(v, cfg.decimals)),
                _ => String::new(),
            };
            let g = p.layout_no_wrap(format!("{}{}", s.name, val), small.clone(), vis.text_color());
            let w = 12.0 + g.size().x + 10.0;
            if x + w > r.right() && x > r.left() {
                x = r.left();
                y += 14.0;
            }
            p.rect_filled(Rect::from_min_size(pos2(x, y + 2.0), vec2(8.0, 8.0)), CornerRadius::same(2), colors[i]);
            p.galley(pos2(x + 12.0, y), g, vis.text_color());
            x += w;
        }
        top = y + 16.0;
    }

    if n_series == 0 || visible.iter().all(|v| v.is_empty()) {
        p.text(r.center(), Align2::CENTER_CENTER, "waiting for numbers\u{2026}", small, weak);
        return;
    }

    if kind == "pie" {
        let vals: Vec<f64> = st.chart.iter().map(|s| s.pts.back().map_or(0.0, |p| p.1.max(0.0))).collect();
        let total: f64 = vals.iter().sum();
        let area = Rect::from_min_max(pos2(r.left(), top), r.max);
        let rad = (area.width().min(area.height()) / 2.0 - 2.0).max(8.0);
        let c = area.center();
        if total <= 0.0 {
            p.circle_stroke(c, rad, Stroke::new(1.0_f32, weak));
            return;
        }
        let mut a0 = -90.0f32;
        for (i, v) in vals.iter().enumerate() {
            let sweep = (*v / total * 360.0) as f32;
            if sweep <= 0.0 {
                continue;
            }
            let n = ((sweep / 4.0).ceil() as usize).max(2);
            let mut m = egui::Mesh::default();
            m.colored_vertex(c, colors[i]);
            for k in 0..=n {
                let a = (a0 + sweep * k as f32 / n as f32).to_radians();
                m.colored_vertex(c + vec2(a.cos(), a.sin()) * rad, colors[i]);
            }
            for k in 1..=n as u32 {
                m.add_triangle(0, k, k + 1);
            }
            p.add(Shape::mesh(m));
            // Separator line.
            let a = a0.to_radians();
            p.line_segment([c, c + vec2(a.cos(), a.sin()) * rad], Stroke::new(1.5_f32, vis.extreme_bg_color));
            a0 += sweep;
        }
        if let Some(pos) = resp.hover_pos() {
            let d = pos - c;
            if d.length() <= rad {
                let ang = (d.y.atan2(d.x).to_degrees() + 90.0).rem_euclid(360.0);
                let mut acc = 0.0;
                for (i, v) in vals.iter().enumerate() {
                    acc += v / total * 360.0;
                    if (ang as f64) < acc {
                        resp.clone().on_hover_text_at_pointer(format!(
                            "{}: {} ({}%)",
                            st.chart[i].name,
                            cfg.present(&fmt_num(*v, cfg.decimals)),
                            fmt_num(v / total * 100.0, 1)
                        ));
                        break;
                    }
                }
            }
        }
        return;
    }

    // Value range.
    let latest_only = kind == "latest";
    let values: Vec<f64> = if latest_only {
        visible.iter().filter_map(|v| v.last().map(|p| p.1)).collect()
    } else {
        visible.iter().flatten().map(|p| p.1).collect()
    };
    let (mut lo, mut hi) = if cfg.max > cfg.min {
        (cfg.min, cfg.max)
    } else {
        let (a, b) = values.iter().fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        if matches!(kind, "bars" | "latest" | "area") {
            (a.min(0.0), b.max(0.0))
        } else {
            (a, b)
        }
    };
    if hi - lo < 1e-9 {
        lo -= 1.0;
        hi += 1.0;
    }
    let step = nice_step(hi - lo, 4.0);
    if !(cfg.max > cfg.min) {
        lo = (lo / step).floor() * step;
        hi = (hi / step).ceil() * step;
    }

    // Plot area, leaving room for labels and axis titles.
    let label_w = [lo, hi].iter().map(|v| p.layout_no_wrap(tick_label(*v, step), small.clone(), weak).size().x).fold(0.0, f32::max);
    let left = r.left() + label_w + 6.0 + if cfg.y_title.is_empty() { 0.0 } else { 14.0 };
    let bottom = r.bottom() - 14.0 - if cfg.x_title.is_empty() { 0.0 } else { 13.0 };
    let plot = Rect::from_min_max(pos2(left, top + 4.0), pos2(r.right() - 4.0, bottom));
    if plot.width() < 20.0 || plot.height() < 16.0 {
        return;
    }
    let y_of = |v: f64| plot.bottom() - (((v - lo) / (hi - lo)).clamp(-0.05, 1.05) as f32) * plot.height();
    let grid = Stroke::new(1.0_f32, weak.gamma_multiply(0.3));
    let mut v = lo;
    while v <= hi + step * 0.01 {
        let y = y_of(v);
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
        p.text(pos2(plot.left() - 4.0, y), Align2::RIGHT_CENTER, tick_label(v, step), small.clone(), weak);
        v += step;
    }
    if !cfg.y_title.is_empty() {
        rotated_text(&p, pos2(r.left(), plot.center().y), &cfg.y_title, small.clone(), weak);
    }
    if !cfg.x_title.is_empty() {
        p.text(pos2(plot.center().x, r.bottom()), Align2::CENTER_BOTTOM, &cfg.x_title, small.clone(), weak);
    }
    let base_y = y_of(0.0f64.clamp(lo, hi));

    if latest_only {
        let n = n_series.max(1) as f32;
        let slot = plot.width() / n;
        let bw = (slot * 0.6).min(60.0);
        for (i, s) in st.chart.iter().enumerate() {
            let Some(&(_, v)) = visible[i].last() else { continue };
            let cx = plot.left() + slot * (i as f32 + 0.5);
            let y = y_of(v);
            let bar = Rect::from_x_y_ranges(cx - bw / 2.0..=cx + bw / 2.0, y.min(base_y)..=y.max(base_y));
            p.rect_filled(bar, CornerRadius::same(2), colors[i]);
            p.text(pos2(cx, y.min(base_y) - 1.0), Align2::CENTER_BOTTOM, fmt_num(v, cfg.decimals), small.clone(), vis.text_color());
            let name = p.layout(s.name.clone(), small.clone(), weak, slot - 2.0);
            p.galley(pos2(cx - name.size().x / 2.0, plot.bottom() + 2.0), name, weak);
        }
        return;
    }

    let t0 = visible.iter().filter_map(|v| v.first().map(|p| p.0)).fold(f64::MAX, f64::min);
    let t1 = visible.iter().filter_map(|v| v.last().map(|p| p.0)).fold(f64::MIN, f64::max);
    let span = (t1 - t0).max(1e-3);
    let x_of = |t: f64| plot.left() + ((t - t0) / span) as f32 * plot.width();
    p.text(plot.left_bottom() + vec2(0.0, 2.0), Align2::LEFT_TOP, fmt_time_label(t0, span), small.clone(), weak);
    p.text(plot.right_bottom() + vec2(0.0, 2.0), Align2::RIGHT_TOP, fmt_time_label(t1, span), small.clone(), weak);
    if plot.width() > 220.0 {
        p.text(pos2(plot.center().x, plot.bottom() + 2.0), Align2::CENTER_TOP, fmt_time_label((t0 + t1) / 2.0, span), small.clone(), weak);
    }

    if kind == "bars" {
        // Time buckets; each series averaged per bucket, bars side by side.
        let buckets = ((plot.width() / (6.0 * n_series as f32 + 4.0)) as usize).clamp(1, 60);
        let bw = plot.width() / buckets as f32;
        let sub = (bw * 0.8) / n_series as f32;
        for (i, pts) in visible.iter().enumerate() {
            let mut sums = vec![(0.0f64, 0u32); buckets];
            for &(t, v) in pts {
                let b = (((t - t0) / span) * buckets as f64).floor().clamp(0.0, buckets as f64 - 1.0) as usize;
                sums[b].0 += v;
                sums[b].1 += 1;
            }
            for (b, (sum, n)) in sums.iter().enumerate() {
                if *n == 0 {
                    continue;
                }
                let v = sum / *n as f64;
                let x = plot.left() + bw * b as f32 + bw * 0.1 + sub * i as f32;
                let y = y_of(v);
                p.rect_filled(Rect::from_x_y_ranges(x..=x + (sub - 1.0).max(1.0), y.min(base_y)..=y.max(base_y)), CornerRadius::ZERO, colors[i]);
            }
        }
        return;
    }

    for (i, pts) in visible.iter().enumerate() {
        // Thin out to about one point per pixel.
        let stride = (pts.len() as f32 / plot.width()).ceil().max(1.0) as usize;
        let line: Vec<Pos2> = pts.iter().step_by(stride).chain(pts.last()).map(|&(t, v)| pos2(x_of(t), y_of(v))).collect();
        if kind == "area" && line.len() > 1 {
            let fill = colors[i].gamma_multiply(if n_series > 1 { 0.25 } else { 0.35 });
            let mut m = egui::Mesh::default();
            for q in &line {
                m.colored_vertex(*q, fill);
                m.colored_vertex(pos2(q.x, base_y), fill);
            }
            for k in 0..line.len() as u32 - 1 {
                let a = k * 2;
                m.add_triangle(a, a + 1, a + 2);
                m.add_triangle(a + 1, a + 3, a + 2);
            }
            p.add(Shape::mesh(m));
        }
        if line.len() == 1 {
            p.circle_filled(line[0], 3.0, colors[i]);
        } else {
            p.add(Shape::line(line, Stroke::new(2.0_f32, colors[i])));
        }
    }

    // Hover: the nearest point of each series.
    if let Some(pos) = resp.hover_pos().filter(|q| plot.contains(*q)) {
        let t = t0 + ((pos.x - plot.left()) / plot.width()) as f64 * span;
        p.line_segment([pos2(pos.x, plot.top()), pos2(pos.x, plot.bottom())], Stroke::new(1.0_f32, weak.gamma_multiply(0.6)));
        let mut lines = vec![fmt_datetime(t)];
        for (i, pts) in visible.iter().enumerate() {
            if let Some(&(pt, pv)) = pts.iter().min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())) {
                p.circle_filled(pos2(x_of(pt), y_of(pv)), 3.5, colors[i]);
                lines.push(format!("{}: {}", st.chart[i].name, cfg.present(&fmt_num(pv, cfg.decimals))));
            }
        }
        resp.on_hover_text_at_pointer(lines.join("\n"));
    }
}

// ---- history on disk ----------------------------------------------------

fn data_dir() -> PathBuf {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"),
    }
    .join("mqtt-explorer")
    .join("history")
}

fn history_path(id: u64) -> PathBuf {
    data_dir().join(format!("{id}.json"))
}

/// Does this widget keep anything on disk?
pub fn persists(cfg: &WidgetCfg) -> bool {
    cfg.id < POPUP_BASE && ((cfg.kind == Kind::Chart && cfg.persist) || (cfg.kind == Kind::Energy && super::meter_series(cfg).is_none()))
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct HistoryFile {
    series: Vec<(String, Vec<(f64, f64)>)>,
    /// Energy: "yyyy-mm-dd" -> (first, last) reading of that day.
    days: BTreeMap<String, (f64, f64)>,
}

/// Load once, before the first message.
pub fn ensure_loaded(cfg: &WidgetCfg, st: &mut WState) {
    if st.hist_loaded {
        return;
    }
    st.hist_loaded = true;
    // Energy meters read their old file too, to move it into the database.
    if !persists(cfg) && cfg.kind != Kind::Energy {
        return;
    }
    let Ok(text) = std::fs::read_to_string(history_path(cfg.id)) else { return };
    let Ok(h) = serde_json::from_str::<HistoryFile>(&text) else { return };
    let keep = cfg.history.clamp(2, 100_000) as usize;
    if cfg.kind == Kind::Chart {
        st.chart = h
            .series
            .into_iter()
            .map(|(name, pts)| {
                let skip = pts.len().saturating_sub(keep);
                SeriesData { name, pts: pts.into_iter().skip(skip).collect() }
            })
            .collect();
    }
    st.energy_days = h.days;
}

/// Write what changed since the last call.
pub fn save_dirty(widgets: &[&WidgetCfg], states: &mut HashMap<u64, WState>) {
    for cfg in widgets {
        let Some(st) = states.get_mut(&cfg.id) else { continue };
        if !st.hist_dirty || !persists(cfg) {
            continue;
        }
        st.hist_dirty = false;
        let file = HistoryFile {
            series: if cfg.kind == Kind::Chart { st.chart.iter().map(|s| (s.name.clone(), s.pts.iter().copied().collect())).collect() } else { Vec::new() },
            days: st.energy_days.clone(),
        };
        let dir = data_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            continue;
        }
        let path = history_path(cfg.id);
        let tmp = path.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_string(&file) {
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// Forget a widget's history (the "Clear history" button).
pub fn clear(id: u64, st: Option<&mut WState>) {
    let _ = std::fs::remove_file(history_path(id));
    if let Some(st) = st {
        st.chart.clear();
        st.energy_days.clear();
    }
}

// ---- energy: day and month bars -----------------------------------------

pub(super) fn day_key(ts: f64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(ts as i64, 0)
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

impl WState {
    pub(super) fn energy_day_reading(&mut self, v: f64, ts: f64) {
        let key = day_key(ts);
        let e = self.energy_days.entry(key).or_insert((v, v));
        if v < e.0 {
            // Meter reset: count from here.
            *e = (v, v);
        }
        e.1 = v;
        while self.energy_days.len() > 800 {
            let first = self.energy_days.keys().next().cloned().unwrap();
            self.energy_days.remove(&first);
        }
        self.hist_dirty = true;
    }
}

/// Use per day, from the first reading of each day to the first of the
/// next (or the latest reading, for the last day).
pub fn daily_use(days: &BTreeMap<String, (f64, f64)>) -> Vec<(String, f64)> {
    let v: Vec<(&String, &(f64, f64))> = days.iter().collect();
    v.iter()
        .enumerate()
        .map(|(i, (k, (first, last)))| {
            let end = v.get(i + 1).map(|n| n.1 .0).filter(|n| *n >= *first).unwrap_or(*last);
            ((*k).clone(), (end - first).max(0.0))
        })
        .collect()
}

pub fn monthly_use(days: &BTreeMap<String, (f64, f64)>) -> Vec<(String, f64)> {
    let mut m: BTreeMap<String, f64> = BTreeMap::new();
    for (k, v) in daily_use(days) {
        *m.entry(k[..7.min(k.len())].to_string()).or_default() += v;
    }
    m.into_iter().collect()
}

/// Use in `month` ("2026-12") and, when the readings start later than the
/// 1st with nothing from the month before, the day they start.
pub fn month_use(days: &BTreeMap<String, (f64, f64)>, month: &str) -> Option<(f64, Option<String>)> {
    if days.is_empty() {
        return None;
    }
    let total = monthly_use(days).into_iter().find(|(m, _)| m == month).map_or(0.0, |(_, v)| v);
    let first = days.keys().next()?;
    let partial = (first.starts_with(month) && !first.ends_with("-01")).then(|| first.clone());
    Some((total, partial))
}

/// The energy meter's old file, once its readings are in the database.
pub fn retire_file(id: u64) {
    let p = history_path(id);
    if p.exists() {
        let _ = std::fs::rename(&p, p.with_extension("json.imported"));
    }
}

/// Day readings from the database, merged with those seen since starting.
pub fn merge_days(st: &mut WState, db: BTreeMap<String, (f64, f64)>) {
    for (d, (first, last)) in db {
        let e = st.energy_days.entry(d).or_insert((first, last));
        e.0 = first;
        if e.1 < last {
            e.1 = last;
        }
    }
}

/// Bars below the meter; a click switches between days and months.
/// A "nice" step (1, 2 or 5 times a power of ten) to cut `span` in about `n`.
pub fn round_step(span: f64, n: f64) -> f64 {
    let raw = (span / n).max(1e-12);
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    mag * if f < 1.5 { 1.0 } else if f < 3.0 { 2.0 } else if f < 7.0 { 5.0 } else { 10.0 }
}

/// "2026-12" -> "Dec" (with the year for January).
pub fn month_label(k: &str) -> String {
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let m: usize = k.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
    let name = NAMES[(m.clamp(1, 12)) - 1];
    if m == 1 {
        format!("{name} {}", k.get(2..4).unwrap_or(""))
    } else {
        name.to_string()
    }
}

/// Use per day or month as bars with a value axis and a read-out on hover
/// (History tab, energy meter pop-up). `cur` is today's day or month: drawn
/// lighter, "so far".
pub fn use_plot(ui: &egui::Ui, rect: Rect, resp: &egui::Response, data: &[(String, f64)], months: bool, cur: &str, unit: &str) {
    let vis = ui.visuals();
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, vis.extreme_bg_color);
    let font = FontId::proportional(10.5);
    let weak = vis.weak_text_color();
    let accent = vis.hyperlink_color;
    let hi = data.iter().map(|d| d.1).fold(0.0f64, f64::max).max(1e-9);
    let step = round_step(hi, 4.0);
    let top = (hi / step).ceil() * step;
    let label_w = p.layout_no_wrap(fmt_num(top, -1), font.clone(), weak).size().x + 10.0;
    let plot = Rect::from_min_max(rect.min + vec2(label_w, 10.0), rect.max - vec2(8.0, 22.0));
    if plot.width() < 40.0 || plot.height() < 30.0 || data.is_empty() {
        return;
    }
    let y_of = |v: f64| plot.bottom() - (v / top) as f32 * plot.height();
    let grid = Stroke::new(1.0_f32, vis.faint_bg_color.gamma_multiply(1.6));
    let mut v = 0.0;
    while v <= top + step * 0.01 {
        p.line_segment([pos2(plot.left(), y_of(v)), pos2(plot.right(), y_of(v))], grid);
        p.text(pos2(plot.left() - 6.0, y_of(v)), Align2::RIGHT_CENTER, fmt_num((v / step).round() * step, -1), font.clone(), weak);
        v += step;
    }
    let slot = plot.width() / data.len() as f32;
    let every = ((40.0 / slot).ceil() as usize).max(1);
    let hover = resp.hover_pos();
    let unit = if unit.trim().is_empty() { String::new() } else { format!(" {}", unit.trim()) };
    for (i, (k, v)) in data.iter().enumerate() {
        let x0 = plot.left() + i as f32 * slot;
        let bar = Rect::from_min_max(pos2(x0 + slot * 0.15, y_of(*v)), pos2(x0 + slot * 0.85, plot.bottom()));
        let hot = hover.is_some_and(|m| m.x >= x0 && m.x < x0 + slot && plot.expand(4.0).contains(m));
        let fill = if k == cur { accent.gamma_multiply(0.55) } else { accent };
        p.rect_filled(bar, 2.0, if hot { vis.strong_text_color() } else { fill });
        if i % every == 0 || i + 1 == data.len() {
            let label = if months { month_label(k) } else { k.get(8..).unwrap_or(k).trim_start_matches('0').to_string() };
            p.text(pos2(x0 + slot * 0.5, plot.bottom() + 3.0), Align2::CENTER_TOP, label, font.clone(), weak);
        }
        if hot {
            let text = format!("{}  {}{unit}{}", k, fmt_num((*v * 1000.0).round() / 1000.0, -1), if k == cur { " (so far)" } else { "" });
            let g = p.layout_no_wrap(text, font.clone(), vis.strong_text_color());
            let mut at = pos2(x0 + slot * 0.5 - g.size().x / 2.0, plot.top());
            at.x = at.x.clamp(plot.left(), (plot.right() - g.size().x).max(plot.left()));
            let bg = Rect::from_min_size(at - vec2(4.0, 2.0), g.size() + vec2(8.0, 4.0));
            p.rect_filled(bg, 3.0, vis.window_fill.gamma_multiply(0.95));
            p.galley(at, g, vis.strong_text_color());
        }
    }
}

/// The energy meter's button for its use pop-up: three little bars.
pub(super) fn use_icon(ui: &egui::Ui, r: Rect, hot: bool) {
    let p = ui.painter_at(r);
    let vis = ui.visuals();
    p.rect_filled(r.shrink(1.0), 3.0, vis.window_fill.gamma_multiply(if hot { 0.95 } else { 0.7 }));
    let c = if hot { vis.hyperlink_color } else { vis.weak_text_color() };
    let base = r.bottom() - 4.0;
    for (i, h) in [5.0, 10.0, 7.0].into_iter().enumerate() {
        let x = r.left() + 5.0 + i as f32 * 4.5;
        p.rect_filled(Rect::from_min_max(pos2(x, base - h), pos2(x + 3.0, base)), 0.5, c);
    }
}

/// The energy meter's use per day or month, larger, in a window of its own.
pub(super) fn energy_popup(ctx: &egui::Context, cfg: &WidgetCfg, st: &mut WState, now: f64) {
    let mut open = true;
    let title = if cfg.title.trim().is_empty() { "Energy use".to_string() } else { format!("{} \u{2013} use", cfg.title.trim()) };
    let mut months = st.energy_popup_months;
    let days = &st.energy_days;
    crate::popwin::Win::new(("energy-use", cfg.id), title).size(640.0, 400.0).fixed_height().open(&mut open).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut months, false, "Per day");
            ui.selectable_value(&mut months, true, "Per month");
        });
        let mut data = if months { monthly_use(days) } else { daily_use(days) };
        let keep = if months { 13 } else { 31 };
        data.drain(..data.len().saturating_sub(keep));
        let cur = if months { day_key(now)[..7].to_string() } else { day_key(now) };
        let unit = cfg.unit.trim();
        let dec = cfg.decimals.clamp(0, 3);
        let total: f64 = data.iter().map(|d| d.1).sum();
        let now_v = data.iter().find(|d| d.0 == cur).map_or(0.0, |d| d.1);
        let n = data.iter().filter(|d| d.0 != cur).count();
        ui.label(format!(
            "{} so far {} {unit}   \u{b7}   average {} {unit} per {}   \u{b7}   total shown {} {unit}",
            if months { "This month" } else { "Today" },
            fmt_num(now_v, dec),
            if n > 0 { fmt_num((total - now_v) / n as f64, dec) } else { "\u{2013}".into() },
            if months { "month" } else { "day" },
            fmt_num(total, dec)
        ));
        if data.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| ui.label(RichText::new("Collecting readings: the first bar shows after the meter's first day.").weak()));
            return;
        }
        let h = (ui.available_height() - 24.0).max(140.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        use_plot(ui, rect, &resp, &data, months, &cur, unit);
        let source = if super::meter_series(cfg).is_some() { "the history database" } else { "the meter's own readings file" };
        ui.label(RichText::new(format!("From the first and last reading of each day, kept in {source}. The lighter bar is still counting.")).weak().small());
    });
    st.energy_popup_months = months;
    if !open {
        st.energy_popup = false;
    }
}

pub(super) fn energy_bars(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, rect: Rect, accent: Color32) {
    let resp = ui.interact(rect, Id::new(("ebars", cfg.id)), Sense::click());
    let months = st.energy_months.unwrap_or(cfg.energy_bars == "months");
    if resp.clicked() {
        st.energy_months = Some(!months);
    }
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let weak = vis.weak_text_color();
    let small = FontId::proportional(9.5);
    let (data, count) = if months { (monthly_use(&st.energy_days), 12) } else { (daily_use(&st.energy_days), 14) };
    let data: Vec<(String, f64)> = data.into_iter().rev().take(count).collect::<Vec<_>>().into_iter().rev().collect();
    let head = if months { "per month" } else { "per day" };
    p.text(rect.left_top(), Align2::LEFT_TOP, format!("{} {head}", cfg.unit), small.clone(), weak);
    p.text(rect.right_top(), Align2::RIGHT_TOP, if months { "show days \u{203a}" } else { "show months \u{203a}" }, small.clone(), weak);
    let plot = Rect::from_min_max(pos2(rect.left(), rect.top() + 14.0), pos2(rect.right(), rect.bottom() - 12.0));
    if data.is_empty() {
        p.text(plot.center(), Align2::CENTER_CENTER, "collecting readings\u{2026}", small, weak);
        return;
    }
    let max = data.iter().map(|d| d.1).fold(0.0, f64::max).max(1e-9);
    let slot = plot.width() / count as f32;
    let bw = (slot * 0.7).max(2.0);
    let today = if months { day_key(now_ts())[..7].to_string() } else { day_key(now_ts()) };
    let offset = count - data.len();
    let mut hover = None;
    for (i, (k, v)) in data.iter().enumerate() {
        let cx = plot.left() + slot * ((i + offset) as f32 + 0.5);
        let h = (*v / max) as f32 * plot.height();
        let bar = Rect::from_min_max(pos2(cx - bw / 2.0, plot.bottom() - h.max(1.0)), pos2(cx + bw / 2.0, plot.bottom()));
        let current = *k == today;
        p.rect_filled(bar, CornerRadius::same(1), if current { accent.gamma_multiply(0.55) } else { accent });
        let label = if months { k.get(5..7).unwrap_or("").to_string() } else { k.get(8..10).unwrap_or("").to_string() };
        if slot >= 12.0 || i % 2 == 0 {
            p.text(pos2(cx, plot.bottom() + 1.0), Align2::CENTER_TOP, label, small.clone(), weak);
        }
        if resp.hover_pos().is_some_and(|q| (q.x - cx).abs() <= slot / 2.0) {
            hover = Some(format!("{k}: {} {}{}", fmt_num(*v, cfg.decimals.clamp(0, 3)), cfg.unit, if current { " (so far)" } else { "" }));
        }
    }
    if let Some(t) = hover {
        resp.on_hover_text_at_pointer(t);
    }
}

fn now_ts() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

// ---- editor -------------------------------------------------------------

pub(super) fn editor_rows(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    ui.label("Chart type");
    egui::ComboBox::from_id_salt("ed-chart-type")
        .selected_text(CHART_TYPES.iter().find(|t| t.0 == c.chart_type).map_or("Line", |t| t.1))
        .show_ui(ui, |ui| {
            for (k, name) in CHART_TYPES {
                if ui.selectable_label(c.chart_type == k, name).clicked() {
                    c.chart_type = k.into();
                }
            }
        });
    ui.end_row();
    multi_row(
        ui,
        "Series",
        &mut c.series,
        "optional, Label=JSON path[=color], one per line:\nKitchen=kitchen.temp\nHall=hall.temp=orange\n\nEmpty: one series per topic (with wildcards),\nor per number field of a JSON object",
    );
    ui.label("Y axis");
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut c.min).prefix("min ").speed(0.5));
        ui.add(egui::DragValue::new(&mut c.max).prefix("max ").speed(0.5));
        ui.label(RichText::new("equal = automatic").weak());
    });
    ui.end_row();
    ui.label("Axis titles");
    ui.horizontal(|ui| {
        let r = ui.add(TextEdit::singleline(&mut c.x_title).hint_text("x, e.g. Time").desired_width(110.0));
        crate::util::hint_menu(&r, &mut c.x_title, "x, e.g. Time");
        let r = ui.add(TextEdit::singleline(&mut c.y_title).hint_text("y, e.g. \u{b0}C").desired_width(110.0));
        crate::util::hint_menu(&r, &mut c.y_title, "y, e.g. \u{b0}C");
    });
    ui.end_row();
    ui.label("Points");
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut c.history).range(2..=100_000).prefix("keep "));
        ui.add(egui::DragValue::new(&mut c.span_min).range(0..=525_600).prefix("show last ").suffix(" min"));
        ui.label(RichText::new("0 = all").weak());
    });
    ui.end_row();
    ui.label("Options");
    ui.horizontal(|ui| {
        ui.checkbox(&mut c.legend, "Legend");
        ui.checkbox(&mut c.persist, "Keep history across restarts");
    });
    ui.end_row();
    ui.label("");
    ui.horizontal(|ui| {
        ui.checkbox(&mut c.from_db, "Start with the recorded values").on_hover_text(
            "Fill the chart from the history database over the time shown (\u{201c}show last\u{201d}, or 24 hours). \
             The topic must be recorded (History tab); with a JSON path or a Series list, record those paths as its fields.",
        );
    });
    ui.end_row();
    display_rows(ui, c);
}

#[cfg(test)]
mod db_tests {
    use super::*;

    fn pick(cfg: &WidgetCfg) -> DbPick {
        db_request(cfg, &mut WState::default(), 1000.0).unwrap().0
    }

    #[test]
    fn charts_pick_recorded_series() {
        let mut c = WidgetCfg::new(Kind::Chart, 1);
        c.from_db = true;
        c.sub_topic = "home/+/temp".into();
        let p = pick(&c);
        assert_eq!(p("home/kitchen/temp").as_deref(), Some("kitchen"));
        assert_eq!(p("home/kitchen/temp#x"), None);
        c.sub_topic = "plug/1".into();
        c.title = "Plug".into();
        let p = pick(&c);
        assert_eq!(p("plug/1").as_deref(), Some("Plug"));
        assert_eq!(p("plug/1#power").as_deref(), Some("power"));
        assert_eq!(p("plug/2"), None);
        c.json_path = "power".into();
        let p = pick(&c);
        assert_eq!(p("plug/1#power").as_deref(), Some("Plug"));
        assert_eq!(p("plug/1"), None);
        c.series = "Watts=power\nVolts=volts=orange".into();
        let p = pick(&c);
        assert_eq!(p("plug/1#volts").as_deref(), Some("Volts"));
        assert_eq!(p("plug/1#current"), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charts_and_energy_days() {
        assert_eq!(series_name_for_topic("home/+/temp", "home/kitchen/temp"), "kitchen");
        assert_eq!(series_name_for_topic("home/#", "home/a/b"), "a/b");
        assert_eq!(nice_step(10.0, 4.0), 2.5);
        assert_eq!(nice_step(0.9, 4.0), 0.25);
        let s = series_cfg("Kitchen=kitchen.temp\nHall=hall.temp=orange\nraw");
        assert_eq!(s[0].1, "kitchen.temp");
        assert!(s[1].2.is_some());
        assert_eq!(s[2].1, "raw");

        let mut cfg = WidgetCfg::new(Kind::Chart, 1);
        cfg.history = 3;
        let mut st = WState::default();
        st.chart_message(&cfg, "t", r#"{"a":1,"b":2}"#, r#"{"a":1,"b":2}"#, 1.0);
        st.chart_message(&cfg, "t", r#"{"a":3,"b":4}"#, r#"{"a":3,"b":4}"#, 2.0);
        st.chart_message(&cfg, "t", r#"{"a":9,"b":9}"#, r#"{"a":9,"b":9}"#, 1.5); // replayed: older
        assert_eq!(st.chart.len(), 2);
        assert_eq!(st.chart[0].pts.len(), 2);

        let mut days = BTreeMap::new();
        days.insert("2026-11-30".to_string(), (100.0, 108.0));
        days.insert("2026-12-01".to_string(), (110.0, 115.0));
        days.insert("2026-12-02".to_string(), (116.0, 118.5));
        let d = daily_use(&days);
        assert_eq!(d[0].1, 10.0);
        assert_eq!(d[1].1, 6.0);
        assert_eq!(d[2].1, 2.5);
        let m = monthly_use(&days);
        assert_eq!(m, vec![("2026-11".to_string(), 10.0), ("2026-12".to_string(), 8.5)]);
    }
}

#[cfg(test)]
mod use_tests {
    use super::*;

    #[test]
    fn energy_popup_and_bars_draw() {
        let mut c = WidgetCfg::new(Kind::Energy, 1);
        c.unit = "kWh".into();
        let mut st = WState::default();
        for (i, d) in ["2026-12-20", "2026-12-21", "2026-12-22"].iter().enumerate() {
            st.energy_days.insert(d.to_string(), (100.0 + i as f64 * 3.0, 102.5 + i as f64 * 3.0));
        }
        st.energy_popup = true;
        let ctx = egui::Context::default();
        for months in [false, true, false] {
            st.energy_popup_months = months;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |_| {});
                energy_popup(ctx, &c, &mut st, 1_766_400_000.0);
            });
        }
        assert!(st.energy_popup);
        assert_eq!(month_label("2027-01"), "Jan 27");
        assert_eq!(round_step(10.0, 4.0), 2.0);
    }
}
