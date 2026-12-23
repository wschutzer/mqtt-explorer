//! The app's look: the Inter font, layered gray surfaces instead of lines,
//! soft corners and one accent color. Modeled on the Rerun viewer, a modern
//! egui app, so it costs no more to draw than egui's own look.

use egui::epaint::Shadow;
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Visuals};
use std::sync::Arc;

/// Semi-bold text, for headings and card titles.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// Fill of a dashboard card.
pub fn card_fill(v: &Visuals) -> Color32 {
    if v.dark_mode { DARK.card } else { LIGHT.card }
}

pub const CARD_RADIUS: u8 = 12;

/// A card's soft shadow (light theme only: dark cards stand out by color).
pub fn card_shadow(v: &Visuals) -> Option<Shadow> {
    (!v.dark_mode).then_some(Shadow { offset: [0, 1], blur: 6, spread: 0, color: Color32::from_black_alpha(22) })
}

struct Palette {
    /// Behind everything (panels).
    base: Color32,
    /// Windows, menus, tooltips.
    raised: Color32,
    card: Color32,
    /// Text fields, plot backgrounds.
    sunken: Color32,
    /// Buttons and other controls at rest, hovered, pressed.
    control: Color32,
    control_hover: Color32,
    control_press: Color32,
    /// Thin lines: separators, window outlines.
    line: Color32,
    text: Color32,
    text_strong: Color32,
    text_weak: Color32,
    accent: Color32,
    selection: Color32,
    faint: Color32,
    warn: Color32,
    error: Color32,
    shadow: Color32,
}

const DARK: Palette = Palette {
    base: Color32::from_rgb(0x11, 0x13, 0x16),
    raised: Color32::from_rgb(0x1a, 0x1d, 0x21),
    card: Color32::from_rgb(0x1c, 0x1f, 0x24),
    sunken: Color32::from_rgb(0x0b, 0x0c, 0x0e),
    control: Color32::from_rgb(0x2a, 0x2e, 0x35),
    control_hover: Color32::from_rgb(0x35, 0x3a, 0x42),
    control_press: Color32::from_rgb(0x40, 0x46, 0x50),
    line: Color32::from_rgb(0x2a, 0x2e, 0x35),
    text: Color32::from_rgb(0xd5, 0xd9, 0xe0),
    text_strong: Color32::from_rgb(0xf6, 0xf7, 0xf9),
    text_weak: Color32::from_rgb(0x8a, 0x91, 0x9c),
    accent: Color32::from_rgb(0x4c, 0x8d, 0xf6),
    selection: Color32::from_rgb(0x1f, 0x4a, 0x8f),
    faint: Color32::from_rgb(0x16, 0x18, 0x1c),
    warn: Color32::from_rgb(0xf0, 0xb4, 0x29),
    error: Color32::from_rgb(0xf0, 0x5a, 0x5a),
    shadow: Color32::from_black_alpha(90),
};

const LIGHT: Palette = Palette {
    base: Color32::from_rgb(0xf2, 0xf3, 0xf5),
    raised: Color32::from_rgb(0xff, 0xff, 0xff),
    card: Color32::from_rgb(0xff, 0xff, 0xff),
    sunken: Color32::from_rgb(0xf7, 0xf8, 0xfa),
    control: Color32::from_rgb(0xe6, 0xe8, 0xec),
    control_hover: Color32::from_rgb(0xdb, 0xde, 0xe3),
    control_press: Color32::from_rgb(0xcf, 0xd3, 0xd9),
    line: Color32::from_rgb(0xdf, 0xe2, 0xe7),
    text: Color32::from_rgb(0x2b, 0x30, 0x37),
    text_strong: Color32::from_rgb(0x0d, 0x0f, 0x12),
    text_weak: Color32::from_rgb(0x6b, 0x72, 0x7d),
    accent: Color32::from_rgb(0x25, 0x63, 0xeb),
    selection: Color32::from_rgb(0xc9, 0xdb, 0xfb),
    faint: Color32::from_rgb(0xf6, 0xf7, 0xf9),
    warn: Color32::from_rgb(0xb4, 0x6a, 0x00),
    error: Color32::from_rgb(0xd0, 0x30, 0x30),
    shadow: Color32::from_black_alpha(40),
};

