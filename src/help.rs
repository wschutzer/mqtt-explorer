// SPDX-License-Identifier: GPL-3.0-or-later
//! The manual: Markdown files in `docs/`, installed next to the program.
//! Read here for the Help tab, and turned into web pages for a browser
//! (`--docs-html DIR`, or "Open in web browser").

use std::path::{Path, PathBuf};

/// The pages, in reading order.
pub const PAGES: [&str; 11] = [
    "index.md",
    "getting-started.md",
    "explorer.md",
    "dashboards.md",
    "widgets.md",
    "scripting.md",
    "rules.md",
    "history.md",
    "video.md",
    "settings.md",
    "troubleshooting.md",
];

/// Where the manual is online, when no copy is installed.
pub const ONLINE: &str = "https://github.com/wschutzer/mqtt-explorer/blob/main/docs/index.md";

pub struct Section {
    /// Anchor, as GitHub makes it from the heading ("values-templates-and-names").
    pub slug: String,
    pub heading: String,
    /// 1 for "#", 2 for "##"...
    pub level: usize,
    /// The section's Markdown, its heading included.
    pub text: String,
}

pub struct Page {
    pub file: String,
    pub title: String,
    pub sections: Vec<Section>,
}

pub struct Docs {
    pub dir: PathBuf,
    pub pages: Vec<Page>,
}

/// Ask the main window to show the manual at `target` ("widgets.md#gauge").
/// Works from any window (the widget editor may be one of its own).
pub fn request(ctx: &egui::Context, target: &str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("help-request"), target.to_string()));
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

/// The pending request, if any (taken).
pub fn take_request(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(egui::Id::new("help-request")))
}

/// Where the manual is: installed beside the program, or the source tree's
/// `docs` folder when run from there.
pub fn docs_dir() -> Option<PathBuf> {
    let mut cand: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("MQTT_EXPLORER_DOCS") {
        cand.push(d.into());
    }
    if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()) {
        if let Some(bin) = exe.parent() {
            cand.push(bin.join("../share/doc/mqtt-explorer"));
            cand.push(bin.join("docs"));
            cand.push(bin.join("../../docs"));
            cand.push(bin.join("../../../docs"));
        }
    }
    let data = match std::env::var_os("XDG_DATA_HOME") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"),
    };
    cand.push(data.join("doc/mqtt-explorer"));
    cand.push("/usr/local/share/doc/mqtt-explorer".into());
    cand.push("/usr/share/doc/mqtt-explorer".into());
    cand.into_iter().find(|d| d.join("index.md").is_file()).map(|d| d.canonicalize().unwrap_or(d))
}

/// GitHub's anchor for a heading: lower case, spaces to hyphens, other
/// punctuation dropped.
pub fn slug(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// Split a page into sections at its headings (not inside code blocks).
pub fn split(file: &str, text: &str) -> Page {
    let mut sections: Vec<Section> = Vec::new();
    let mut fence = false;
    let mut cur = Section { slug: String::new(), heading: String::new(), level: 0, text: String::new() };
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            fence = !fence;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if !fence && (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            if !cur.text.trim().is_empty() {
                sections.push(cur);
            }
            let heading = t[hashes..].trim().to_string();
            cur = Section { slug: slug(&heading), heading, level: hashes, text: String::new() };
        }
        cur.text.push_str(line);
        cur.text.push('\n');
    }
    if !cur.text.trim().is_empty() {
        sections.push(cur);
    }
    let title = sections.iter().find(|s| s.level == 1).map(|s| s.heading.clone()).unwrap_or_else(|| file.trim_end_matches(".md").to_string());
    Page { file: file.to_string(), title, sections }
}

pub fn load(dir: &Path) -> Result<Docs, String> {
    let mut pages = Vec::new();
    for f in PAGES {
        match std::fs::read_to_string(dir.join(f)) {
            Ok(t) => pages.push(split(f, &t)),
            Err(e) if f == "index.md" => return Err(format!("{}: {e}", dir.join(f).display())),
            Err(_) => {}
        }
    }
    Ok(Docs { dir: dir.to_path_buf(), pages })
}

