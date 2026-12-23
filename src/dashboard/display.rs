// SPDX-License-Identifier: GPL-3.0-or-later
//! Display widgets: clock, alarm banner, status, badge, shape, image,
//! QR code, table, timeline, spinner, ring, divider, panel, Markdown and
//! the code editor.

use super::*;
use egui::text::{LayoutJob, TextFormat};

// ---- shared helpers -----------------------------------------------------

/// Does a value mean "yes"? Empty, 0, false, off, no, ok, idle ... mean no.
pub(super) fn truthy(v: &str) -> bool {
    !matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "" | "0" | "0.0" | "false" | "off" | "no" | "ok" | "none" | "null" | "closed" | "idle" | "clear" | "normal"
    )
}

/// A condition such as `> 30`, `pf < 0.9`, `== ALARM`, `!= ok`,
/// `contains error` or `temp >= 28.5`. Empty: the value is truthy.
/// `raw` is the whole message (for a path), `val` the widget's value.
pub(super) fn rule_holds(rule: &str, raw: Option<&str>, val: &str) -> bool {
    let rule = rule.trim();
    if rule.is_empty() {
        return truthy(val);
    }
    const OPS: [&str; 7] = [">=", "<=", "==", "!=", ">", "<", "contains"];
    // Find the first operator; what precedes it (if anything) is a JSON path.
    let found = OPS.iter().filter_map(|op| rule.find(op).map(|i| (i, *op))).min_by_key(|(i, op)| (*i, usize::MAX - op.len()));
    let Some((i, op)) = found else {
        // A bare path: truthy test of that field.
        return raw.and_then(|r| json_extract(r, rule)).is_some_and(|v| truthy(&v));
    };
    let path = rule[..i].trim();
    let rhs = rule[i + op.len()..].trim().trim_matches('"');
    let lhs = if path.is_empty() {
        val.trim().to_string()
    } else {
        match raw.and_then(|r| json_extract(r, path)) {
            Some(v) => v,
            None => return false,
        }
    };
    let (a, b) = (parse_number(&lhs), parse_number(rhs));
    match (op, a, b) {
        (">", Some(a), Some(b)) => a > b,
        ("<", Some(a), Some(b)) => a < b,
        (">=", Some(a), Some(b)) => a >= b,
        ("<=", Some(a), Some(b)) => a <= b,
        ("==", Some(a), Some(b)) => a == b,
        ("!=", Some(a), Some(b)) => a != b,
        ("==", _, _) => lhs.trim().eq_ignore_ascii_case(rhs),
        ("!=", _, _) => !lhs.trim().eq_ignore_ascii_case(rhs),
        ("contains", _, _) => lhs.to_lowercase().contains(&rhs.to_lowercase()),
        _ => false,
    }
}

/// Color for a value from lines `from..to=color` (numbers) or `text=color`.
pub(super) fn rule_color(rules: &str, val: &str) -> Option<Color32> {
    if let Some(n) = parse_number(val) {
        if let Some(c) = zone_at(&parse_zones(rules), n) {
            return Some(c);
        }
    }
    let v = val.trim();
    rules.lines().filter(|l| !l.contains("..")).find_map(|l| {
        let (k, c) = l.split_once('=')?;
        k.trim().eq_ignore_ascii_case(v).then(|| named_color(c)).flatten()
    })
}

/// "5 s ago", "3 min ago", "2 h ago", or a date.
pub(super) fn ago(secs: f64) -> String {
    let s = secs.max(0.0);
    if s < 60.0 {
        format!("{} s ago", s as u64)
    } else if s < 3600.0 {
        format!("{} min ago", (s / 60.0) as u64)
    } else if s < 86400.0 * 2.0 {
        format!("{} h ago", (s / 3600.0) as u64)
    } else {
        format!("{} days ago", (s / 86400.0) as u64)
    }
}

/// Repaint after `secs` if the widget is on screen.
fn tick(ui: &egui::Ui, r: Rect, secs: f64) {
    let minimized = ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false));
    if !minimized && ui.is_rect_visible(r) {
        ui.ctx().request_repaint_after(Duration::from_secs_f64(secs.max(0.05)));
    }
}

/// Fill a star-shaped polygon (every point visible from `c`).
fn fan(p: &Painter, c: Pos2, pts: &[Pos2], color: Color32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(c, color);
    for q in pts {
        m.colored_vertex(*q, color);
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(m));
}

fn polar(c: Pos2, deg: f32, r: f32) -> Pos2 {
    let a = deg.to_radians();
    c + vec2(a.cos(), a.sin()) * r
}

// ---- clock --------------------------------------------------------------

/// "+05:30", "-3", "UTC" -> minutes east of UTC. Empty: local time.
pub(super) fn parse_offset(s: &str) -> Option<i32> {
    let t = s.trim().to_ascii_uppercase();
    let t = t.trim_start_matches("UTC").trim_start_matches("GMT").trim();
    if t.is_empty() {
        return Some(0); // "", "UTC" or "GMT"
    }
    let (sign, rest) = match t.as_bytes()[0] {
        b'-' => (-1, &t[1..]),
        b'+' => (1, &t[1..]),
        _ => (1, t),
    };
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h.trim().parse::<i32>().ok()?, m.trim().parse::<i32>().ok()?),
        None => {
            let f: f64 = rest.trim().parse().ok()?;
            (f.trunc() as i32, ((f.fract()) * 60.0).round() as i32)
        }
    };
    (h <= 14 && m < 60).then_some(sign * (h * 60 + m))
}

fn clock_now(cfg: &WidgetCfg) -> chrono::NaiveDateTime {
    match parse_offset(&cfg.tz_offset) {
        Some(min) if !cfg.tz_offset.trim().is_empty() => {
            (chrono::Utc::now() + chrono::Duration::minutes(min as i64)).naive_utc()
        }
        _ => chrono::Local::now().naive_local(),
    }
}

