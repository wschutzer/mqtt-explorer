# MQTT Explorer (Rust)

A native Linux GUI for MQTT, rewritten in Rust from the earlier `mqtt_explorer.py` (Tkinter).
It is a single binary with no Python, no GTK, and no web runtime.

* **Explorer tab:** the topics you subscribe to as a tree, with last value, message count and
  time; a JSON viewer that copies whole messages, single values or field paths; the last 25
  messages of each topic; a live log; a publish bar.
* **Dashboard tab:** panels of widgets bound to MQTT topics, laid out on a configurable grid.
  It works like *IoT MQTT Panel* or *MQTT Dash* on Android. You can have several dashboards.
  They can be exported and imported as JSON.
* **Rules tab:** alert rules. A rule watches a topic and raises an alert when a value goes out of range, changes, stops arriving, or a script says so; alerts can show a desktop notification, publish a message or run a command. See [Alerts and rules](docs/rules.md).
* **History tab:** chosen topics, or only some fields of their JSON messages, recorded to a database, with charts over hours to a year, use per day and month for counters, and CSV export. Energy meters are recorded by themselves. See [History](docs/history.md).
* **Help tab:** this program's manual (see [Manual](#manual)).

## Manual

The full manual is in [docs/](docs/index.md). It covers every widget, scripts (with a guide to
writing them well), alert rules, the history and the settings. The program shows it in its
**Help** tab (F1), and each widget's settings have a **?** button that opens the part about that
widget. `mqtt-explorer --docs-html DIR` writes it as web pages.

* [Getting started](docs/getting-started.md)
* [The Explorer](docs/explorer.md)
* [Dashboards](docs/dashboards.md)
* [Widgets](docs/widgets.md): 43 kinds, from push buttons and switches to analog panel meters,
  energy meters with rolling drums, charts and RTSP cameras
* [Scripts and bindings](docs/scripting.md)
* [Alerts and rules](docs/rules.md)
* [History](docs/history.md)
* [Video](docs/video.md)
* [Settings and files](docs/settings.md)
* [Troubleshooting](docs/troubleshooting.md)

## Download (64-bit ARM)

The [Releases](https://github.com/wschutzer/mqtt-explorer/releases) page has a prebuilt binary for 64-bit ARM Linux (aarch64): a Raspberry Pi 3, 4 or 5 running a 64-bit OS, and similar boards.
It needs glibc 2.30 or newer: Raspberry Pi OS / Debian 11 or later, Ubuntu 20.04 or later.

```sh
tar xzf mqtt-explorer-*-aarch64-linux.tar.gz
cd mqtt-explorer-*-aarch64-linux
./install.sh             # installs to ~/.local/bin and adds a menu entry
```

For other machines, build from source as below.

## Build and install

You need Rust (https://rustup.rs) and a C compiler (`build-essential`).
No `-dev` packages are needed: OpenGL/EGL, X11 and Wayland libraries are loaded at run time.

```sh
./install.sh             # builds, installs to ~/.local/bin and adds a menu entry
./install.sh --uninstall
sudo ./install.sh --system   # /usr/local instead
```

Or build by hand with `cargo build --release`. The binary is `target/release/mqtt-explorer`.

On a Raspberry Pi 3 the first build takes a long time and needs swap; `install.sh` limits it to 2 jobs.

### Portability

The binary depends only on glibc. Everything else is loaded at run time if present:

* `libGL`/`libEGL` (Mesa)
* `libX11`/`libxkbcommon` or `libwayland-client`

It therefore runs on Debian/Raspberry Pi OS, Ubuntu, Fedora, Arch, openSUSE and others, under X11 or Wayland.
A binary runs on distributions whose glibc is the same as or newer than the build machine's.
Build on the oldest distribution you want to support, or build on each one.
The release binaries are built with [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) against an old glibc, for example `cargo zigbuild --release --target aarch64-unknown-linux-gnu.2.31`.
To build for x86-64, run the same commands on an x86-64 machine.

## Settings

Settings are kept in `~/.config/mqtt-explorer/config.json`, the history database in
`~/.local/share/mqtt-explorer/history.db`. See [Settings and files](docs/settings.md).

## License

Copyright (C) 2026 the MQTT Explorer authors.

This program is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version. See [LICENSE](LICENSE).

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.

The program includes the [Inter](https://github.com/rsms/inter) font by The Inter Project Authors,
under the SIL Open Font License 1.1 ([assets/fonts/Inter-LICENSE.txt](assets/fonts/Inter-LICENSE.txt)).

It also includes Cisco's [OpenH264](https://github.com/cisco/openh264) decoder, compiled from source
(BSD 2-Clause license, [assets/OpenH264-LICENSE.txt](assets/OpenH264-LICENSE.txt)). Cisco pays the MPEG LA H.264 patent royalties only for its own prebuilt
OpenH264 binaries, not for copies compiled into other programs like this one; if that matters where
you use it, choose the ffmpeg decoder in the widget's settings.
