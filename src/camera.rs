//! Finding IP cameras and their streams: ONVIF WS-Discovery, ONVIF media
//! profiles, RTSP DESCRIBE (with Basic/Digest login) and reading the
//! resolution from the stream's H.264/H.265 parameter sets.
//! Plain blocking sockets with short timeouts; run it from a thread.

use base64::Engine as _;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Camera {
    pub ip: Ipv4Addr,
    pub name: String,
    pub model: String,
    /// ONVIF device service address.
    pub xaddr: Option<String>,
    /// Open RTSP port.
    pub rtsp_port: Option<u16>,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { ip: Ipv4Addr::UNSPECIFIED, name: String::new(), model: String::new(), xaddr: None, rtsp_port: None }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StreamInfo {
    /// Profile name, or the camera brand the address belongs to.
    pub label: String,
    /// Without user and password.
    pub url: String,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub kbps: u32,
    pub audio: String,
    pub ok: bool,
    pub status: String,
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

/// Texts of every element with this local name, whatever its prefix.
pub fn tag_texts(xml: &str, local: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(pos) = xml[i..].find('<') {
        let start = i + pos + 1;
        let rest = &xml[start..];
        let end_name = rest.find([' ', '>', '/', '\t', '\r', '\n']).unwrap_or(rest.len());
        let name = &rest[..end_name];
        let lname = name.rsplit(':').next().unwrap_or(name);
        i = start;
        if lname != local || name.starts_with('/') {
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        if rest[..gt].ends_with('/') {
            continue; // <x/>
        }
        let body_start = start + gt + 1;
        let close = format!("</{name}>");
        if let Some(c) = xml[body_start..].find(&close) {
            out.push(unescape(xml[body_start..body_start + c].trim()));
            i = body_start + c + close.len();
        }
    }
    out
}

pub fn tag_text(xml: &str, local: &str) -> Option<String> {
    tag_texts(xml, local).into_iter().next()
}

/// Every element with this local name, whole (with its attributes and body).
fn elements<'a>(xml: &'a str, local: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(pos) = xml[i..].find('<') {
        let start = i + pos;
        let rest = &xml[start + 1..];
        let end_name = rest.find([' ', '>', '/', '\t', '\r', '\n']).unwrap_or(rest.len());
        let name = &rest[..end_name];
        i = start + 1;
        if name.starts_with('/') || name.rsplit(':').next() != Some(local) {
            continue;
        }
        let close = format!("</{name}>");
        if let Some(c) = xml[start..].find(&close) {
            out.push(&xml[start..start + c + close.len()]);
            i = start + c + close.len();
        }
    }
    out
}

fn attr(element: &str, name: &str) -> Option<String> {
    let head = &element[..element.find('>').unwrap_or(element.len())];
    let key = format!(" {name}=\"");
    let p = head.find(&key)? + key.len();
    Some(head[p..].split('"').next()?.to_string())
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        for (i, x) in b.iter_mut().enumerate() {
            *x = (t >> ((i % 16) * 8)) as u8 ^ (i as u8).wrapping_mul(151);
        }
    }
    b
}

fn uuid() -> String {
    let b: [u8; 16] = random_bytes();
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn md5_hex(s: &str) -> String {
    use md5::Digest;
    md5::Md5::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// `scheme://host[:port]/path` → (host, port, path).
pub fn split_url(url: &str, default_port: u16) -> Option<(String, u16, String)> {
    let rest = &url[url.find("://")? + 3..];
    let (auth, path) = match rest.find(['/', '?']) {
        Some(p) => (&rest[..p], &rest[p..]),
        None => (rest, "/"),
    };
    let hostport = auth.rsplit('@').next()?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.contains(']') || h.ends_with(']') => (h.to_string(), p.parse().ok()?),
        _ => (hostport.to_string(), default_port),
    };
    let path = if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    Some((host, port, path))
}

/// User and password in a URL, `%`-decoded.
pub fn credentials(url: &str) -> (String, String) {
    let Some(p) = url.find("://") else { return Default::default() };
    let rest = &url[p + 3..];
    let auth_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let Some(at) = rest[..auth_end].rfind('@') else { return Default::default() };
    let (u, pw) = rest[..at].split_once(':').unwrap_or((&rest[..at], ""));
    (pct_decode(u), pct_decode(pw))
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'!' | b'$' | b'*' | b'+' | b',' | b';' | b'=' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The URL with this user and password in it.
pub fn with_credentials(url: &str, user: &str, pass: &str) -> String {
    let Some(p) = url.find("://") else { return url.to_string() };
    let (scheme, rest) = url.split_at(p + 3);
    let auth_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let rest = match rest[..auth_end].rfind('@') {
        Some(at) => &rest[at + 1..],
        None => rest,
    };
    if user.is_empty() {
        return format!("{scheme}{rest}");
    }
    let cred = if pass.is_empty() { pct_encode(user) } else { format!("{}:{}", pct_encode(user), pct_encode(pass)) };
    format!("{scheme}{cred}@{rest}")
}

fn connect(host: &str, port: u16, timeout: Duration) -> std::io::Result<TcpStream> {
    let addr = (host, port)
        .to_socket_addrs()?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| std::io::Error::other("no IPv4 address"))?;
    let s = TcpStream::connect_timeout(&addr, timeout)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    Ok(s)
}

// ---------------------------------------------------------------------------
// Digest login (RFC 2617), for RTSP and HTTP
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Debug)]
struct Challenge {
    digest: bool,
    realm: String,
    nonce: String,
    opaque: Option<String>,
    qop: Option<String>,
}

