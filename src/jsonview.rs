// SPDX-License-Identifier: GPL-3.0-or-later
//! A JSON record viewer: a tree of the fields (or the formatted text), with
//! copying of the whole record, one value, or a field's path in the form
//! the rest of the program uses ("sensor.values[0]").

use egui::{Color32, RichText};
use serde_json::Value;

/// Arrays and objects show at most this many members.
const MAX_MEMBERS: usize = 500;

/// A message, parsed once: keep it while the message is shown.
pub struct JsonDoc {
    pub value: Option<Value>,
    pretty: String,
}

impl JsonDoc {
    pub fn new(text: String) -> Self {
        let t = text.trim();
        let value = if t.starts_with('{') || t.starts_with('[') { serde_json::from_str::<Value>(t).ok() } else { None };
        let pretty = value.as_ref().and_then(|v| serde_json::to_string_pretty(v).ok()).unwrap_or(text);
        JsonDoc { value, pretty }
    }

    /// The text, formatted when it is JSON.
    pub fn pretty(&self) -> &str {
        &self.pretty
    }
}

#[derive(Clone, Default)]
struct ViewState {
    text_mode: bool,
    /// Bumped by "Expand all"/"Collapse all", so the branches start afresh.
    gen: u64,
    open_all: Option<bool>,
    /// The field clicked last: its path.
    selected: Option<String>,
}

/// A copy request: what to put on the clipboard and what to say about it.
pub type Copied = Option<String>;

/// Show `doc`. Returns a note when something was copied ("Value copied").
#[cfg(test)]
pub fn show(ui: &mut egui::Ui, id_salt: impl std::hash::Hash, doc: &JsonDoc) -> Copied {
    show_with(ui, id_salt, doc, |_, _| {})
}

/// Like [`show`], with more buttons for the selected field: `extra(ui, path)`.
pub fn show_with(ui: &mut egui::Ui, id_salt: impl std::hash::Hash, doc: &JsonDoc, mut extra: impl FnMut(&mut egui::Ui, &str)) -> Copied {
    let id = ui.make_persistent_id(("jsonview", id_salt));
    let mut st: ViewState = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let mut note = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("Copy all").on_hover_text("The whole record, formatted").clicked() {
            ui.ctx().copy_text(doc.pretty().to_string());
            note = Some("Record copied".to_string());
        }
        if let Some(v) = &doc.value {
            if ui.button("Copy compact").on_hover_text("The whole record on one line").clicked() {
                ui.ctx().copy_text(v.to_string());
                note = Some("Record copied (one line)".to_string());
            }
            ui.separator();
            ui.selectable_value(&mut st.text_mode, false, "Tree");
            ui.selectable_value(&mut st.text_mode, true, "Text");
            if !st.text_mode {
                if ui.button("Expand all").clicked() {
                    st.gen += 1;
                    st.open_all = Some(true);
                }
                if ui.button("Collapse all").clicked() {
                    st.gen += 1;
                    st.open_all = Some(false);
                }
            }
        }
    });
    let frame = egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(6.0).corner_radius(4.0);
    match doc.value.as_ref().filter(|_| !st.text_mode) {
        None => {
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(&doc.pretty).monospace()).wrap().selectable(true));
            });
        }
        Some(v) => {
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut cx = Cx { id, st: &mut st, note: &mut note, extra: &mut extra };
                cx.node(ui, None, "", v, 0);
            });
        }
    }
    // Expand/Collapse all act once.
    st.open_all = None;
    #[cfg(test)]
    tests::SELECTED.with(|s| *s.borrow_mut() = st.selected.clone());
    ui.data_mut(|d| d.insert_temp(id, st));
    note
}

struct Cx<'a> {
    id: egui::Id,
    st: &'a mut ViewState,
    note: &'a mut Option<String>,
    extra: &'a mut dyn FnMut(&mut egui::Ui, &str),
}

