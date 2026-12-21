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
                let mut cx = Cx { id, st: &mut st, note: &mut note };
                cx.node(ui, None, "", v, 0);
            });
            if let Some(p) = st.selected.clone() {
                let shown = if p.is_empty() { "(the whole record)".to_string() } else { p.clone() };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Field").weak());
                    ui.label(RichText::new(&shown).monospace().strong());
                    if !p.is_empty() && ui.small_button("Copy path").on_hover_text("For a widget's or rule's \u{201c}JSON field\u{201d}").clicked() {
                        ui.ctx().copy_text(p.clone());
                        note = Some(format!("Path {p} copied"));
                    }
                    if let Some(val) = lookup(v, &p) {
                        if ui.small_button("Copy value").clicked() {
                            ui.ctx().copy_text(value_text(val));
                            note = Some("Value copied".to_string());
                        }
                    }
                    if !p.is_empty() {
                        extra(ui, &p);
                    }
                });
            }
        }
    }
    // Expand/Collapse all act once.
    st.open_all = None;
    ui.data_mut(|d| d.insert_temp(id, st));
    note
}

struct Cx<'a> {
    id: egui::Id,
    st: &'a mut ViewState,
    note: &'a mut Option<String>,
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
        header.body(|ui| body(self, ui));
    }

    fn leaf(&mut self, ui: &mut egui::Ui, key: Option<&str>, path: &str, v: &Value) {
        let selected = self.st.selected.as_deref() == Some(path);
        let r = ui
            .horizontal(|ui| {
                // Line up with the branches' text (after their arrow).
                ui.add_space(ui.spacing().indent);
                if let Some(k) = key {
                    ui.label(RichText::new(k).monospace().color(if selected { ui.visuals().selection.stroke.color } else { ui.visuals().text_color() }));
                    ui.label(RichText::new(":").monospace().weak());
                }
                ui.add(egui::Label::new(RichText::new(leaf_text(v)).monospace().color(leaf_color(ui, v))).wrap())
            })
            .response
            .interact(egui::Sense::click());
        self.row_menu(&r, path, v);
    }

    /// Click: select the field. Right-click: copy menu.
    fn row_menu(&mut self, r: &egui::Response, path: &str, v: &Value) {
        if r.clicked() {
            self.st.selected = Some(path.to_string());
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