fn challenge(headers: &[(String, String)]) -> Option<Challenge> {
    let values: Vec<&str> =
        headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("www-authenticate")).map(|(_, v)| v.as_str()).collect();
    let pick = values.iter().find(|v| v.trim_start().to_ascii_lowercase().starts_with("digest")).or(values.first())?;
    let v = pick.trim_start();
    let digest = v.to_ascii_lowercase().starts_with("digest");
    let params = v.split_once(' ').map(|x| x.1).unwrap_or("");
    let get = |k: &str| -> Option<String> {
        // k="v" or k=v
        let lower = params.to_ascii_lowercase();
        let mut from = 0;
        while let Some(p) = lower[from..].find(k) {
            let at = from + p;
            let before_ok = at == 0 || matches!(lower.as_bytes()[at - 1], b' ' | b',');
            let after = &params[at + k.len()..];
            if before_ok && after.trim_start().starts_with('=') {
                let val = after.trim_start()[1..].trim_start();
                return Some(if let Some(q) = val.strip_prefix('"') {
                    q.split('"').next().unwrap_or("").to_string()
                } else {
                    val.split(',').next().unwrap_or("").trim().to_string()
                });
            }
            from = at + k.len();
        }
        None
    };
    Some(Challenge {
        digest,
        realm: get("realm").unwrap_or_default(),
        nonce: get("nonce").unwrap_or_default(),
        opaque: get("opaque"),
        qop: get("qop").map(|q| if q.split(',').any(|x| x.trim() == "auth") { "auth".to_string() } else { q }),
    })
}

fn authorization(ch: &Challenge, method: &str, uri: &str, user: &str, pass: &str, cnonce: &str) -> String {
    if !ch.digest {
        return format!("Basic {}", B64.encode(format!("{user}:{pass}")));
    }
    let ha1 = md5_hex(&format!("{user}:{}:{pass}", ch.realm));
    let ha2 = md5_hex(&format!("{method}:{uri}"));
    let mut s = format!("Digest username=\"{user}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\"", ch.realm, ch.nonce);
    let response = match ch.qop.as_deref() {
        Some("auth") => {
            let r = md5_hex(&format!("{ha1}:{}:00000001:{cnonce}:auth:{ha2}", ch.nonce));
            s.push_str(&format!(", qop=auth, nc=00000001, cnonce=\"{cnonce}\""));
            r
        }
        _ => md5_hex(&format!("{ha1}:{}:{ha2}", ch.nonce)),
    };
    s.push_str(&format!(", response=\"{response}\""));
    if let Some(o) = &ch.opaque {
        s.push_str(&format!(", opaque=\"{o}\""));
    }
    s
}

// ---------------------------------------------------------------------------
// A tiny HTTP/RTSP exchange
// ---------------------------------------------------------------------------

struct Response {
    code: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(h, _)| h.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
}

fn read_response(s: &mut TcpStream, until_eof: bool) -> std::io::Result<Response> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Err(std::io::Error::other("connection closed"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 256 * 1024 {
            return Err(std::io::Error::other("header too long"));
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.lines();
    let status = lines.next().unwrap_or("");
    let code = status.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).collect();
    let mut body = buf[head_end + 4..].to_vec();
    let len = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse::<usize>().ok());
    let chunked = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked"));
    let deadline = Instant::now() + Duration::from_secs(6);
    match len {
        Some(n) => {
            while body.len() < n && Instant::now() < deadline {
                let r = s.read(&mut chunk)?;
                if r == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..r]);
            }
            body.truncate(n);
        }
        None if until_eof || chunked => {
            while Instant::now() < deadline {
                match s.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(r) => body.extend_from_slice(&chunk[..r]),
                    Err(_) => break,
                }
                if chunked && body.ends_with(b"0\r\n\r\n") {
                    break;
                }
            }
            if chunked {
                body = dechunk(&body);
            }
        }
        None => {}
    }
    Ok(Response { code, headers, body })
}

fn dechunk(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some(nl) = b[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let size_s = String::from_utf8_lossy(&b[i..i + nl]).to_string();
        let Ok(size) = usize::from_str_radix(size_s.split(';').next().unwrap_or("").trim(), 16) else { break };
        i += nl + 2;
        if size == 0 || i + size > b.len() {
            break;
        }
        out.extend_from_slice(&b[i..i + size]);
        i += size + 2;
    }
    out
}