/// Install fonts and both themes' styles.
pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("inter".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf"))));
    fonts.font_data.insert("inter-semibold".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf"))));
    let prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // Inter first; egui's own fonts after it, for symbols and emoji.
    let mut regular = vec!["inter".to_string()];
    regular.extend(prop.iter().cloned());
    let mut semi = vec!["inter-semibold".to_string()];
    semi.extend(prop.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(fonts);

    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            let p = if theme == Theme::Dark { &DARK } else { &LIGHT };
            s.text_styles = [
                (TextStyle::Small, FontId::proportional(11.0)),
                (TextStyle::Body, FontId::proportional(13.5)),
                (TextStyle::Button, FontId::proportional(13.5)),
                (TextStyle::Heading, semibold(17.0)),
                (TextStyle::Monospace, FontId::monospace(12.5)),
            ]
            .into();

            let sp = &mut s.spacing;
            sp.item_spacing = egui::vec2(8.0, 6.0);
            sp.button_padding = egui::vec2(10.0, 4.0);
            sp.interact_size.y = 24.0;
            sp.window_margin = Margin::same(12);
            sp.menu_margin = Margin::same(6);
            sp.menu_spacing = 2.0;
            sp.indent = 16.0;
            sp.slider_rail_height = 6.0;
            sp.combo_height = 300.0;
            sp.scroll = egui::style::ScrollStyle::thin();

            let v = &mut s.visuals;
            v.dark_mode = theme == Theme::Dark;
            v.panel_fill = p.base;
            v.window_fill = p.raised;
            v.window_stroke = Stroke::new(1.0_f32, p.line);
            v.window_corner_radius = CornerRadius::same(10);
            v.menu_corner_radius = CornerRadius::same(8);
            v.window_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: p.shadow };
            v.popup_shadow = Shadow { offset: [0, 3], blur: 10, spread: 0, color: p.shadow };
            v.window_highlight_topmost = false;
            v.extreme_bg_color = p.sunken;
            v.text_edit_bg_color = Some(p.sunken);
            v.faint_bg_color = p.faint;
            v.code_bg_color = p.control;
            v.hyperlink_color = p.accent;
            v.warn_fg_color = p.warn;
            v.error_fg_color = p.error;
            v.weak_text_color = Some(p.text_weak);
            v.selection.bg_fill = p.selection;
            v.selection.stroke = Stroke::new(1.0_f32, if v.dark_mode { p.accent.linear_multiply(1.2) } else { p.accent });
            v.slider_trailing_fill = true;
            v.striped = false;
            v.indent_has_left_vline = false;
            v.collapsing_header_frame = false;
            v.handle_shape = egui::style::HandleShape::Circle;
            v.interact_cursor = Some(egui::CursorIcon::PointingHand);
            v.text_cursor.stroke = Stroke::new(2.0_f32, p.accent);

            let r = CornerRadius::same(6);
            let w = &mut v.widgets;
            w.noninteractive.bg_fill = p.raised;
            w.noninteractive.weak_bg_fill = p.raised;
            w.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
            w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
            w.noninteractive.corner_radius = r;
            for (wv, fill) in [(&mut w.inactive, p.control), (&mut w.hovered, p.control_hover), (&mut w.active, p.control_press), (&mut w.open, p.control_hover)] {
                wv.bg_fill = fill;
                wv.weak_bg_fill = fill;
                wv.bg_stroke = Stroke::NONE;
                wv.corner_radius = r;
                wv.expansion = 0.0;
            }
            w.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
            w.hovered.fg_stroke = Stroke::new(1.5_f32, p.text_strong);
            w.active.fg_stroke = Stroke::new(2.0_f32, p.text_strong);
            w.open.fg_stroke = Stroke::new(1.0_f32, p.text_strong);
            // Text fields get a frame in the controls' color: invisible on
            // buttons (same as their fill), visible around a sunken field.
            w.inactive.bg_stroke = Stroke::new(1.0_f32, p.control);
            w.hovered.bg_stroke = Stroke::new(1.0_f32, p.line.linear_multiply(1.6));
            w.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fonts_parse() {
        for f in [&include_bytes!("../assets/fonts/Inter-Regular.ttf")[..], &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..]] {
            assert_eq!(&f[..4], &[0, 1, 0, 0]);
        }
    }
}