/// Links in Markdown text: the targets of `[text](target)`.
pub fn links(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("](") {
        rest = &rest[i + 2..];
        if let Some(end) = rest.find(')') {
            let target = rest[..end].trim();
            if !target.is_empty() && !target.contains(' ') {
                out.push(target.to_string());
            }
            rest = &rest[end..];
        }
    }
    out
}

/// A link inside the manual ("rules.md#the-alert-log", "#gauge") as
/// (page, anchor); None for anything else (web links).
pub fn internal(target: &str, current: &str) -> Option<(String, Option<String>)> {
    if target.contains("://") || target.starts_with("mailto:") {
        return None;
    }
    let (file, anchor) = match target.split_once('#') {
        Some((f, a)) => (f, Some(a.to_string())),
        None => (target, None),
    };
    let file = if file.is_empty() { current } else { file.trim_start_matches("./") };
    PAGES.contains(&file).then(|| (file.to_string(), anchor))
}

/// The manual as web pages in `out`; returns the index page.
pub fn write_html(docs: &Docs, out: &Path) -> Result<PathBuf, String> {
    use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd};
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let nav: String = docs
        .pages
        .iter()
        .map(|p| format!("<a href=\"{}\">{}</a>", p.file.replace(".md", ".html"), escape(&p.title)))
        .collect::<Vec<_>>()
        .join("\n");
    for (i, page) in docs.pages.iter().enumerate() {
        let text: String = page.sections.iter().map(|s| s.text.as_str()).collect();
        let events: Vec<Event> = Parser::new_ext(&text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH).collect();
        // Headings get GitHub's anchors; links to pages point to the web pages.
        let mut fixed = Vec::with_capacity(events.len());
        let mut k = 0;
        while k < events.len() {
            match &events[k] {
                Event::Start(Tag::Heading { level, classes, attrs, .. }) => {
                    let mut words = String::new();
                    for e in &events[k + 1..] {
                        match e {
                            Event::End(TagEnd::Heading(_)) => break,
                            Event::Text(t) | Event::Code(t) => words.push_str(t),
                            _ => {}
                        }
                    }
                    fixed.push(Event::Start(Tag::Heading { level: *level, id: Some(CowStr::from(slug(&words))), classes: classes.clone(), attrs: attrs.clone() }));
                }
                Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                    let dest = match internal(dest_url, &page.file) {
                        Some((f, a)) => {
                            let f = if f == page.file && dest_url.starts_with('#') { String::new() } else { f.replace(".md", ".html") };
                            CowStr::from(match a {
                                Some(a) => format!("{f}#{a}"),
                                None => f,
                            })
                        }
                        None => dest_url.clone(),
                    };
                    fixed.push(Event::Start(Tag::Link { link_type: *link_type, dest_url: dest, title: title.clone(), id: id.clone() }));
                }
                e => fixed.push(e.clone()),
            }
            k += 1;
        }
        let mut body = String::new();
        html::push_html(&mut body, fixed.into_iter());
        let prev = i.checked_sub(1).and_then(|j| docs.pages.get(j));
        let next = docs.pages.get(i + 1);
        let pager = format!(
            "<p class=\"pager\">{}{}</p>",
            prev.map(|p| format!("<a href=\"{}\">&larr; {}</a>", p.file.replace(".md", ".html"), escape(&p.title))).unwrap_or_default(),
            next.map(|p| format!("<a class=\"next\" href=\"{}\">{} &rarr;</a>", p.file.replace(".md", ".html"), escape(&p.title))).unwrap_or_default()
        );
        let doc = format!(
            "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
             <title>{} \u{2013} MQTT Explorer</title><style>{CSS}</style></head>\n\
             <body><nav><b>MQTT Explorer {}</b>\n{nav}</nav><main>\n{body}\n{pager}</main></body></html>\n",
            escape(&page.title),
            env!("CARGO_PKG_VERSION")
        );
        let path = out.join(page.file.replace(".md", ".html"));
        std::fs::write(&path, doc).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(out.join("index.html"))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

