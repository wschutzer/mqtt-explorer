// SPDX-License-Identifier: GPL-3.0-or-later
//! Input widgets: knob, circular slider, range, stepper, checkbox,
//! joystick, date and time pickers, icon button, radio list.

use super::*;

/// All numbers in a text, e.g. "18.5,22" or {"lo":18.5,"hi":22} -> [18.5, 22].
pub(super) fn numbers_in(text: &str) -> Vec<f64> {
    text.split(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .filter_map(|t| t.trim_matches(|c| c == 'e' || c == 'E').parse::<f64>().ok())
        .collect()
}

/// "07:30", "7:30:00" or {"time":"07:30"} -> (7, 30).
pub(super) fn parse_hm(text: &str) -> Option<(u32, u32)> {
    let b = text.as_bytes();
    // The first colon with a digit on each side.
    let i = (1..b.len().saturating_sub(1)).find(|&i| b[i] == b':' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit())?;
    let hs = b[..i].iter().rev().take_while(|c| c.is_ascii_digit()).count();
    let h: u32 = text[i - hs..i].parse().ok()?;
    let m: u32 = text[i + 1..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()?;
    (h < 24 && m < 60).then_some((h, m))
}

/// Round to the step and keep inside the range.
fn snap(v: f64, lo: f64, hi: f64, step: f64) -> f64 {
    let v = if step > 0.0 { lo + ((v - lo) / step).round() * step } else { v };
    v.clamp(lo, hi)
}

/// Send with a template that has named placeholders ({lo}, {x} ...).
fn send_with(cfg: &WidgetCfg, default_tpl: &str, values: &[(&str, String)], out: &mut Vec<DashAction>) {
    let t = cfg.pub_template.trim();
    let mut payload = if t.is_empty() || t == "{value}" { default_tpl.to_string() } else { cfg.pub_template.clone() };
    for (k, v) in values {
        payload = payload.replace(&format!("{{{k}}}"), v);
    }
    send_raw(cfg, &payload, out);
}

pub(super) fn value_text(cfg: &WidgetCfg, v: f64) -> String {
    let t = cfg.present(&fmt_num(v, cfg.decimals));
    let f = cfg.format.trim();
    if cfg.unit.trim().is_empty() || !(f.is_empty() || f == "{value}") {
        t
    } else {
        format!("{t} {}", cfg.unit.trim())
    }
}

fn init_slider(cfg: &WidgetCfg, st: &mut WState) -> (f64, f64) {
    let (lo, hi) = cfg.range();
    if !st.slider_init {
        st.slider = lo;
        st.slider_init = true;
    }
    (lo, hi)
}

/// Point on a circle at `deg` degrees (0 = right, clockwise on screen).
fn polar(c: Pos2, deg: f32, r: f32) -> Pos2 {
    let a = deg.to_radians();
    c + vec2(a.cos(), a.sin()) * r
}

fn arc_points(c: Pos2, r: f32, from: f32, to: f32) -> Vec<Pos2> {
    let n = (((to - from).abs() / 4.0).ceil() as usize).max(2);
    (0..=n).map(|i| polar(c, from + (to - from) * i as f32 / n as f32, r)).collect()
}

// ---- knob ---------------------------------------------------------------

pub(super) fn knob(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, accent: Color32) {
    let (lo, hi) = init_slider(cfg, st);
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeVertical).on_hover_text("Drag up/down or use the mouse wheel");
    let text_h = 22.0;
    let r = ((rect.width().min(rect.height() - text_h)) / 2.0 * 0.82).max(12.0);
    let c = pos2(rect.center().x, rect.top() + (rect.height() - text_h) / 2.0);

    // Drag (up or right increases) and the mouse wheel.
    let span = hi - lo;
    let mut changed = false;
    if resp.dragged() {
        let d = resp.drag_delta();
        st.slider = (st.slider + (d.x - d.y) as f64 * span / (r as f64 * 5.0).max(120.0)).clamp(lo, hi);
        changed = true;
    }
    let mut wheel_send = false;
    if resp.hovered() {
        let wheel = ui.input(|i| i.raw_scroll_delta.y);
        if wheel != 0.0 {
            let step = if cfg.step > 0.0 { cfg.step } else { span / 100.0 };
            st.slider = snap(st.slider + step * wheel.signum() as f64, lo, hi, cfg.step);
            wheel_send = true;
        }
    }
    st.slider_active = resp.dragged();
    let v = snap(st.slider, lo, hi, cfg.step);
    if (changed && cfg.continuous) || resp.drag_stopped() || wheel_send {
        if resp.drag_stopped() {
            st.slider = v;
        }
        send_value(cfg, &fmt_num(v, cfg.decimals), out);
    }

    // Drawing: 270° scale, value arc, knob body with an indicator.
    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let f = ((v - lo) / span) as f32;
    let (a0, sweep) = (135.0f32, 270.0f32);
    let track_r = r * 1.0;
    p.add(Shape::line(arc_points(c, track_r, a0, a0 + sweep), Stroke::new(r * 0.07, vis.widgets.inactive.bg_fill)));
    if f > 0.0 {
        p.add(Shape::line(arc_points(c, track_r, a0, a0 + sweep * f), Stroke::new(r * 0.07, accent)));
    }
    for i in 0..=10 {
        let a = a0 + sweep * i as f32 / 10.0;
        p.circle_filled(polar(c, a, r * 1.16), (r * 0.025).max(1.2), vis.weak_text_color());
    }
    let body = r * 0.78;
    p.circle_filled(c + vec2(0.0, body * 0.06), body, Color32::from_black_alpha(90));
    p.circle_filled(c, body, Color32::from_gray(if vis.dark_mode { 58 } else { 225 }));
    rounded_vgrad(
        &p,
        Rect::from_center_size(c, vec2(body * 2.0, body * 2.0)),
        body,
        Color32::from_white_alpha(40),
        Color32::from_black_alpha(60),
    );
    p.circle_stroke(c, body, Stroke::new(1.0_f32, Color32::from_black_alpha(120)));
    let a = a0 + sweep * f;
    p.line_segment([polar(c, a, body * 0.35), polar(c, a, body * 0.85)], Stroke::new((r * 0.07).max(2.0), accent));
    if resp.hovered() || resp.dragged() {
        p.circle_stroke(c, body + 2.0, Stroke::new(1.0_f32, accent.gamma_multiply(0.6)));
    }
    p.text(pos2(rect.center().x, rect.bottom() - 2.0), Align2::CENTER_BOTTOM, value_text(cfg, v), FontId::proportional(16.0), vis.strong_text_color());
}

// ---- circular slider ----------------------------------------------------

pub(super) fn arc_slider(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, accent: Color32) {
    let (lo, hi) = init_slider(cfg, st);
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let start = cfg.arc_start as f32;
    let sweep = (cfg.arc_sweep as f32).clamp(30.0, 360.0);
    let r = (rect.width().min(rect.height()) / 2.0 * 0.82).max(14.0);
    let thick = (r * 0.17).max(5.0);
    let c = rect.center();

    // Pointer angle -> position along the arc (outside it: the nearer end).
    if let (true, Some(pos)) = (resp.dragged() || resp.clicked(), resp.interact_pointer_pos()) {
        let d = pos - c;
        let ang = d.y.atan2(d.x).to_degrees();
        let rel = (ang - start).rem_euclid(360.0);
        let t = if rel <= sweep {
            rel / sweep
        } else if rel - sweep < 360.0 - rel {
            1.0
        } else {
            0.0
        };
        st.slider = lo + (hi - lo) * t as f64;
    }
    st.slider_active = resp.dragged();
    let v = snap(st.slider, lo, hi, cfg.step);
    let send = if cfg.continuous { resp.dragged() && resp.drag_delta() != egui::Vec2::ZERO } else { false }
        || resp.drag_stopped()
        || resp.clicked();
    if send {
        st.slider = v;
        send_value(cfg, &fmt_num(v, cfg.decimals), out);
    }

    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let f = ((v - lo) / (hi - lo)) as f32;
    p.add(Shape::line(arc_points(c, r, start, start + sweep), Stroke::new(thick, vis.widgets.inactive.bg_fill)));
    if f > 0.0 {
        p.add(Shape::line(arc_points(c, r, start, start + sweep * f), Stroke::new(thick, accent)));
    }
    let h = polar(c, start + sweep * f, r);
    p.circle_filled(h, thick * 0.75, Color32::WHITE);
    p.circle_stroke(h, thick * 0.75, Stroke::new(2.0_f32, accent));
    p.text(c, Align2::CENTER_CENTER, value_text(cfg, v), FontId::proportional((r * 0.36).clamp(12.0, 30.0)), vis.strong_text_color());
}

// ---- range --------------------------------------------------------------

pub(super) fn range(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, accent: Color32) {
    let (lo, hi) = cfg.range();
    if !st.range_init {
        st.range = (lo + (hi - lo) * 0.25, lo + (hi - lo) * 0.75);
        st.range_init = true;
    }
    let size = ui.available_size();
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let text_size = (rect.height() * 0.3).clamp(13.0, 20.0);
    let track_y = (rect.top() + text_size + 8.0 + (rect.height() - text_size - 8.0) / 2.0).min(rect.bottom() - 12.0);
    let x0 = rect.left() + 12.0;
    let x1 = rect.right() - 12.0;
    let x_of = |v: f64| x0 + (x1 - x0) * ((v - lo) / (hi - lo)) as f32;
    let v_of = |x: f32| lo + (hi - lo) * ((x - x0) / (x1 - x0)).clamp(0.0, 1.0) as f64;

    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.drag_started() || (resp.clicked() && st.range_drag.is_none()) {
            let (a, b) = (x_of(st.range.0), x_of(st.range.1));
            st.range_drag = Some(if (pos.x - a).abs() <= (pos.x - b).abs() { 0 } else { 1 });
        }
        if let Some(h) = st.range_drag {
            let v = snap(v_of(pos.x), lo, hi, cfg.step);
            if h == 0 {
                st.range.0 = v.min(st.range.1);
            } else {
                st.range.1 = v.max(st.range.0);
            }
        }
    }
    let done = resp.drag_stopped() || resp.clicked();
    let live = cfg.continuous && resp.dragged() && resp.drag_delta() != egui::Vec2::ZERO;
    if done || live {
        let d = cfg.decimals;
        send_with(cfg, "{lo},{hi}", &[("lo", fmt_num(st.range.0, d)), ("hi", fmt_num(st.range.1, d))], out);
    }
    if done {
        st.range_drag = None;
    }

    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    let text = format!("{} \u{2013} {}", value_text(cfg, st.range.0), value_text(cfg, st.range.1));
    p.text(pos2(rect.center().x, rect.top()), Align2::CENTER_TOP, text, FontId::proportional(text_size), vis.strong_text_color());
    let th = 6.0;
    p.rect_filled(Rect::from_min_max(pos2(x0, track_y - th / 2.0), pos2(x1, track_y + th / 2.0)), CornerRadius::same(3), vis.widgets.inactive.bg_fill);
    let (a, b) = (x_of(st.range.0), x_of(st.range.1));
    p.rect_filled(Rect::from_min_max(pos2(a, track_y - th / 2.0), pos2(b, track_y + th / 2.0)), CornerRadius::same(3), accent);
    for (i, x) in [a, b].into_iter().enumerate() {
        let active = st.range_drag == Some(i as u8);
        p.circle_filled(pos2(x, track_y), if active { 10.0 } else { 9.0 }, Color32::WHITE);
        p.circle_stroke(pos2(x, track_y), 9.0, Stroke::new(2.0_f32, accent));
    }
    let small = FontId::proportional(10.0);
    p.text(pos2(x0, track_y + 12.0), Align2::LEFT_TOP, fmt_num(lo, -1), small.clone(), vis.weak_text_color());
    p.text(pos2(x1, track_y + 12.0), Align2::RIGHT_TOP, fmt_num(hi, -1), small, vis.weak_text_color());
}

