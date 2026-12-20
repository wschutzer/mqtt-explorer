//! Video widget: an RTSP camera, an MJPEG stream, or anything ffmpeg can open.
//! H.264 and MJPEG cameras are decoded built in (see native.rs); the rest by
//! an `ffmpeg` child process, scaled by ffmpeg to the card's size and read as
//! raw RGBA frames. The stream runs only while the card's switch is on and the
//! card is drawn; with it off, "Grab" fetches a single frame.

use super::*;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Largest frame asked from ffmpeg (pixels).
const MAX_W: f32 = 1920.0;
const MAX_H: f32 = 1080.0;
/// The reader stops a stream nobody has drawn for this long (window hidden).
pub const UNSEEN_S: f64 = 3.0;

/// What a decoder thread and the card share.
#[derive(Default)]
pub struct Shared {
    /// Newest frame not shown yet.
    pub frame: Mutex<Option<Vec<u8>>>,
    pub frames: AtomicU64,
    /// When the card last drew it (f64 bits).
    pub seen: AtomicU64,
    /// Last error message.
    pub error: Mutex<String>,
    pub done: AtomicBool,
    /// Stopped because nobody was looking, not because of an error.
    pub idle: AtomicBool,
    /// The card is done with the stream: the built-in decoder stops.
    pub stop: AtomicBool,
    /// The built-in decoder can't play this stream (why): ffmpeg should.
    pub fallback: Mutex<Option<String>>,
    /// What the built-in decoder is decoding, for the hover text.
    pub decoder: Mutex<String>,
}

struct Stream {
    /// None: the built-in decoder.
    child: Option<Child>,
    shared: Arc<Shared>,
    size: [usize; 2],
    /// URL and settings it was started with.
    key: String,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(c) = self.child.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[derive(Default)]
pub struct VideoState {
    stream: Option<Stream>,
    tex: Option<egui::TextureHandle>,
    /// Failed starts in a row, for the retry delay.
    fails: u32,
    retry_at: f64,
    /// The hardware decoder did not work for this widget: use software.
    hw_failed: bool,
    /// Which decoder the running stream uses, for the hover text.
    decoder: String,
    /// The built-in decoder can't play this stream (why): ffmpeg plays it.
    native_failed: Option<String>,
    /// Built-in starts in a row that showed nothing.
    native_misses: u32,
    status: String,
    /// Shown large in a window.
    big: bool,
    big_rect: Option<Rect>,
    /// A different size was wanted since this time (restart once it settles).
    resize_since: Option<f64>,
    /// When the card was last drawn.
    pub drawn: f64,
    /// The feed runs. Off (the default) holds no stream, decoder or connection.
    on: bool,
    /// Fetching one frame while the feed is off: started at this time.
    grab: Option<f64>,
}

/// Longest wait for a grabbed frame (connect, then the first keyframe).
const GRAB_S: f64 = 25.0;

/// Stop the streams of cards that were not drawn this frame (another
/// dashboard or tab is showing).
pub fn sweep(states: &mut HashMap<u64, WState>, now: f64) {
    for st in states.values_mut() {
        if let Some(v) = st.video.as_mut() {
            if v.stream.is_some() && now - v.drawn > 0.5 {
                v.stream = None;
                v.grab = None;
                v.big = false;
            }
        }
    }
}

/// `rtsp://user:pass@host/…` with the password replaced by `***`.
pub fn redact(url: &str) -> String {
    match password_span(url) {
        Some((a, b)) => format!("{}***{}", &url[..a], &url[b..]),
        None => url.to_string(),
    }
}

/// The URL without its password (the user name stays).
pub fn strip_password(url: &str) -> String {
    match password_span(url) {
        Some((a, b)) => format!("{}{}", &url[..a - 1], &url[b..]),
        None => url.to_string(),
    }
}

/// Byte range of the password in `scheme://user:pass@host`.
fn password_span(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://")? + 3;
    let rest = &url[start..];
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let at = rest[..auth_end].rfind('@')?;
    let colon = rest[..at].find(':')?;
    Some((start + colon + 1, start + at))
}

/// `text` with the password of `url` hidden, wherever the URL appears.
pub fn redact_in(text: &str, url: &str) -> String {
    match password_span(url) {
        Some((a, b)) if b > a => text.replace(url, &redact(url)).replace(&url[a..b], "***"),
        _ => text.to_string(),
    }
}

/// Is there an ffmpeg to fall back on?
fn have_ffmpeg() -> bool {
    static HAVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAVE.get_or_init(|| {
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("ffmpeg").is_file()))
    })
}

