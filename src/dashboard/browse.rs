//! "Find streams" window of the video widget: find cameras on the network,
//! list their streams (ONVIF, or the usual addresses of common brands),
//! preview one and use it.

use super::*;
use crate::camera::{self, Camera, StreamInfo};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct ScanJob {
    done: bool,
    cameras: Vec<Camera>,
    note: String,
}

#[derive(Default)]
struct FindJob {
    done: bool,
    progress: String,
    streams: Vec<StreamInfo>,
    error: String,
    device: String,
}

struct Preview {
    url: String,
    cfg: WidgetCfg,
    st: WState,
}

#[derive(Default)]
struct Browser {
    open: bool,
    /// The pass this window was last drawn in: when the editor closes, the
    /// window stops being drawn, and closes too.
    last_pass: u64,
    focus_login: bool,
    host: String,
    port: u16,
    user: String,
    pass: String,
    xaddr: Option<String>,
    cameras: Vec<Camera>,
    scan_note: String,
    scan: Option<Arc<Mutex<ScanJob>>>,
    find: Option<Arc<Mutex<FindJob>>>,
    streams: Vec<StreamInfo>,
    find_note: String,
    find_error: String,
    preview: Option<Preview>,
}

thread_local! {
    static BROWSER: RefCell<Browser> = RefCell::new(Browser::default());
}

/// Open the window, starting from the widget's current URL.
pub fn open(url: &str) {
    BROWSER.with_borrow_mut(|b| {
        b.open = true;
        if let Some((host, port, _)) = camera::split_url(url, 554) {
            b.host = host;
            b.port = port;
        }
        if b.port == 0 {
            b.port = 554;
        }
        let (u, p) = camera::credentials(url);
        if !u.is_empty() {
            b.user = u;
            b.pass = p;
        }
    });
}

/// Draw the window if open; "Use" puts the chosen stream in `url`.
pub fn window(ctx: &egui::Context, url: &mut String) {
    // Drawn outside the RefCell borrow (inside it the window never showed).
    let mut taken = BROWSER.with_borrow_mut(std::mem::take);
    window_inner(ctx, url, &mut taken);
    BROWSER.with_borrow_mut(|b| *b = taken);
}

fn window_inner(ctx: &egui::Context, url: &mut String, b: &mut Browser) {
    {
        let now = now();
        let pass = ctx.cumulative_pass_nr();
        // The editor was closed in between: so is this window.
        if b.open && b.last_pass > 0 && pass > b.last_pass + 1 {
            b.open = false;
        }
        if !b.open {
            b.preview = None;
            b.last_pass = 0;
            return;
        }
        b.last_pass = pass;
        poll(b);
        let mut open = true;
        crate::popwin::Win::new("camera-browser", "Find camera streams")
            .size(700.0, 560.0)
            .fixed_height()
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| body(ui, b, url, now));
            });
        if !open {
            b.open = false;
            b.preview = None;
        }
        if b.scan.is_some() || b.find.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

fn poll(b: &mut Browser) {
    if let Some(job) = &b.scan {
        let j = job.lock().unwrap();
        b.scan_note = j.note.clone();
        if j.done {
            b.cameras = j.cameras.clone();
            drop(j);
            b.scan = None;
        }
    }
    if let Some(job) = &b.find {
        let j = job.lock().unwrap();
        b.find_note = j.progress.clone();
        b.streams = j.streams.clone();
        b.find_error = j.error.clone();
        if j.done {
            if !j.device.is_empty() {
                b.find_note = j.device.clone();
            }
            drop(j);
            b.find = None;
        }
    }
}

fn start_scan(b: &mut Browser, ctx: &egui::Context) {
    let job = Arc::new(Mutex::new(ScanJob::default()));
    b.scan = Some(job.clone());
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let base = camera::local_ipv4();
        job.lock().unwrap().note = match base {
            Some(ip) if camera::is_private(ip) => {
                let o = ip.octets();
                format!("Asking for ONVIF cameras and checking RTSP ports on {}.{}.{}.1\u{2013}254\u{2026}", o[0], o[1], o[2])
            }
            _ => "Asking for ONVIF cameras\u{2026}".into(),
        };
        let (onvif, ports) = std::thread::scope(|s| {
            let a = s.spawn(|| camera::onvif_discover(std::time::Duration::from_secs(3)));
            let p = s.spawn(move || base.map(|ip| camera::sweep_ports(ip, &[554, 8554])).unwrap_or_default());
            (a.join().unwrap_or_default(), p.join().unwrap_or_default())
        });
        let mut cams = onvif;
        for (ip, port) in ports {
            match cams.iter_mut().find(|c| c.ip == ip) {
                Some(c) => {
                    if c.rtsp_port.is_none() || port == 554 {
                        c.rtsp_port = Some(port);
                    }
                }
                None => cams.push(Camera { ip, rtsp_port: Some(port), ..Default::default() }),
            }
        }
        cams.sort_by_key(|c| c.ip);
        let mut j = job.lock().unwrap();
        j.note = match cams.len() {
            0 => "No cameras found. Type the camera's address below.".into(),
            1 => "1 camera found".into(),
            n => format!("{n} cameras found"),
        };
        j.cameras = cams;
        j.done = true;
        ctx.request_repaint();
    });
}

