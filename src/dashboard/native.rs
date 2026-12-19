//! Built-in video decoding, without ffmpeg: RTSP cameras sending H.264
//! (decoded by OpenH264) or MJPEG, read with retina; and MJPEG streams or
//! JPEG snapshots over plain HTTP. The picture is scaled, cropped and
//! letterboxed here, the same way the ffmpeg filter does it.
//!
//! Anything else (H.265, HLS, files, HTTPS, …) is reported as
//! [`End::Unsupported`], and the widget hands the stream to ffmpeg.

use super::video::{Shared, UNSEEN_S};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// How long to wait for a camera to answer or to send the next picture.
const WAIT: Duration = Duration::from_secs(10);
/// Largest JPEG accepted from an HTTP stream.
const MAX_JPEG: usize = 16 << 20;

/// How the picture fills the frame: as in the widget's "Picture" settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// 0 = whole picture with bars, 1 = fill and crop the edges.
    pub crop: f32,
    pub stretch: bool,
}

/// What to play, and how.
pub struct Job {
    pub url: String,
    pub udp: bool,
    pub fps: u32,
    pub fit: Fit,
    pub size: [usize; 2],
}

/// Why a stream stopped.
#[derive(Debug)]
pub enum End {
    /// Asked to stop, or nobody is looking.
    Stop,
    /// An error worth showing (no connection, wrong password, …).
    Fail(String),
    /// Fine, but not something the built-in decoder handles: use ffmpeg.
    Unsupported(String),
}

/// Errors ffmpeg would run into just the same: no reason to hand the stream over.
pub fn final_error(e: &str) -> bool {
    const SAME: [&str; 7] = [
        "rejected the user or password",
        "Connection refused",
        "no stream at this address",
        "no answer",
        "No answer",
        "Can't find",
        "Bad URL",
    ];
    SAME.iter().any(|m| e.contains(m))
}

/// Whether to try the built-in decoder for this URL at all.
pub fn can_try(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    l.starts_with("rtsp://") || l.starts_with("http://")
}

