// SPDX-License-Identifier: GPL-3.0-or-later
//! MQTT connection running in a background thread.
//!
//! The GUI talks to the network thread through the rumqttc client handle and
//! receives everything back through a bounded channel, so a busy broker can
//! never block the screen. When the GUI falls behind, messages are dropped
//! (and counted) instead of eating all the memory.

use rumqttc::tokio_rustls::rustls::{
    self,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{verify_tls12_signature, verify_tls13_signature, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, ServerName, UnixTime},
    ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
};
use rumqttc::{
    Client, ConnectionError, Event, MqttOptions, Packet, QoS, TlsConfiguration, Transport,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MAX_QUEUE: usize = 20_000;
pub const MAX_STORED_PAYLOAD: usize = 100_000;
const MAX_PACKET: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinkState {
    Disconnected,
    Connecting,
    Connected,
    Error,
}

pub enum NetEvent {
    Status { gen: u64, state: LinkState, text: String },
    Msg { gen: u64, topic: String, payload: Vec<u8>, qos: u8, retain: bool, ts: f64, size: usize },
}

pub struct ConnectParams {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    pub username: String,
    pub password: String,
    pub tls: bool,
    /// Accept any server certificate (self-signed, own CA, wrong host name).
    pub tls_accept_any: bool,
}

pub fn qos_of(q: u8) -> QoS {
    match q {
        1 => QoS::AtLeastOnce,
        2 => QoS::ExactlyOnce,
        _ => QoS::AtMostOnce,
    }
}

fn qos_num(q: QoS) -> u8 {
    match q {
        QoS::AtMostOnce => 0,
        QoS::AtLeastOnce => 1,
        QoS::ExactlyOnce => 2,
    }
}

pub struct Link {
    tx: SyncSender<NetEvent>,
    ctx: egui::Context,
    gen: u64,
    client: Option<Client>,
    stop: Option<Arc<AtomicBool>>,
    /// Filters we want to be subscribed to (re-sent after every reconnect).
    desired: Arc<Mutex<BTreeMap<String, u8>>>,
    pub dropped: Arc<AtomicU64>,
    pub connected: bool,
    /// The watcher (rules, recording): its copy of every message.
    tap: Option<Tap>,
}

/// Where the network thread sends copies for the watcher.
#[derive(Clone)]
pub struct Tap {
    pub tx: std::sync::mpsc::SyncSender<crate::watch::Tap>,
    pub board: Arc<Mutex<crate::watch::Board>>,
    /// Copies are only made while this is set.
    pub wanted: Arc<AtomicBool>,
    pub outbox: Arc<crate::watch::Outbox>,
}

impl Tap {
    fn up(&self, up: bool) {
        self.outbox.up.store(up, Ordering::Relaxed);
        let _ = self.tx.send(crate::watch::Tap::Up(up));
    }
}

impl Link {
    pub fn new(ctx: egui::Context) -> (Self, Receiver<NetEvent>) {
        let (tx, rx) = sync_channel(MAX_QUEUE);
        let link = Link {
            tx,
            ctx,
            gen: 0,
            client: None,
            stop: None,
            desired: Arc::default(),
            dropped: Arc::default(),
            connected: false,
            tap: None,
        };
        (link, rx)
    }

    pub fn set_tap(&mut self, tap: Tap) {
        self.tap = Some(tap);
    }

    /// Events from older connections carry an older generation number.
    pub fn is_current(&self, gen: u64) -> bool {
        gen == self.gen && self.client.is_some()
    }

    pub fn connect(&mut self, p: ConnectParams) -> Result<(), String> {
        self.disconnect();
        let mut opts = MqttOptions::new(p.client_id.trim(), p.host.trim(), p.port);
        opts.set_keep_alive(Duration::from_secs(30));
        opts.set_max_packet_size(MAX_PACKET, MAX_PACKET);
        opts.set_clean_session(true);
        if !p.username.is_empty() {
            opts.set_credentials(p.username, p.password);
        }
        if p.tls {
            let tls = if p.tls_accept_any { accept_any_tls() } else { system_tls()? };
            opts.set_transport(Transport::tls_with_config(tls));
        }
        let (client, mut connection) = Client::new(opts, 1000);
        self.gen += 1;
        let stop = Arc::new(AtomicBool::new(false));
        let ctx = NetCtx {
            gen: self.gen,
            tx: self.tx.clone(),
            ctx: self.ctx.clone(),
            stop: stop.clone(),
            desired: self.desired.clone(),
            dropped: self.dropped.clone(),
            client: client.clone(),
            tap: self.tap.clone(),
        };
        if let Some(t) = &self.tap {
            *t.outbox.client.lock().unwrap_or_else(|e| e.into_inner()) = Some(client.clone());
        }
        std::thread::Builder::new()
            .name("mqtt-net".into())
            .spawn(move || ctx.run(&mut connection))
            .map_err(|e| e.to_string())?;
        self.client = Some(client);
        self.stop = Some(stop);
        Ok(())
    }

    pub fn disconnect(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(c) = self.client.take() {
            let _ = c.try_disconnect();
        }
        if let Some(t) = &self.tap {
            *t.outbox.client.lock().unwrap_or_else(|e| e.into_inner()) = None;
            t.up(false);
        }
        self.connected = false;
    }

    /// Make the broker subscriptions match `want`.
    pub fn set_subscriptions(&mut self, want: BTreeMap<String, u8>) {
        let mut cur = self.desired.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = &self.client {
            for f in cur.keys() {
                if !want.contains_key(f) {
                    let _ = c.try_unsubscribe(f.clone());
                }
            }
            for (f, q) in &want {
                if cur.get(f) != Some(q) {
                    let _ = c.try_subscribe(f.clone(), qos_of(*q));
                }
            }
        }
        *cur = want;
    }

    pub fn publish(&self, topic: &str, payload: Vec<u8>, qos: u8, retain: bool) -> Result<(), String> {
        match &self.client {
            Some(c) if self.connected => c
                .try_publish(topic, qos_of(qos), retain, payload)
                .map_err(|e| e.to_string()),
            _ => Err("not connected".into()),
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// TLS with the system's CA certificates. Unreadable certificates are skipped.
fn system_tls() -> Result<TlsConfiguration, String> {
    let mut roots = RootCertStore::empty();
    let certs = rustls_native_certs::load_native_certs()
        .map_err(|e| format!("cannot load system CA certificates: {e}"))?;
    for cert in certs {
        let _ = roots.add(cert);
    }
    if roots.is_empty() {
        return Err("no usable system CA certificates found (install ca-certificates)".into());
    }
    let cfg = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConfiguration::Rustls(Arc::new(cfg)))
}

/// TLS that accepts whatever certificate the server shows, e.g. a
/// self-generated one. The connection is still encrypted and the handshake
/// signatures are still checked (the server must own the certificate's key),
/// but the server's identity is not verified.
fn accept_any_tls() -> TlsConfiguration {
    let algs = rustls::crypto::ring::default_provider().signature_verification_algorithms;
    let cfg = ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyCert(algs)))
        .with_no_client_auth();
    TlsConfiguration::Rustls(Arc::new(cfg))
}

#[derive(Debug)]
struct AcceptAnyCert(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for AcceptAnyCert {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0).or_else(|_| self.verify_any(message, cert, dss))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0).or_else(|_| self.verify_any(message, cert, dss))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

impl AcceptAnyCert {
    /// Fallback for certificates rustls cannot parse, such as old X.509 v1
    /// certificates (common for self-made broker certificates): take the
    /// public key out of the certificate ourselves and check the handshake
    /// signature with it.
    fn verify_any(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let (alg_id, key) = cert_public_key(cert.as_ref()).ok_or_else(|| {
            rustls::Error::General("cannot read the public key of the server certificate".into())
        })?;
        let algs = self
            .0
            .mapping
            .iter()
            .find(|(scheme, _)| *scheme == dss.scheme)
            .map(|(_, algs)| *algs)
            .unwrap_or(&[]);
        for alg in algs {
            if alg.public_key_alg_id().as_ref() == alg_id
                && alg.verify_signature(key, message, dss.signature()).is_ok()
            {
                return Ok(HandshakeSignatureValid::assertion());
            }
        }
        Err(rustls::Error::General(
            "the server's handshake signature does not match its certificate".into(),
        ))
    }
}

/// Read one DER element: (tag, contents, rest).
fn der_next(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&len0, mut rest) = rest.split_first()?;
    let len = if len0 < 0x80 {
        len0 as usize
    } else {
        let n = (len0 & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n].iter().fold(0usize, |l, &b| (l << 8) | b as usize);
        rest = &rest[n..];
        len
    };
    if rest.len() < len {
        return None;
    }
    Some((tag, &rest[..len], &rest[len..]))
}