// ---- stepper ------------------------------------------------------------

pub(super) fn stepper(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, accent: Color32) {
    let (lo, hi) = init_slider(cfg, st);
    let step = if cfg.step > 0.0 { cfg.step } else { 1.0 };
    let bh = ui.available_height().clamp(26.0, 48.0);
    center_v(ui, bh);
    let mut new = None;
    ui.horizontal(|ui| {
        let bw = bh * 1.1;
        let text_w = (ui.available_width() - 2.0 * bw - 16.0).max(30.0);
        let btn = |sym: &str| {
            egui::Button::new(RichText::new(sym).size(bh * 0.55).color(Color32::WHITE))
                .fill(accent)
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(bw, bh))
        };
        if ui.add_enabled(st.slider > lo, btn("\u{2212}")).clicked() {
            new = Some(st.slider - step);
        }
        let (r, _) = ui.allocate_exact_size(vec2(text_w, bh), Sense::hover());
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            value_text(cfg, st.slider),
            FontId::proportional((bh * 0.5).clamp(13.0, 24.0)),
            ui.visuals().strong_text_color(),
        );
        if ui.add_enabled(st.slider < hi, btn("+")).clicked() {
            new = Some(st.slider + step);
        }
    });
    if let Some(v) = new {
        st.slider = snap(v, lo, hi, cfg.step);
        send_value(cfg, &fmt_num(st.slider, cfg.decimals), out);
    }
}