fn start_find(b: &mut Browser, ctx: &egui::Context) {
    let job = Arc::new(Mutex::new(FindJob::default()));
    b.find = Some(job.clone());
    b.streams.clear();
    b.find_error.clear();
    b.preview = None;
    let (host, port, user, pass, xaddr) = (b.host.trim().to_string(), b.port, b.user.clone(), b.pass.clone(), b.xaddr.clone());
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let set = |f: &dyn Fn(&mut FindJob)| {
            f(&mut job.lock().unwrap());
            ctx.request_repaint();
        };
        let result = camera::find_streams(&host, port, &user, &pass, xaddr, &|p: &str| set(&|j| j.progress = p.to_string()), &|s| {
            set(&|j| j.streams.push(s.clone()))
        });
        set(&|j| {
            match &result {
                Ok(device) => {
                    j.device = device.clone();
                    if j.streams.is_empty() {
                        j.error = "No streams found. Check the address and port, or the camera's manual for its RTSP path.".into();
                    }
                }
                Err(e) => j.error = e.clone(),
            }
            j.progress.clear();
            j.done = true;
        });
    });
}

/// The stream to suggest for a dashboard card: the smallest H.264 one of
/// at least 320 pixels across (cheap to decode, sharp enough).
fn suggested(streams: &[StreamInfo]) -> Option<usize> {
    let ok = |s: &&StreamInfo| s.ok && s.width >= 320;
    streams
        .iter()
        .enumerate()
        .filter(|(_, s)| ok(s) && s.codec == "H.264")
        .min_by_key(|(_, s)| s.width * s.height)
        .or_else(|| streams.iter().enumerate().filter(|(_, s)| ok(s)).min_by_key(|(_, s)| s.width * s.height))
        .map(|(i, _)| i)
}