const CSS: &str = "\
:root{color-scheme:light dark;--fg:#1d1f23;--bg:#fff;--soft:#f3f4f6;--line:#d8dbe0;--link:#1f6fd1}\
@media(prefers-color-scheme:dark){:root{--fg:#dfe2e7;--bg:#16181c;--soft:#22252b;--line:#363a42;--link:#6aa8ff}}\
body{margin:0;display:flex;font:16px/1.55 Inter,system-ui,sans-serif;color:var(--fg);background:var(--bg)}\
nav{position:sticky;top:0;height:100vh;overflow:auto;box-sizing:border-box;width:230px;flex:none;padding:18px;background:var(--soft);border-right:1px solid var(--line)}\
nav a{display:block;padding:4px 0;color:var(--fg);text-decoration:none}nav a:hover{color:var(--link)}nav b{display:block;margin-bottom:12px}\
main{max-width:860px;padding:12px 32px 48px;min-width:0}a{color:var(--link)}\
code{background:var(--soft);padding:1px 4px;border-radius:4px;font-size:90%}\
pre{background:var(--soft);padding:10px 14px;border-radius:6px;overflow:auto}pre code{padding:0;background:none}\
table{border-collapse:collapse;margin:12px 0}th,td{border:1px solid var(--line);padding:5px 9px;text-align:left;vertical-align:top}\
th{background:var(--soft)}h1,h2,h3{line-height:1.25}h2{margin-top:1.8em;border-bottom:1px solid var(--line);padding-bottom:4px}\
.pager{display:flex;justify-content:space-between;margin-top:40px;border-top:1px solid var(--line);padding-top:12px}.pager .next{margin-left:auto}\
@media(max-width:700px){body{display:block}nav{position:static;width:auto;height:auto}main{padding:12px 16px}}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_like_github() {
        assert_eq!(slug("Values, templates and names"), "values-templates-and-names");
        assert_eq!(slug("Push button"), "push-button");
        assert_eq!(slug("Writing scripts that work well"), "writing-scripts-that-work-well");
    }

    #[test]
    fn pages_split_and_link() {
        let p = split("x.md", "# Title\n\nintro\n\n## One\n\n```sh\n# not a heading\n```\n\n## Two\nsee [a](rules.md#the-alert-log) and [b](#one) and [c](https://x.org)\n");
        assert_eq!(p.title, "Title");
        let slugs: Vec<&str> = p.sections.iter().map(|s| s.slug.as_str()).collect();
        assert_eq!(slugs, ["title", "one", "two"]);
        let l = links(&p.sections[2].text);
        assert_eq!(l, ["rules.md#the-alert-log", "#one", "https://x.org"]);
        assert_eq!(internal(&l[0], "x.md"), Some(("rules.md".into(), Some("the-alert-log".into()))));
        assert_eq!(internal(&l[1], "widgets.md"), Some(("widgets.md".into(), Some("one".into()))));
        assert_eq!(internal(&l[2], "x.md"), None);
    }

    /// The real manual: every page is there, and every link inside it leads
    /// to a page and heading that exist.
    #[test]
    fn manual_links_resolve() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
        let docs = load(&dir).unwrap();
        assert_eq!(docs.pages.len(), PAGES.len());
        let mut bad = Vec::new();
        for p in &docs.pages {
            for s in &p.sections {
                for l in links(&s.text) {
                    let Some((file, anchor)) = internal(&l, &p.file) else { continue };
                    let Some(target) = docs.pages.iter().find(|q| q.file == file) else {
                        bad.push(format!("{}: {l}", p.file));
                        continue;
                    };
                    if let Some(a) = anchor {
                        if !target.sections.iter().any(|t| t.slug == a) {
                            bad.push(format!("{}: {l}", p.file));
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "broken links: {bad:#?}");
        // Every widget type has its section in widgets.md.
        let w = docs.pages.iter().find(|p| p.file == "widgets.md").unwrap();
        for k in crate::dashboard::Kind::ALL {
            let a = crate::dashboard::help_anchor(k);
            assert!(w.sections.iter().any(|s| s.slug == a), "no section {a} for {k:?}");
        }
        let out = std::env::temp_dir().join(format!("mqtt-explorer-docs-{}", std::process::id()));
        let index = write_html(&docs, &out).unwrap();
        let html = std::fs::read_to_string(index).unwrap();
        assert!(html.contains("href=\"widgets.html\""), "{html}");
        let w = std::fs::read_to_string(out.join("widgets.html")).unwrap();
        assert!(w.contains("id=\"push-button\"") && w.contains("href=\"dashboards.html#widget-settings\""));
        let _ = std::fs::remove_dir_all(&out);
    }
}