pub(super) fn clock(ui: &mut egui::Ui, cfg: &WidgetCfg, accent: Color32) {
    use chrono::Timelike;
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let t = clock_now(cfg);
    let (h, m, s) = (t.hour(), t.minute(), t.second());
    let nanos = t.nanosecond() as f64 / 1e9;
    tick(ui, rect, if cfg.show_seconds { 1.0 - nanos } else { 60.0 - s as f64 - nanos });
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let date = t.format("%a %d %b %Y").to_string();

    if cfg.analog {
        let date_h = if cfg.show_date { 16.0 } else { 0.0 };
        let r = ((rect.width().min(rect.height() - date_h)) / 2.0 - 2.0).max(10.0);
        let c = pos2(rect.center().x, rect.top() + (rect.height() - date_h) / 2.0);
        p.circle_filled(c, r, vis.extreme_bg_color);
        p.circle_stroke(c, r, Stroke::new((r * 0.04).max(1.5), vis.widgets.inactive.bg_fill));
        for i in 0..60 {
            let a = i as f32 * 6.0 - 90.0;
            let major = i % 5 == 0;
            let (len, w) = if major { (r * 0.13, (r * 0.035).max(1.5)) } else { (r * 0.05, 1.0) };
            if major || r > 40.0 {
                p.line_segment([polar(c, a, r * 0.92 - len), polar(c, a, r * 0.92)], Stroke::new(w, vis.text_color()));
            }
        }
        if r > 45.0 {
            let f = FontId::proportional((r * 0.14).clamp(9.0, 16.0));
            for i in 1..=12 {
                let a = i as f32 * 30.0 - 90.0;
                p.text(polar(c, a, r * 0.66), Align2::CENTER_CENTER, i.to_string(), f.clone(), vis.text_color());
            }
        }
        let sm = s as f32;
        let mm = m as f32 + sm / 60.0;
        let hh = (h % 12) as f32 + mm / 60.0;
        let hand = |deg: f32, len: f32, w: f32, col: Color32| {
            p.line_segment([polar(c, deg + 180.0, len * 0.15), polar(c, deg, len)], Stroke::new(w, col));
        };
        hand(hh * 30.0 - 90.0, r * 0.5, (r * 0.07).max(2.5), vis.strong_text_color());
        hand(mm * 6.0 - 90.0, r * 0.78, (r * 0.045).max(2.0), vis.strong_text_color());
        if cfg.show_seconds {
            hand(sm * 6.0 - 90.0, r * 0.85, (r * 0.018).max(1.0), accent);
        }
        p.circle_filled(c, (r * 0.05).max(2.5), accent);
        if cfg.show_date {
            p.text(pos2(c.x, rect.bottom()), Align2::CENTER_BOTTOM, date, FontId::proportional(12.0), vis.weak_text_color());
        }
        return;
    }

    let (hh, suffix) = if cfg.hour12 {
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        (h12, if h < 12 { " AM" } else { " PM" })
    } else {
        (h, "")
    };
    let main = if cfg.show_seconds { format!("{hh:02}:{m:02}:{s:02}") } else { format!("{hh:02}:{m:02}") };
    // Fit the time to the width.
    let probe = p.layout_no_wrap(main.clone(), FontId::monospace(20.0), vis.text_color());
    let date_h = if cfg.show_date { 18.0 } else { 0.0 };
    let suffix_w = if suffix.is_empty() { 0.0 } else { 0.6 };
    let size = (20.0 * rect.width() * 0.92 / (probe.size().x * (1.0 + suffix_w * 0.25))).min((rect.height() - date_h) * 0.75).clamp(10.0, 120.0);
    let g = p.layout_no_wrap(main, FontId::monospace(size), vis.strong_text_color());
    let sg = p.layout_no_wrap(suffix.trim().to_string(), FontId::proportional(size * 0.35), vis.weak_text_color());
    let total_w = g.size().x + if suffix.is_empty() { 0.0 } else { sg.size().x + 4.0 };
    let top = rect.top() + (rect.height() - date_h - g.size().y) / 2.0;
    let x = rect.center().x - total_w / 2.0;
    p.galley(pos2(x, top), g.clone(), vis.strong_text_color());
    if !suffix.is_empty() {
        p.galley(pos2(x + g.size().x + 4.0, top + g.size().y * 0.18), sg, vis.weak_text_color());
    }
    if cfg.show_date {
        p.text(pos2(rect.center().x, top + g.size().y + 2.0), Align2::CENTER_TOP, date, FontId::proportional(13.0), vis.weak_text_color());
    }
}

// ---- alarm banner and status -------------------------------------------

pub(super) fn alarm(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let active = st.value.as_deref().is_some_and(|v| rule_holds(&cfg.rule, st.raw.as_deref(), v));
    if !active {
        let text = if st.value.is_none() { "waiting for data".to_string() } else { format!("\u{2714} {}", cfg.ok_text) };
        if st.value.is_none() || !cfg.ok_text.is_empty() {
            p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(15.0), vis.weak_text_color());
        }
        return;
    }
    let mut fill = accent;
    if cfg.blink && animation_level() < 2 {
        let now = ui.input(|i| i.time);
        if (now * 2.0) as i64 % 2 == 1 {
            fill = accent.gamma_multiply(0.55);
        }
        tick(ui, rect, 0.5 - (now % 0.5));
    }
    p.rect_filled(rect, CornerRadius::same(6), fill);
    let msg = cfg.label.replace("{value}", &cfg.present(st.value.as_deref().unwrap_or("")));
    let text = format!("\u{26a0} {}", if msg.trim().is_empty() { cfg.present(st.value.as_deref().unwrap_or("")) } else { msg });
    let size = (rect.height() * 0.32).clamp(12.0, 22.0);
    let g = p.layout(text, FontId::proportional(size), Color32::WHITE, rect.width() - 12.0);
    p.galley(rect.center() - g.size() / 2.0, g, Color32::WHITE);
}

pub(super) fn status(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, now: f64) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let green = Color32::from_rgb(0x3c, 0xc0, 0x5a);
    let red = Color32::from_rgb(0xe0, 0x3b, 0x2f);
    let orange = Color32::from_rgb(0xf0, 0x8a, 0x24);
    let age = now - st.last_ts;
    let (color, text) = match st.value.as_deref() {
        None => (vis.weak_text_color(), "no data yet".to_string()),
        Some(v) => {
            let state = cfg.state_of_status(v);
            let fresh = cfg.timeout_s == 0 || age <= cfg.timeout_s as f64;
            match state {
                Some(false) => (red, format!("{} \u{b7} {}", cfg.present(v), ago(age))),
                Some(true) if fresh => (green, format!("{} \u{b7} {}", cfg.present(v), ago(age))),
                _ if fresh => (green, format!("seen {}", ago(age))),
                _ => (orange, format!("silent \u{b7} last seen {}", ago(age))),
            }
        }
    };
    if st.value.is_some() {
        tick(ui, rect, if age < 60.0 { 1.0 } else { 10.0 });
    }
    let r = (rect.height() * 0.12).clamp(5.0, 10.0);
    let g = p.layout(text, FontId::proportional(13.0), vis.text_color(), rect.width() - r * 2.0 - 12.0);
    let w = r * 2.0 + 8.0 + g.size().x;
    let x = rect.center().x - w / 2.0;
    let c = pos2(x + r, rect.center().y);
    p.circle_filled(c, r * 1.6, color.gamma_multiply(0.25));
    p.circle_filled(c, r, color);
    p.galley(pos2(c.x + r + 8.0, rect.center().y - g.size().y / 2.0), g, vis.text_color());
}

// ---- badge and shape ----------------------------------------------------

pub(super) fn badge(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let Some(v) = st.value.as_deref() else {
        p.text(rect.center(), Align2::CENTER_CENTER, "\u{2014}", FontId::proportional(16.0), vis.weak_text_color());
        return;
    };
    let fill = rule_color(&cfg.zones, v).unwrap_or(accent);
    let text = cfg.present(v);
    let size = (rect.height() * 0.3).clamp(12.0, 26.0);
    let text_col = if fill.r() as u32 + fill.g() as u32 * 2 + fill.b() as u32 > 600 { Color32::from_gray(20) } else { Color32::WHITE };
    let g = p.layout_no_wrap(text, FontId::proportional(size), text_col);
    let pad = vec2(size * 0.8, size * 0.35);
    let pill = Rect::from_center_size(rect.center(), (g.size() + pad * 2.0).min(rect.size()));
    p.rect_filled(pill, CornerRadius::same((pill.height() / 2.0).min(255.0) as u8), fill);
    p.galley(pill.center() - g.size() / 2.0, g, text_col);
}