/// Copies of widgets for sharing: camera passwords left out.
pub fn without_secrets(widgets: &mut [WidgetCfg]) {
    for w in widgets.iter_mut().filter(|w| w.kind == Kind::Video) {
        w.video_url = strip_password(&w.video_url);
    }
}

fn spawn(ctx: &egui::Context, cfg: &WidgetCfg, url: &str, key: String, size: [usize; 2], hw: bool, now: f64) -> Result<Stream, String> {
    let [w, h] = size;
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("rtsp") {
        cmd.args(["-rtsp_transport", if cfg.video_udp { "udp" } else { "tcp" }, "-timeout", "10000000"]);
    } else if !lower.contains("://") {
        // A file: play it at its own pace, looping.
        cmd.args(["-re", "-stream_loop", "-1"]);
    }
    if lower.contains("://") {
        // Live: time frames by arrival. Cameras' own timestamps jump around,
        // and the frame rate filter then holds, repeats or skips frames.
        cmd.args(["-use_wallclock_as_timestamps", "1"]);
    }
    cmd.args(["-fflags", "nobuffer", "-flags", "low_delay"]);
    if hw {
        cmd.args(["-c:v", "h264_v4l2m2m"]);
    }
    cmd.arg("-i").arg(url);
    let fit = if cfg.video_stretch {
        format!("scale={w}:{h}")
    } else {
        // Scale between "fits inside" (t = 0) and "covers" (t = 1), crop
        // what sticks out, pad what is missing.
        let t = crop_of(cfg);
        let k = format!("min({w}/iw\\,{h}/ih)*pow(max({w}/iw\\,{h}/ih)/min({w}/iw\\,{h}/ih)\\,{t:.3})");
        format!(
            "scale=w='2*trunc(iw*{k}/2)':h='2*trunc(ih*{k}/2)',crop='min(iw,{w})':'min(ih,{h})',format=rgba,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black@0"
        )
    };
    let vf = format!("fps={},{fit},format=rgba", cfg.video_fps.clamp(1, 30));
    cmd.args(["-an", "-sn", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // ffmpeg goes away with us, even if we crash.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "ffmpeg is not installed (sudo apt install ffmpeg)".to_string()
        } else {
            format!("Can't start ffmpeg: {e}")
        }
    })?;
    let shared = Arc::new(Shared::default());
    shared.seen.store(now.to_bits(), Ordering::Relaxed);

    let mut out = child.stdout.take().expect("piped");
    let sh = shared.clone();
    let ctx2 = ctx.clone();
    std::thread::Builder::new()
        .name("video".into())
        .spawn(move || {
            let len = w * h * 4;
            let mut buf = vec![0u8; len];
            while out.read_exact(&mut buf).is_ok() {
                let spare = sh.frame.lock().unwrap().replace(std::mem::take(&mut buf));
                buf = spare.filter(|b| b.len() == len).unwrap_or_else(|| vec![0u8; len]);
                sh.frames.fetch_add(1, Ordering::Relaxed);
                ctx2.request_repaint();
                if crate::util::now() - f64::from_bits(sh.seen.load(Ordering::Relaxed)) > UNSEEN_S {
                    // Nobody is looking (window hidden): closing the pipe ends ffmpeg.
                    sh.idle.store(true, Ordering::Relaxed);
                    break;
                }
            }
            sh.done.store(true, Ordering::Relaxed);
            ctx2.request_repaint();
        })
        .map_err(|e| e.to_string())?;

    let err = child.stderr.take().expect("piped");
    let sh = shared.clone();
    let secret = url.to_string();
    let _ = std::thread::Builder::new().name("video-log".into()).spawn(move || {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            let line = line.trim();
            if !line.is_empty() {
                // ffmpeg may print the URL: never show its password.
                let clean = redact_in(line, &secret);
                *sh.error.lock().unwrap() = clean;
            }
        }
    });
    Ok(Stream { child: Some(child), shared, size, key })
}

