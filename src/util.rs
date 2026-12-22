// SPDX-License-Identifier: GPL-3.0-or-later
//! Small helpers: payload decoding, time formatting, topic checks, JSON paths.

use chrono::{Local, TimeZone};
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch.
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn local(ts: f64) -> chrono::DateTime<Local> {
    let secs = ts.floor() as i64;
    let nanos = ((ts - ts.floor()) * 1e9) as u32;
    Local
        .timestamp_opt(secs, nanos)
        .single()
        .unwrap_or_else(Local::now)
}

/// `HH:MM:SS.mmm`
pub fn fmt_time(ts: f64) -> String {
    local(ts).format("%H:%M:%S%.3f").to_string()
}

/// `HH:MM:SS`
pub fn fmt_hms(ts: f64) -> String {
    local(ts).format("%H:%M:%S").to_string()
}

/// Local time in a chrono format (`%H:%M`, `%d %b`, …).
pub fn fmt_local(ts: f64, fmt: &str) -> String {
    local(ts).format(fmt).to_string()
}

/// `YYYY-MM-DD HH:MM:SS`
pub fn fmt_datetime(ts: f64) -> String {
    local(ts).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Control characters are shown as a middle dot.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if (c < ' ' && c != '\t' && c != '\n') || c == '\u{7f}' {
                '\u{b7}'
            } else {
                c
            }
        })
        .collect()
}

fn hexdump(data: &[u8]) -> String {
    let mut s = String::from("<binary>");
    for b in data.iter().take(64) {
        s.push_str(&format!(" {b:02x}"));
    }
    if data.len() > 64 {
        s.push_str(" ...");
    }
    s
}

/// Payload bytes as displayable text.
pub fn decode_payload(data: &[u8]) -> String {
    match std::str::from_utf8(data) {
        Ok(s) => clean(s),
        Err(_) => hexdump(data),
    }
}

/// One-line, shortened version of a payload.
pub fn preview(data: &[u8], limit: usize) -> String {
    let cut = &data[..data.len().min(limit * 4)];
    let text = match std::str::from_utf8(cut) {
        Ok(s) => clean(s),
        // The cut landed inside a multi-byte character: keep the valid part.
        Err(e) if e.error_len().is_none() && cut.len() < data.len() => {
            clean(std::str::from_utf8(&cut[..e.valid_up_to()]).unwrap_or(""))
        }
        Err(_) => hexdump(data),
    };
    let text = text.replace(['\n', '\t'], " ");
    if text.chars().count() > limit {
        let mut t: String = text.chars().take(limit).collect();
        t.push('\u{2026}');
        t
    } else {
        text
    }
}

/// Basic check of an MQTT subscription filter.
pub fn valid_filter(f: &str) -> bool {
    if f.is_empty() {
        return false;
    }
    let parts: Vec<&str> = f.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        if part.contains('#') && (*part != "#" || i != parts.len() - 1) {
            return false;
        }
        if part.contains('+') && *part != "+" {
            return false;
        }
    }
    true
}

/// A topic that can be published to (no wildcards).
pub fn valid_topic(t: &str) -> bool {
    !t.is_empty() && !t.contains('#') && !t.contains('+')
}