pub(super) const SHAPES: [(&str, &str); 10] = [
    ("circle", "Circle"),
    ("square", "Square"),
    ("triangle", "Triangle"),
    ("star", "Star"),
    ("heart", "Heart"),
    ("drop", "Drop"),
    ("arrow", "Arrow (value = direction in degrees)"),
    ("gear", "Gear (turns while on)"),
    ("pie", "Pie (fills with the value)"),
    ("bulb", "Light bulb"),
];

pub(super) fn shape(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let off = vis.widgets.inactive.bg_fill;
    let val = st.value.as_deref();
    let num = val.and_then(parse_number);
    let (lo, hi) = cfg.range();
    let kind = cfg.shape.as_str();
    let color = match val {
        None => off,
        Some(v) => rule_color(&cfg.zones, v).unwrap_or(if matches!(kind, "arrow" | "pie") || truthy(v) { accent } else { off }),
    };
    let text_h = if cfg.show_value { 18.0 } else { 0.0 };
    let r = ((rect.width().min(rect.height() - text_h)) / 2.0 * 0.85).max(6.0);
    let c = pos2(rect.center().x, rect.top() + (rect.height() - text_h) / 2.0);
    match kind {
        "square" => {
            p.rect_filled(Rect::from_center_size(c, vec2(r * 1.7, r * 1.7)), CornerRadius::same((r * 0.25) as u8), color);
        }
        "triangle" => {
            let pts = vec![polar(c, -90.0, r), polar(c, 30.0, r), polar(c, 150.0, r)];
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        "star" => {
            let pts: Vec<Pos2> = (0..10).map(|i| polar(c, i as f32 * 36.0 - 90.0, if i % 2 == 0 { r } else { r * 0.45 })).collect();
            fan(&p, c, &pts, color);
        }
        "heart" => {
            let s = r / 17.0;
            let hc = c + vec2(0.0, r * 0.05);
            let pts: Vec<Pos2> = (0..72)
                .map(|i| {
                    let t = i as f32 / 72.0 * std::f32::consts::TAU;
                    let x = 16.0 * t.sin().powi(3);
                    let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                    hc + vec2(x * s, -y * s)
                })
                .collect();
            fan(&p, hc, &pts, color);
        }
        "drop" => {
            // A circle with a point on top.
            let rr = r * 0.66;
            let dc = c + vec2(0.0, r - rr);
            let mut poly = vec![c - vec2(0.0, r)];
            poly.extend((0..=40).map(|i| polar(dc, -50.0 + i as f32 * (280.0 / 40.0), rr)));
            fan(&p, dc, &poly, color);
        }
        "arrow" => {
            let deg = num.unwrap_or(0.0) as f32;
            let rot = |q: egui::Vec2| {
                let a = deg.to_radians();
                c + vec2(q.x * a.cos() - q.y * a.sin(), q.x * a.sin() + q.y * a.cos())
            };
            // Pointing up at 0 degrees, clockwise.
            let pts = [
                vec2(0.0, -r),
                vec2(r * 0.6, -r * 0.1),
                vec2(r * 0.2, -r * 0.1),
                vec2(r * 0.2, r),
                vec2(-r * 0.2, r),
                vec2(-r * 0.2, -r * 0.1),
                vec2(-r * 0.6, -r * 0.1),
            ];
            let pts: Vec<Pos2> = pts.iter().map(|q| rot(*q)).collect();
            fan(&p, rot(vec2(0.0, -r * 0.1)), &pts, color);
            p.circle_stroke(c, r * 1.08, Stroke::new(1.0_f32, vis.weak_text_color().gamma_multiply(0.4)));
        }
        "gear" => {
            let spin = val.is_some_and(truthy) && animation_level() < 2;
            let phase = if spin { (ui.input(|i| i.time) * 60.0 % 360.0) as f32 } else { 0.0 };
            if spin {
                super::animate_frame(ui, rect, 33, 100);
            }
            let teeth = 10;
            let pts: Vec<Pos2> = (0..teeth * 4)
                .map(|i| {
                    let a = i as f32 / (teeth * 4) as f32 * 360.0 + phase;
                    polar(c, a, if (i / 2) % 2 == 0 { r } else { r * 0.78 })
                })
                .collect();
            fan(&p, c, &pts, color);
            p.circle_filled(c, r * 0.3, ui.visuals().faint_bg_color.gamma_multiply(1.6));
        }
        "pie" => {
            let f = num.map_or(0.0, |v| ((v - lo) / (hi - lo)).clamp(0.0, 1.0)) as f32;
            p.circle_filled(c, r, off);
            if f > 0.0 {
                let n = ((f * 72.0).ceil() as usize).max(2);
                let mut pts = vec![c];
                pts.extend((0..=n).map(|i| polar(c, -90.0 + 360.0 * f * i as f32 / n as f32, r)));
                let mut m = egui::Mesh::default();
                m.colored_vertex(c, color);
                for q in &pts[1..] {
                    m.colored_vertex(*q, color);
                }
                for i in 1..pts.len() as u32 - 1 {
                    m.add_triangle(0, i, i + 1);
                }
                p.add(Shape::mesh(m));
            }
        }
        "bulb" => {
            let bc = c - vec2(0.0, r * 0.2);
            if color != off {
                p.circle_filled(bc, r * 0.95, color.gamma_multiply(0.18));
            }
            p.circle_filled(bc, r * 0.62, color);
            let base = Rect::from_center_size(c + vec2(0.0, r * 0.62), vec2(r * 0.55, r * 0.4));
            p.rect_filled(base, CornerRadius::same(2), vis.widgets.inactive.fg_stroke.color);
            for k in 1..3 {
                let y = base.top() + base.height() * k as f32 / 3.0;
                p.line_segment([pos2(base.left(), y), pos2(base.right(), y)], Stroke::new(1.0_f32, vis.extreme_bg_color));
            }
        }
        _ => {
            p.circle_filled(c, r, color);
        }
    }
    if cfg.show_value {
        let text = val.map(|v| cfg.present(v)).unwrap_or_else(|| "\u{2014}".into());
        p.text(pos2(rect.center().x, rect.bottom()), Align2::CENTER_BOTTOM, text, FontId::proportional(14.0), vis.text_color());
    }
}

// ---- image and QR code --------------------------------------------------

/// PNG/JPEG bytes, raw or base64 (also as a data: URI), to an image no
/// larger than 1280 px on a side.
pub(super) fn decode_image(payload: &[u8]) -> Result<egui::ColorImage, String> {
    use base64::Engine;
    let is_img = |b: &[u8]| b.starts_with(&[0x89, b'P', b'N', b'G']) || b.starts_with(&[0xff, 0xd8, 0xff]);
    let bytes: std::borrow::Cow<[u8]> = if is_img(payload) {
        payload.into()
    } else {
        let text = String::from_utf8_lossy(payload);
        let t = text.trim().trim_matches('"');
        let t = t.split_once("base64,").map_or(t, |(_, b)| b);
        let clean: String = t.chars().filter(|c| !c.is_whitespace()).collect();
        let b = base64::engine::general_purpose::STANDARD
            .decode(clean.trim_end_matches('='))
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(clean.trim_end_matches('=')))
            .map_err(|_| "not a PNG or JPEG image (raw or base64)".to_string())?;
        if !is_img(&b) {
            return Err("decoded data is not a PNG or JPEG image".into());
        }
        b.into()
    };
    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let img = if img.width() > 1280 || img.height() > 1280 { img.thumbnail(1280, 1280) } else { img };
    let rgba = img.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba))
}