fn spawn_native(ctx: &egui::Context, cfg: &WidgetCfg, url: &str, key: String, size: [usize; 2], now: f64) -> Result<Stream, String> {
    let shared = Arc::new(Shared::default());
    shared.seen.store(now.to_bits(), Ordering::Relaxed);
    let job = super::native::Job {
        url: url.to_string(),
        udp: cfg.video_udp,
        fps: cfg.video_fps,
        fit: super::native::Fit { crop: crop_of(cfg), stretch: cfg.video_stretch },
        size,
    };
    super::native::spawn(ctx, job, shared.clone())?;
    Ok(Stream { child: None, shared, size, key })
}

/// How much to crop: 0 = whole picture, 1 = fill.
fn crop_of(cfg: &WidgetCfg) -> f32 {
    if cfg.video_fill { 1.0 } else { cfg.video_crop.clamp(0.0, 1.0) }
}

fn retry_delay(fails: u32) -> f64 {
    (2f64.powi(fails.min(5) as i32)).min(30.0)
}

/// Pixel size to ask ffmpeg for, for a rectangle on screen.
fn pixels(rect: Rect, ppp: f32) -> [usize; 2] {
    let k = (MAX_W / (rect.width() * ppp)).min(MAX_H / (rect.height() * ppp)).min(1.0);
    let w = ((rect.width() * ppp * k).round() as usize).max(32) & !1;
    let h = ((rect.height() * ppp * k).round() as usize).max(32) & !1;
    [w, h]
}

fn near(a: [usize; 2], b: [usize; 2]) -> bool {
    let d = |x: usize, y: usize| (x as f32 - y as f32).abs() / (y as f32).max(1.0);
    d(a[0], b[0]) < 0.12 && d(a[1], b[1]) < 0.12
}