/// POST a SOAP request; logs in with HTTP Digest if asked to.
fn http_post(url: &str, body: &str, user: &str, pass: &str) -> Result<(u16, String), String> {
    let (host, port, path) = split_url(url, 80).ok_or("bad address")?;
    let mut auth: Option<String> = None;
    for _ in 0..2 {
        let mut s = connect(&host, port, Duration::from_millis(2500)).map_err(|e| e.to_string())?;
        let mut req = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/soap+xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        if let Some(a) = &auth {
            req.push_str(&format!("Authorization: {a}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(body);
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let r = read_response(&mut s, true).map_err(|e| e.to_string())?;
        if r.code == 401 && auth.is_none() && !user.is_empty() {
            if let Some(ch) = challenge(&r.headers) {
                let c = format!("{:08x}", u32::from_le_bytes(random_bytes()));
                auth = Some(authorization(&ch, "POST", &path, user, pass, &c));
                continue;
            }
        }
        return Ok((r.code, String::from_utf8_lossy(&r.body).into_owned()));
    }
    Err("login failed".into())
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

/// This machine's address on the local network (the one with the default route).
pub fn local_ipv4() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // nothing is sent
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Private networks only: we never sweep addresses on the internet.
pub fn is_private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

/// ONVIF WS-Discovery: cameras answering a multicast probe within `wait`.
pub fn onvif_discover(wait: Duration) -> Vec<Camera> {
    let mut found: Vec<Camera> = Vec::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return found };
    let _ = sock.set_multicast_ttl_v4(2);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(300)));
    let probe = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><e:Envelope xmlns:e="http://www.w3.org/2003/05/soap-envelope" xmlns:w="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:dn="http://www.onvif.org/ver10/network/wsdl"><e:Header><w:MessageID>uuid:{}</w:MessageID><w:To e:mustUnderstand="true">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To><w:Action e:mustUnderstand="true">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action></e:Header><e:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></e:Body></e:Envelope>"#,
        uuid()
    );
    let dest: SocketAddr = "239.255.255.250:3702".parse().unwrap();
    let start = Instant::now();
    let mut sent = 0;
    let mut buf = vec![0u8; 65536];
    while start.elapsed() < wait {
        if sent < 2 && start.elapsed() >= Duration::from_millis(700 * sent) {
            let _ = sock.send_to(probe.as_bytes(), dest);
            sent += 1;
        }
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let IpAddr::V4(ip) = from.ip() else { continue };
        let xml = String::from_utf8_lossy(&buf[..n]).to_string();
        if found.iter().any(|c| c.ip == ip) {
            continue;
        }
        let xaddrs = tag_text(&xml, "XAddrs").unwrap_or_default();
        let xaddr = pick_xaddr(&xaddrs, ip);
        let scopes = tag_text(&xml, "Scopes").unwrap_or_default();
        let scope = |kind: &str| {
            scopes
                .split_whitespace()
                .filter_map(|s| s.strip_prefix(&format!("onvif://www.onvif.org/{kind}/")))
                .map(|s| pct_decode(s).replace('_', " "))
                .next()
                .unwrap_or_default()
        };
        found.push(Camera { ip, name: scope("name"), model: scope("hardware"), xaddr, rtsp_port: None });
    }
    found
}

/// The XAddr to use: the one on the address that answered, else the first
/// IPv4 one with its host replaced by that address.
fn pick_xaddr(xaddrs: &str, ip: Ipv4Addr) -> Option<String> {
    let list: Vec<&str> = xaddrs.split_whitespace().filter(|x| x.starts_with("http")).collect();
    if let Some(x) = list.iter().find(|x| split_url(x, 80).is_some_and(|(h, _, _)| h == ip.to_string())) {
        return Some(x.to_string());
    }
    let x = list.iter().find(|x| !x.contains('['))?;
    let (_, port, path) = split_url(x, 80)?;
    Some(format!("http://{ip}:{port}{path}"))
}

/// Hosts of the local /24 with an open TCP port among `ports`.
pub fn sweep_ports(base: Ipv4Addr, ports: &[u16]) -> Vec<(Ipv4Addr, u16)> {
    if !is_private(base) {
        return Vec::new();
    }
    let o = base.octets();
    let targets: Vec<(Ipv4Addr, u16)> =
        (1..=254u8).flat_map(|h| ports.iter().map(move |p| (Ipv4Addr::new(o[0], o[1], o[2], h), *p))).collect();
    let results = std::sync::Mutex::new(Vec::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|sc| {
        for _ in 0..48 {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(ip, port)) = targets.get(i) else { break };
                if TcpStream::connect_timeout(&SocketAddr::from((ip, port)), Duration::from_millis(400)).is_ok() {
                    results.lock().unwrap().push((ip, port));
                }
            });
        }
    });
    let mut r = results.into_inner().unwrap();
    r.sort();
    r
}

// ---------------------------------------------------------------------------
// ONVIF
// ---------------------------------------------------------------------------