pub(super) fn image_view(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState) {
    if let Some(img) = st.image_new.take() {
        let opts = egui::TextureOptions::LINEAR;
        match &mut st.image_tex {
            Some(t) if t.size() == img.size => t.set(img, opts),
            slot => *slot = Some(ui.ctx().load_texture(format!("img-{}", cfg.id), img, opts)),
        }
    }
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    if let Some(t) = &st.image_tex {
        let s = t.size_vec2();
        let a = cfg.rotation.to_radians();
        let (sin, cos) = (a.sin().abs(), a.cos().abs());
        // Fit the rotated image's bounding box.
        let bb = vec2(s.x * cos + s.y * sin, s.x * sin + s.y * cos);
        let k = (rect.width() / bb.x).min(rect.height() / bb.y);
        if cfg.rotation.rem_euclid(360.0) == 0.0 {
            let r = Rect::from_center_size(rect.center(), s * k);
            p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        } else {
            let c = rect.center();
            let half = s * k / 2.0;
            let rot = |v: egui::Vec2| c + vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos());
            let mut m = egui::Mesh::with_texture(t.id());
            for (v, uv) in [
                (vec2(-half.x, -half.y), pos2(0.0, 0.0)),
                (vec2(half.x, -half.y), pos2(1.0, 0.0)),
                (vec2(half.x, half.y), pos2(1.0, 1.0)),
                (vec2(-half.x, half.y), pos2(0.0, 1.0)),
            ] {
                m.vertices.push(egui::epaint::Vertex { pos: rot(v), uv, color: Color32::WHITE });
            }
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            p.add(Shape::mesh(m));
        }
    }
    if let Some(e) = &st.image_err {
        let g = p.layout(format!("\u{26a0} {e}"), FontId::proportional(12.0), vis.error_fg_color, rect.width() - 8.0);
        p.galley(pos2(rect.left() + 4.0, rect.bottom() - g.size().y - 2.0), g, vis.error_fg_color);
    } else if st.image_tex.is_none() {
        p.text(rect.center(), Align2::CENTER_CENTER, "no image yet", FontId::proportional(13.0), vis.weak_text_color());
    }
}

pub(super) fn qr(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let content = match st.value.as_deref() {
        Some(v) => cfg.present(v),
        None => cfg.text.clone(),
    };
    if content.trim().is_empty() {
        p.text(rect.center(), Align2::CENTER_CENTER, "nothing to encode yet", FontId::proportional(13.0), vis.weak_text_color());
        return;
    }
    if st.qr.as_ref().is_none_or(|(c, _, _)| *c != content) {
        st.qr = qrcode::QrCode::new(content.as_bytes())
            .ok()
            .map(|q| (content.clone(), q.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect(), q.width()));
        if st.qr.is_none() {
            st.qr = Some((content.clone(), Vec::new(), 0));
        }
    }
    let Some((_, cells, n)) = &st.qr else { return };
    if *n == 0 {
        p.text(rect.center(), Align2::CENTER_CENTER, "too long for a QR code", FontId::proportional(13.0), vis.error_fg_color);
        return;
    }
    let side = rect.width().min(rect.height());
    let module = (side / (*n as f32 + 4.0)).floor().max(1.0);
    let full = module * (*n as f32 + 4.0);
    let bg = Rect::from_center_size(rect.center(), vec2(full, full));
    p.rect_filled(bg, CornerRadius::same(3), Color32::WHITE);
    let origin = bg.min + vec2(module * 2.0, module * 2.0);
    for y in 0..*n {
        let mut x = 0;
        while x < *n {
            if cells[y * n + x] {
                let start = x;
                while x < *n && cells[y * n + x] {
                    x += 1;
                }
                let r = Rect::from_min_size(origin + vec2(start as f32 * module, y as f32 * module), vec2((x - start) as f32 * module, module));
                p.rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
            } else {
                x += 1;
            }
        }
    }
}

// ---- table --------------------------------------------------------------

/// JSON (array of objects or arrays, object of objects, or a flat object)
/// to a header and rows of text.
pub(super) fn table_from_json(text: &str, columns: &str, decimals: i32) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    use serde_json::Value;
    let root: Value = serde_json::from_str(text.trim()).ok()?;
    let cell = |v: Option<&Value>| -> String {
        match v {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => match n.as_f64() {
                Some(f) if decimals >= 0 => fmt_num(f, decimals),
                _ => n.to_string(),
            },
            Some(other) => other.to_string(),
        }
    };
    let get = |v: &Value, path: &str| -> Option<Value> {
        let mut cur = v;
        for seg in path.split('.') {
            cur = match cur {
                Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
                _ => cur.get(seg)?,
            };
        }
        Some(cur.clone())
    };
    // (key, row) pairs; the key is the object key when the root is an object.
    let rows: Vec<(String, Value)> = match &root {
        Value::Array(a) => a.iter().enumerate().map(|(i, v)| ((i + 1).to_string(), v.clone())).collect(),
        Value::Object(o) if o.values().all(|v| v.is_object() || v.is_array()) && !o.is_empty() => {
            o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        }
        Value::Object(o) => {
            let rows = o.iter().map(|(k, v)| vec![k.clone(), cell(Some(v))]).collect();
            return Some((vec!["Name".into(), "Value".into()], rows));
        }
        _ => return None,
    };
    let keyed = matches!(root, Value::Object(_));
    let mut cols: Vec<(String, String)> = parse_pairs(columns);
    if cols.is_empty() {
        if keyed {
            cols.push(("@key".into(), String::new()));
        }
        match rows.first().map(|r| &r.1) {
            Some(Value::Object(o)) => cols.extend(o.keys().map(|k| (k.clone(), k.clone()))),
            Some(Value::Array(a)) => cols.extend((0..a.len()).map(|i| (i.to_string(), format!("{}", i + 1)))),
            _ => cols.push(("@value".into(), "Value".into())),
        }
    }
    let header = cols.iter().map(|(_, h)| h.clone()).collect();
    let body = rows
        .iter()
        .map(|(k, v)| {
            cols.iter()
                .map(|(path, _)| match path.as_str() {
                    "@key" => k.clone(),
                    "@value" => cell(Some(v)),
                    p => cell(get(v, p).as_ref()),
                })
                .collect()
        })
        .collect();
    Some((header, body))
}