/// The public key of an X.509 certificate of any version:
/// (AlgorithmIdentifier contents, key bytes).
fn cert_public_key(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    const SEQUENCE: u8 = 0x30;
    let (SEQUENCE, certificate, _) = der_next(cert)? else { return None };
    let (SEQUENCE, tbs, _) = der_next(certificate)? else { return None };
    let mut rest = tbs;
    // [0] version is present in v2/v3 certificates only.
    if let (0xa0, _, after) = der_next(rest)? {
        rest = after;
    }
    // serialNumber, signature, issuer, validity, subject
    for _ in 0..5 {
        rest = der_next(rest)?.2;
    }
    let (SEQUENCE, spki, _) = der_next(rest)? else { return None };
    let (SEQUENCE, alg_id, after) = der_next(spki)? else { return None };
    let (0x03, bits, _) = der_next(after)? else { return None };
    let (0, key) = bits.split_first()? else { return None };
    Some((alg_id, key))
}

struct NetCtx {
    gen: u64,
    tx: SyncSender<NetEvent>,
    ctx: egui::Context,
    stop: Arc<AtomicBool>,
    desired: Arc<Mutex<BTreeMap<String, u8>>>,
    dropped: Arc<AtomicU64>,
    client: Client,
    tap: Option<Tap>,
}