// ---- checkbox -----------------------------------------------------------

pub(super) fn checkbox(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, accent: Color32) {
    let on = st.switch_on.unwrap_or(false);
    let caption = if cfg.label.is_empty() { "Enabled" } else { cfg.label.as_str() };
    let font = FontId::proportional(16.0);
    let galley = ui.painter().layout_no_wrap(caption.to_string(), font, ui.visuals().text_color());
    let box_s = 22.0;
    let w = box_s + 10.0 + galley.size().x;
    center_v(ui, box_s + 4.0);
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), box_s + 4.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let x = row.center().x - w / 2.0;
    let b = Rect::from_min_size(pos2(x.max(row.left()), row.center().y - box_s / 2.0), vec2(box_s, box_s));
    let p = ui.painter();
    let vis = ui.visuals();
    if on {
        p.rect_filled(b, CornerRadius::same(4), accent);
        let pts = vec![b.left_top() + vec2(5.0, 11.5), b.left_top() + vec2(9.5, 16.0), b.left_top() + vec2(17.0, 6.5)];
        p.add(Shape::line(pts, Stroke::new(2.6_f32, Color32::WHITE)));
    } else {
        p.rect_filled(b, CornerRadius::same(4), vis.extreme_bg_color);
        p.rect_stroke(b, CornerRadius::same(4), Stroke::new(1.5_f32, vis.widgets.inactive.fg_stroke.color), StrokeKind::Inside);
    }
    if st.switch_on.is_none() {
        p.rect_stroke(b.expand(2.0), CornerRadius::same(5), Stroke::new(1.0_f32, vis.weak_text_color()), StrokeKind::Outside);
    }
    p.galley(pos2(b.right() + 10.0, row.center().y - galley.size().y / 2.0), galley, vis.text_color());
    if resp.clicked() {
        let new = !on;
        st.switch_on = Some(new);
        send_raw(cfg, &cfg.switch_payload(new), out);
    }
}

