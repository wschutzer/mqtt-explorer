// SPDX-License-Identifier: GPL-3.0-or-later
//! The Help tab: the manual's pages, with search, links between pages, and
//! a way to open it in a web browser.

use super::*;
use crate::help::{self, Docs};

#[derive(Default)]
pub struct HelpUi {
    docs: Option<Result<Docs, String>>,
    page: String,
    /// Section to scroll to on the next frame.
    anchor: Option<String>,
    back: Vec<String>,
    search: String,
    note: String,
    cache: egui_commonmark::CommonMarkCache,
    /// Bumped on every page change, so each visit starts at the top.
    visit: u64,
}

impl HelpUi {
    fn docs(&mut self) -> Option<&Docs> {
        if self.docs.is_none() {
            self.docs = Some(match help::docs_dir() {
                Some(d) => help::load(&d),
                None => Err("The manual isn't installed next to the program.".to_string()),
            });
        }
        self.docs.as_ref().and_then(|d| d.as_ref().ok())
    }

    /// Show `target` ("widgets.md#gauge", "rules.md").
    pub fn go(&mut self, target: &str) {
        let current = if self.page.is_empty() { "index.md".to_string() } else { self.page.clone() };
        let Some((page, anchor)) = help::internal(target, &current) else { return };
        if !self.page.is_empty() && (self.page != page || anchor.is_some()) {
            self.back.push(self.page.clone());
            if self.back.len() > 50 {
                self.back.remove(0);
            }
        }
        if self.page != page {
            self.visit += 1;
        }
        self.page = page;
        self.anchor = anchor;
        self.search.clear();
    }
}

impl App {
    /// A help request from anywhere (a widget editor's "?"): open the tab.
    pub(super) fn help_requests(&mut self, ctx: &egui::Context) {
        if let Some(t) = help::take_request(ctx) {
            self.help_ui.go(&t);
            self.tab = Tab::Help;
        }
        if ctx.input(|i| i.key_pressed(Key::F1)) {
            if self.help_ui.page.is_empty() {
                self.help_ui.go("index.md");
            }
            self.tab = Tab::Help;
        }
    }

    pub(super) fn help_tab(&mut self, ui: &mut egui::Ui) {
        let h = &mut self.help_ui;
        if h.page.is_empty() {
            h.go("index.md");
        }
        if h.docs().is_none() {
            let err = match &h.docs {
                Some(Err(e)) => e.clone(),
                _ => String::new(),
            };
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("The manual wasn't found").size(16.0));
                ui.label(RichText::new(err).weak());
                ui.label("It is read from the docs folder of the source code, or where install.sh puts it (~/.local/share/doc/mqtt-explorer).");
                ui.hyperlink_to("Read it online", help::ONLINE);
                if ui.button("Look again").clicked() {
                    h.docs = None;
                }
            });
            return;
        }

        egui::SidePanel::left("help-pages").resizable(true).default_width(240.0).width_range(180.0..=420.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("help-pages").auto_shrink([false; 2]).show(ui, |ui| help_side(ui, h));
        });
        egui::CentralPanel::default().show_inside(ui, |ui| help_page(ui, h));
    }
}