fn body(ui: &mut egui::Ui, b: &mut Browser, url: &mut String, now: f64) {
    let weak = ui.visuals().weak_text_color();
    ui.horizontal(|ui| {
        if ui.add_enabled(b.scan.is_none(), egui::Button::new("Scan the network")).clicked() {
            start_scan(b, ui.ctx());
        }
        if b.scan.is_some() {
            ui.spinner();
        }
        ui.label(RichText::new(&b.scan_note).color(weak));
    });
    let mut pick = None;
    if !b.cameras.is_empty() {
        ui.label(RichText::new("Click a camera to list its streams (it may ask for its user and password first).").size(11.0).color(weak));
        egui::ScrollArea::vertical().id_salt("cams").max_height(150.0).show(ui, |ui| {
            egui::Grid::new("cam-list").num_columns(3).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
                for (i, c) in b.cameras.iter().enumerate() {
                    let desc = [c.name.as_str(), c.model.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" \u{b7} ");
                    let selected = b.host == c.ip.to_string();
                    let mut text = RichText::new(c.ip.to_string());
                    if selected {
                        text = text.strong();
                    }
                    if ui.selectable_label(selected, text).on_hover_text("List this camera's streams").clicked() {
                        pick = Some(i);
                    }
                    let mut tags = Vec::new();
                    if c.xaddr.is_some() {
                        tags.push("ONVIF".to_string());
                    }
                    if let Some(p) = c.rtsp_port {
                        tags.push(format!("RTSP :{p}"));
                    }
                    ui.label(RichText::new(format!("{desc}   {}", tags.join(", "))).color(weak));
                    if ui.add_enabled(b.find.is_none(), egui::Button::new("Streams\u{2026}")).clicked() {
                        pick = Some(i);
                    }
                    ui.end_row();
                }
            });
        });
    }
    if let Some(i) = pick {
        let c = b.cameras[i].clone();
        b.host = c.ip.to_string();
        b.port = c.rtsp_port.unwrap_or(554);
        b.xaddr = c.xaddr.clone();
        b.find_note.clear();
        if b.find.is_none() {
            start_find(b, ui.ctx());
        }
        if b.user.is_empty() || b.pass.is_empty() {
            b.focus_login = true;
        }
    }
    ui.separator();
    egui::Grid::new("cam-login").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label("Camera");
        ui.horizontal(|ui| {
            let r = ui.add(TextEdit::singleline(&mut b.host).hint_text("192.168.1.20").desired_width(170.0));
            if crate::util::hint_menu(&r, &mut b.host, "192.168.1.20") || r.changed() {
                b.xaddr = None;
            }
            ui.label("RTSP port");
            ui.add(egui::DragValue::new(&mut b.port).range(1..=65535));
        });
        ui.end_row();
        ui.label("User");
        ui.horizontal(|ui| {
            let u = ui.add(TextEdit::singleline(&mut b.user).hint_text("admin").desired_width(120.0));
            crate::util::hint_menu(&u, &mut b.user, "admin");
            ui.label("Password");
            let p = ui.add(TextEdit::singleline(&mut b.pass).password(true).desired_width(140.0));
            if std::mem::take(&mut b.focus_login) {
                if b.user.is_empty() { u.request_focus() } else { p.request_focus() }
            }
            // Enter in the password field lists the streams.
            if p.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && b.find.is_none() {
                b.focus_login = false;
                start_find(b, ui.ctx());
            }
        });
        ui.end_row();
    });
    ui.horizontal(|ui| {
        if ui.add_enabled(b.find.is_none() && !b.host.trim().is_empty(), egui::Button::new("Find streams")).clicked() {
            start_find(b, ui.ctx());
        }
        if b.find.is_some() {
            ui.spinner();
        }
        ui.label(RichText::new(&b.find_note).color(weak));
    });
    if !b.find_error.is_empty() {
        ui.colored_label(ui.visuals().warn_fg_color, &b.find_error);
    }

    if !b.streams.is_empty() {
        let best = suggested(&b.streams);
        let mut preview_req = None;
        let mut use_req = None;
        egui::Grid::new("cam-streams").num_columns(7).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
            for h in ["", "Stream", "Codec", "Size", "fps", "kbit/s", ""] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for (i, s) in b.streams.iter().enumerate() {
                if best == Some(i) {
                    ui.label(RichText::new("\u{2605}").color(Color32::from_rgb(0xf0, 0xb4, 0x29)))
                        .on_hover_text("Suggested for dashboard cards: the smallest H.264 stream, cheap to decode");
                } else {
                    ui.label("");
                }
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(&s.label).wrap_mode(egui::TextWrapMode::Extend));
                    ui.add(egui::Label::new(RichText::new(&s.url).size(10.0).color(weak)).wrap_mode(egui::TextWrapMode::Extend));
                });
                ui.label(&s.codec);
                ui.label(if s.width > 0 { format!("{}\u{d7}{}", s.width, s.height) } else { "?".into() });
                ui.label(if s.fps > 0.0 { format!("{}", s.fps) } else { String::new() });
                ui.label(if s.kbps > 0 { s.kbps.to_string() } else { String::new() });
                ui.horizontal(|ui| {
                    if s.ok {
                        if ui.button("Preview").clicked() {
                            preview_req = Some(i);
                        }
                        if ui.button("Use this stream").on_hover_text("Put this stream's URL, with the user and password, in the widget's Stream URL").clicked() {
                            use_req = Some(i);
                        }
                    } else {
                        ui.colored_label(ui.visuals().warn_fg_color, &s.status);
                    }
                });
                ui.end_row();
            }
        });
        if b.streams.iter().any(|s| s.codec == "H.265") {
            ui.label(RichText::new("H.265 streams decode slowly on a Raspberry Pi 3: prefer H.264 ones.").size(11.0).color(weak));
        }
        if let Some(i) = preview_req {
            let full = camera::with_credentials(&b.streams[i].url, &b.user, &b.pass);
            let cfg = WidgetCfg {
                id: u64::MAX - 7,
                kind: Kind::Video,
                title: b.streams[i].label.clone(),
                video_url: full.clone(),
                video_fps: 5,
                ..WidgetCfg::default()
            };
            b.preview = Some(Preview { url: full, cfg, st: WState::default() });
        }
        if let Some(i) = use_req {
            *url = camera::with_credentials(&b.streams[i].url, &b.user, &b.pass);
            b.open = false;
            b.preview = None;
        }
    }
    if let Some(p) = &mut b.preview {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Preview: {}", p.cfg.title)).strong());
            ui.label(RichText::new(video::redact(&p.url)).size(10.0).color(weak));
        });
        if ui.small_button("Stop preview").clicked() {
            b.preview = None;
            return;
        }
        let Some(p) = &mut b.preview else { return };
        let (r, _) = ui.allocate_exact_size(vec2(352.0, 198.0), Sense::hover());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        video::show(&mut child, &p.cfg, &mut p.st, now);
    }
}
