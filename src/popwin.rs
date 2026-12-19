//! Pop-up windows: separate desktop windows (egui viewports) when the
//! setting allows and the platform can, egui windows inside the main
//! window otherwise.

use egui::{Context, Id, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId};

pub struct Win<'a> {
    id: Id,
    title: String,
    size: [f32; 2],
    open: Option<&'a mut bool>,
    resizable: bool,
    /// Fit the desktop window's height to its contents when it opens.
    fit: bool,
}

impl<'a> Win<'a> {
    pub fn new(id: impl std::hash::Hash, title: impl Into<String>) -> Self {
        Win { id: Id::new(("popwin", id)), title: title.into(), size: [460.0, 360.0], open: None, resizable: true, fit: true }
    }
    pub fn size(mut self, w: f32, h: f32) -> Self {
        self.size = [w, h];
        self
    }
    pub fn open(mut self, open: &'a mut bool) -> Self {
        self.open = Some(open);
        self
    }
    /// Keep the given height instead of fitting the contents (for windows
    /// whose contents fill whatever space they get, like a video).
    pub fn fixed_height(mut self) -> Self {
        self.fit = false;
        self
    }

    pub fn show(self, ctx: &Context, add: impl FnOnce(&mut egui::Ui)) {
        let Win { id, title, size, mut open, resizable, fit } = self;
        if open.as_deref() == Some(&false) {
            return;
        }
        let mut add = Some(add);
        let vid = ViewportId(id);
        let builder = ViewportBuilder::default()
            .with_title(title.clone())
            .with_app_id("mqtt-explorer")
            .with_inner_size(size)
            .with_min_inner_size([220.0, 120.0])
            .with_resizable(resizable);
        ctx.show_viewport_immediate(vid, builder, |ctx, class| {
            if class == ViewportClass::Embedded {
                let mut w = egui::Window::new(&title).id(id).collapsible(false).resizable(resizable).default_width(size[0]);
                if let Some(o) = open.as_deref_mut() {
                    w = w.open(o);
                }
                w.show(ctx, |ui| {
                    if let Some(add) = add.take() {
                        add(ui)
                    }
                });
                return;
            }
            let frame = egui::Frame::central_panel(&ctx.style()).fill(ctx.style().visuals.window_fill).inner_margin(12);
            let r = egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
                if let Some(add) = add.take() {
                    add(ui)
                }
                ui.min_rect().height()
            });
            // (frames shown, main window pass): counting starts over when
            // the window was not shown in the previous pass.
            let pass = ctx.cumulative_pass_nr_for(ViewportId::ROOT);
            let frames = ctx.memory_mut(|m| {
                let (n, last) = m.data.get_temp_mut_or_default::<(u32, u64)>(id.with("frames"));
                if *last + 1 < pass {
                    *n = 0;
                }
                *last = pass;
                *n += 1;
                *n
            });
            // A new window comes to the front.
            if frames == 2 {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            // Fit the height to the contents during the first frames.
            if fit {
                if (2..=4).contains(&frames) {
                    let want = r.inner + 24.0;
                    // (Wayland tells no window positions, so no inner_rect.)
                    let have = Some(ctx.screen_rect().size());
                    let monitor = ctx.input(|i| i.viewport().monitor_size);
                    let cap = monitor.map_or(900.0, |m| m.y * 0.85);
                    if let Some(have) = have {
                        let want = want.clamp(120.0, cap);
                        if (have.y - want).abs() > 4.0 {
                            ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(have.x, want)));
                        }
                    }
                }
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                if let Some(o) = open.as_deref_mut() {
                    *o = false;
                }
            }
        });
    }
}

/// Whether `ui` is in a desktop window of its own (not the main window).
pub fn in_own_window(ui: &egui::Ui) -> bool {
    ui.ctx().viewport_id() != ViewportId::ROOT
}