/// Start a stream on a thread of its own; it ends by setting `shared.done`.
pub fn spawn(ctx: &egui::Context, job: Job, shared: Arc<Shared>) -> Result<(), String> {
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("video-native".into())
        .spawn(move || {
            let mut out = Out::new(&ctx, &shared, &job);
            let res = if job.url.to_ascii_lowercase().starts_with("rtsp") {
                match tokio::runtime::Builder::new_current_thread().enable_io().enable_time().build() {
                    Ok(rt) => rt.block_on(rtsp(&job, &mut out)),
                    Err(e) => Err(End::Fail(e.to_string())),
                }
            } else {
                http(&job, &mut out)
            };
            match res {
                Ok(()) | Err(End::Stop) => {}
                Err(End::Fail(e)) => *shared.error.lock().unwrap() = super::video::redact_in(&e, &job.url),
                Err(End::Unsupported(why)) => *shared.fallback.lock().unwrap() = Some(why),
            }
            shared.done.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Hands finished frames to the card, at most `fps` a second.
struct Out {
    ctx: egui::Context,
    sh: Arc<Shared>,
    size: [usize; 2],
    fit: Fit,
    interval: f64,
    last: f64,
    spare: Vec<u8>,
}

impl Out {
    fn new(ctx: &egui::Context, sh: &Arc<Shared>, job: &Job) -> Self {
        Out {
            ctx: ctx.clone(),
            sh: sh.clone(),
            size: job.size,
            fit: job.fit,
            interval: 1.0 / job.fps.clamp(1, 30) as f64,
            last: f64::NEG_INFINITY,
            spare: Vec::new(),
        }
    }

    /// Time for the next picture? (A little early is fine: cameras jitter.)
    fn due(&self) -> bool {
        crate::util::now() - self.last >= self.interval * 0.85
    }

    /// Stop when asked to, or when the card hasn't been drawn for a while.
    fn alive(&self) -> Result<(), End> {
        if self.sh.stop.load(Ordering::Relaxed) {
            return Err(End::Stop);
        }
        if crate::util::now() - f64::from_bits(self.sh.seen.load(Ordering::Relaxed)) > UNSEEN_S {
            self.sh.idle.store(true, Ordering::Relaxed);
            return Err(End::Stop);
        }
        Ok(())
    }

    /// A buffer for the next frame (the one the card has given back, if any).
    fn buffer(&mut self) -> Vec<u8> {
        let len = self.size[0] * self.size[1] * 4;
        let mut b = std::mem::take(&mut self.spare);
        b.resize(len, 0);
        b
    }

    fn put(&mut self, frame: Vec<u8>) {
        self.last = crate::util::now();
        let old = self.sh.frame.lock().unwrap().replace(frame);
        self.spare = old.unwrap_or_default();
        self.sh.frames.fetch_add(1, Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    fn set_decoder(&self, what: &str) {
        *self.sh.decoder.lock().unwrap() = what.to_string();
    }
}

// ---------------------------------------------------------------- RTSP

/// `%40` and friends in the user name or password of a URL.
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The URL without credentials, and the credentials.
fn split_login(raw: &str) -> Result<(url::Url, Option<(String, String)>), End> {
    let mut url = url::Url::parse(raw.trim()).map_err(|e| End::Fail(format!("Bad URL: {e}")))?;
    let login = if url.username().is_empty() {
        None
    } else {
        Some((pct_decode(url.username()), pct_decode(url.password().unwrap_or(""))))
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    Ok((url, login))
}

async fn within<T, E: std::fmt::Display>(what: &str, f: impl std::future::Future<Output = Result<T, E>>) -> Result<T, End> {
    match tokio::time::timeout(WAIT, f).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(End::Fail(rtsp_error(&e.to_string()))),
        Err(_) => Err(End::Fail(format!("{what}: no answer from the camera"))),
    }
}

/// retina's errors are long and technical: keep the gist.
fn rtsp_error(e: &str) -> String {
    let l = e.to_ascii_lowercase();
    if l.contains("401") || l.contains("unauthorized") {
        "The camera rejected the user or password".into()
    } else if l.contains("connection refused") {
        "Connection refused (is the address and port right?)".into()
    } else if l.contains("404") || l.contains("not found") {
        "The camera has no stream at this address".into()
    } else {
        // First line, without the long connection context retina adds.
        let first = e.lines().next().unwrap_or(e);
        first.split("\n\nconn:").next().unwrap_or(first).trim().to_string()
    }
}

async fn rtsp(job: &Job, out: &mut Out) -> Result<(), End> {
    use futures_util::StreamExt;
    use retina::client::{Credentials, PlayOptions, Session, SessionOptions, SetupOptions, Transport};
    use retina::codec::{CodecItem, FrameFormat};

    let (url, login) = split_login(&job.url)?;
    let creds = login.map(|(username, password)| Credentials { username, password });
    let opts = SessionOptions::default().creds(creds).user_agent("mqtt-explorer".into());
    let mut session = within("Connecting", Session::describe(url, opts)).await?;
    out.alive()?;

    let videos: Vec<(usize, String)> = session
        .streams()
        .iter()
        .enumerate()
        .filter(|(_, s)| s.media() == "video")
        .map(|(i, s)| (i, s.encoding_name().to_ascii_lowercase()))
        .collect();
    let Some((index, codec)) = videos.iter().find(|(_, c)| c == "h264" || c == "jpeg").cloned() else {
        let what = match videos.first() {
            Some((_, c)) => format!("the camera sends {}", c.to_uppercase()),
            None => "the camera sends no video".into(),
        };
        return Err(if videos.is_empty() { End::Fail(what) } else { End::Unsupported(what) });
    };
    let transport = if job.udp { Transport::Udp(Default::default()) } else { Transport::Tcp(Default::default()) };
    within("Setting up", session.setup(index, SetupOptions::default().transport(transport).frame_format(FrameFormat::SIMPLE))).await?;
    let playing = within("Starting", session.play(PlayOptions::default())).await?;
    let mut frames = Box::pin(playing.demuxed().map_err(|e| End::Fail(rtsp_error(&e.to_string())))?);

    let jpeg = codec == "jpeg";
    out.set_decoder(if jpeg { "built-in (MJPEG)" } else { "built-in (H.264, OpenH264)" });
    let mut decoder = if jpeg {
        None
    } else {
        Some(openh264::decoder::Decoder::new().map_err(|e| End::Fail(format!("H.264 decoder: {e}")))?)
    };
    let mut keyframe_seen = false;
    let mut bad = 0u32;
    let mut last_picture = crate::util::now();
    loop {
        out.alive()?;
        let item = match tokio::time::timeout(Duration::from_millis(500), frames.next()).await {
            Err(_) => {
                if crate::util::now() - last_picture > WAIT.as_secs_f64() {
                    return Err(End::Fail("No pictures from the camera for 10 s".into()));
                }
                continue;
            }
            Ok(None) => return Err(End::Fail("The camera ended the stream".into())),
            Ok(Some(Err(e))) => return Err(End::Fail(rtsp_error(&e.to_string()))),
            Ok(Some(Ok(item))) => item,
        };
        let CodecItem::VideoFrame(f) = item else { continue };
        last_picture = crate::util::now();
        if let Some(dec) = decoder.as_mut() {
            // Every frame is decoded (they depend on each other); only the
            // ones due are scaled and shown.
            if !keyframe_seen {
                if !f.is_random_access_point() {
                    continue;
                }
                keyframe_seen = true;
            }
            match dec.decode(f.data()) {
                Ok(Some(yuv)) => {
                    bad = 0;
                    if out.due() {
                        use openh264::formats::YUVSource;
                        let mut buf = out.buffer();
                        fit_yuv(&mut buf, out.size, out.fit, yuv.dimensions(), (yuv.y(), yuv.u(), yuv.v()), yuv.strides());
                        out.put(buf);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    bad += 1;
                    if bad > 50 {
                        return Err(End::Unsupported(format!("the built-in H.264 decoder can't read this stream ({e})")));
                    }
                    if bad > 3 {
                        // Start again at the next key frame.
                        keyframe_seen = false;
                    }
                }
            }
        } else if out.due() {
            show_jpeg(out, f.data())?;
        }
    }
}

fn show_jpeg(out: &mut Out, data: &[u8]) -> Result<(), End> {
    let img = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg)
        .map_err(|e| End::Fail(format!("Bad JPEG picture: {e}")))?
        .into_rgb8();
    let mut buf = out.buffer();
    fit_rgb(&mut buf, out.size, out.fit, (img.width() as usize, img.height() as usize), img.as_raw());
    out.put(buf);
    Ok(())
}

// ---------------------------------------------------------------- HTTP

fn io_fail(e: std::io::Error) -> End {
    match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => End::Fail("No answer from the camera".into()),
        std::io::ErrorKind::ConnectionRefused => End::Fail("Connection refused (is the address and port right?)".into()),
        _ => End::Fail(e.to_string()),
    }
}

/// MJPEG (`multipart/x-mixed-replace`) or a JPEG snapshot fetched again for each frame.
fn http(job: &Job, out: &mut Out) -> Result<(), End> {
    let (url, login) = split_login(&job.url)?;
    let host = url.host_str().ok_or_else(|| End::Fail("The URL has no host".into()))?.to_string();
    let port = url.port_or_known_default().unwrap_or(80);
    let mut target = url.path().to_string();
    if let Some(q) = url.query() {
        target.push('?');
        target.push_str(q);
    }
    let auth = login.map(|(u, p)| {
        use base64::Engine as _;
        format!("Authorization: Basic {}\r\n", base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}")))
    });
    loop {
        out.alive()?;
        let addr = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| End::Fail(format!("Can't find {host}: {e}")))?
            .next()
            .ok_or_else(|| End::Fail(format!("Can't find {host}")))?;
        let mut conn = TcpStream::connect_timeout(&addr, WAIT).map_err(io_fail)?;
        conn.set_read_timeout(Some(WAIT)).map_err(io_fail)?;
        let host_hdr = if port == 80 { host.clone() } else { format!("{host}:{port}") };
        let req = format!(
            "GET {target} HTTP/1.0\r\nHost: {host_hdr}\r\nUser-Agent: mqtt-explorer\r\nAccept: */*\r\n{}\r\n",
            auth.as_deref().unwrap_or("")
        );
        conn.write_all(req.as_bytes()).map_err(io_fail)?;
        let mut r = BufReader::with_capacity(64 * 1024, conn);
        let (status, headers) = read_head(&mut r)?;
        let header = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
        match status {
            200 => {}
            401 if header("www-authenticate").is_some_and(|v| v.to_ascii_lowercase().starts_with("digest")) => {
                return Err(End::Unsupported("the camera wants a digest login".into()))
            }
            401 | 403 => return Err(End::Fail("The camera rejected the user or password".into())),
            404 => return Err(End::Fail("The camera has no stream at this address".into())),
            s => return Err(End::Fail(format!("The camera answered HTTP {s}"))),
        }
        let ctype = header("content-type").unwrap_or("").to_ascii_lowercase();
        if ctype.starts_with("multipart/") {
            out.set_decoder("built-in (MJPEG over HTTP)");
            return mjpeg(&mut r, out);
        }
        if ctype.starts_with("image/jpeg") || ctype.starts_with("image/jpg") {
            out.set_decoder("built-in (JPEG snapshots)");
            let len = header("content-length").and_then(|v| v.trim().parse::<usize>().ok());
            let body = read_body(&mut r, len)?;
            show_jpeg(out, &body)?;
            // The next snapshot when it is due.
            while !out.due() {
                out.alive()?;
                std::thread::sleep(Duration::from_millis(50));
            }
            continue;
        }
        let what = if ctype.is_empty() { "an unknown kind of stream".to_string() } else { ctype };
        return Err(End::Unsupported(format!("the camera sends {what}")));
    }
}

/// Status code and headers of an HTTP answer.
fn read_head(r: &mut impl BufRead) -> Result<(u16, Vec<(String, String)>), End> {
    let mut line = String::new();
    r.read_line(&mut line).map_err(io_fail)?;
    let status = line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|_| line.starts_with("HTTP/"))
        .ok_or_else(|| End::Unsupported("the server doesn't answer plain HTTP".into()))?;
    let headers = read_headers(r)?;
    Ok((status, headers))
}

/// Header lines up to the empty line.
fn read_headers(r: &mut impl BufRead) -> Result<Vec<(String, String)>, End> {
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).map_err(io_fail)? == 0 {
            return Err(End::Fail("The camera closed the connection".into()));
        }
        let t = line.trim_end();
        if t.is_empty() {
            return Ok(headers);
        }
        if headers.len() > 100 {
            return Err(End::Fail("Too many headers".into()));
        }
        if let Some((k, v)) = t.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
}

fn read_body(r: &mut impl BufRead, len: Option<usize>) -> Result<Vec<u8>, End> {
    match len {
        Some(n) if n <= MAX_JPEG => {
            let mut b = vec![0u8; n];
            r.read_exact(&mut b).map_err(io_fail)?;
            Ok(b)
        }
        Some(_) => Err(End::Fail("Picture too large".into())),
        None => read_jpeg(r),
    }
}

/// A JPEG without a known length: up to its end marker (FF D9).
fn read_jpeg(r: &mut impl BufRead) -> Result<Vec<u8>, End> {
    let mut b = Vec::new();
    let mut skipped = 0;
    // Skip whatever comes before the start marker (FF D8).
    loop {
        let n = r.read_until(0xFF, &mut b).map_err(io_fail)?;
        if n == 0 {
            return Err(End::Fail("The camera closed the connection".into()));
        }
        let mut next = [0u8; 1];
        r.read_exact(&mut next).map_err(io_fail)?;
        if next[0] == 0xD8 {
            b.clear();
            b.extend_from_slice(&[0xFF, 0xD8]);
            break;
        }
        skipped += b.len();
        b.clear();
        if skipped > MAX_JPEG {
            return Err(End::Fail("No picture found".into()));
        }
    }
    loop {
        let n = r.read_until(0xFF, &mut b).map_err(io_fail)?;
        if n == 0 {
            return Err(End::Fail("The camera closed the connection".into()));
        }
        let mut next = [0u8; 1];
        r.read_exact(&mut next).map_err(io_fail)?;
        b.push(next[0]);
        if next[0] == 0xD9 {
            return Ok(b);
        }
        if b.len() > MAX_JPEG {
            return Err(End::Fail("Picture too large".into()));
        }
    }
}

/// Parts of a `multipart/x-mixed-replace` stream: headers, then a JPEG.
fn mjpeg(r: &mut impl BufRead, out: &mut Out) -> Result<(), End> {
    loop {
        out.alive()?;
        let body = next_part(r)?;
        if out.due() {
            show_jpeg(out, &body)?;
        }
    }
}

/// The next part: headers after the boundary line, then the picture.
fn next_part(r: &mut impl BufRead) -> Result<Vec<u8>, End> {
    {
        let mut len = None;
        let mut started = false;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).map_err(io_fail)? == 0 {
                return Err(End::Fail("The camera ended the stream".into()));
            }
            let t = line.trim();
            if t.is_empty() {
                if started {
                    break;
                }
                continue;
            }
            if t.starts_with("--") && !started {
                continue;
            }
            if line.len() > 1000 {
                return Err(End::Unsupported("the stream isn't MJPEG".into()));
            }
            started = true;
            if let Some((k, v)) = t.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    len = v.trim().parse::<usize>().ok();
                }
            }
        }
        read_body(r, len)
    }
}