pub(super) fn table(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState) {
    if st.table.is_none() {
        ui.add_space(8.0);
        let msg = if st.value.is_some() { "the message is not a JSON table" } else { "no data yet" };
        ui.label(RichText::new(msg).weak());
        return;
    }
    let (header, rows) = st.table.as_ref().unwrap();
    let mut order: Vec<usize> = (0..rows.len()).collect();
    if let Some((col, asc)) = st.sort {
        order.sort_by(|&a, &b| {
            let (x, y) = (rows[a].get(col).map_or("", |s| s.as_str()), rows[b].get(col).map_or("", |s| s.as_str()));
            let o = match (x.parse::<f64>(), y.parse::<f64>()) {
                (Ok(p), Ok(q)) => p.partial_cmp(&q).unwrap_or(std::cmp::Ordering::Equal),
                _ => x.to_lowercase().cmp(&y.to_lowercase()),
            };
            if asc { o } else { o.reverse() }
        });
    }
    if cfg.max_rows > 0 {
        order.truncate(cfg.max_rows as usize);
    }
    let mut clicked = None;
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        egui::ScrollArea::both().id_salt(("table", cfg.id)).auto_shrink([false; 2]).show(ui, |ui| {
            egui::Grid::new(("table-grid", cfg.id)).striped(cfg.striped).spacing(vec2(14.0, 4.0)).show(ui, |ui| {
                if cfg.header {
                    for (i, h) in header.iter().enumerate() {
                        let arrow = match st.sort {
                            Some((c, true)) if c == i => " \u{23f6}",
                            Some((c, false)) if c == i => " \u{23f7}",
                            _ => "",
                        };
                        let r = ui.add(Label::new(RichText::new(format!("{h}{arrow}")).strong()).sense(Sense::click()));
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Sort").clicked() {
                            clicked = Some(i);
                        }
                    }
                    ui.end_row();
                }
                for &i in &order {
                    for c in 0..header.len() {
                        let s = rows[i].get(c).map_or("", |s| s.as_str());
                        if parse_number(s).is_some() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(s).monospace()));
                        } else {
                            ui.label(s);
                        }
                    }
                    ui.end_row();
                }
            });
        });
    });
    if let Some(i) = clicked {
        st.sort = match st.sort {
            Some((c, true)) if c == i => Some((i, false)),
            Some((c, false)) if c == i => None,
            _ => Some((i, true)),
        };
    }
}

// ---- timeline -----------------------------------------------------------

pub(super) struct Event {
    pub title: String,
    pub time: String,
    pub detail: String,
    pub color: Option<Color32>,
}

fn level_color(s: &str) -> Option<Color32> {
    let c = |r, g, b| Some(Color32::from_rgb(r, g, b));
    match s.trim().to_ascii_lowercase().as_str() {
        "error" | "err" | "critical" | "fatal" | "alarm" => c(0xe0, 0x3b, 0x2f),
        "warning" | "warn" => c(0xf0, 0x8a, 0x24),
        "info" | "notice" => c(0x2f, 0x6f, 0xe0),
        "ok" | "success" | "done" => c(0x3c, 0xc0, 0x5a),
        "debug" => c(0x88, 0x88, 0x88),
        other => named_color(other),
    }
}

fn fmt_event_time(v: &str, now_ts: f64) -> String {
    use chrono::TimeZone;
    if let Some(n) = parse_number(v) {
        let secs = if n > 1e12 { n / 1000.0 } else { n };
        if secs > 1e8 {
            if let Some(t) = chrono::Local.timestamp_opt(secs as i64, 0).single() {
                let today = chrono::Local.timestamp_opt(now_ts as i64, 0).single().map(|d| d.date_naive());
                return if Some(t.date_naive()) == today { t.format("%H:%M:%S").to_string() } else { t.format("%d %b %H:%M").to_string() };
            }
        }
    }
    v.to_string()
}

/// One message to an event. `fields` holds lines like `title=msg`.
pub(super) fn event_from(raw: &str, val: &str, fields: &str, ts: f64) -> Event {
    let map = parse_pairs(fields);
    let field = |role: &str, defaults: &[&str]| -> Option<String> {
        let paths: Vec<String> = match map.iter().find(|(k, _)| k == role) {
            Some((_, p)) => vec![p.clone()],
            None => defaults.iter().map(|s| s.to_string()).collect(),
        };
        paths.iter().find_map(|p| json_extract(raw, p))
    };
    let is_json = raw.trim_start().starts_with('{');
    let title = if is_json { field("title", &["title", "event", "message", "msg", "name"]) } else { None };
    let time = if is_json { field("time", &["time", "ts", "timestamp", "date"]) } else { None };
    Event {
        title: title.unwrap_or_else(|| val.trim().to_string()),
        time: time.map(|t| fmt_event_time(&t, ts)).unwrap_or_else(|| fmt_event_time(&ts.to_string(), ts)),
        detail: if is_json { field("detail", &["detail", "details", "description", "text"]).unwrap_or_default() } else { String::new() },
        color: if is_json { field("color", &["color", "level", "severity", "status"]).as_deref().and_then(level_color) } else { None },
    }
}

pub(super) fn timeline(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, accent: Color32) {
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        if st.events.is_empty() {
            ui.label(RichText::new("no events yet").weak());
            return;
        }
        egui::ScrollArea::vertical().id_salt(("timeline", cfg.id)).auto_shrink([false; 2]).show(ui, |ui| {
            let vis = ui.visuals().clone();
            let n = st.events.len();
            for (k, e) in st.events.iter().rev().enumerate() {
                let top = ui.cursor().min;
                ui.horizontal_top(|ui| {
                    ui.add_space(22.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&e.title).strong());
                            ui.label(RichText::new(&e.time).size(11.0).weak());
                        });
                        if !e.detail.is_empty() {
                            ui.add(Label::new(RichText::new(&e.detail).size(12.0).color(vis.weak_text_color())).wrap());
                        }
                    });
                });
                let bottom = ui.cursor().min.y;
                let x = top.x + 9.0;
                let line = Stroke::new(2.0_f32, vis.widgets.inactive.bg_fill);
                if k + 1 < n {
                    ui.painter().line_segment([pos2(x, top.y + 12.0), pos2(x, bottom + 4.0)], line);
                }
                ui.painter().circle_filled(pos2(x, top.y + 9.0), 5.5, e.color.unwrap_or(accent));
                ui.add_space(4.0);
            }
        });
    });
}

// ---- spinner and ring ---------------------------------------------------