#[cfg(test)]
mod glyph_tests {
    use super::*;

    /// Every character the program writes (as `\u{…}` escapes or as such in
    /// its text, comments aside) must be in its fonts: a missing one shows
    /// as an empty box.
    #[test]
    fn every_symbol_has_a_glyph() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let mut chars = std::collections::BTreeMap::<char, String>::new();
        // The program's text and the manual (the Help tab uses these fonts too).
        let mut dirs = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src")), std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/docs"))];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                    continue;
                }
                if p.extension().is_none_or(|x| x != "rs" && x != "md") {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap();
                for (n, line) in text.lines().enumerate() {
                    let code = line.trim_start();
                    if code.starts_with("//") || code.starts_with("///") {
                        continue;
                    }
                    let code = code.split(" // ").next().unwrap_or(code);
                    let at = format!("{}:{}", p.file_name().unwrap().to_string_lossy(), n + 1);
                    let mut rest = code;
                    while let Some(i) = rest.find("\\u{") {
                        let r = &rest[i + 3..];
                        if let Some(end) = r.find('}') {
                            if let Some(c) = u32::from_str_radix(&r[..end], 16).ok().and_then(char::from_u32) {
                                chars.entry(c).or_insert_with(|| at.clone());
                            }
                        }
                        rest = &rest[i + 3..];
                    }
                    for c in code.chars().filter(|c| !c.is_ascii()) {
                        chars.entry(c).or_insert_with(|| at.clone());
                    }
                }
            }
        }
        // A glyph's pixels in the font atlas, as egui draws it.
        let pixels = |c: char, font: &FontId| -> Option<Vec<bool>> {
            let g = ctx.fonts(|f| f.layout_no_wrap(c.to_string(), font.clone(), Color32::WHITE));
            let uv = g.rows.first()?.glyphs.first()?.uv_rect;
            let img = ctx.fonts(|f| f.image());
            let (w, [x0, y0], [x1, y1]) = (img.size[0], uv.min, uv.max);
            let mut out = Vec::new();
            for y in y0 as usize..y1 as usize {
                for x in x0 as usize..x1 as usize {
                    out.push(img.pixels[y * w + x].a() > 100);
                }
            }
            Some(out)
        };
        let fonts = [FontId::proportional(13.5), FontId::monospace(12.5)];
        // egui's stand-in for missing characters: an empty square.
        let boxes: Vec<Option<Vec<bool>>> = fonts.iter().map(|f| pixels('\u{25fb}', f)).collect();
        let missing: Vec<String> = chars
            .iter()
            .filter(|(c, _)| !c.is_control() && !c.is_whitespace() && **c != '\u{fe0f}' && **c != '\u{25fb}')
            // The power symbol isn't in the fonts: paint_icon draws it.
            .filter(|(c, _)| **c != '\u{23fb}')
            .filter(|(c, _)| {
                // Proportional: the font of labels, buttons and menus.
                fonts.iter().zip(&boxes).take(1).all(|(f, bx)| {
                    let has = ctx.fonts(|fs| fs.has_glyph(f, **c));
                    !has || pixels(**c, f) == *bx
                })
            })
            .map(|(c, at)| format!("U+{:04X} {c} ({at})", *c as u32))
            .collect();
        assert!(missing.is_empty(), "no glyph for:\n{}", missing.join("\n"));
    }
}

