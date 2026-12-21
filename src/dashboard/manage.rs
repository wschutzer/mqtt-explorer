// SPDX-License-Identifier: GPL-3.0-or-later
//! Copy and paste, groups, snapshots and color schemes.

use super::*;
use std::collections::HashSet;
use std::path::PathBuf;

// ---- copy and paste -----------------------------------------------------

/// Widgets as clipboard text.
pub(super) fn widgets_json(widgets: &[WidgetCfg]) -> String {
    let mut widgets = widgets.to_vec();
    super::without_secrets(&mut widgets);
    let v = serde_json::json!({ "mqtt_explorer_widgets": 1, "widgets": widgets });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// Clipboard text to widgets: our wrapper, a list of widgets or one widget.
pub(super) fn parse_widgets(text: &str) -> Option<Vec<WidgetCfg>> {
    let v: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let list = match &v {
        serde_json::Value::Object(o) if o.contains_key("widgets") && !o.contains_key("columns") => o.get("widgets")?.clone(),
        serde_json::Value::Object(o) if o.contains_key("kind") => serde_json::Value::Array(vec![v.clone()]),
        serde_json::Value::Array(_) => v.clone(),
        _ => return None,
    };
    let ws: Vec<WidgetCfg> = serde_json::from_value(list).ok()?;
    (!ws.is_empty()).then_some(ws)
}

/// Add widgets to a dashboard with new ids, keeping their layout relative
/// to each other, at the first place where the whole block fits.
/// Groups get new names so a pasted copy is a group of its own.
pub(super) fn paste_into(dash: &mut Dashboard, widgets: &[WidgetCfg], next_id: &mut u64) -> Vec<u64> {
    if widgets.is_empty() {
        return Vec::new();
    }
    let cols = dash.columns.max(1);
    let c0 = widgets.iter().map(|w| w.col).min().unwrap_or(0);
    let r0 = widgets.iter().map(|w| w.row).min().unwrap_or(0);
    let mut block: Vec<WidgetCfg> = widgets
        .iter()
        .map(|w| {
            let mut w = w.clone();
            w.w = w.w.clamp(1, cols);
            w.col -= c0;
            w.row -= r0;
            w.col = w.col.min(cols - w.w);
            w
        })
        .collect();
    let bw = block.iter().map(|w| w.col + w.w).max().unwrap_or(1).min(cols);
    let fits = |dash: &Dashboard, dc: u32, dr: u32| {
        block.iter().all(|w| w.col + dc + w.w <= cols && !dash.collides(w.col + dc, w.row + dr, w.w, w.h, u64::MAX))
    };
    let (mut dc, mut dr) = (0, 0);
    'search: for row in 0.. {
        for col in 0..=(cols - bw) {
            if fits(dash, col, row) {
                (dc, dr) = (col, row);
                break 'search;
            }
        }
    }
    let mut renamed: HashMap<String, String> = HashMap::new();
    let mut ids = Vec::new();
    for w in &mut block {
        w.col += dc;
        w.row += dr;
        w.id = *next_id;
        *next_id += 1;
        w.month_base = None;
        if !w.group.is_empty() {
            let n = renamed.len();
            let new = renamed.entry(w.group.clone()).or_insert_with(|| unique_group(dash, n));
            w.group = new.clone();
        }
        ids.push(w.id);
    }
    dash.widgets.extend(block);
    ids
}

fn unique_group(dash: &Dashboard, skip: usize) -> String {
    let used: HashSet<&str> = dash.widgets.iter().map(|w| w.group.as_str()).collect();
    (1..).map(|i| format!("group{}", i + skip)).find(|g| !used.contains(g.as_str())).unwrap()
}

/// Put the selected widgets in one new group.
pub(super) fn group(dash: &mut Dashboard, ids: &HashSet<u64>) -> String {
    let name = unique_group(dash, 0);
    for w in dash.widgets.iter_mut().filter(|w| ids.contains(&w.id)) {
        w.group = name.clone();
    }
    name
}