impl Cx<'_> {
    fn node(&mut self, ui: &mut egui::Ui, key: Option<&str>, path: &str, v: &Value, depth: usize) {
        match v {
            Value::Object(m) if !m.is_empty() => {
                let head = format!("{}{{{}}}", key.map(|k| format!("{k}  ")).unwrap_or_default(), plural(m.len(), "field"));
                self.branch(ui, path, head, depth, v, |cx, ui| {
                    for (k, child) in m.iter().take(MAX_MEMBERS) {
                        let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                        cx.node(ui, Some(k), &p, child, depth + 1);
                    }
                    more(ui, m.len());
                });
            }
            Value::Array(a) if !a.is_empty() => {
                let head = format!("{}[{}]", key.map(|k| format!("{k}  ")).unwrap_or_default(), plural(a.len(), "item"));
                self.branch(ui, path, head, depth, v, |cx, ui| {
                    for (i, child) in a.iter().enumerate().take(MAX_MEMBERS) {
                        let p = format!("{path}[{i}]");
                        cx.node(ui, Some(&format!("[{i}]")), &p, child, depth + 1);
                    }
                    more(ui, a.len());
                });
            }
            leaf => self.leaf(ui, key, path, leaf),
        }
    }

    fn branch(&mut self, ui: &mut egui::Ui, path: &str, head: String, depth: usize, v: &Value, body: impl FnOnce(&mut Self, &mut egui::Ui)) {
        let id = self.id.with(("node", path, self.st.gen));
        let open = self.st.open_all.unwrap_or(depth < 2);
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
        if let Some(o) = self.st.open_all {
            state.set_open(o);
        }
        let selected = self.st.selected.as_deref() == Some(path);
        let header = state.show_header(ui, |ui| {
            let r = ui.add(egui::Label::new(RichText::new(head).monospace().strong().color(if selected { ui.visuals().selection.stroke.color } else { ui.visuals().strong_text_color() })).sense(egui::Sense::click()));
            self.row_menu(&r, path, v);
        });
        // The selected branch's buttons go right under its heading.
        let sel = self.st.selected.as_deref() == Some(path);
        let (_, _, opened) = header.body(|ui| {
            if sel {
                self.actions(ui, path, v);
            }
            body(self, ui)
        });
        if sel && opened.is_none() {
            self.actions(ui, path, v);
        }
    }

    /// One widget for the whole line, drawn here: a click anywhere on its
    /// text selects it (separate labels would take the click for text
    /// selection, leaving only the gaps clickable).
    fn leaf(&mut self, ui: &mut egui::Ui, key: Option<&str>, path: &str, v: &Value) {
        use egui::text::{LayoutJob, TextFormat};
        let selected = self.st.selected.as_deref() == Some(path);
        let vis = ui.visuals().clone();
        let mono = egui::TextStyle::Monospace.resolve(ui.style());
        // Line up with the branches' text (after their arrow).
        let indent = ui.spacing().indent;
        let width = ui.available_width().max(indent + 40.0);
        let mut job = LayoutJob::default();
        job.wrap.max_width = width - indent;
        if let Some(k) = key {
            let kc = if selected { vis.selection.stroke.color } else { vis.text_color() };
            job.append(k, 0.0, TextFormat::simple(mono.clone(), kc));
            job.append(": ", 0.0, TextFormat::simple(mono.clone(), vis.weak_text_color()));
        }
        job.append(&leaf_text(v), 0.0, TextFormat::simple(mono, leaf_color(ui, v)));
        let galley = ui.fonts(|f| f.layout_job(job));
        let (rect, r) = ui.allocate_exact_size(egui::vec2(width, galley.size().y), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            if selected {
                ui.painter().rect_filled(rect, 2.0, vis.selection.bg_fill.gamma_multiply(0.35));
            } else if r.hovered() {
                ui.painter().rect_filled(rect, 2.0, vis.widgets.hovered.weak_bg_fill);
            }
            ui.painter().galley(rect.min + egui::vec2(indent, 0.0), galley, vis.text_color());
        }
        #[cfg(test)]
        tests::RECTS.with(|r| r.borrow_mut().push((path.to_string(), rect.min.x + indent, rect.center().y)));
        self.row_menu(&r, path, v);
        if self.st.selected.as_deref() == Some(path) {
            self.actions(ui, path, v);
        }
    }

    /// The selected field's buttons, right under it: copy its path or value,
    /// and what the caller adds (record it, plot it, an alert …).
    fn actions(&mut self, ui: &mut egui::Ui, path: &str, v: &Value) {
        let frame = egui::Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(egui::Margin::symmetric(6, 3)).corner_radius(3.0);
        #[cfg(test)]
        tests::RECTS.with(|r| r.borrow_mut().push((format!("buttons:{path}"), 0.0, ui.cursor().top())));
        ui.horizontal(|ui| {
            ui.add_space(ui.spacing().indent);
            frame.show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    if path.is_empty() {
                        ui.label(RichText::new("the whole record").weak().small());
                    } else {
                        ui.label(RichText::new(path).monospace().small().weak());
                        if ui.small_button("Copy path").on_hover_text("For a widget's or rule's \u{201c}JSON field\u{201d}").clicked() {
                            ui.ctx().copy_text(path.to_string());
                            *self.note = Some(format!("Path {path} copied"));
                        }
                    }
                    if ui.small_button("Copy value").clicked() {
                        ui.ctx().copy_text(value_text(v));
                        *self.note = Some("Value copied".to_string());
                    }
                    if !path.is_empty() {
                        (self.extra)(ui, path);
                    }
                });
            });
        });
    }

    /// Click: select the field. Right-click: copy menu.
    fn row_menu(&mut self, r: &egui::Response, path: &str, v: &Value) {
        if r.clicked() {
            // A second click closes its buttons.
            self.st.selected = if self.st.selected.as_deref() == Some(path) { None } else { Some(path.to_string()) };
        }
        let r = r.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
        r.context_menu(|ui| {
            if ui.button("Copy value").clicked() {
                ui.ctx().copy_text(value_text(v));
                *self.note = Some("Value copied".to_string());
                ui.close();
            }
            if v.is_object() || v.is_array() {
                if ui.button("Copy value, formatted").clicked() {
                    ui.ctx().copy_text(serde_json::to_string_pretty(v).unwrap_or_default());
                    *self.note = Some("Value copied".to_string());
                    ui.close();
                }
            }
            if !path.is_empty() && ui.button("Copy path").on_hover_text(path).clicked() {
                ui.ctx().copy_text(path.to_string());
                *self.note = Some(format!("Path {path} copied"));
                ui.close();
            }
        });
    }
}