/// Does `topic` match subscription `filter`?
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    if topic.starts_with('$') && (filter.starts_with('#') || filter.starts_with('+')) {
        return false;
    }
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) => {
                if a != b {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// Pick a value out of a JSON document with a path like `a.b[2].c`
/// (a leading `$` is allowed). Strings come back without quotes.
pub fn json_extract(text: &str, path: &str) -> Option<String> {
    let root: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let mut cur = &root;
    for seg in path.trim().split('.') {
        if seg.is_empty() || seg == "$" {
            continue;
        }
        let (name, mut rest) = match seg.find('[') {
            Some(i) => (&seg[..i], &seg[i..]),
            None => (seg, ""),
        };
        if !name.is_empty() && name != "$" {
            cur = cur.get(name)?;
        }
        while let Some(inner) = rest.strip_prefix('[') {
            let end = inner.find(']')?;
            let idx: usize = inner[..end].trim().parse().ok()?;
            cur = cur.get(idx)?;
            rest = &inner[end + 1..];
        }
    }
    Some(match cur {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    })
}

/// Text to number; booleans count as 1/0.
pub fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim();
    match t.to_ascii_lowercase().as_str() {
        "true" => return Some(1.0),
        "false" => return Some(0.0),
        _ => {}
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Number to text. `decimals < 0` means "as short as possible".
pub fn fmt_num(v: f64, decimals: i32) -> String {
    if decimals >= 0 {
        return format!("{:.*}", decimals as usize, v);
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Lines of `left=right` (or a bare `value`, which means `value=value`).
pub fn parse_pairs(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| match l.split_once('=') {
            Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
            None => (l.to_string(), l.to_string()),
        })
        .collect()
}

/// `#rrggbb`, `rrggbb`, `r,g,b` or `{"r":..,"g":..,"b":..}`.
pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let t = s.trim();
    let hex = t.strip_prefix('#').unwrap_or(t);
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let v = u32::from_str_radix(hex, 16).ok()?;
        return Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
    }
    if t.starts_with('{') {
        let v: serde_json::Value = serde_json::from_str(t).ok()?;
        let c = |k: &str| v.get(k).and_then(|x| x.as_f64()).map(|x| x.clamp(0.0, 255.0) as u8);
        return Some([c("r")?, c("g")?, c("b")?]);
    }
    let parts: Vec<&str> = t.split(',').map(str::trim).collect();
    if parts.len() == 3 {
        let mut out = [0u8; 3];
        for (o, p) in out.iter_mut().zip(parts) {
            *o = p.parse::<f64>().ok()?.clamp(0.0, 255.0) as u8;
        }
        return Some(out);
    }
    None
}

/// How long ago, roughly: "just now", "12 s ago", "5 min ago", "3 h 20 min ago", "2 days ago".
pub fn ago(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    match s {
        0..=1 => "just now".into(),
        2..=59 => format!("{s} s ago"),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => match (s % 3600) / 60 {
            0 => format!("{} h ago", s / 3600),
            m => format!("{} h {m} min ago", s / 3600),
        },
        _ if s < 2 * 86400 => "1 day ago".into(),
        _ => format!("{} days ago", s / 86400),
    }
}

/// Values a text field's grey hint offers to fill in: its example
/// ("e.g. home/#") or its default ("ON  (received value meaning on)").
/// Hints that only describe the field ("optional: …", "empty = …") offer none.
pub fn hint_values(hint: &str) -> Vec<String> {
    fn cut(s: &str) -> &str {
        let mut end = s.len();
        for stop in ["  ", " (", "\n", " or "] {
            if let Some(i) = s.find(stop) {
                end = end.min(i);
            }
        }
        s[..end].trim().trim_end_matches([',', ';']).trim()
    }
    const DESCRIBES: [&str; 23] = [
        "optional", "empty", "shown", "text ", "sent ", "fixed", "one per", "number", "filter", "payload", "topic", "name",
        "search", "also ", "received=", "{value} is", "{value} =", "markdown", "none", "path=", "the ", "(", "role=",
    ];
    let mut out: Vec<String> = Vec::new();
    let mut push = |v: &str| {
        let v = v.trim();
        let lower = v.to_lowercase();
        if !v.is_empty() && v.chars().count() <= 200 && !lower.starts_with("a ") && !lower.starts_with("an ") && !out.iter().any(|o| o == v) {
            out.push(v.to_string());
        }
    };
    let lower = hint.to_lowercase();
    match hint.find("e.g.") {
        Some(i) => {
            let before = hint[..i].trim_end();
            let after = &hint[i + 4..];
            // "{value} or e.g. X": the part before is a value too.
            if let Some(b) = before.strip_suffix(" or") {
                if !DESCRIBES.iter().any(|d| b.to_lowercase().starts_with(d)) {
                    push(cut(b));
                }
            }
            if let Some(lines) = after.strip_prefix('\n') {
                // A multi-line example: the lines that follow.
                let text: Vec<&str> = lines.lines().filter(|l| !l.trim_start().starts_with('(') && !l.contains(" = ")).collect();
                if text.len() > 1 {
                    push(&text.join("\n"));
                } else if let Some(l) = text.first() {
                    push(cut(l));
                }
            } else {
                // "e.g. %, °C": each is a choice.
                let line = after.lines().next().unwrap_or("");
                let end = ["  ", " ("].iter().filter_map(|s| line.find(s)).min().unwrap_or(line.len());
                for part in line[..end].split(", ") {
                    push(cut(part));
                }
            }
        }
        None if !DESCRIBES.iter().any(|d| lower.starts_with(d)) => {
            let first = cut(hint);
            push(first);
            // "# or sensors/+/temp": both.
            if let Some((_, rest)) = hint.lines().next().unwrap_or("").split_once(" or ") {
                push(cut(rest));
            }
        }
        None => {}
    }
    out
}

/// A right-click menu on a text field: fill in the hint's example or
/// default, copy, paste, clear. Returns true if the text changed.
pub fn hint_menu(resp: &egui::Response, value: &mut String, hint: &str) -> bool {
    fill_menu(resp, value, &hint_values(hint))
}

/// The same menu with the values to offer given.
pub fn fill_menu(resp: &egui::Response, value: &mut String, fills: &[String]) -> bool {
    if value.is_empty() && !fills.is_empty() && !resp.has_focus() {
        resp.clone().on_hover_text("Right-click to fill in the example");
    }
    let mut changed = false;
    resp.context_menu(|ui| {
        for f in fills {
            let shown: String = f.lines().next().unwrap_or("").chars().take(40).collect();
            let more = if f.lines().count() > 1 || f.chars().count() > 40 { "\u{2026}" } else { "" };
            if ui.add_enabled(value != f, egui::Button::new(format!("Use \u{201c}{shown}{more}\u{201d}"))).clicked() {
                *value = f.clone();
                changed = true;
                ui.close();
            }
        }
        if !fills.is_empty() {
            ui.separator();
        }
        if ui.add_enabled(!value.is_empty(), egui::Button::new("Copy")).clicked() {
            ui.ctx().copy_text(value.clone());
            ui.close();
        }
        if ui.button("Paste").clicked() {
            resp.request_focus();
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            ui.close();
        }
        if ui.add_enabled(!value.is_empty(), egui::Button::new("Clear")).clicked() {
            value.clear();
            changed = true;
            ui.close();
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching() {
        assert!(topic_matches("#", "a/b"));
        assert!(topic_matches("a/#", "a"));
        assert!(topic_matches("a/+/c", "a/b/c"));
        assert!(!topic_matches("a/+/c", "a/b/d"));
        assert!(!topic_matches("+/x", "$SYS/x"));
        assert!(!topic_matches("a/b", "a/b/c"));
    }

    #[test]
    fn filters() {
        assert!(valid_filter("a/+/#"));
        assert!(!valid_filter("a/#/b"));
        assert!(!valid_filter("a/b+"));
    }

    #[test]
    fn json() {
        let doc = r#"{"a":{"b":[1,{"c":"x"}]},"t":21.5}"#;
        assert_eq!(json_extract(doc, "t").as_deref(), Some("21.5"));
        assert_eq!(json_extract(doc, "a.b[1].c").as_deref(), Some("x"));
        assert_eq!(json_extract(doc, "$.a.b[0]").as_deref(), Some("1"));
        assert_eq!(json_extract(doc, "nope"), None);
    }

    #[test]
    fn numbers_and_colors() {
        assert_eq!(fmt_num(3.0, -1), "3");
        assert_eq!(fmt_num(0.1 + 0.2, -1), "0.3");
        assert_eq!(fmt_num(2.345, 1), "2.3");
        assert_eq!(parse_color("#ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_color("1, 2, 3"), Some([1, 2, 3]));
        assert_eq!(parse_color(r#"{"r":9,"g":8,"b":7}"#), Some([9, 8, 7]));
    }

    #[test]
    fn previews() {
        assert_eq!(preview(b"a\nb", 10), "a b");
        assert_eq!(preview("é".repeat(50).as_bytes(), 5), "ééééé\u{2026}");
        assert!(preview(&[0xff, 0xfe], 10).starts_with("<binary>"));
    }

    #[test]
    fn ages() {
        assert_eq!(ago(0.4), "just now");
        assert_eq!(ago(12.0), "12 s ago");
        assert_eq!(ago(300.0), "5 min ago");
        assert_eq!(ago(3.0 * 3600.0 + 1200.0), "3 h 20 min ago");
        assert_eq!(ago(7200.0), "2 h ago");
        assert_eq!(ago(90000.0), "1 day ago");
        assert_eq!(ago(5.0 * 86400.0), "5 days ago");
    }

    #[test]
    fn hint_fills() {
        let v = |h: &str| hint_values(h);
        assert_eq!(v("ON  (received value meaning on)"), ["ON"]);
        assert_eq!(v("OFF"), ["OFF"]);
        assert_eq!(v("e.g. home/#  (wildcards allowed)"), ["home/#"]);
        assert_eq!(v("optional, e.g. sensor.temp or values[0]"), ["sensor.temp"]);
        assert_eq!(v("# or sensors/+/temp"), ["#", "sensors/+/temp"]);
        assert_eq!(v("{value} or e.g. {\"level\":{value}}"), ["{value}", "{\"level\":{value}}"]);
        assert_eq!(v("x, e.g. Time"), ["Time"]);
        assert_eq!(v("shown after the value, e.g. %, \u{b0}C"), ["%", "\u{b0}C"]);
        assert_eq!(v("fixed content, e.g. a URL"), Vec::<String>::new());
        assert_eq!(v("empty = same as state topic"), Vec::<String>::new());
        assert_eq!(v("optional: name of a dashboard to show as a pop-up"), Vec::<String>::new());
        assert_eq!(v("received=shown, e.g.\n0=Idle\n1=Running"), ["0=Idle\n1=Running"]);
        assert_eq!(v("{value} (yyyy-mm-dd)"), ["{value}"]);
        assert_eq!(v("value > 30 ? 'red' : 'green'"), ["value > 30 ? 'red' : 'green'"]);
        assert_eq!(v("e.g. All clear (empty = blank)"), ["All clear"]);
    }
}