// ---------------------------------------------------------------- scaling

/// Where each output pixel along one axis takes its source from: the two
/// neighbors and the weight of the second (0–256), or None for padding.
fn axis(dst: usize, src: usize, scale: f64, offset: f64) -> Vec<Option<(u32, u32, u32)>> {
    let last = src.saturating_sub(1) as f64;
    (0..dst)
        .map(|o| {
            let p = o as f64 + 0.5 - offset;
            if p < 0.0 || p >= src as f64 * scale {
                return None;
            }
            let s = (p / scale - 0.5).clamp(0.0, last);
            let i0 = s.floor();
            let i1 = (i0 + 1.0).min(last);
            Some((i0 as u32, i1 as u32, ((s - i0) * 256.0) as u32))
        })
        .collect()
}

/// Scale factors and offsets that place a `src` picture in a `dst` frame.
fn place(dst: [usize; 2], src: (usize, usize), fit: Fit) -> ((f64, f64), (f64, f64)) {
    let (w, h) = (dst[0] as f64, dst[1] as f64);
    let (sw, sh) = (src.0.max(1) as f64, src.1.max(1) as f64);
    if fit.stretch {
        return ((w / sw, h / sh), (0.0, 0.0));
    }
    // Between "fits inside" (crop 0) and "covers" (crop 1), as the ffmpeg filter does.
    let (a, b) = (w / sw, h / sh);
    let (lo, hi) = (a.min(b), a.max(b));
    let k = lo * (hi / lo).powf(fit.crop.clamp(0.0, 1.0) as f64);
    ((k, k), ((w - sw * k) / 2.0, (h - sh * k) / 2.0))
}