impl NetCtx {
    fn send(&self, ev: NetEvent) {
        let is_msg = matches!(ev, NetEvent::Msg { .. });
        if let Err(TrySendError::Full(_)) = self.tx.try_send(ev) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        if is_msg {
            // Bursts of messages share one frame: at most 20 redraws a
            // second (10 with economical animations).
            let ms = if crate::dashboard::animation_level() == 0 { 50 } else { 100 };
            self.ctx.request_repaint_after(std::time::Duration::from_millis(ms));
        } else {
            self.ctx.request_repaint();
        }
    }

    fn status(&self, state: LinkState, text: String) {
        self.send(NetEvent::Status { gen: self.gen, state, text });
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn run(self, connection: &mut rumqttc::Connection) {
        let mut backoff = 1u64;
        let mut was_connected = false;
        for item in connection.iter() {
            if self.stopped() {
                return;
            }
            match item {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    backoff = 1;
                    was_connected = true;
                    let subs = self.desired.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    for (f, q) in subs {
                        let _ = self.client.try_subscribe(f, qos_of(q));
                    }
                    self.status(LinkState::Connected, "Connected".into());
                    if let Some(t) = &self.tap {
                        t.up(true);
                    }
                }
                Ok(Event::Incoming(Packet::Publish(p))) => {
                    let size = p.payload.len();
                    let payload = p.payload[..size.min(MAX_STORED_PAYLOAD)].to_vec();
                    let ts = crate::util::now();
                    if let Some(t) = self.tap.as_ref().filter(|t| t.wanted.load(Ordering::Relaxed)) {
                        crate::watch::Watch::offer(&t.tx, &t.board, crate::watch::Tap::Msg { topic: p.topic.clone(), payload: payload.clone(), retain: p.retain, ts });
                    }
                    self.send(NetEvent::Msg {
                        gen: self.gen,
                        topic: p.topic,
                        payload,
                        qos: qos_num(p.qos),
                        retain: p.retain,
                        ts,
                        size,
                    });
                }
                Ok(_) => {}
                Err(e) => {
                    if self.stopped() {
                        return;
                    }
                    let (state, text) = match &e {
                        ConnectionError::ConnectionRefused(code) => {
                            (LinkState::Error, format!("Refused by broker: {code:?} \u{2013} retrying\u{2026}"))
                        }
                        _ if was_connected => (
                            LinkState::Connecting,
                            "Connection lost \u{2013} reconnecting\u{2026}".to_string(),
                        ),
                        other => (
                            LinkState::Error,
                            format!("Cannot reach broker: {other} \u{2013} retrying in {backoff} s"),
                        ),
                    };
                    was_connected = false;
                    if let Some(t) = &self.tap {
                        t.up(false);
                    }
                    self.status(state, text);
                    for _ in 0..backoff * 10 {
                        if self.stopped() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    backoff = (backoff * 2).min(15);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual check against a TLS server with a self-signed certificate:
    ///   openssl req -x509 -newkey rsa:2048 -nodes -subj /CN=test -keyout k.pem -out c.pem
    ///   openssl s_server -accept 18883 -cert c.pem -key k.pem
    ///   TLS_PROBE_PORT=18883 cargo test --release tls_probe -- --ignored --nocapture
    /// (set TLS_PROBE_HOST to try another host)
    #[test]
    #[ignore]
    fn tls_probe() {
        let port: u16 = std::env::var("TLS_PROBE_PORT").expect("TLS_PROBE_PORT").parse().unwrap();
        for accept in [false, true] {
            // Note: a real broker may answer "not authorized"; that still proves TLS works.
            let (mut link, rx) = Link::new(egui::Context::default());
            link.connect(ConnectParams {
                host: std::env::var("TLS_PROBE_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
                port,
                client_id: format!("probe-{accept}"),
                username: String::new(),
                password: String::new(),
                tls: true,
                tls_accept_any: accept,
            })
            .unwrap();
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(NetEvent::Status { text, .. }) => println!("accept_any={accept}: {text}"),
                Ok(_) => println!("accept_any={accept}: got a message"),
                Err(_) => println!("accept_any={accept}: no status within 10 s"),
            }
            link.disconnect();
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}