pub fn show(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, now: f64) {
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
    let url = st.url_override.clone().unwrap_or_else(|| cfg.video_url.trim().to_string());
    let key = format!(
        "{url}|{}|{}|{:.2}|{}|{}|{}",
        cfg.video_udp, cfg.video_fps, crop_of(cfg), cfg.video_stretch, cfg.video_hw, cfg.video_ffmpeg
    );
    let vs = st.video.get_or_insert_with(VideoState::default);
    vs.drawn = now;
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), Color32::from_gray(12));
    let weak = ui.visuals().weak_text_color();
    if url.is_empty() {
        p.text(rect.center(), Align2::CENTER_CENTER, "Set the stream URL in the settings", FontId::proportional(12.0), weak);
        vs.stream = None;
        return;
    }
    if resp.clicked() {
        vs.big = !vs.big;
    }
    if !vs.on && vs.grab.is_none() {
        // Off: nothing runs. The last grabbed frame stays on the card.
        vs.stream = None;
        vs.resize_since = None;
        if vs.tex.is_none() {
            vs.status.clear();
        }
        finish(ui, cfg, vs, rect, &p, &resp, true, now);
        return;
    }
    if vs.grab.is_some_and(|t| now - t > GRAB_S) {
        vs.stream = None;
        vs.grab = None;
        vs.status = "No picture came \u{2013} try again".into();
        finish(ui, cfg, vs, rect, &p, &resp, true, now);
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let want = pixels(if vs.big { vs.big_rect.unwrap_or(rect) } else { rect }, ppp);

    // A finished stream: an error, or stopped while nobody looked.
    if vs.stream.as_ref().is_some_and(|s| s.shared.done.load(Ordering::Relaxed)) {
        let s = vs.stream.take().unwrap();
        let frames = s.shared.frames.load(Ordering::Relaxed);
        let err = s.shared.error.lock().unwrap().clone();
        let idle = s.shared.idle.load(Ordering::Relaxed);
        let fallback = s.shared.fallback.lock().unwrap().take();
        let native = s.child.is_none();
        drop(s);
        if native && frames == 0 && !idle {
            vs.native_misses += 1;
        }
        if idle {
            vs.retry_at = now;
        } else if let Some(why) = fallback {
            // Not for the built-in decoder: ffmpeg, at once.
            vs.native_failed = Some(why);
            vs.retry_at = now;
        } else if native && vs.native_misses >= 3 && have_ffmpeg() && !super::native::final_error(&err) {
            // Three tries and nothing: perhaps ffmpeg gets along with this camera.
            vs.native_failed = Some(if err.is_empty() { "the built-in decoder showed nothing".into() } else { err });
            vs.retry_at = now;
        } else if frames == 0 && !vs.hw_failed && cfg.video_hw {
            // Perhaps not H.264, or no hardware decoder here: software from now on.
            vs.hw_failed = true;
            vs.retry_at = now;
        } else if vs.grab.is_some() {
            // A single frame: no retries.
            vs.grab = None;
            vs.status = if err.is_empty() { "No picture came".to_string() } else { err };
        } else {
            vs.fails = if frames > 0 { 1 } else { vs.fails + 1 };
            vs.retry_at = now + retry_delay(vs.fails);
            let why = if err.is_empty() { "the stream ended".to_string() } else { err };
            vs.status = format!("{} \u{2013} retrying", why);
        }
    }
    // Restart for a new URL at once, for a new size once it has settled.
    if let Some(s) = &vs.stream {
        if s.key != key {
            vs.stream = None;
            vs.retry_at = now;
            vs.native_failed = None;
            vs.native_misses = 0;
        } else if !near(s.size, want) {
            let since = *vs.resize_since.get_or_insert(now);
            if now - since > 0.6 {
                vs.stream = None;
                vs.retry_at = now;
                vs.resize_since = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            }
        } else {
            vs.resize_since = None;
        }
    }
    if vs.stream.is_none() && (vs.on || vs.grab.is_some()) {
        if now >= vs.retry_at || vs.grab.is_some() {
            let native = !cfg.video_ffmpeg && !cfg.video_hw && vs.native_failed.is_none() && super::native::can_try(&url);
            let hw = cfg.video_hw && !vs.hw_failed;
            let started = if native { spawn_native(ui.ctx(), cfg, &url, key, want, now) } else { spawn(ui.ctx(), cfg, &url, key, want, hw, now) };
            match started {
                Ok(s) => {
                    vs.stream = Some(s);
                    vs.decoder = if native {
                        String::new()
                    } else {
                        let how = if hw {
                            "hardware"
                        } else if cfg.video_hw {
                            "software (the hardware decoder did not work for this stream)"
                        } else {
                            "software"
                        };
                        match &vs.native_failed {
                            Some(why) => format!("ffmpeg, {how} \u{2013} {why}"),
                            None => format!("ffmpeg, {how}"),
                        }
                    };
                    if vs.grab.is_some() {
                        vs.status = "Grabbing a frame\u{2026}".into();
                    } else if vs.tex.is_none() {
                        vs.status = "Connecting\u{2026}".into();
                    }
                }
                Err(e) => {
                    vs.grab = None;
                    vs.fails += 1;
                    vs.retry_at = now + retry_delay(vs.fails).max(10.0);
                    vs.status = match (&vs.native_failed, have_ffmpeg()) {
                        // Can't play it built in, and there is no ffmpeg.
                        (Some(why), false) => format!("Can't show this stream: {why}. Installing ffmpeg would help (sudo apt install ffmpeg)."),
                        _ => e,
                    };
                }
            }
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((vs.retry_at - now).clamp(0.1, 30.0)));
        }
    }

    // New frame to the texture.
    let mut got = false;
    if let Some(s) = &vs.stream {
        s.shared.seen.store(now.to_bits(), Ordering::Relaxed);
        let frame = s.shared.frame.lock().unwrap().take();
        if let Some(frame) = frame {
            let img = egui::ColorImage::from_rgba_unmultiplied(s.size, &frame);
            match &mut vs.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => vs.tex = Some(ui.ctx().load_texture(format!("video-{}", cfg.id), img, egui::TextureOptions::LINEAR)),
            }
            vs.fails = 0;
            vs.native_misses = 0;
            vs.status.clear();
            got = true;
        }
    }
    if got && vs.grab.take().is_some() && !vs.on {
        // Got the frame: let go of the camera.
        vs.stream = None;
    }
    if vs.grab.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    finish(ui, cfg, vs, rect, &p, &resp, !vs.on, now);
}