fn more(ui: &mut egui::Ui, n: usize) {
    if n > MAX_MEMBERS {
        ui.label(RichText::new(format!("\u{2026} and {} more (see Text)", n - MAX_MEMBERS)).weak());
    }
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// A value as copied: strings without quotes, the rest as JSON.
pub fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn leaf_text(v: &Value) -> String {
    match v {
        Value::Object(_) => "{}".into(),
        Value::Array(_) => "[]".into(),
        other => other.to_string(),
    }
}

fn leaf_color(ui: &egui::Ui, v: &Value) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match v {
        Value::String(_) => if dark { Color32::from_rgb(0x9c, 0xd6, 0x8a) } else { Color32::from_rgb(0x2e, 0x7d, 0x32) },
        Value::Number(_) => if dark { Color32::from_rgb(0x8a, 0xbe, 0xf5) } else { Color32::from_rgb(0x15, 0x65, 0xc0) },
        Value::Bool(_) => if dark { Color32::from_rgb(0xf0, 0xb3, 0x6a) } else { Color32::from_rgb(0xb2, 0x5b, 0x00) },
        _ => ui.visuals().weak_text_color(),
    }
}

/// Follow a path made by this viewer ("a.b[2].c").
pub fn lookup<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = root;
    if path.is_empty() {
        return Some(cur);
    }
    let mut rest = path;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            let end = r.find(']')?;
            cur = cur.get(r[..end].parse::<usize>().ok()?)?;
            rest = &r[end + 1..];
        } else {
            let r = rest.strip_prefix('.').unwrap_or(rest);
            let end = r.find(['.', '[']).unwrap_or(r.len());
            cur = cur.get(&r[..end])?;
            rest = &r[end..];
        }
    }
    Some(cur)
}