fn axes(dst: [usize; 2], src: (usize, usize), fit: Fit) -> (Vec<Option<(u32, u32, u32)>>, Vec<Option<(u32, u32, u32)>>) {
    let ((kx, ky), (ox, oy)) = place(dst, src, fit);
    (axis(dst[0], src.0, kx, ox), axis(dst[1], src.1, ky, oy))
}

#[inline]
fn lerp(a: u8, b: u8, f: u32) -> u32 {
    a as u32 * (256 - f) + b as u32 * f
}

#[inline]
fn clamp8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// YUV 4:2:0 (BT.601, limited range) to RGBA, scaled into `dst`.
pub fn fit_yuv(
    dst: &mut [u8],
    size: [usize; 2],
    fit: Fit,
    src: (usize, usize),
    (y, u, v): (&[u8], &[u8], &[u8]),
    (ys, us, vs): (usize, usize, usize),
) {
    let (xs, rows) = axes(size, src, fit);
    let cw = src.0.div_ceil(2).max(1);
    let ch = src.1.div_ceil(2).max(1);
    for (oy, row) in rows.iter().enumerate() {
        let line = &mut dst[oy * size[0] * 4..(oy + 1) * size[0] * 4];
        let Some((r0, r1, fy)) = *row else {
            line.fill(0);
            continue;
        };
        let (y0, y1) = (&y[r0 as usize * ys..], &y[r1 as usize * ys..]);
        let cr = ((r0 as usize + (fy >> 7) as usize) / 2).min(ch - 1);
        let (u0, v0) = (&u[cr * us..], &v[cr * vs..]);
        for (px, col) in line.chunks_exact_mut(4).zip(&xs) {
            let Some((c0, c1, fx)) = *col else {
                px.copy_from_slice(&[0, 0, 0, 0]);
                continue;
            };
            let (c0, c1) = (c0 as usize, c1 as usize);
            let top = lerp(y0[c0], y0[c1], fx);
            let bot = lerp(y1[c0], y1[c1], fx);
            let luma = ((top * (256 - fy) + bot * fy) >> 16) as i32;
            let cc = ((c0 + (fx >> 7) as usize) / 2).min(cw - 1);
            let (d, e) = (u0[cc] as i32 - 128, v0[cc] as i32 - 128);
            let c = 298 * (luma - 16) + 128;
            px[0] = clamp8((c + 409 * e) >> 8);
            px[1] = clamp8((c - 100 * d - 208 * e) >> 8);
            px[2] = clamp8((c + 516 * d) >> 8);
            px[3] = 255;
        }
    }
}