fn help_side(ui: &mut egui::Ui, h: &mut HelpUi) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(!h.back.is_empty(), egui::Button::new("\u{2190} Back")).clicked() {
            if let Some(p) = h.back.pop() {
                h.visit += 1;
                h.page = p;
                h.anchor = None;
            }
        }
        if ui.button("Contents").clicked() {
            h.go("index.md");
        }
    });
    ui.add(TextEdit::singleline(&mut h.search).hint_text("Search the manual").desired_width(ui.available_width()));
    ui.add_space(6.0);
    let Some(docs) = h.docs.as_ref().and_then(|d| d.as_ref().ok()) else { return };
    let mut go = None;
    for p in &docs.pages {
        let here = p.file == h.page && h.search.trim().is_empty();
        if ui.add(egui::Button::selectable(here, RichText::new(&p.title).strong()).truncate()).clicked() {
            go = Some(p.file.clone());
        }
        if here {
            // The page's sections, to jump to.
            for s in p.sections.iter().filter(|s| s.level == 2) {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    if ui.add(egui::Button::new(RichText::new(&s.heading).small()).frame(false).truncate()).clicked() {
                        go = Some(format!("{}#{}", p.file, s.slug));
                    }
                });
            }
        }
    }
    ui.add_space(10.0);
    ui.separator();
    ui.label(RichText::new(format!("MQTT Explorer {}", env!("CARGO_PKG_VERSION"))).weak().small());
    if ui.button("Open in web browser").on_hover_text("Write the manual as web pages and open them").clicked() {
        let out = cache_dir().join("manual");
        h.note = match crate::help::write_html(docs, &out) {
            Ok(index) => match std::process::Command::new("xdg-open").arg(&index).spawn() {
                Ok(_) => format!("Opened {}", index.display()),
                Err(e) => format!("Wrote {}, but couldn't open a browser: {e}", index.display()),
            },
            Err(e) => format!("Couldn't write the web pages: {e}"),
        };
    }
    ui.add(egui::Label::new(RichText::new(docs.dir.display().to_string()).small().weak()).truncate())
        .on_hover_text("Where the manual's files are; any text editor opens them");
    if !h.note.is_empty() {
        ui.label(RichText::new(&h.note).small().weak());
    }
    if let Some(t) = go {
        h.go(&t);
    }
}

fn help_page(ui: &mut egui::Ui, h: &mut HelpUi) {
    let Some(docs) = h.docs.as_ref().and_then(|d| d.as_ref().ok()) else { return };
    let q = h.search.trim().to_lowercase();
    let mut go = None;
    if !q.is_empty() {
        // Search: the sections that mention every word.
        let words: Vec<&str> = q.split_whitespace().collect();
        egui::ScrollArea::vertical().id_salt("help-search").auto_shrink([false; 2]).show(ui, |ui| {
            let mut n = 0;
            for p in &docs.pages {
                for s in &p.sections {
                    let low = s.text.to_lowercase();
                    if !words.iter().all(|w| low.contains(w)) {
                        continue;
                    }
                    n += 1;
                    let label = if s.level == 1 { p.title.clone() } else { format!("{} \u{203a} {}", p.title, s.heading) };
                    if ui.link(RichText::new(label).strong()).clicked() {
                        go = Some(format!("{}#{}", p.file, s.slug));
                    }
                    // The first line that mentions the first word.
                    if let Some(line) = s.text.lines().find(|l| l.to_lowercase().contains(words[0]) && !l.starts_with('#')) {
                        let line = line.trim().trim_start_matches(['*', '|', '-', ' ']);
                        ui.label(RichText::new(crate::util::preview(line.as_bytes(), 160)).weak());
                    }
                    ui.add_space(6.0);
                }
            }
            if n == 0 {
                ui.label(RichText::new("Nothing found.").weak());
            }
        });
    } else if let Some(page) = docs.pages.iter().find(|p| p.file == h.page) {
        // Links inside the manual are followed here; web links open in the browser.
        for s in &page.sections {
            for l in help::links(&s.text) {
                if help::internal(&l, &page.file).is_some() {
                    h.cache.add_link_hook(l);
                }
            }
        }
        egui::ScrollArea::vertical().id_salt(("help-page", &page.file, h.visit)).auto_shrink([false; 2]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(900.0));
            for s in &page.sections {
                if h.anchor.as_deref() == Some(s.slug.as_str()) {
                    ui.scroll_to_cursor(Some(Align::TOP));
                    h.anchor = None;
                }
                egui_commonmark::CommonMarkViewer::new().show(ui, &mut h.cache, &s.text);
            }
            ui.add_space(30.0);
        });
        let hooks: Vec<String> = h.cache.link_hooks().iter().filter(|(_, clicked)| **clicked).map(|(k, _)| k.clone()).collect();
        for k in hooks {
            h.cache.add_link_hook(k.clone()); // reset
            if go.is_none() {
                go = Some(k);
            }
        }
    }
    if let Some(t) = go {
        h.go(&t);
    }
}

/// `$XDG_CACHE_HOME/mqtt-explorer` or ~/.cache/mqtt-explorer.
fn cache_dir() -> std::path::PathBuf {
    match std::env::var_os("XDG_CACHE_HOME") {
        Some(d) if !d.is_empty() => std::path::PathBuf::from(d),
        _ => std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"),
    }
    .join("mqtt-explorer")
}