/// Paths of the values in a record that aren't objects or arrays, in the
/// form used for JSON fields ("a.b[0]"), at most `max` of them.
pub fn leaf_paths(v: &Value, max: usize) -> Vec<String> {
    fn walk(v: &Value, path: String, out: &mut Vec<String>, max: usize) {
        if out.len() >= max {
            return;
        }
        match v {
            Value::Object(m) if !m.is_empty() => {
                for (k, c) in m {
                    walk(c, if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, out, max);
                }
            }
            Value::Array(a) if !a.is_empty() => {
                for (i, c) in a.iter().enumerate().take(20) {
                    walk(c, format!("{path}[{i}]"), out, max);
                }
            }
            _ if !path.is_empty() => out.push(path),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(v, String::new(), &mut out, max);
    out
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    thread_local! {
        /// Where each leaf was drawn: (path, x of its text, middle y).
        pub(super) static RECTS: RefCell<Vec<(String, f32, f32)>> = const { RefCell::new(Vec::new()) };
        pub(super) static SELECTED: RefCell<Option<String>> = const { RefCell::new(None) };
    }
    use super::*;

    #[test]
    fn paths_match_json_extract() {
        let text = r#"{"a": {"list": [1, {"x": "hi"}]}, "b": true}"#;
        let v: Value = serde_json::from_str(text).unwrap();
        for p in ["a.list[1].x", "a.list[0]", "b", "a"] {
            assert_eq!(lookup(&v, p).map(value_text), crate::util::json_extract(text, p), "{p}");
        }
        assert!(lookup(&v, "a.nope").is_none());
        assert_eq!(leaf_paths(&v, 10), ["a.list[0]", "a.list[1].x", "b"]);
        let d = JsonDoc::new("not json".into());
        assert!(d.value.is_none() && d.pretty() == "not json");
        assert!(JsonDoc::new(text.into()).pretty().contains("\n"));
    }

    #[test]
    fn click_on_the_text_selects() {
        let doc = JsonDoc::new(r#"{"a": {"n": 5, "list": [1, {"x": "hi"}]}, "b": "some text", "c": 2}"#.into());
        let ctx = egui::Context::default();
        let frame = |events: Vec<egui::Event>| {
            RECTS.with(|r| r.borrow_mut().clear());
            let input = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(ui, "t", &doc);
                });
            });
        };
        frame(vec![]);
        frame(vec![]);
        for target in ["b", "c", "a.n"] {
            let (_, x, y) = RECTS.with(|r| r.borrow().iter().find(|(p, ..)| p == target).cloned()).expect(target);
            // On the text itself: a few characters in.
            let pos = egui::pos2(x + 12.0, y);
            frame(vec![egui::Event::PointerMoved(pos)]);
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(vec![button(true)]);
            frame(vec![button(false)]);
            frame(vec![]);
            assert_eq!(SELECTED.with(|s| s.borrow().clone()).as_deref(), Some(target));
        }
    }

    /// As in the History tab: a chart, the viewer in a bottom panel, and
    /// a clickable table filling the rest.
    #[test]
    fn click_in_history_layout() {
        let doc = JsonDoc::new(r#"{"a": {"n": 5}, "b": "some text", "c": 2}"#.into());
        let ctx = egui::Context::default();
        let table_clicks = std::cell::Cell::new(0);
        let frame = |events: Vec<egui::Event>| {
            RECTS.with(|r| r.borrow_mut().clear());
            let input = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 200.0), egui::Sense::hover());
                    egui::TopBottomPanel::bottom("rec").resizable(true).default_height(220.0).height_range(80.0..=ui.available_height().max(100.0)).show_inside(ui, |ui| {
                        ui.strong("Value of …");
                        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                            show(ui, "t", &doc);
                        });
                    });
                    ui.strong("Values");
                    egui::ScrollArea::horizontal().auto_shrink([false; 2]).show(ui, |ui| {
                        egui_extras::TableBuilder::new(ui)
                            .striped(true)
                            .resizable(true)
                            .sense(egui::Sense::click())
                            .column(egui_extras::Column::initial(190.0))
                            .column(egui_extras::Column::initial(900.0))
                            .auto_shrink([false; 2])
                            .header(20.0, |mut h| {
                                h.col(|ui| {
                                    ui.strong("Time");
                                });
                                h.col(|ui| {
                                    ui.strong("Value");
                                });
                            })
                            .body(|body| {
                                body.rows(20.0, 100, |mut row| {
                                    row.col(|ui| {
                                        ui.label("t");
                                    });
                                    row.col(|ui| {
                                        ui.label("v");
                                    });
                                    if row.response().clicked() {
                                        table_clicks.set(table_clicks.get() + 1);
                                    }
                                });
                            });
                    });
                });
            });
        };
        frame(vec![]);
        frame(vec![]);
        for target in ["b", "c", "a.n"] {
            let (_, x, y) = RECTS.with(|r| r.borrow().iter().find(|(p, ..)| p == target).cloned()).expect(target);
            let pos = egui::pos2(x + 12.0, y);
            frame(vec![egui::Event::PointerMoved(pos)]);
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(vec![button(true)]);
            frame(vec![button(false)]);
            frame(vec![]);
            assert_eq!(SELECTED.with(|s| s.borrow().clone()).as_deref(), Some(target), "clicked at {pos:?}; table rows clicked: {}", table_clicks.get());
            // Its buttons are right under it.
            let (_, _, top) = RECTS.with(|r| r.borrow().iter().find(|(p, ..)| *p == format!("buttons:{target}")).cloned()).expect("buttons");
            let (_, _, y) = RECTS.with(|r| r.borrow().iter().find(|(p, ..)| p == target).cloned()).expect(target);
            assert!(top > y && top - y < 20.0, "{target}: buttons at {top}, field at {y}; {:?}", RECTS.with(|r| r.borrow().clone()));
        }
    }

    #[test]
    fn viewer_draws() {
        let doc = JsonDoc::new(r#"{"a": {"list": [1, {"x": "hi"}]}, "b": null}"#.into());
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(ui, "t", &doc);
                });
            });
        }
    }
}