/// Small on/off switch.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (r, mut resp) = ui.allocate_exact_size(vec2(30.0, 16.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let track = if *on { ui.visuals().selection.bg_fill } else { Color32::from_gray(if resp.hovered() { 95 } else { 75 }) };
    ui.painter().rect_filled(r, CornerRadius::same(8), track);
    let x = egui::lerp((r.left() + 8.0)..=(r.right() - 8.0), t);
    ui.painter().circle_filled(pos2(x, r.center().y), 6.0, Color32::from_gray(240));
    resp
}

/// The feed switch and "Grab", bottom left on the card: always while the
/// feed is off, on hover while it runs.
fn controls(ui: &mut egui::Ui, rect: Rect, id: u64, vs: &mut VideoState, hovered: bool, now: f64) {
    if (vs.on && !hovered && vs.grab.is_none()) || rect.height() < 40.0 || rect.width() < 80.0 {
        return;
    }
    let area = Rect::from_min_size(rect.left_bottom() + vec2(6.0, -28.0), vec2(rect.width() - 12.0, 22.0));
    let mut bar = ui.new_child(egui::UiBuilder::new().id_salt(("video-ctl", id)).max_rect(area).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let bg = bar.painter().add(Shape::Noop);
    bar.add_space(6.0);
    let was = vs.on;
    toggle(&mut bar, &mut vs.on).on_hover_text(if vs.on { "Feed on \u{2013} click to stop it" } else { "Feed off \u{2013} click to start it" });
    bar.label(egui::RichText::new(if vs.on { "On" } else { "Off" }).size(11.0).color(Color32::from_gray(220)));
    if !vs.on {
        let busy = vs.grab.is_some();
        let b = bar
            .add_enabled(!busy, egui::Button::new(egui::RichText::new(if busy { "Grabbing\u{2026}" } else { "Grab frame" }).size(11.0)).small())
            .on_hover_text("Fetch and show a single frame");
        if b.clicked() {
            vs.grab = Some(now);
            vs.retry_at = now;
            ui.ctx().request_repaint();
        }
    }
    bar.add_space(6.0);
    let used = Rect::from_min_max(area.min, pos2(bar.min_rect().right(), area.bottom()));
    bar.painter().set(bg, Shape::rect_filled(used, CornerRadius::same(11), Color32::from_black_alpha(170)));
    if was != vs.on {
        ui.ctx().request_repaint();
        vs.stream = None;
        vs.grab = None;
        vs.retry_at = now;
        vs.fails = 0;
        vs.status.clear();
        if !vs.on {
            // Off: let go of everything, the picture too.
            vs.tex = None;
            vs.big = false;
        }
    }
}

fn draw_tex(p: &Painter, r: Rect, tex: &egui::TextureHandle) {
    let ts = tex.size_vec2();
    let k = (r.width() / ts.x).min(r.height() / ts.y);
    let dst = Rect::from_center_size(r.center(), ts * k);
    p.image(tex.id(), dst, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// The picture, status, hover text and large view.
#[allow(clippy::too_many_arguments)]
fn finish(ui: &mut egui::Ui, cfg: &WidgetCfg, vs: &mut VideoState, rect: Rect, p: &Painter, resp: &egui::Response, off: bool, now: f64) {
    if let Some(t) = &vs.tex {
        draw_tex(p, rect, t);
    } else if off && vs.status.is_empty() && vs.grab.is_none() {
        let weak = ui.visuals().weak_text_color();
        p.text(rect.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, "Feed off", FontId::proportional(13.0), weak);
    }
    if !vs.status.is_empty() {
        let font = FontId::proportional(11.0);
        let g = p.layout(vs.status.clone(), font, Color32::from_gray(220), rect.width() - 16.0);
        let box_ = Rect::from_center_size(rect.center(), g.size() + vec2(12.0, 8.0));
        p.rect_filled(box_, CornerRadius::same(4), Color32::from_black_alpha(170));
        p.galley(box_.min + vec2(6.0, 4.0), g, Color32::from_gray(220));
    }
    // Last, so the picture never covers them.
    controls(ui, rect, cfg.id, vs, resp.hovered() || resp.contains_pointer(), now);
    if resp.hovered() {
        let click = if vs.big { "Click to close the large view" } else { "Click to view large" };
        let click = if off && vs.tex.is_some() { format!("{click}\nFeed off \u{2013} showing a grabbed frame") } else { click.to_string() };
        let decoder = match &vs.stream {
            Some(s) if s.child.is_none() => s.shared.decoder.lock().unwrap().clone(),
            _ => vs.decoder.clone(),
        };
        resp.clone().on_hover_text(if decoder.is_empty() { click } else { format!("{click}\nDecoding: {decoder}") });
    }

    if vs.big {
        let mut open = true;
        let title = if cfg.title.trim().is_empty() { "Video".to_string() } else { cfg.title.clone() };
        let tex = vs.tex.clone();
        let mut big_rect = None;
        crate::popwin::Win::new(("video-big", cfg.id), title)
            .size(800.0, 470.0)
            .fixed_height()
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                let (r, _) = ui.allocate_exact_size(ui.available_size().max(vec2(160.0, 90.0)), Sense::hover());
                ui.painter().rect_filled(r, 0.0, Color32::BLACK);
                if let Some(t) = &tex {
                    draw_tex(ui.painter(), r, t);
                }
                big_rect = Some(r);
            });
        if !open {
            vs.big = false;
            vs.big_rect = None;
        } else if big_rect.is_some() {
            vs.big_rect = big_rect;
        }
    }
}

pub fn editor_rows(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    ui.label("Stream URL");
    ui.vertical(|ui| {
        ui.add(
            TextEdit::singleline(&mut c.video_url)
                .hint_text("rtsp://user:password@camera:554/stream2")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text(
            "RTSP (H.264 or MJPEG) and HTTP MJPEG streams or JPEG snapshots play built in.\n\
             H.265, HLS, HTTPS and video files need ffmpeg (sudo apt install ffmpeg).\n\
             The password is left out when the dashboard is exported or shared.",
        );
        if ui.button("Find streams\u{2026}").on_hover_text("Look for cameras on the network and list their streams").clicked() {
            super::browse::open(&c.video_url);
        }
    });
    ui.end_row();
    ui.label("RTSP transport");
    ui.horizontal(|ui| {
        ui.radio_value(&mut c.video_udp, false, "TCP");
        ui.radio_value(&mut c.video_udp, true, "UDP");
        ui.label(RichText::new("TCP is more reliable over Wi-Fi").weak());
    });
    ui.end_row();
    ui.label("Frame rate");
    ui.add(egui::DragValue::new(&mut c.video_fps).range(1..=30).suffix(" fps"))
        .on_hover_text("Fewer frames use less CPU");
    ui.end_row();
    if c.video_fill {
        c.video_fill = false;
        c.video_crop = 1.0;
    }
    ui.label("Picture");
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            let whole = !c.video_stretch && c.video_crop <= 0.0;
            let fill = !c.video_stretch && c.video_crop >= 1.0;
            if ui.radio(whole, "Whole picture").on_hover_text("Black bars where the shapes differ").clicked() {
                c.video_stretch = false;
                c.video_crop = 0.0;
            }
            if ui.radio(fill, "Fill (crop the edges)").clicked() {
                c.video_stretch = false;
                c.video_crop = 1.0;
            }
            if ui.radio(c.video_stretch, "Stretch").on_hover_text("Fill the card with the whole picture, distorted").clicked() {
                c.video_stretch = true;
            }
        });
        if !c.video_stretch {
            ui.horizontal(|ui| {
                let mut pct = (c.video_crop * 100.0).round();
                if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).step_by(5.0).suffix(" %")).changed() {
                    c.video_crop = pct / 100.0;
                }
                ui.label(RichText::new("crop: 0 % shows it all, 100 % fills the card").weak());
            });
        }
    });
    ui.end_row();
    if c.video_hw {
        c.video_ffmpeg = true;
    }
    ui.label("Decoder");
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.radio_value(&mut c.video_ffmpeg, false, "Built-in").on_hover_text(
                "H.264 and MJPEG, without ffmpeg. Other streams (H.265, HLS, files)\n\
                 go to ffmpeg by themselves, if it is installed.",
            );
            ui.radio_value(&mut c.video_ffmpeg, true, "ffmpeg").on_hover_text("Always use ffmpeg (it must be installed)");
        });
        if c.video_ffmpeg {
            ui.checkbox(&mut c.video_hw, "Hardware H.264 decoder (Raspberry Pi)").on_hover_text(
                "Worth trying for big streams (1080p, High profile). On a Pi 3, copying the frames out of\n\
                 the decoder can cost more CPU than decoding small streams in software, so compare in top.\n\
                 Falls back to software decoding by itself if the stream or the machine can't use it.",
            );
        } else {
            c.video_hw = false;
        }
    });
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords() {
        let u = "rtsp://admin:s3cr:et@10.0.0.5:554/stream2";
        assert_eq!(redact(u), "rtsp://admin:***@10.0.0.5:554/stream2");
        assert_eq!(strip_password(u), "rtsp://admin@10.0.0.5:554/stream2");
        assert_eq!(redact("rtsp://cam/x@y"), "rtsp://cam/x@y");
        assert_eq!(strip_password("http://user@cam/"), "http://user@cam/");
        assert_eq!(pixels(Rect::from_min_size(pos2(0.0, 0.0), vec2(301.0, 3000.0)), 1.0)[1], 1080);
    }

    /// Drives a card headless against a camera named by CAM_URL (manual check).
    #[test]
    #[ignore]
    fn switch_and_grab() {
        let url = std::env::var("CAM_URL").unwrap();
        let ctx = egui::Context::default();
        let mut cfg = WidgetCfg::new(Kind::Video, 7);
        cfg.video_url = url;
        let mut st = WState::default();
        let mut area = Rect::NOTHING;
        let mut frame = |st: &mut WState, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    area = ui.available_rect_before_wrap();
                    show(ui, &cfg, st, crate::util::now());
                });
            });
            area
        };
        let click = |p: Pos2| {
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() },
                egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() },
            ]
        };
        let wait = |st: &mut WState, frame: &mut dyn FnMut(&mut WState, Vec<egui::Event>) -> Rect, what: &str, cond: &dyn Fn(&VideoState) -> bool| {
            for _ in 0..300 {
                frame(st, vec![]);
                if cond(st.video.as_ref().unwrap()) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("timed out: {what}; status {:?}", st.video.as_ref().unwrap().status);
        };
        let r = frame(&mut st, vec![]);
        frame(&mut st, vec![]);
        let v = st.video.as_ref().unwrap();
        assert!(!v.on && v.stream.is_none() && v.tex.is_none(), "starts off, idle");
        let toggle_at = r.left_bottom() + vec2(6.0 + 6.0 + 15.0, -17.0);
        let grab_at = r.left_bottom() + vec2(110.0, -17.0);
        // Grab one frame.
        frame(&mut st, click(grab_at));
        frame(&mut st, vec![]);
        assert!(st.video.as_ref().unwrap().grab.is_some(), "grab started");
        wait(&mut st, &mut frame, "grabbed frame", &|v| v.tex.is_some() && v.grab.is_none());
        let v = st.video.as_ref().unwrap();
        assert!(v.stream.is_none(), "released after the grab");
        eprintln!("grab ok: {:?}", v.tex.as_ref().unwrap().size());
        // Switch on: frames keep coming.
        frame(&mut st, click(toggle_at));
        frame(&mut st, vec![]);
        assert!(st.video.as_ref().unwrap().on, "switched on");
        wait(&mut st, &mut frame, "stream", &|v| v.stream.as_ref().is_some_and(|s| s.shared.frames.load(Ordering::Relaxed) > 5));
        let shared = st.video.as_ref().unwrap().stream.as_ref().unwrap().shared.clone();
        // Hover so the switch shows, then switch off.
        frame(&mut st, vec![egui::Event::PointerMoved(toggle_at)]);
        frame(&mut st, click(toggle_at));
        frame(&mut st, vec![]);
        let v = st.video.as_ref().unwrap();
        assert!(!v.on && v.stream.is_none() && v.tex.is_none(), "off releases all");
        assert!(shared.stop.load(Ordering::Relaxed));
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(Arc::strong_count(&shared), 1, "decoder thread gone");
        eprintln!("switch ok");
    }
}
