// SPDX-License-Identifier: GPL-3.0-or-later
//! MQTT Explorer - native Linux GUI.
//!
//! Two tabs:
//!   * Explorer  - browse topics as a tree, inspect payloads, publish.
//!   * Dashboard - build panels of widgets (buttons, switches, sliders,
//!                 gauges, charts, ...) bound to MQTT topics.

mod app;
mod config;
mod dashboard;
mod mqtt;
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
            "mqtt-explorer {}\n\nMQTT explorer and widget dashboard.\nSettings: {}",
            env!("CARGO_PKG_VERSION"),
            config::config_path().display()
        );
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MQTT Explorer")
            .with_app_id("mqtt-explorer")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([760.0, 440.0]),
        ..Default::default()
    };
    eframe::run_native("MQTT Explorer", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