pub(super) fn spinner(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let busy = st.value.as_deref().is_some_and(|v| rule_holds(&cfg.rule, st.raw.as_deref(), v));
    let text_h = 18.0;
    let r = ((rect.width().min(rect.height() - text_h)) / 2.0 * 0.6).clamp(6.0, 40.0);
    let c = pos2(rect.center().x, rect.top() + (rect.height() - text_h) / 2.0);
    let w = (r * 0.18).max(2.5);
    if busy {
        p.circle_stroke(c, r, Stroke::new(w, vis.widgets.inactive.bg_fill));
        if animation_level() < 2 {
            let t = ui.input(|i| i.time) as f32;
            let start = (t * 300.0) % 360.0;
            let len = 90.0 + 60.0 * (t * 2.0).sin();
            let pts: Vec<Pos2> = (0..=24).map(|i| polar(c, start + len * i as f32 / 24.0, r)).collect();
            p.add(Shape::line(pts, Stroke::new(w, accent)));
            super::animate_frame(ui, rect, 33, 100);
        } else {
            p.text(c, Align2::CENTER_CENTER, "\u{23f3}", FontId::proportional(r * 1.2), accent);
        }
        let label = cfg.label.replace("{value}", &cfg.present(st.value.as_deref().unwrap_or("")));
        p.text(pos2(rect.center().x, rect.bottom()), Align2::CENTER_BOTTOM, label, FontId::proportional(13.0), vis.text_color());
    } else {
        let (sym, col, text) = match st.value {
            None => ("\u{2014}", vis.weak_text_color(), String::new()),
            Some(_) => ("\u{2714}", Color32::from_rgb(0x3c, 0xc0, 0x5a), cfg.ok_text.clone()),
        };
        p.text(c, Align2::CENTER_CENTER, sym, FontId::proportional(r * 1.3), col);
        p.text(pos2(rect.center().x, rect.bottom()), Align2::CENTER_BOTTOM, text, FontId::proportional(13.0), vis.weak_text_color());
    }
}

pub(super) fn ring(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &WState, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let (lo, hi) = cfg.range();
    let val = st.value.as_deref().and_then(parse_number);
    let r = (rect.width().min(rect.height()) / 2.0 * 0.86).max(8.0);
    let c = rect.center();
    let w = (r * 0.16).max(4.0);
    p.circle_stroke(c, r, Stroke::new(w, vis.widgets.inactive.bg_fill));
    let col = val.and_then(|v| zone_at(&parse_zones(&cfg.zones), v)).unwrap_or(accent);
    if let Some(v) = val {
        let f = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
        if f > 0.0 {
            let n = ((f * 90.0).ceil() as usize).max(2);
            let pts: Vec<Pos2> = (0..=n).map(|i| polar(c, -90.0 + 360.0 * f * i as f32 / n as f32, r)).collect();
            p.add(Shape::line(pts, Stroke::new(w, col)));
            p.circle_filled(polar(c, -90.0, r), w / 2.0, col);
            p.circle_filled(polar(c, -90.0 + 360.0 * f, r), w / 2.0, col);
        }
    }
    let text = match (val, st.value.as_deref()) {
        (Some(_), Some(s)) => inputs::value_text(cfg, parse_number(s).unwrap_or(0.0)),
        _ => "\u{2014}".into(),
    };
    let size = (r * 0.42).clamp(10.0, 32.0);
    let g = p.layout_no_wrap(text, FontId::proportional(size), vis.strong_text_color());
    let k = ((r * 2.0 - w * 2.0 - 6.0) / g.size().x).min(1.0);
    if k < 1.0 {
        let t = g.text().to_string();
        p.text(c, Align2::CENTER_CENTER, t, FontId::proportional(size * k), vis.strong_text_color());
    } else {
        p.galley(c - g.size() / 2.0, g, vis.strong_text_color());
    }
}

// ---- divider, panel, Markdown -------------------------------------------

/// Drawn without a card: a line with the title on it.
pub(super) fn divider(ui: &mut egui::Ui, cfg: &WidgetCfg, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect.expand(8.0));
    let vis = ui.visuals();
    let stroke = Stroke::new(1.5_f32, accent.gamma_multiply(0.7));
    if cfg.vertical {
        let x = rect.center().x;
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], stroke);
        return;
    }
    let y = rect.center().y;
    if cfg.title.is_empty() {
        p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke);
        return;
    }
    let g = p.layout_no_wrap(cfg.title.clone(), FontId::proportional(cfg.font_size.clamp(10.0, 40.0)), vis.strong_text_color());
    let gw = g.size().x;
    let x = rect.left() + 4.0;
    p.galley(pos2(x, y - g.size().y / 2.0), g, vis.strong_text_color());
    if x + gw + 10.0 < rect.right() {
        p.line_segment([pos2(x + gw + 10.0, y), pos2(rect.right(), y)], stroke);
    }
}

pub(super) fn markdown_text(cfg: &WidgetCfg, st: &WState) -> String {
    let v = st.value.as_deref().map(|v| cfg.present(v));
    if cfg.text.trim().is_empty() {
        v.unwrap_or_else(|| "*waiting for a message*".into())
    } else {
        cfg.text.replace("{value}", v.as_deref().unwrap_or("\u{2014}"))
    }
}

pub(super) fn markdown(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState) {
    let text = markdown_text(cfg, st);
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        egui::ScrollArea::vertical().id_salt(("md", cfg.id)).auto_shrink([false; 2]).show(ui, |ui| {
            egui_commonmark::CommonMarkViewer::new().show(ui, &mut st.md_cache, &text);
        });
    });
}

/// A heading card: accent stripe, large title, Markdown body.
pub(super) fn panel(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, accent: Color32, outer: Rect) {
    let stripe = Rect::from_min_size(outer.min + vec2(0.0, 0.0), vec2(5.0, outer.height()));
    ui.painter().with_clip_rect(outer).rect_filled(stripe, CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }, accent);
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            if !cfg.icon.trim().is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(cfg.font_size * 1.2, cfg.font_size * 1.2), Sense::hover());
                inputs::paint_icon(ui.painter(), r.center(), cfg.font_size, cfg.icon.trim(), accent);
            }
            ui.add(Label::new(RichText::new(&cfg.title).size(cfg.font_size.clamp(10.0, 60.0)).strong()).truncate());
        });
        if !cfg.text.trim().is_empty() || st.value.is_some() {
            let text = markdown_text(cfg, st);
            ui.horizontal_top(|ui| {
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    egui_commonmark::CommonMarkViewer::new().show(ui, &mut st.md_cache, &text);
                });
            });
        }
    });
}

// ---- code editor --------------------------------------------------------