// ---- joystick -----------------------------------------------------------

pub(super) fn joystick(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, accent: Color32, now: f64) {
    let avail = ui.available_size();
    let (rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
    let side = (rect.width().min(rect.height() - 18.0)).max(40.0);
    let c = pos2(rect.center().x, rect.top() + side / 2.0);
    let base_r = side / 2.0 * 0.95;
    let knob_r = base_r * 0.3;
    let travel = base_r - knob_r;
    let (ax, ay) = match cfg.axes.as_str() {
        "x" => (true, false),
        "y" => (false, true),
        _ => (true, true),
    };

    if let (true, Some(pos)) = (resp.dragged() || resp.drag_started(), resp.interact_pointer_pos()) {
        let mut d = (pos - c) / travel;
        if !ax {
            d.x = 0.0;
        }
        if !ay {
            d.y = 0.0;
        }
        if d.length() > 1.0 {
            d = d.normalized();
        }
        st.joy = (d.x, -d.y);
    }
    if resp.drag_stopped() {
        st.joy = (0.0, 0.0);
    }
    // Send changes, at most every interval while held; the release at once.
    let dec = cfg.decimals.clamp(0, 4);
    let q = |v: f32| (v as f64 * 10f64.powi(dec)).round() / 10f64.powi(dec);
    let cur = (q(st.joy.0) as f32, q(st.joy.1) as f32);
    let interval = cfg.interval_ms.clamp(20, 10_000) as f64 / 1000.0;
    // Nothing goes out until the stick is first moved.
    if st.joy_sent.is_none() && !resp.dragged() {
        st.joy_sent = Some(cur);
    }
    if st.joy_sent != Some(cur) {
        if resp.drag_stopped() || now - st.joy_last >= interval {
            send_with(cfg, r#"{"x":{x},"y":{y}}"#, &[("x", fmt_num(cur.0 as f64, dec)), ("y", fmt_num(cur.1 as f64, dec))], out);
            st.joy_sent = Some(cur);
            st.joy_last = now;
        } else {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(interval - (now - st.joy_last)));
        }
    }

    let p = ui.painter_at(rect);
    let vis = ui.visuals();
    p.circle_filled(c, base_r, vis.extreme_bg_color);
    p.circle_stroke(c, base_r, Stroke::new(2.0_f32, vis.widgets.inactive.bg_fill));
    let guide = Stroke::new(1.0_f32, vis.weak_text_color().gamma_multiply(0.5));
    if ax {
        p.line_segment([c - vec2(travel, 0.0), c + vec2(travel, 0.0)], guide);
    }
    if ay {
        p.line_segment([c - vec2(0.0, travel), c + vec2(0.0, travel)], guide);
    }
    let k = c + vec2(st.joy.0, -st.joy.1) * travel;
    p.circle_filled(k + vec2(0.0, 2.0), knob_r, Color32::from_black_alpha(80));
    p.circle_filled(k, knob_r, accent);
    rounded_vgrad(&p, Rect::from_center_size(k, vec2(knob_r * 2.0, knob_r * 2.0)), knob_r, Color32::from_white_alpha(60), Color32::from_black_alpha(40));
    let label = match (ax, ay) {
        (true, true) => format!("x {}   y {}", fmt_num(cur.0 as f64, dec), fmt_num(cur.1 as f64, dec)),
        (true, false) => format!("x {}", fmt_num(cur.0 as f64, dec)),
        _ => format!("y {}", fmt_num(cur.1 as f64, dec)),
    };
    p.text(pos2(rect.center().x, rect.bottom()), Align2::CENTER_BOTTOM, label, FontId::monospace(11.0), vis.weak_text_color());
}

// ---- date and time ------------------------------------------------------

pub(super) fn date(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>) {
    let today = chrono::Local::now().date_naive();
    let mut d = st.date.unwrap_or(today);
    let id = format!("date-{}", cfg.id);
    center_v(ui, 30.0);
    let mut changed = false;
    ui.vertical_centered(|ui| {
        let mut b = egui_extras::DatePickerButton::new(&mut d).id_salt(&id).calendar_week(false).format("%Y-%m-%d");
        if cfg.year_min > 0 && cfg.year_max >= cfg.year_min {
            b = b.start_end_years(cfg.year_min..=cfg.year_max);
        }
        changed = ui.add(b).changed();
        if st.date.is_none() {
            ui.label(RichText::new("not set yet").size(11.0).weak());
        }
    });
    if changed {
        st.date = Some(d);
        send_value(cfg, &d.format("%Y-%m-%d").to_string(), out);
    }
}

pub(super) fn time(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>) {
    let (mut h, mut m) = st.time.unwrap_or((7, 0));
    let step = cfg.minute_step.clamp(1, 30);
    center_v(ui, 30.0);
    let mut changed = false;
    ui.horizontal(|ui| {
        let w = 120.0;
        ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
        let font = 18.0;
        egui::ComboBox::from_id_salt(("time-h", cfg.id)).width(48.0).selected_text(RichText::new(format!("{h:02}")).size(font)).show_ui(ui, |ui| {
            for v in 0..24 {
                changed |= ui.selectable_value(&mut h, v, format!("{v:02}")).changed();
            }
        });
        ui.label(RichText::new(":").size(font));
        egui::ComboBox::from_id_salt(("time-m", cfg.id)).width(48.0).selected_text(RichText::new(format!("{m:02}")).size(font)).show_ui(ui, |ui| {
            for v in (0..60).step_by(step as usize) {
                changed |= ui.selectable_value(&mut m, v, format!("{v:02}")).changed();
            }
        });
    });
    if st.time.is_none() {
        ui.vertical_centered(|ui| ui.label(RichText::new("not set yet").size(11.0).weak()));
    }
    if changed {
        st.time = Some((h, m));
        send_value(cfg, &format!("{h:02}:{m:02}"), out);
    }
}

// ---- icon button and radio list -----------------------------------------

/// Symbols offered in the editor (all present in the built-in fonts).
pub(super) const ICONS: &[&str] = &[
    "\u{23fb}", "\u{2600}", "\u{1f319}", "\u{1f4a1}", "\u{1f512}", "\u{1f513}", "\u{1f514}", "\u{2699}", "\u{1f3e0}", "\u{1f525}",
    "\u{2744}", "\u{1f4a7}", "\u{25b6}", "\u{23f8}", "\u{23f9}", "\u{27f3}", "\u{2b06}", "\u{2b07}", "\u{2b05}", "\u{27a1}",
    "\u{2714}", "\u{2716}", "\u{26a0}", "\u{1f4f7}", "\u{1f50c}", "\u{1f50b}", "\u{1f4f6}", "\u{1f3b5}", "\u{1f50a}", "\u{1f507}",
    "\u{2b50}", "\u{2764}",
];

/// Paint an icon centred at `c`, `size` px tall. The power symbol is not in
/// the built-in fonts, so it is drawn.
pub(super) fn paint_icon(p: &Painter, c: Pos2, size: f32, icon: &str, color: Color32) {
    if icon == "\u{23fb}" {
        let r = size * 0.36;
        let w = (size * 0.09).max(1.5);
        p.add(Shape::line(arc_points(c, r, -50.0, 230.0), Stroke::new(w, color)));
        p.line_segment([c - vec2(0.0, r * 1.25), c - vec2(0.0, r * 0.15)], Stroke::new(w, color));
    } else {
        p.text(c, Align2::CENTER_CENTER, icon, FontId::proportional(size), color);
    }
}

pub(super) fn icon_button(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, accent: Color32) {
    let caption_h = if cfg.label.is_empty() { 0.0 } else { 20.0 };
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = ((rect.width().min(rect.height() - caption_h)) / 2.0 * 0.85).clamp(12.0, 90.0);
    let c = pos2(rect.center().x, rect.top() + (rect.height() - caption_h) / 2.0);
    let down = resp.is_pointer_button_down_on();
    button_press(ui, &resp, cfg, st, out, ui.input(|i| i.time));
    let p = ui.painter_at(rect);
    let fill = if down { accent.gamma_multiply(0.6) } else if resp.hovered() { accent.gamma_multiply(1.15) } else { accent };
    p.circle_filled(c + vec2(0.0, 2.0), r, Color32::from_black_alpha(70));
    p.circle_filled(c, r, fill);
    paint_icon(&p, c, r * 0.95, cfg.icon.trim(), Color32::WHITE);
    if !cfg.label.is_empty() {
        p.text(pos2(rect.center().x, rect.bottom()), Align2::CENTER_BOTTOM, &cfg.label, FontId::proportional(14.0), ui.visuals().text_color());
    }
}

/// A push button click: open a dashboard, or send the payload.
fn click(cfg: &WidgetCfg, out: &mut Vec<DashAction>) {
    if cfg.open_dashboard.trim().is_empty() {
        send_raw(cfg, &cfg.on_payload, out);
    } else {
        out.push(DashAction::Open { name: cfg.open_dashboard.trim().to_string(), params: parse_pairs(&cfg.open_params), panel: cfg.open_panel });
    }
}

/// Push button presses: momentary, click, and long press.
pub(super) fn button_press(ui: &egui::Ui, resp: &egui::Response, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, now: f64) {
    let down = resp.is_pointer_button_down_on();
    if cfg.momentary {
        if down != st.pressed {
            st.pressed = down;
            send_raw(cfg, if down { &cfg.on_payload } else { &cfg.off_payload }, out);
        }
        return;
    }
    if !cfg.has_long_press() {
        if resp.clicked() {
            click(cfg, out);
        }
        return;
    }
    let hold = cfg.long_ms.max(200) as f64 / 1000.0;
    if down {
        let t0 = *st.press_t0.get_or_insert(now);
        let f = ((now - t0) / hold).min(1.0) as f32;
        if !st.long_fired && f >= 1.0 {
            st.long_fired = true;
            send_publish(cfg, &cfg.long_payload, true, out);
        } else if !st.long_fired {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        // How far the hold has got: a bar along the bottom.
        let r = resp.rect;
        let bar = Rect::from_min_size(pos2(r.left() + 6.0, r.bottom() - 5.0), vec2((r.width() - 12.0) * f, 3.0));
        ui.painter().rect_filled(bar, CornerRadius::same(1), Color32::WHITE.gamma_multiply(0.8));
    } else if st.press_t0.take().is_some() {
        if !std::mem::take(&mut st.long_fired) && (resp.clicked() || resp.hovered()) {
            click(cfg, out);
        }
    }
}

pub(super) fn radio_list(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>) {
    let opts = parse_pairs(&cfg.options);
    let cur = st.value.as_deref().map(str::trim);
    let mut picked = None;
    let mut items = |ui: &mut egui::Ui| {
        for (label, payload) in &opts {
            if ui.radio(Some(payload.as_str()) == cur, RichText::new(label).size(15.0)).clicked() {
                picked = Some(payload.clone());
            }
        }
    };
    if cfg.vertical {
        egui::ScrollArea::vertical().id_salt(("radio", cfg.id)).auto_shrink([false; 2]).show(ui, |ui| items(ui));
    } else {
        center_v(ui, 24.0);
        ui.horizontal_wrapped(|ui| items(ui));
    }
    if let Some(p) = picked {
        send_raw(cfg, &p, out);
        st.value = Some(p);
    }
}

// ---- editor -------------------------------------------------------------

pub(super) fn icon_row(ui: &mut egui::Ui, icon: &mut String) {
    ui.label("Icon");
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(icon).desired_width(60.0).hint_text("none"));
            if !icon.is_empty() && ui.small_button("None").clicked() {
                icon.clear();
            }
            ui.label(RichText::new("With an icon the button is round; the caption goes below it.").size(11.0).weak());
        });
        ui.horizontal_wrapped(|ui| {
            for sym in ICONS {
                let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                let selected = icon.trim() == *sym;
                let vis = ui.visuals();
                if selected {
                    ui.painter().rect_filled(r, CornerRadius::same(4), vis.selection.bg_fill);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(4), vis.widgets.hovered.bg_fill);
                }
                paint_icon(ui.painter(), r.center(), 18.0, sym, vis.text_color());
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *icon = sym.to_string();
                }
            }
        });
    });
    ui.end_row();
}