fn soap(body: &str, user: &str, pass: &str, clock_offset: i64) -> String {
    let header = if user.is_empty() {
        String::new()
    } else {
        let nonce: [u8; 16] = random_bytes();
        let created = (chrono::Utc::now() + chrono::Duration::seconds(clock_offset)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let digest = password_digest(&nonce, &created, pass);
        format!(
            r#"<s:Header><Security s:mustUnderstand="1" xmlns="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd"><UsernameToken><Username>{}</Username><Password Type="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest">{digest}</Password><Nonce EncodingType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary">{}</Nonce><Created xmlns="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd">{created}</Created></UsernameToken></Security></s:Header>"#,
            escape(user),
            B64.encode(nonce)
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope">{header}<s:Body xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">{body}</s:Body></s:Envelope>"#
    )
}

/// WS-Security PasswordDigest: base64(sha1(nonce + created + password)).
fn password_digest(nonce: &[u8], created: &str, pass: &str) -> String {
    use sha1::Digest;
    let mut h = sha1::Sha1::new();
    h.update(nonce);
    h.update(created.as_bytes());
    h.update(pass.as_bytes());
    B64.encode(h.finalize())
}

fn fault(xml: &str) -> Option<String> {
    if !xml.contains("Fault") {
        return None;
    }
    let reason = tag_text(xml, "Text").or_else(|| tag_texts(xml, "Value").into_iter().last()).unwrap_or_else(|| "SOAP fault".into());
    Some(reason)
}

/// Seconds the camera's clock is ahead of ours (WS-Security needs it close).
fn clock_offset(xaddr: &str) -> i64 {
    let body = r#"<GetSystemDateAndTime xmlns="http://www.onvif.org/ver10/device/wsdl"/>"#;
    let Ok((200, xml)) = http_post(xaddr, &soap(body, "", "", 0), "", "") else { return 0 };
    let Some(utc) = elements(&xml, "UTCDateTime").first().map(|s| s.to_string()) else { return 0 };
    let n = |k: &str| tag_text(&utc, k).and_then(|v| v.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(s)) = (n("Year"), n("Month"), n("Day"), n("Hour"), n("Minute"), n("Second")) else {
        return 0;
    };
    let Some(cam) = chrono::NaiveDate::from_ymd_opt(y as i32, mo as u32, d as u32).and_then(|d| d.and_hms_opt(h as u32, mi as u32, s as u32))
    else {
        return 0;
    };
    (cam.and_utc() - chrono::Utc::now()).num_seconds()
}

pub struct OnvifInfo {
    pub manufacturer: String,
    pub model: String,
    pub streams: Vec<StreamInfo>,
}

/// Profiles and their RTSP addresses, via ONVIF.
pub fn onvif_streams(xaddr: &str, user: &str, pass: &str, cam_ip: &str) -> Result<OnvifInfo, String> {
    let off = clock_offset(xaddr);
    let call = |url: &str, body: &str| -> Result<String, String> {
        let (code, xml) = http_post(url, &soap(body, user, pass, off), user, pass)?;
        if let Some(f) = fault(&xml) {
            let low = f.to_ascii_lowercase();
            if low.contains("auth") || low.contains("password") || low.contains("sender not") || code == 401 {
                return Err(format!("ONVIF login rejected ({f})"));
            }
            return Err(format!("ONVIF: {f}"));
        }
        if code == 401 {
            return Err("ONVIF login rejected".into());
        }
        if code != 200 {
            return Err(format!("ONVIF: HTTP {code}"));
        }
        Ok(xml)
    };
    let dev = call(xaddr, r#"<GetDeviceInformation xmlns="http://www.onvif.org/ver10/device/wsdl"/>"#).ok();
    let manufacturer = dev.as_deref().and_then(|x| tag_text(x, "Manufacturer")).unwrap_or_default();
    let model = dev.as_deref().and_then(|x| tag_text(x, "Model")).unwrap_or_default();
    let caps = call(xaddr, r#"<GetCapabilities xmlns="http://www.onvif.org/ver10/device/wsdl"><Category>Media</Category></GetCapabilities>"#)?;
    let media = elements(&caps, "Media").first().and_then(|m| tag_text(m, "XAddr")).unwrap_or_else(|| xaddr.to_string());
    let media = rehost(&media, cam_ip);
    let profiles = call(&media, r#"<GetProfiles xmlns="http://www.onvif.org/ver10/media/wsdl"/>"#)?;
    let mut streams = Vec::new();
    for p in elements(&profiles, "Profiles") {
        let Some(token) = attr(p, "token") else { continue };
        let name = tag_text(p, "Name").unwrap_or_else(|| token.clone());
        let enc = elements(p, "VideoEncoderConfiguration").first().map(|s| s.to_string()).unwrap_or_default();
        let num = |k: &str| tag_text(&enc, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let body = format!(
            r#"<GetStreamUri xmlns="http://www.onvif.org/ver10/media/wsdl"><StreamSetup><Stream xmlns="http://www.onvif.org/ver10/schema">RTP-Unicast</Stream><Transport xmlns="http://www.onvif.org/ver10/schema"><Protocol>RTSP</Protocol></Transport></StreamSetup><ProfileToken>{}</ProfileToken></GetStreamUri>"#,
            escape(&token)
        );
        let uri = match call(&media, &body) {
            Ok(x) => tag_text(&x, "Uri").map(|u| rehost(&u, cam_ip)),
            Err(_) => None,
        };
        let Some(url) = uri else { continue };
        streams.push(StreamInfo {
            label: name,
            url,
            codec: tag_text(&enc, "Encoding").unwrap_or_default(),
            width: num("Width") as u32,
            height: num("Height") as u32,
            fps: num("FrameRateLimit"),
            kbps: num("BitrateLimit") as u32,
            ..Default::default()
        });
    }
    if streams.is_empty() {
        return Err("ONVIF: the camera listed no video streams".into());
    }
    Ok(OnvifInfo { manufacturer, model, streams })
}

/// Cameras often report a wrong (factory) address in URLs: use the one we reached.
fn rehost(url: &str, ip: &str) -> String {
    let Some((host, port, path)) = split_url(url, 0) else { return url.to_string() };
    if host == ip || host.parse::<Ipv4Addr>().is_err() {
        return url.to_string();
    }
    let scheme = &url[..url.find("://").unwrap_or(0)];
    let port = if port == 0 { String::new() } else { format!(":{port}") };
    format!("{scheme}://{ip}{port}{path}")
}

// ---------------------------------------------------------------------------
// RTSP
// ---------------------------------------------------------------------------

/// Usual stream addresses by brand, main stream then sub stream.
pub const KNOWN_PATHS: [(&str, &str); 28] = [
    ("Hikvision / Annke main", "/Streaming/Channels/101"),
    ("Hikvision / Annke sub", "/Streaming/Channels/102"),
    ("Dahua / Amcrest / Lorex main", "/cam/realmonitor?channel=1&subtype=0"),
    ("Dahua / Amcrest / Lorex sub", "/cam/realmonitor?channel=1&subtype=1"),
    ("Reolink main", "/h264Preview_01_main"),
    ("Reolink sub", "/h264Preview_01_sub"),
    ("TP-Link Tapo / Vigi main", "/stream1"),
    ("TP-Link Tapo / Vigi sub", "/stream2"),
    ("Axis", "/axis-media/media.amp"),
    ("Uniview main", "/media/video1"),
    ("Uniview sub", "/media/video2"),
    ("Foscam main", "/videoMain"),
    ("Foscam sub", "/videoSub"),
    ("Hanwha / Wisenet", "/profile2/media.smp"),
    ("Xiongmai / generic main", "/live/main"),
    ("Xiongmai / generic sub", "/live/sub"),
    ("Generic", "/live/ch00_0"),
    ("Generic sub", "/live/ch00_1"),
    ("Generic", "/ch0_0.h264"),
    ("Generic sub", "/ch0_1.h264"),
    ("Generic", "/11"),
    ("Generic sub", "/12"),
    ("Generic", "/live"),
    ("Generic", "/live.sdp"),
    ("Generic", "/h264"),
    ("Generic", "/onvif1"),
    ("Generic", "/av0_0"),
    ("Root path", "/"),
];

pub enum Describe {
    Ok(StreamInfo),
    /// Wrong user or password.
    Unauthorized,
    NotFound,
    Failed(String),
}

/// RTSP DESCRIBE: does the stream exist, and what is it.
pub fn describe(url: &str, user: &str, pass: &str) -> Describe {
    let Some((host, port, path)) = split_url(url, 554) else { return Describe::Failed("bad address".into()) };
    if url.to_ascii_lowercase().starts_with("rtsps") {
        return Describe::Failed("rtsps (TLS) can't be checked here".into());
    }
    let mut s = match connect(&host, port, Duration::from_millis(2500)) {
        Ok(s) => s,
        Err(e) => return Describe::Failed(e.to_string()),
    };
    let plain = format!("rtsp://{host}{}{path}", if port == 554 { String::new() } else { format!(":{port}") });
    let mut auth: Option<String> = None;
    for cseq in 1..=3 {
        let mut req = format!("DESCRIBE {plain} RTSP/1.0\r\nCSeq: {cseq}\r\nUser-Agent: mqtt-explorer\r\nAccept: application/sdp\r\n");
        if let Some(a) = &auth {
            req.push_str(&format!("Authorization: {a}\r\n"));
        }
        req.push_str("\r\n");
        if s.write_all(req.as_bytes()).is_err() {
            return Describe::Failed("connection closed".into());
        }
        let r = match read_response(&mut s, false) {
            Ok(r) => r,
            Err(e) => return Describe::Failed(e.to_string()),
        };
        match r.code {
            200 => {
                let sdp = String::from_utf8_lossy(&r.body).to_string();
                let mut info = parse_sdp(&sdp);
                info.url = plain.clone();
                info.ok = true;
                info.status = "OK".into();
                return Describe::Ok(info);
            }
            401 if auth.is_none() && !user.is_empty() => {
                let Some(ch) = challenge(&r.headers) else { return Describe::Unauthorized };
                let c = format!("{:08x}", u32::from_le_bytes(random_bytes()));
                auth = Some(authorization(&ch, "DESCRIBE", &plain, user, pass, &c));
                // Some cameras close the connection after a 401.
                if r.header("Connection").is_some_and(|v| v.eq_ignore_ascii_case("close")) {
                    match connect(&host, port, Duration::from_millis(2500)) {
                        Ok(n) => s = n,
                        Err(e) => return Describe::Failed(e.to_string()),
                    }
                }
            }
            401 | 403 => return Describe::Unauthorized,
            404 | 400 | 454 | 459 => return Describe::NotFound,
            0 => return Describe::Failed("not an RTSP answer".into()),
            c => return Describe::Failed(format!("RTSP {c}")),
        }
    }
    Describe::Unauthorized
}

/// Codec, size and frame rate from an SDP description.
pub fn parse_sdp(sdp: &str) -> StreamInfo {
    let mut info = StreamInfo::default();
    let mut section = "";
    let mut video_pt = String::new();
    for line in sdp.lines().map(str::trim) {
        if let Some(m) = line.strip_prefix("m=") {
            section = if m.starts_with("video") {
                video_pt = m.split_whitespace().nth(3).unwrap_or("").to_string();
                "video"
            } else if m.starts_with("audio") {
                "audio"
            } else {
                ""
            };
            continue;
        }
        if let Some(map) = line.strip_prefix("a=rtpmap:") {
            let enc = map.split_whitespace().nth(1).unwrap_or("").split('/').next().unwrap_or("").to_string();
            if section == "video" && info.codec.is_empty() {
                info.codec = match enc.to_ascii_uppercase().as_str() {
                    "H265" | "HEVC" => "H.265".into(),
                    "H264" => "H.264".into(),
                    "JPEG" => "MJPEG".into(),
                    other => other.to_string(),
                };
            } else if section == "audio" && info.audio.is_empty() {
                info.audio = enc;
            }
        }
        if section == "video" {
            if let Some(f) = line.strip_prefix("a=framerate:") {
                info.fps = f.trim().parse().unwrap_or(0.0);
            }
            if let Some(d) = line.strip_prefix("a=x-dimensions:") {
                let mut it = d.split(',').map(|v| v.trim().parse::<u32>().unwrap_or(0));
                info.width = it.next().unwrap_or(0);
                info.height = it.next().unwrap_or(0);
            }
            if let Some(f) = line.strip_prefix("a=framesize:") {
                if let Some((w, h)) = f.split_whitespace().nth(1).and_then(|s| s.split_once('-')) {
                    info.width = w.parse().unwrap_or(0);
                    info.height = h.parse().unwrap_or(0);
                }
            }
            if let Some(fmtp) = line.strip_prefix("a=fmtp:") {
                if !video_pt.is_empty() && !fmtp.starts_with(&video_pt) {
                    continue;
                }
                for kv in fmtp.split(';') {
                    let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                    let k = k.trim().rsplit(' ').next().unwrap_or("");
                    let size = match k {
                        "sprop-parameter-sets" => v.split(',').next().and_then(|s| B64.decode(s.trim()).ok()).and_then(|n| h264_size(&n)),
                        "sprop-sps" => B64.decode(v.trim()).ok().and_then(|n| h265_size(&n)),
                        _ => None,
                    };
                    if let Some((w, h)) = size {
                        info.width = w;
                        info.height = h;
                    }
                }
            }
        }
    }
    info
}

// ---------------------------------------------------------------------------
// H.264 / H.265 sequence parameter sets
// ---------------------------------------------------------------------------

struct Bits {
    b: Vec<u8>,
    pos: usize,
}

impl Bits {
    /// From a NAL unit, without emulation-prevention bytes.
    fn new(nal: &[u8]) -> Bits {
        let mut b = Vec::with_capacity(nal.len());
        let mut zeros = 0;
        for &x in nal {
            if zeros >= 2 && x == 3 {
                zeros = 0;
                continue;
            }
            zeros = if x == 0 { zeros + 1 } else { 0 };
            b.push(x);
        }
        Bits { b, pos: 0 }
    }
    fn u(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.b.get(self.pos / 8)?;
            v = (v << 1) | ((byte >> (7 - self.pos % 8)) & 1) as u32;
            self.pos += 1;
        }
        Some(v)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos += n;
        (self.pos <= self.b.len() * 8).then_some(())
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.u(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.u(zeros)?)
    }
    fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 1 { k.div_ceil(2) as i32 } else { -((k / 2) as i32) })
    }
}

/// Picture size from an H.264 SPS NAL unit.
pub fn h264_size(nal: &[u8]) -> Option<(u32, u32)> {
    let mut r = Bits::new(nal);
    if r.u(8)? & 0x1f != 7 {
        return None;
    }
    let profile = r.u(8)?;
    r.skip(16)?;
    r.ue()?;
    let mut chroma = 1;
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        chroma = r.ue()?;
        if chroma == 3 {
            r.u(1)?;
        }
        r.ue()?;
        r.ue()?;
        r.u(1)?;
        if r.u(1)? == 1 {
            for i in 0..if chroma != 3 { 8 } else { 12 } {
                if r.u(1)? == 1 {
                    let size = if i < 6 { 16 } else { 64 };
                    let (mut last, mut next) = (8i32, 8i32);
                    for _ in 0..size {
                        if next != 0 {
                            next = (last + r.se()? + 256) % 256;
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    }
    r.ue()?;
    match r.ue()? {
        0 => {
            r.ue()?;
        }
        1 => {
            r.u(1)?;
            r.se()?;
            r.se()?;
            for _ in 0..r.ue()? {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?;
    r.u(1)?;
    let w_mbs = r.ue()? + 1;
    let h_units = r.ue()? + 1;
    let frame_mbs_only = r.u(1)?;
    if frame_mbs_only == 0 {
        r.u(1)?;
    }
    r.u(1)?;
    let (mut cl, mut cr, mut ct, mut cb) = (0, 0, 0, 0);
    if r.u(1)? == 1 {
        cl = r.ue()?;
        cr = r.ue()?;
        ct = r.ue()?;
        cb = r.ue()?;
    }
    let (sub_w, sub_h) = match chroma {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let (ux, uy) = if chroma == 0 { (1, 2 - frame_mbs_only) } else { (sub_w, sub_h * (2 - frame_mbs_only)) };
    let w = w_mbs * 16 - ux * (cl + cr);
    let h = (2 - frame_mbs_only) * h_units * 16 - uy * (ct + cb);
    Some((w, h))
}

/// Picture size from an H.265 SPS NAL unit.
pub fn h265_size(nal: &[u8]) -> Option<(u32, u32)> {
    let mut r = Bits::new(nal);
    let header = r.u(16)?;
    if (header >> 9) & 0x3f != 33 {
        return None;
    }
    r.u(4)?;
    let sub_layers = r.u(3)? as usize;
    r.u(1)?;
    // profile_tier_level
    r.skip(88)?;
    r.u(8)?;
    let mut prof = Vec::new();
    for _ in 0..sub_layers {
        prof.push((r.u(1)?, r.u(1)?));
    }
    if sub_layers > 0 {
        for _ in sub_layers..8 {
            r.u(2)?;
        }
    }
    for (p, l) in prof {
        if p == 1 {
            r.skip(88)?;
        }
        if l == 1 {
            r.u(8)?;
        }
    }
    r.ue()?;
    let chroma = r.ue()?;
    if chroma == 3 {
        r.u(1)?;
    }
    let mut w = r.ue()?;
    let mut h = r.ue()?;
    if r.u(1)? == 1 {
        let (sw, sh) = match chroma {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        let (l, rr, t, b) = (r.ue()?, r.ue()?, r.ue()?, r.ue()?);
        w -= sw * (l + rr);
        h -= sh * (t + b);
    }
    Some((w, h))
}

// ---------------------------------------------------------------------------
// Finding a camera's streams
// ---------------------------------------------------------------------------

/// ONVIF first; without it, the usual addresses. Returns a line about the device.
pub fn find_streams(
    host: &str,
    port: u16,
    user: &str,
    pass: &str,
    xaddr: Option<String>,
    progress: &dyn Fn(&str),
    found: &dyn Fn(&StreamInfo),
) -> Result<String, String> {
    if host.is_empty() {
        return Err("Type the camera's address, or pick one found by the scan.".into());
    }
    // ONVIF: the address from the scan, else the usual ports.
    let mut onvif_error = String::new();
    let mut candidates: Vec<String> = xaddr.into_iter().collect();
    if candidates.is_empty() {
        for p in [80u16, 8000, 8080, 2020, 8899, 5000] {
            progress(&format!("Looking for ONVIF on port {p}\u{2026}"));
            let ok = (host, p)
                .to_socket_addrs_v4()
                .is_some_and(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_millis(600)).is_ok());
            if ok {
                candidates.push(format!("http://{host}:{p}/onvif/device_service"));
            }
        }
    }
    for x in candidates {
        progress("Asking the camera for its streams (ONVIF)\u{2026}");
        match onvif_streams(&x, user, pass, host) {
            Ok(info) => {
                let mut device = format!("{} {}", info.manufacturer, info.model).trim().to_string();
                let n = info.streams.len();
                for (i, mut s) in info.streams.into_iter().enumerate() {
                    progress(&format!("Checking stream {}/{n}\u{2026}", i + 1));
                    match describe(&s.url, user, pass) {
                        Describe::Ok(d) => {
                            s.ok = true;
                            s.status = "OK".into();
                            if s.width == 0 {
                                (s.width, s.height) = (d.width, d.height);
                            }
                            if s.codec.is_empty() {
                                s.codec = d.codec;
                            }
                            s.audio = d.audio;
                        }
                        Describe::Unauthorized => s.status = "RTSP login rejected".into(),
                        Describe::NotFound => s.status = "not found".into(),
                        Describe::Failed(e) => s.status = e,
                    }
                    s.codec = nice_codec(&s.codec);
                    found(&s);
                }
                if device.is_empty() {
                    device = "ONVIF camera".into();
                }
                return Ok(format!("{device} \u{2013} streams listed by ONVIF"));
            }
            Err(e) => onvif_error = e,
        }
    }
    if onvif_error.contains("login rejected") {
        return Err(format!("{onvif_error}. Check the user and password."));
    }

    // The usual addresses, stopping at the first rejected login.
    let mut tried = 0;
    let mut hits = 0;
    let n = KNOWN_PATHS.len();
    for (i, (label, path)) in KNOWN_PATHS.iter().enumerate() {
        let url = if port == 554 { format!("rtsp://{host}{path}") } else { format!("rtsp://{host}:{port}{path}") };
        progress(&format!("Trying {path} ({}/{n})\u{2026}", i + 1));
        tried += 1;
        match describe(&url, user, pass) {
            Describe::Ok(mut s) => {
                // The root path often repeats another stream.
                if *path == "/" && hits > 0 {
                    continue;
                }
                hits += 1;
                s.label = label.to_string();
                s.codec = nice_codec(&s.codec);
                found(&s);
            }
            Describe::Unauthorized => {
                return Err(if user.is_empty() {
                    "The camera wants a user and password.".into()
                } else {
                    "The camera rejected the user or password. Stopped trying, so the account isn't locked.".into()
                });
            }
            Describe::NotFound => {}
            Describe::Failed(e) => {
                if hits == 0 && tried == 1 {
                    return Err(format!("No RTSP server at {host}:{port} ({e})."));
                }
            }
        }
    }
    Ok(format!("tried {tried} usual addresses (no ONVIF{})", if onvif_error.is_empty() { String::new() } else { format!(": {onvif_error}") }))
}

fn nice_codec(c: &str) -> String {
    match c.to_ascii_uppercase().as_str() {
        "H264" | "H.264" => "H.264".into(),
        "H265" | "HEVC" | "H.265" => "H.265".into(),
        "JPEG" | "MJPEG" => "MJPEG".into(),
        _ => c.to_string(),
    }
}

trait V4 {
    fn to_socket_addrs_v4(&self) -> Option<std::net::SocketAddr>;
}
impl V4 for (&str, u16) {
    fn to_socket_addrs_v4(&self) -> Option<std::net::SocketAddr> {
        use std::net::ToSocketAddrs;
        self.to_socket_addrs().ok()?.find(|a| a.is_ipv4())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn sps_sizes() {
        assert_eq!(h264_size(&hex("6764001facd9405005bb011000000300100000030140f1831960")), Some((1280, 720)));
        assert_eq!(h264_size(&hex("674d4028eca03c0113f2e022000003000200000300281e30632c")), Some((1920, 1080)));
        assert_eq!(h264_size(&hex("6742c016d900a02ff97011000003000100000300140f162e48")), Some((640, 360)));
        assert_eq!(
            h265_size(&hex("4201010408000003009e0800000300003f9000a0402d2cb2b349265780b7020200040000030004000003002820")),
            Some((640, 360))
        );
    }

    #[test]
    fn digest_rfc2617() {
        let ch = Challenge {
            digest: true,
            realm: "testrealm@host.com".into(),
            nonce: "dcd98b7102dd2f0e8b11d0f600bfb0c093".into(),
            opaque: Some("5ccc069c403ebaf9f0171e9517f40e41".into()),
            qop: Some("auth".into()),
        };
        let a = authorization(&ch, "GET", "/dir/index.html", "Mufasa", "Circle Of Life", "0a4f113b");
        assert!(a.contains("response=\"6629fae49393a05397450978507c4ef1\""), "{a}");
        let hdr = vec![("WWW-Authenticate".to_string(), r#"Digest realm="IP Camera(C2357)", nonce="abc", stale="FALSE""#.to_string())];
        let c = challenge(&hdr).unwrap();
        assert!(c.digest);
        assert_eq!(c.realm, "IP Camera(C2357)");
        assert_eq!(c.nonce, "abc");
        let nonce: Vec<u8> = (0..16).collect();
        assert_eq!(password_digest(&nonce, "2026-12-19T10:00:00Z", "secret"), "F2D45tnChd1HmAQ4VhEcUujQAnU=");
    }

    #[test]
    fn urls_and_xml() {
        assert_eq!(split_url("rtsp://u:p@10.0.0.5:8554/a/b?x=1", 554), Some(("10.0.0.5".into(), 8554, "/a/b?x=1".into())));
        assert_eq!(split_url("rtsp://cam", 554), Some(("cam".into(), 554, "/".into())));
        assert_eq!(credentials("rtsp://ad%40m:p%3Aw@h/x"), ("ad@m".into(), "p:w".into()));
        let u = with_credentials("rtsp://10.0.0.5/stream2", "admin", "p@ss:w");
        assert_eq!(u, "rtsp://admin:p%40ss%3Aw@10.0.0.5/stream2");
        assert_eq!(credentials(&u), ("admin".into(), "p@ss:w".into()));
        assert_eq!(with_credentials("rtsp://old:x@h/s", "", ""), "rtsp://h/s");
        assert_eq!(rehost("rtsp://192.168.1.64:554/Streaming/Channels/101", "10.0.0.9"), "rtsp://10.0.0.9:554/Streaming/Channels/101");

        let xml = r#"<env:Body><trt:GetProfilesResponse><trt:Profiles token="Profile_1" fixed="true"><tt:Name>mainStream</tt:Name>
            <tt:VideoEncoderConfiguration token="V1"><tt:Name>v</tt:Name><tt:Encoding>H264</tt:Encoding><tt:Resolution><tt:Width>2560</tt:Width><tt:Height>1440</tt:Height></tt:Resolution>
            <tt:RateControl><tt:FrameRateLimit>25</tt:FrameRateLimit><tt:BitrateLimit>4096</tt:BitrateLimit></tt:RateControl></tt:VideoEncoderConfiguration></trt:Profiles>
            <trt:Profiles token="Profile_2"><tt:Name>subStream</tt:Name></trt:Profiles></trt:GetProfilesResponse></env:Body>"#;
        let ps = elements(xml, "Profiles");
        assert_eq!(ps.len(), 2);
        assert_eq!(attr(ps[0], "token").as_deref(), Some("Profile_1"));
        assert_eq!(tag_text(ps[0], "Name").as_deref(), Some("mainStream"));
        let enc = elements(ps[0], "VideoEncoderConfiguration")[0];
        assert_eq!(tag_text(enc, "Width").as_deref(), Some("2560"));
        assert_eq!(tag_text(ps[1], "Name").as_deref(), Some("subStream"));
        assert_eq!(
            pick_xaddr("http://[fe80::1]/onvif/device_service http://192.168.1.64/onvif/device_service", "10.0.0.9".parse().unwrap()).as_deref(),
            Some("http://10.0.0.9:80/onvif/device_service")
        );
    }

    #[test]
    fn sdp() {
        let sdp = "v=0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 profile-level-id=420029; packetization-mode=1; sprop-parameter-sets=Z0LAFtkAoC/5cBEAAAMAAQAAAwAUDxYuSA==,aMuMsg==\r\na=framerate:15\r\nm=audio 0 RTP/AVP 8\r\na=rtpmap:8 PCMA/8000\r\n";
        let i = parse_sdp(sdp);
        assert_eq!(i.codec, "H.264");
        assert_eq!((i.width, i.height), (640, 360));
        assert_eq!(i.fps, 15.0);
        assert_eq!(i.audio, "PCMA");
    }
}
