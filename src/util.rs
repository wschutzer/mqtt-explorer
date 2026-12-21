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

/// Full payload text; JSON is indented for readability.
pub fn pretty(data: &[u8]) -> String {
    let text = decode_payload(data);
    let t = text.trim();
    if t.starts_with('{') || t.starts_with('[') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
            if let Ok(p) = serde_json::to_string_pretty(&v) {
                return p;
            }
        }
    }
    text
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
}