/// RGB (3 bytes a pixel) to RGBA, scaled into `dst`.
pub fn fit_rgb(dst: &mut [u8], size: [usize; 2], fit: Fit, src: (usize, usize), rgb: &[u8]) {
    let (xs, rows) = axes(size, src, fit);
    let stride = src.0 * 3;
    for (oy, row) in rows.iter().enumerate() {
        let line = &mut dst[oy * size[0] * 4..(oy + 1) * size[0] * 4];
        let Some((r0, r1, fy)) = *row else {
            line.fill(0);
            continue;
        };
        let (a, b) = (&rgb[r0 as usize * stride..], &rgb[r1 as usize * stride..]);
        for (px, col) in line.chunks_exact_mut(4).zip(&xs) {
            let Some((c0, c1, fx)) = *col else {
                px.copy_from_slice(&[0, 0, 0, 0]);
                continue;
            };
            let (c0, c1) = (c0 as usize * 3, c1 as usize * 3);
            for k in 0..3 {
                let top = lerp(a[c0 + k], a[c1 + k], fx);
                let bot = lerp(b[c0 + k], b[c1 + k], fx);
                px[k] = ((top * (256 - fy) + bot * fy) >> 16) as u8;
            }
            px[3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Fit = Fit { crop: 0.0, stretch: false };

    /// Rows and columns of `frame` that hold picture (alpha > 0).
    fn extent(frame: &[u8], size: [usize; 2]) -> (usize, usize, usize, usize) {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for y in 0..size[1] {
            for x in 0..size[0] {
                if frame[(y * size[0] + x) * 4 + 3] > 0 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        (x0, y0, x1, y1)
    }

    #[test]
    fn letterbox_crop_stretch() {
        // A 16:9 picture in a 4:3 frame: the same boxes the ffmpeg filter gives.
        let src = (640, 360);
        let rgb = vec![200u8; 640 * 360 * 3];
        let size = [400, 400];
        let mut f = vec![0u8; 400 * 400 * 4];
        fit_rgb(&mut f, size, WHOLE, src, &rgb);
        assert_eq!(extent(&f, size), (0, 87, 400, 312)); // 225 rows from 87.5
        fit_rgb(&mut f, size, Fit { crop: 1.0, stretch: false }, src, &rgb);
        assert_eq!(extent(&f, size), (0, 0, 400, 400));
        fit_rgb(&mut f, size, Fit { crop: 0.0, stretch: true }, src, &rgb);
        assert_eq!(extent(&f, size), (0, 0, 400, 400));
        assert_eq!(&f[..4], &[200, 200, 200, 255]);
    }

    #[test]
    fn yuv_colors() {
        // 4x2 picture: Y = 235 (white) with neutral chroma, then pure red.
        let size = [4, 2];
        let mut f = vec![0u8; 4 * 2 * 4];
        let y = [235u8; 8];
        let uv = [128u8; 4];
        fit_yuv(&mut f, size, WHOLE, (4, 2), (&y, &uv, &uv), (4, 2, 2));
        assert!(f.chunks(4).all(|p| p == [255, 255, 255, 255]));
        let y = [81u8; 8];
        let (u, v) = ([90u8; 2], [240u8; 2]);
        fit_yuv(&mut f, size, WHOLE, (4, 2), (&y, &u, &v), (4, 2, 2));
        assert!(f.chunks(4).all(|p| p[0] > 250 && p[1] < 5 && p[2] < 5), "{:?}", &f[..4]);
    }

    #[test]
    fn logins() {
        let (url, login) = split_login("rtsp://adm%40n:p%3Ass@10.0.0.5:554/s2").unwrap();
        assert_eq!(url.as_str(), "rtsp://10.0.0.5:554/s2");
        assert_eq!(login, Some(("adm@n".into(), "p:ss".into())));
        assert!(final_error(&rtsp_error("RTSP 401 Unauthorized")) && !final_error("The camera ended the stream"));
        assert!(can_try("RTSP://x/") && can_try("http://x/") && !can_try("https://x/") && !can_try("/home/v.mp4"));
    }

    #[test]
    fn multipart() {
        // Two parts, one with and one without a length; junk before the JPEG.
        let jpg = {
            let mut b = Vec::new();
            image::RgbImage::from_pixel(8, 8, image::Rgb([255, 0, 0]))
                .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Jpeg)
                .unwrap();
            b
        };
        let mut s = Vec::new();
        s.extend_from_slice(format!("--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", jpg.len()).as_bytes());
        s.extend_from_slice(&jpg);
        s.extend_from_slice(b"\r\n--frame\r\nContent-Type: image/jpeg\r\n\r\n");
        s.extend_from_slice(&jpg);
        s.extend_from_slice(b"\r\n--frame\r\n");
        let mut r = BufReader::new(&s[..]);
        assert_eq!(next_part(&mut r).unwrap(), jpg);
        assert_eq!(next_part(&mut r).unwrap(), jpg);
        assert!(matches!(next_part(&mut r), Err(End::Fail(_))));
        let mut r = BufReader::new(&b"HTTP/1.0 200 OK\r\nContent-Type: image/jpeg\r\n\r\n"[..]);
        let (code, h) = read_head(&mut r).unwrap();
        assert_eq!((code, h[0].1.as_str()), (200, "image/jpeg"));
    }
}
