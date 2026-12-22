// SPDX-License-Identifier: GPL-3.0-or-later
//! MQTT Explorer - native Linux GUI.
//!
//! Tabs (the manual, docs/, is shown in the Help tab; help.rs):
//!   * Explorer   - browse topics as a tree, inspect payloads, publish.
//!   * Dashboard  - build panels of widgets (buttons, switches, sliders,
//!                  gauges, charts, ...) bound to MQTT topics.
//!   * Rules      - alert rules and their alerts (rules.rs, watch.rs).
//!   * History    - topics recorded to SQLite (history.rs), also by the
//!                  background recorder, `--recorder` (recorder.rs).
//!   * Connection - broker settings and appearance.

mod app;
mod camera;
mod popwin;
mod recorder;
mod theme;
mod config;
mod dashboard;
mod history;
mod help;
mod jsonview;
mod mqtt;
mod rules;
mod watch;
mod script;
mod topics;
mod util;

fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("mqtt-explorer {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!(
            "mqtt-explorer {}\n\nMQTT explorer and widget dashboard.\nSettings: {}\n\n\
             mqtt-explorer --recorder         record the History tab's topics without a window\n\
             mqtt-explorer --recorder-service start|stop|restart|enable|disable|status\n\
                                              control it as a systemd user service\n\
             mqtt-explorer --docs-html DIR    write the manual as web pages\n\
             mqtt-explorer --scan-cameras     list cameras on the local network\n\
             CAMERA_PASSWORD=... mqtt-explorer --find-streams HOST[:PORT] [USER]",
            env!("CARGO_PKG_VERSION"),
            config::config_path().display()
        );
        return Ok(());
    }
    let args: Vec<String> = std::env::args().collect();
    // The background recorder (History tab), without a window.
    if args.get(1).map(String::as_str) == Some("--recorder") {
        std::process::exit(recorder::run());
    }
    if args.get(1).map(String::as_str) == Some("--recorder-service") {
        std::process::exit(recorder::control(args.get(2).map(String::as_str).unwrap_or("status")));
    }
    // The manual as web pages.
    if args.get(1).map(String::as_str) == Some("--docs-html") {
        let Some(out) = args.get(2) else {
            eprintln!("usage: mqtt-explorer --docs-html DIR");
            std::process::exit(2);
        };
        let res = help::docs_dir().ok_or_else(|| "the manual isn't installed next to the program".to_string()).and_then(|d| help::load(&d)).and_then(|d| help::write_html(&d, std::path::Path::new(out)));
        match res {
            Ok(index) => println!("{}", index.display()),
            Err(e) => {
                eprintln!("mqtt-explorer: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // Camera checks without the window (same code as "Find streams").
    if args.get(1).map(String::as_str) == Some("--scan-cameras") {
        let base = camera::local_ipv4();
        let onvif = camera::onvif_discover(std::time::Duration::from_secs(3));
        for c in &onvif {
            println!("ONVIF  {}  {} {}  {}", c.ip, c.name, c.model, c.xaddr.as_deref().unwrap_or(""));
        }
        for (ip, port) in base.map(|ip| camera::sweep_ports(ip, &[554, 8554])).unwrap_or_default() {
            println!("RTSP   {ip}:{port}");
        }
        return Ok(());
    }
    if args.get(1).map(String::as_str) == Some("--find-streams") {
        // --find-streams HOST[:PORT] [USER]; the password comes from $CAMERA_PASSWORD.
        let target = args.get(2).cloned().unwrap_or_default();
        let (host, port) = match target.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().unwrap_or(554)),
            None => (target, 554),
        };
        let user = args.get(3).cloned().unwrap_or_default();
        let pass = std::env::var("CAMERA_PASSWORD").unwrap_or_default();
        let r = camera::find_streams(&host, port, &user, &pass, std::env::var("ONVIF_XADDR").ok(), &|p| eprintln!("  {p}"), &|s| {
            println!("{:<28} {:<6} {:>4}x{:<4} {:>5} fps {:>6} kbit/s  {}  {}", s.label, s.codec, s.width, s.height, s.fps, s.kbps, s.status, s.url)
        });
        match r {
            Ok(d) => println!("{d}"),
            Err(e) => println!("error: {e}"),
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MQTT Explorer")
            .with_app_id("mqtt-explorer")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([760.0, 440.0]),
        // With vsync, a buffer swap on Wayland waits for the compositor's
        // go-ahead, which a pop-up window that is not on screen yet never
        // gets: the whole app would hang. Frames are drawn on demand anyway.
        vsync: false,
        ..Default::default()
    };
    eframe::run_native("MQTT Explorer", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