pub(super) fn editor_rows(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    match c.kind {
        Kind::Knob | Kind::ArcSlider | Kind::Stepper => {
            range_rows(ui, c, true);
            display_rows(ui, c);
            text_row(ui, "Unit", &mut c.unit, "shown after the value, e.g. %, \u{b0}C");
            if c.kind == Kind::ArcSlider {
                ui.label("Arc");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut c.arc_start).range(0.0..=359.0).suffix("\u{b0}").prefix("starts at "));
                    ui.add(egui::DragValue::new(&mut c.arc_sweep).range(30.0..=360.0).suffix("\u{b0}").prefix("runs "));
                    ui.label(RichText::new("0\u{b0} = right, clockwise").weak());
                });
                ui.end_row();
            }
            if c.kind != Kind::Stepper {
                ui.label("Sending");
                ui.checkbox(&mut c.continuous, "Send while turning (otherwise on release)");
                ui.end_row();
            }
            text_row(ui, "Send template", &mut c.pub_template, "{value} or e.g. {\"level\":{value}}");
        }
        Kind::Range => {
            range_rows(ui, c, true);
            display_rows(ui, c);
            text_row(ui, "Unit", &mut c.unit, "shown after the values");
            ui.label("Sending");
            ui.checkbox(&mut c.continuous, "Send while dragging (otherwise on release)");
            ui.end_row();
            text_row(ui, "Send template", &mut c.pub_template, "{lo},{hi} or e.g. {\"min\":{lo},\"max\":{hi}}");
            ui.label("");
            ui.label(RichText::new("Received values: the first two numbers of the message.").size(11.0).weak());
            ui.end_row();
        }
        Kind::Checkbox => {
            text_row(ui, "Caption", &mut c.label, "text next to the box");
            text_row(ui, "State \u{201c}on\u{201d}", &mut c.on_payload, "ON  (received value meaning ticked)");
            text_row(ui, "State \u{201c}off\u{201d}", &mut c.off_payload, "OFF");
            multi_row(ui, "Send when ticked", &mut c.send_on, "empty = the state value");
            multi_row(ui, "Send when cleared", &mut c.send_off, "empty = the state value");
        }
        Kind::Joystick => {
            ui.label("Axes");
            ui.horizontal(|ui| {
                for (k, n) in [("xy", "x and y"), ("x", "x only"), ("y", "y only")] {
                    if ui.selectable_label(c.axes == k, n).clicked() {
                        c.axes = k.into();
                    }
                }
            });
            ui.end_row();
            ui.label("Sending");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.interval_ms).range(20..=10_000).prefix("at most every ").suffix(" ms"));
                ui.add(egui::DragValue::new(&mut c.decimals).range(0..=4).prefix("decimals "));
            });
            ui.end_row();
            text_row(ui, "Send template", &mut c.pub_template, "{\"x\":{x},\"y\":{y}}");
            ui.label("");
            ui.label(RichText::new("x and y run from -1 to 1 (right and up are positive); releasing sends 0, 0.").size(11.0).weak());
            ui.end_row();
        }
        Kind::Date => {
            ui.label("Years offered");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.year_min).range(0..=3000).prefix("from "));
                ui.add(egui::DragValue::new(&mut c.year_max).range(0..=3000).prefix("to "));
                ui.label(RichText::new("0 = default").weak());
            });
            ui.end_row();
            text_row(ui, "Send template", &mut c.pub_template, "{value} (yyyy-mm-dd)");
        }
        Kind::Time => {
            ui.label("Minutes");
            ui.add(egui::DragValue::new(&mut c.minute_step).range(1..=30).prefix("step "));
            ui.end_row();
            text_row(ui, "Send template", &mut c.pub_template, "{value} (HH:MM)");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing() {
        assert_eq!(numbers_in("18.5,22"), vec![18.5, 22.0]);
        assert_eq!(numbers_in(r#"{"lo":-3,"hi":4.5e1}"#), vec![-3.0, 45.0]);
        assert_eq!(parse_hm("07:30"), Some((7, 30)));
        assert_eq!(parse_hm(r#"{"time":"23:05:00"}"#), Some((23, 5)));
        assert_eq!(parse_hm("25:00"), None);
        assert_eq!(snap(7.3, 0.0, 10.0, 0.5), 7.5);
        assert_eq!(snap(12.0, 0.0, 10.0, 1.0), 10.0);
    }
}