/// JSON coloring for the code editor.
pub(super) fn json_job(text: &str, font: FontId, dark: bool) -> LayoutJob {
    let (key, string, number, word, punct, plain) = if dark {
        (
            Color32::from_rgb(0x9c, 0xdc, 0xfe),
            Color32::from_rgb(0xce, 0x91, 0x78),
            Color32::from_rgb(0xb5, 0xce, 0xa8),
            Color32::from_rgb(0x56, 0x9c, 0xd6),
            Color32::from_gray(150),
            Color32::from_gray(210),
        )
    } else {
        (
            Color32::from_rgb(0x00, 0x51, 0x9a),
            Color32::from_rgb(0xa3, 0x15, 0x15),
            Color32::from_rgb(0x09, 0x86, 0x58),
            Color32::from_rgb(0x00, 0x00, 0xff),
            Color32::from_gray(110),
            Color32::from_gray(30),
        )
    };
    let mut job = LayoutJob::default();
    let mut add = |s: &str, c: Color32| {
        job.append(s, 0.0, TextFormat { font_id: font.clone(), color: c, ..Default::default() });
    };
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(b.len());
                // A key if the next non-space character is ':'.
                let rest = &text[i..];
                let is_key = rest.trim_start_matches([' ', '\t']).starts_with(':');
                add(&text[start..i], if is_key { key } else { string });
            }
            b'-' | b'0'..=b'9' => {
                i += 1;
                while i < b.len() && matches!(b[i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    i += 1;
                }
                add(&text[start..i], number);
            }
            b'a'..=b'z' | b'A'..=b'Z' => {
                while i < b.len() && b[i].is_ascii_alphanumeric() {
                    i += 1;
                }
                add(&text[start..i], word);
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                i += 1;
                add(&text[start..i], punct);
            }
            _ => {
                // Up to the next interesting byte (keeping UTF-8 intact).
                i += 1;
                while i < b.len() && !matches!(b[i], b'"' | b'-' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'{' | b'}' | b'[' | b']' | b':' | b',') {
                    i += 1;
                }
                while !text.is_char_boundary(i) {
                    i += 1;
                }
                add(&text[start..i], plain);
            }
        }
    }
    job
}