/// The ids of a widget's whole group (or just the widget).
pub(super) fn group_of(dash: &Dashboard, id: u64) -> Vec<u64> {
    match dash.widgets.iter().find(|w| w.id == id) {
        Some(w) if !w.group.is_empty() => dash.widgets.iter().filter(|o| o.group == w.group).map(|o| o.id).collect(),
        Some(w) => vec![w.id],
        None => Vec::new(),
    }
}

// ---- snapshots ----------------------------------------------------------

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Snapshot {
    pub mqtt_explorer_snapshot: u32,
    pub name: String,
    pub saved: f64,
    pub auto: bool,
    pub dashboards: Vec<Dashboard>,
}

pub(super) struct SnapEntry {
    pub path: PathBuf,
    pub name: String,
    pub saved: f64,
    pub auto: bool,
    pub dashboards: usize,
    pub widgets: usize,
}

fn snap_dir() -> PathBuf {
    crate::config::config_path().parent().map(|p| p.join("snapshots")).unwrap_or_else(|| PathBuf::from("snapshots"))
}

fn now_ts() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Save the dashboards as a snapshot. Automatic ones are pruned to the newest `KEEP_AUTO`.
pub fn save_snapshot(dashboards: &[Dashboard], name: &str, auto: bool) -> Result<(), String> {
    const KEEP_AUTO: usize = 8;
    let dir = snap_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if auto {
        // Nothing changed since the newest automatic snapshot: keep that one.
        let newest = list_snapshots().into_iter().filter(|s| s.auto).max_by(|a, b| a.saved.total_cmp(&b.saved));
        if let Some(n) = newest.and_then(|n| load_snapshot(&n.path)) {
            if serde_json::to_string(&n.dashboards).ok() == serde_json::to_string(dashboards).ok() {
                return Ok(());
            }
        }
    }
    let saved = now_ts();
    let snap = Snapshot { mqtt_explorer_snapshot: 1, name: name.to_string(), saved, auto, dashboards: dashboards.to_vec() };
    let text = serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?;
    let stem: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).take(40).collect();
    let file = dir.join(format!("{}{}-{}.json", if auto { "auto-" } else { "" }, (saved * 1000.0) as u64, stem.trim_matches('-')));
    std::fs::write(&file, text).map_err(|e| e.to_string())?;
    if auto {
        let mut autos: Vec<SnapEntry> = list_snapshots().into_iter().filter(|s| s.auto).collect();
        autos.sort_by(|a, b| b.saved.total_cmp(&a.saved));
        for old in autos.into_iter().skip(KEEP_AUTO) {
            let _ = std::fs::remove_file(old.path);
        }
    }
    Ok(())
}

pub(super) fn list_snapshots() -> Vec<SnapEntry> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(snap_dir()) else { return out };
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(s) = serde_json::from_str::<Snapshot>(&text) else { continue };
        out.push(SnapEntry {
            path,
            name: s.name,
            saved: s.saved,
            auto: s.auto,
            dashboards: s.dashboards.len(),
            widgets: s.dashboards.iter().map(|d| d.widgets.len()).sum(),
        });
    }
    out.sort_by(|a, b| b.saved.total_cmp(&a.saved));
    out
}