pub(super) fn code(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>) {
    if !st.code_init {
        st.code = cfg.text.clone();
        st.code_init = true;
    }
    let is_json = |s: &str| serde_json::from_str::<serde_json::Value>(s.trim()).is_ok();
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        let h = (ui.available_height() - 30.0).max(30.0);
        let font = FontId::monospace(12.0);
        let dark = ui.visuals().dark_mode;
        let looks_json = st.code.trim_start().starts_with(['{', '[']);
        egui::ScrollArea::both().id_salt(("code", cfg.id)).max_height(h).auto_shrink([false; 2]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let lines = st.code.lines().count().max(1) + usize::from(st.code.ends_with('\n'));
                let nums: String = (1..=lines).map(|i| format!("{i}\n")).collect();
                ui.add(Label::new(RichText::new(nums.trim_end()).font(font.clone()).color(ui.visuals().weak_text_color())).selectable(false));
                let f2 = font.clone();
                let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                    let mut job = if looks_json {
                        json_job(buf.as_str(), f2.clone(), dark)
                    } else {
                        LayoutJob::simple(buf.as_str().to_string(), f2.clone(), ui.visuals().text_color(), wrap)
                    };
                    job.wrap.max_width = f32::INFINITY;
                    ui.fonts(|f| f.layout_job(job))
                };
                let resp = ui.add(
                    TextEdit::multiline(&mut st.code)
                        .code_editor()
                        .font(font.clone())
                        .desired_width(f32::INFINITY)
                        .desired_rows(4)
                        .frame(false)
                        .layouter(&mut layouter),
                );
                if resp.changed() {
                    st.code_dirty = true;
                }
            });
        });
        ui.horizontal(|ui| {
            let can_send = valid_topic(cfg.publish_topic());
            if ui.add_enabled(can_send, egui::Button::new("Send")).on_disabled_hover_text("Set a topic to send to").clicked() {
                send_value(cfg, &st.code, out);
                st.code_dirty = false;
            }
            let json = is_json(&st.code);
            if ui.add_enabled(json, egui::Button::new("Format")).on_hover_text("Indent the JSON").clicked() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(st.code.trim()) {
                    st.code = serde_json::to_string_pretty(&v).unwrap_or_default();
                }
            }
            if ui.add_enabled(json, egui::Button::new("Compact")).clicked() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(st.code.trim()) {
                    st.code = v.to_string();
                }
            }
            if st.code_dirty && st.value.is_some() && ui.button("Revert").on_hover_text("Back to the last received message").clicked() {
                let v = st.value.clone().unwrap_or_default();
                st.code = match serde_json::from_str::<serde_json::Value>(&v) {
                    Ok(j) if j.is_object() || j.is_array() => serde_json::to_string_pretty(&j).unwrap_or(v),
                    _ => v,
                };
                st.code_dirty = false;
            }
            if looks_json && !json {
                ui.label(RichText::new("JSON error").size(11.0).color(ui.visuals().error_fg_color));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_tables() {
        assert!(rule_holds("", None, "ON"));
        assert!(!rule_holds("", None, "ok"));
        assert!(rule_holds("> 30", None, "31.5"));
        assert!(!rule_holds(">= 30", None, "29"));
        assert!(rule_holds("pf < 0.9", Some(r#"{"pf":0.85}"#), "x"));
        assert!(!rule_holds("pf < 0.9", Some(r#"{"pf":0.95}"#), "x"));
        assert!(rule_holds("== alarm", None, "ALARM"));
        assert!(rule_holds("contains err", None, "Sensor ERROR 4"));
        assert!(rule_holds("door", Some(r#"{"door":"open"}"#), "x"));
        assert_eq!(rule_color("..10=blue\n10..=red\nidle=gray", "12"), named_color("red"));
        assert_eq!(rule_color("..10=blue\nidle=gray", "Idle"), named_color("gray"));
        assert_eq!(parse_offset(""), Some(0));
        assert_eq!(parse_offset("+05:30"), Some(330));
        assert_eq!(parse_offset("UTC-3"), Some(-180));
        assert_eq!(parse_offset("nonsense"), None);
        let (h, r) = table_from_json(r#"[{"name":"a","t":21.456},{"name":"b","t":3}]"#, "", 1).unwrap();
        assert_eq!(h, vec!["name", "t"]);
        assert_eq!(r[0], vec!["a", "21.5"]);
        let (h, r) = table_from_json(r#"{"kitchen":{"t":21},"hall":{"t":19}}"#, "@key=Room\nt=Temp", -1).unwrap();
        assert_eq!(h, vec!["Room", "Temp"]);
        assert_eq!(r[1], vec!["hall", "19"]);
        let (_, r) = table_from_json(r#"{"a":1,"b":"x"}"#, "", -1).unwrap();
        assert_eq!(r[1], vec!["b", "x"]);
        let e = event_from(r#"{"event":"Door opened","level":"warn","ts":0}"#, "", "", 1.0e9);
        assert_eq!(e.title, "Door opened");
        assert!(e.color.is_some());
        let job = json_job(r#"{"a": [1, true]} é"#, FontId::monospace(12.0), true);
        assert_eq!(job.text, r#"{"a": [1, true]} é"#);
    }
}

// ---- editor -------------------------------------------------------------

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label("");
    ui.add(Label::new(RichText::new(text).size(11.0).weak()).wrap());
    ui.end_row();
}

fn colors_row(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    multi_row(ui, "Colors", &mut c.zones, "one per line: text=color or from..to=color, e.g.\nok=green\nerror=red\n..10=blue\n30..=#ff8800");
}

fn rule_row(ui: &mut egui::Ui, c: &mut WidgetCfg, what: &str) {
    text_row(ui, what, &mut c.rule, "empty = any \u{201c}yes\u{201d} value; or > 30, == ALARM, pf < 0.9, contains error");
}

pub(super) fn editor_rows(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    match c.kind {
        Kind::Clock => {
            ui.label("Style");
            ui.horizontal(|ui| {
                ui.radio_value(&mut c.analog, false, "Digital");
                ui.radio_value(&mut c.analog, true, "Analog");
            });
            ui.end_row();
            ui.label("Show");
            ui.horizontal(|ui| {
                ui.checkbox(&mut c.show_seconds, "Seconds");
                ui.checkbox(&mut c.show_date, "Date");
                ui.add_enabled(!c.analog, egui::Checkbox::new(&mut c.hour12, "12-hour (AM/PM)"));
            });
            ui.end_row();
            text_row(ui, "Time zone", &mut c.tz_offset, "empty = this computer's; or an offset such as +05:30, UTC-3");
            if !c.tz_offset.trim().is_empty() && parse_offset(&c.tz_offset).is_none() {
                note(ui, "\u{26a0} Not an offset: local time is shown.");
            }
        }
        Kind::Alarm => {
            rule_row(ui, c, "Alarm when");
            text_row(ui, "Message", &mut c.label, "{value} is replaced, e.g. Freezer at {value} \u{b0}C");
            text_row(ui, "When clear", &mut c.ok_text, "e.g. All clear (empty = blank)");
            ui.label("Blink");
            ui.checkbox(&mut c.blink, "Flash while active");
            ui.end_row();
            display_rows(ui, c);
            note(ui, "A JSON path in the rule reads another field of the same message, e.g. pf < 0.9.");
        }
        Kind::Status => {
            ui.label("Silent after");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.timeout_s).range(0..=86_400).suffix(" s"));
                ui.label(RichText::new("0 = never").weak());
            });
            ui.end_row();
            text_row(ui, "Online value", &mut c.on_payload, "also understood: online, connected, true, 1 \u{2026}");
            text_row(ui, "Offline value", &mut c.off_payload, "also understood: offline, disconnected, false, 0 \u{2026}");
            multi_row(ui, "Value names", &mut c.mapping, "received=shown");
            note(ui, "Green while messages keep coming, orange when silent, red on an offline value (e.g. a last-will message).");
        }
        Kind::Badge => {
            display_rows(ui, c);
            multi_row(ui, "Value names", &mut c.mapping, "received=shown, e.g.\n0=Idle\n1=Running");
            colors_row(ui, c);
        }
        Kind::Shape => {
            ui.label("Shape");
            egui::ComboBox::from_id_salt("ed-shape")
                .selected_text(SHAPES.iter().find(|s| s.0 == c.shape).map_or("Circle", |s| s.1))
                .show_ui(ui, |ui| {
                    for (k, name) in SHAPES {
                        if ui.selectable_label(c.shape == k, name).clicked() {
                            c.shape = k.into();
                        }
                    }
                });
            ui.end_row();
            if c.shape == "pie" {
                range_rows(ui, c, false);
            }
            colors_row(ui, c);
            note(ui, "Without a matching color: the widget color for \u{201c}yes\u{201d} values, grey for \u{201c}no\u{201d}.");
            ui.label("Value");
            ui.checkbox(&mut c.show_value, "Show it below");
            ui.end_row();
            if c.show_value {
                display_rows(ui, c);
                multi_row(ui, "Value names", &mut c.mapping, "received=shown");
            }
        }
        Kind::Image => {
            note(ui, "The message is the image: PNG or JPEG bytes, or base64 text (a data: URI works too). Large images are scaled down to 1280 px.");
        }
        Kind::Qr => {
            text_row(ui, "Display format", &mut c.format, "{value}, e.g. WIFI:T:WPA;S:home;P:{value};;");
            multi_row(ui, "Without a topic", &mut c.text, "fixed content, e.g. a URL");
        }
        Kind::Table => {
            multi_row(ui, "Columns", &mut c.columns, "path=Header, one per line (empty = all)\nname=Room\ntemp=\u{b0}C\n@key = the object key");
            ui.label("Options");
            ui.horizontal(|ui| {
                ui.checkbox(&mut c.header, "Header");
                ui.checkbox(&mut c.striped, "Stripes");
                ui.add(egui::DragValue::new(&mut c.max_rows).range(0..=10_000).prefix("max rows "));
            });
            ui.end_row();
            ui.label("Decimals");
            ui.add(egui::DragValue::new(&mut c.decimals).range(-1..=8));
            ui.end_row();
            note(ui, "The message: a JSON array of objects or arrays, an object of objects, or a flat object. Click a header to sort.");
        }
        Kind::Timeline => {
            multi_row(ui, "Fields", &mut c.columns, "role=JSON path, e.g.\ntitle=event\ntime=ts\ndetail=info\ncolor=level");
            ui.label("Events kept");
            ui.add(egui::DragValue::new(&mut c.history).range(2..=2000));
            ui.end_row();
            note(ui, "Without fields, title/event/message, time/ts, detail/description and color/level are tried. Plain text becomes the title, with the arrival time.");
        }
        Kind::Spinner => {
            rule_row(ui, c, "Busy when");
            text_row(ui, "Busy text", &mut c.label, "{value} is replaced");
            text_row(ui, "Idle text", &mut c.ok_text, "e.g. Done");
        }
        Kind::Ring => {
            range_rows(ui, c, false);
            display_rows(ui, c);
            text_row(ui, "Unit", &mut c.unit, "%");
            multi_row(ui, "Colors", &mut c.zones, "from..to=color, e.g.\n..20=red\n20..50=orange");
        }
        Kind::Divider => {
            ui.label("Look");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.font_size).range(8.0..=48.0).prefix("title size "));
                ui.checkbox(&mut c.vertical, "Vertical line");
            });
            ui.end_row();
            note(ui, "The title is drawn on the line; with no title, just the line.");
        }
        Kind::Panel => {
            ui.label("Title size");
            ui.add(egui::DragValue::new(&mut c.font_size).range(10.0..=60.0));
            ui.end_row();
            inputs::icon_row(ui, &mut c.icon);
            multi_row(ui, "Text", &mut c.text, "Markdown; {value} = the latest message");
        }
        Kind::Markdown => {
            multi_row(ui, "Text", &mut c.text, "Markdown, e.g.\n## Heading\n**bold** *italic* `code`\n- list\n{value} = the latest message\n(empty = show the message itself)");
            display_rows(ui, c);
        }
        Kind::Code => {
            multi_row(ui, "Start text", &mut c.text, "shown until a message arrives");
            text_row(ui, "Send template", &mut c.pub_template, "{value} = the editor text");
            note(ui, "A message on the state topic replaces the text unless you are editing it. JSON is colored and can be formatted.");
        }
        _ => {}
    }
}