fn load_snapshot(path: &PathBuf) -> Option<Snapshot> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The snapshots window.
pub(super) fn snapshots_window(
    ctx: &egui::Context,
    dui: &mut DashUi,
    dashboards: &mut Vec<Dashboard>,
    current: &mut usize,
    states: &mut HashMap<u64, WState>,
    next_id: &mut u64,
    out: &mut Vec<DashAction>,
) {
    if !dui.snap_open {
        return;
    }
    let mut open = true;
    let mut restore: Option<PathBuf> = None;
    let mut delete: Option<PathBuf> = None;
    let mut refresh = false;
    crate::popwin::Win::new("snapshots", "Snapshots").size(500.0, 480.0).open(&mut open).show(ctx, |ui| {
        ui.label(RichText::new("A snapshot keeps all dashboards and their widgets. Restoring one replaces the current dashboards (a snapshot of them is taken first, so it can be undone).").size(11.5).weak());
        ui.horizontal(|ui| {
            let r = ui.add(TextEdit::singleline(&mut dui.snap_name).hint_text("name, e.g. Before the new layout").desired_width(260.0));
            crate::util::hint_menu(&r, &mut dui.snap_name, "name, e.g. Before the new layout");
            let name = if dui.snap_name.trim().is_empty() { "Snapshot".to_string() } else { dui.snap_name.trim().to_string() };
            if ui.button("Save snapshot").clicked() {
                match save_snapshot(dashboards, &name, false) {
                    Ok(()) => {
                        out.push(DashAction::Info(format!("Snapshot \u{201c}{name}\u{201d} saved")));
                        dui.snap_name.clear();
                    }
                    Err(e) => out.push(DashAction::Info(format!("Could not save the snapshot: {e}"))),
                }
                refresh = true;
            }
        });
        ui.separator();
        if dui.snap_list.is_empty() {
            ui.label(RichText::new("No snapshots yet.").weak());
        }
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            egui::Grid::new("snap-grid").striped(true).num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
                for s in &dui.snap_list {
                    let label = if s.auto { RichText::new(&s.name).italics() } else { RichText::new(&s.name).strong() };
                    ui.label(label);
                    ui.label(RichText::new(fmt_datetime(s.saved)).size(11.5));
                    ui.label(RichText::new(format!("{} dashboards, {} widgets", s.dashboards, s.widgets)).size(11.5).weak());
                    ui.horizontal(|ui| {
                        if dui.snap_confirm.as_ref() == Some(&s.path) {
                            if ui.button(RichText::new("Replace now").color(ui.visuals().warn_fg_color)).clicked() {
                                restore = Some(s.path.clone());
                            }
                            if ui.button("Cancel").clicked() {
                                dui.snap_confirm = None;
                            }
                        } else {
                            if ui.button("Restore").clicked() {
                                dui.snap_confirm = Some(s.path.clone());
                            }
                            if ui.small_button("\u{1f5d1}").on_hover_text("Delete this snapshot").clicked() {
                                delete = Some(s.path.clone());
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        });
        ui.label(RichText::new("Automatic snapshots (in italics) are taken when the program starts and before a dashboard is deleted or replaced; the newest 8 are kept.").size(11.0).weak());
    });
    if let Some(p) = delete {
        let _ = std::fs::remove_file(p);
        refresh = true;
    }
    if let Some(p) = restore {
        dui.snap_confirm = None;
        match load_snapshot(&p) {
            Some(s) if !s.dashboards.is_empty() => {
                let _ = save_snapshot(dashboards, "Before restoring a snapshot", true);
                *dashboards = s.dashboards;
                *current = 0;
                states.clear();
                let max = dashboards.iter().flat_map(|d| d.widgets.iter()).map(|w| w.id).max().unwrap_or(0);
                *next_id = (*next_id).max(max + 1);
                dui.selected.clear();
                dui.drag = None;
                out.push(DashAction::SubsChanged);
                out.push(DashAction::Changed);
                for w in dashboards.iter().flat_map(|d| d.widgets.iter()) {
                    out.push(DashAction::Seed(w.id));
                }
                out.push(DashAction::Info(format!("Restored \u{201c}{}\u{201d}", s.name)));
            }
            _ => out.push(DashAction::Info("That snapshot could not be read".into())),
        }
        refresh = true;
    }
    if refresh {
        dui.snap_list = list_snapshots();
    }
    if !open {
        dui.snap_open = false;
        dui.snap_confirm = None;
    }
}

// ---- color schemes ------------------------------------------------------

pub(super) struct Scheme {
    pub key: &'static str,
    pub name: &'static str,
    pub accent: [u8; 3],
    /// (dark, light)
    pub card: ([u8; 3], [u8; 3]),
    pub bg: ([u8; 3], [u8; 3]),
}

pub(super) const SCHEMES: [Scheme; 7] = [
    Scheme { key: "", name: "Theme default", accent: [0x25, 0x8c, 0xd9], card: ([0, 0, 0], [0, 0, 0]), bg: ([0, 0, 0], [0, 0, 0]) },
    Scheme { key: "ocean", name: "Ocean", accent: [0x1f, 0xa8, 0xd8], card: ([0x14, 0x27, 0x3a], [0xe4, 0xf1, 0xf9]), bg: ([0x0b, 0x17, 0x24], [0xf2, 0xf8, 0xfc]) },
    Scheme { key: "forest", name: "Forest", accent: [0x3f, 0xa6, 0x6a], card: ([0x1b, 0x2a, 0x20], [0xe8, 0xf3, 0xea]), bg: ([0x10, 0x1a, 0x13], [0xf4, 0xf9, 0xf5]) },
    Scheme { key: "sunset", name: "Sunset", accent: [0xe8, 0x74, 0x3b], card: ([0x2e, 0x1f, 0x1a], [0xfb, 0xec, 0xe4]), bg: ([0x1c, 0x12, 0x10], [0xfd, 0xf6, 0xf2]) },
    Scheme { key: "graphite", name: "Graphite", accent: [0x9a, 0xa6, 0xb2], card: ([0x26, 0x28, 0x2a], [0xea, 0xec, 0xee]), bg: ([0x15, 0x16, 0x17], [0xf6, 0xf7, 0xf8]) },
    Scheme { key: "neon", name: "Neon", accent: [0xc0, 0x4c, 0xff], card: ([0x1b, 0x14, 0x28], [0xf2, 0xe9, 0xfb]), bg: ([0x0d, 0x09, 0x15], [0xfa, 0xf6, 0xfd]) },
    Scheme { key: "contrast", name: "High contrast", accent: [0xff, 0xc4, 0x00], card: ([0x00, 0x00, 0x00], [0xff, 0xff, 0xff]), bg: ([0x00, 0x00, 0x00], [0xff, 0xff, 0xff]) },
];

pub(super) fn scheme(key: &str) -> Option<&'static Scheme> {
    SCHEMES.iter().find(|s| s.key == key && !s.key.is_empty())
}

pub(super) const DEFAULT_COLOR: [u8; 3] = [0x25, 0x8c, 0xd9];

/// Card and page colors for a scheme in the current theme.
pub(super) fn scheme_colors(s: &Scheme, dark: bool) -> (Color32, Color32) {
    let c = |rgb: [u8; 3]| Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    if dark {
        (c(s.card.0), c(s.bg.0))
    } else {
        (c(s.card.1), c(s.bg.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_keeps_layout_and_renames_groups() {
        let mut dash = Dashboard { columns: 4, ..Default::default() };
        let mut a = WidgetCfg::new(Kind::Text, 1);
        (a.col, a.row, a.w, a.h) = (0, 0, 2, 1);
        dash.widgets.push(a.clone());
        let mut b = WidgetCfg::new(Kind::Gauge, 2);
        (b.col, b.row, b.w, b.h) = (2, 0, 1, 2);
        b.group = "group1".into();
        let mut c = WidgetCfg::new(Kind::Led, 3);
        (c.col, c.row, c.w, c.h) = (3, 0, 1, 1);
        c.group = "group1".into();
        dash.widgets.push(b.clone());
        dash.widgets.push(c.clone());
        let text = widgets_json(&[b, c]);
        let ws = parse_widgets(&text).unwrap();
        let mut next = 10;
        let ids = paste_into(&mut dash, &ws, &mut next);
        assert_eq!(ids, vec![10, 11]);
        let p: Vec<&WidgetCfg> = dash.widgets.iter().filter(|w| w.id >= 10).collect();
        // Same shape: side by side, first free place for the 2-wide block.
        assert_eq!(p[1].col, p[0].col + 1);
        assert_eq!(p[0].row, p[1].row);
        assert!(p[0].group != "group1" && p[0].group == p[1].group);
        assert!(!dash.widgets.iter().any(|w| w.id >= 10 && dash.collides(w.col, w.row, w.w, w.h, w.id)));
        assert!(parse_widgets(r#"{"kind":"text","title":"x"}"#).is_some());
        assert!(parse_widgets("not json").is_none());
        assert_eq!(group_of(&dash, 2), vec![2, 3]);
    }
}
