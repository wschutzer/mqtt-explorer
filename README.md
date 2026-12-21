# MQTT Explorer (Rust)

A native Linux GUI for MQTT, rewritten in Rust from the earlier `mqtt_explorer.py` (Tkinter).
It is a single binary with no Python, no GTK, and no web runtime.

* **Explorer tab:** the original layout.
  * Broker bar.
  * Subscriptions.
  * A topic tree with last value, message count and time. You can filter it.
  * A Details pane: pretty-printed JSON, history, copy, "clear retained", "add to dashboard".
  * A Live log with pause, auto-scroll and filter.
  * A publish bar (Ctrl+Enter publishes).
* **Dashboard tab:** panels of widgets bound to MQTT topics, laid out on a configurable grid.
  It works like *IoT MQTT Panel* or *MQTT Dash* on Android. You can have several dashboards.
  They can be exported and imported as JSON.
* **Rules tab:** alert rules. A rule watches a topic and raises an alert when a value goes out of range, changes, stops arriving, or a script says so; alerts can show a desktop notification, publish a message or run a command. See [Alerts and rules](#alerts-and-rules).
* **History tab:** chosen topics recorded to a database, with charts over hours to a year and CSV export. See [History](#history).

## Widgets

| Widget | Listens to | Sends |
|---|---|---|
| Push button | – | a payload on click. In momentary mode it sends one payload on press and another on release. With an icon chosen it becomes a round icon button with the caption below. |
| Checkbox | like the switch | like the switch (its own payloads for ticked and cleared) |
| Switch | the state topic, matched against its "on" and "off" state values (`ON`/`OFF` by default; after the JSON path, if set) | its own "send when on/off" payloads, verbatim and in any format (for example `1`, `set light on`, `{"power":true}`); empty means the state value is sent |
| Slider (scale) | a number | the value (horizontal or vertical, min/max/step). It sends on release, or continuously while dragging. |
| Knob | a number | the value; turn it by dragging up/down or with the mouse wheel |
| Circular slider | a number | the value; the arc's start angle and length are configurable |
| Range (two handles) | the first two numbers of the message | both ends through a template such as `{lo},{hi}` or `{"min":{lo},"max":{hi}}` |
| Number stepper | a number | the value after each − / + press (min/max/step) |
| Joystick | – | the stick position, x and y from −1 to 1 (or one axis only), through a template like `{"x":{x},"y":{y}}`, at most once per interval while held; releasing sends 0, 0 |
| Date picker | `yyyy-mm-dd` | the chosen date as `yyyy-mm-dd`; the years offered can be limited |
| Time picker | `HH:MM` (also inside JSON) | the chosen time as `HH:MM`, minutes in a configurable step |
| Text / value | anything | – (format template like `{value} °C`, decimals, value names `1=Open`) |
| Gauge | a number | – (240° arc, min/max; optional numbered tick marks with minor ticks; optional cold→hot colors from blue to red; a pointer marks the value) |
| Thermometer | a number | – (tube with a colored column and a scale; defaults to −10…40 °C with cold→hot colors. **Classic** style: ivory plate in a brass rim with red spirit, optionally with a second °F scale. Either style can lie **horizontal**, bulb on the left) |
| Analog meter (V/A) | a number | – (moving-coil panel meter: cream dial, unit on the face, smoothly moving needle, colored zone bands; ranges that cross zero get a bold zero mark and the needle rests there. The scale is numbered at whole values by default; turn off **Whole numbers** to split the range exactly into the divisions) |
| Digital readout (LCD) | a number | – (7-segment multimeter display; optional min/max since start) |
| LED bar meter | a number | – (green/yellow/red segments, horizontal or vertical, 3-second peak hold, optional logarithmic scale) |
| Energy meter (kWh counter) | an ever-increasing total, e.g. kWh | – (classic rolling digit drums with red decimal drums; an optional spinning disc and power readout estimated from how fast the total rises; an optional monthly total; optional bars of the use per day or per month, which switch with a click) |
| Light meter (lux) | a light level | – (logarithmic scale from night to sunlight, with a pointer and a description such as "Office lighting"; the levels are editable) |
| Progress bar | a number | – |
| LED indicator | on/off payloads | – |
| Text input | – | the typed text (through a template). Options: hide the text (passwords), a clear button, a maximum length. |
| Combo box | the current choice | the payload of the chosen `label=payload` entry |
| Multi-choice | the current choice | the payload of the clicked choice; shown as segmented buttons or as a radio list (horizontal or vertical) |
| Color picker | `#rrggbb`, `r,g,b` or `{"r":..}` | the color in the chosen format |
| Chart | numbers: one series, one per topic (with wildcards), one per number field of a JSON object, or the JSON paths you list as `Label=path[=color]` | – (line, area, bars over time, bars of the latest value of each series, or pie; legend, axis titles, a time window, hover values; points can be kept on disk across restarts) |
| Message log | any topic, wildcards allowed | – |
| Clock | – | – (digital or analog, 12/24 h, seconds, date; local time or a fixed offset such as `+05:30`) |
| Alarm banner | a value, or any field of the message | – (a red banner with a message while a rule such as `> 30`, `== ALARM` or `pf < 0.9` holds, optionally flashing; otherwise "All clear") |
| Status dot | anything, e.g. a last-will topic | – (green while messages arrive, orange when silent for too long, red on `offline`; shows "last seen … ago") |
| Badge | a value | – (a colored chip; colors by text or numeric range) |
| Icon / shape | a value | – (circle, square, triangle, star, heart, drop, light bulb, arrow turned by the value in degrees, gear that turns while on, pie filled by the value) |
| Circular progress | a number | – (a ring filled from min to max, with color ranges) |
| Busy spinner | a value or a rule | – (spins while busy, then shows a tick and "Done") |
| Image | PNG or JPEG, raw bytes or base64 (also `data:` URIs) | – |
| QR code | any text (or fixed text) | – |
| Data table | JSON: an array of objects or arrays, an object of objects, or a flat object | – (chosen columns and headers, stripes, row limit, click a header to sort) |
| Timeline | events, JSON (`event`/`title`, `time`/`ts`, `detail`, `level`/`color`) or plain text | – |
| Markdown text | optional; `{value}` in the text is the latest message | – |
| Code editor | text or JSON (shown indented) | the edited text, with line numbers, JSON coloring and Format/Compact buttons |
| Video stream | – (a camera URL) | – (see [Video](#video-rtsp-cameras)) |
| Panel / heading | optional | – (a heading card with an icon and Markdown text) |
| Divider | – | – (a line with a section title, drawn without a card) |

Every widget has these settings:

* **State topic.** Wildcards are allowed.
* **JSON path.** Picks a value out of a JSON payload, for example `sensor.temp` or `values[0].v`.
* **Command topic.** If empty, the widget sends to the state topic.
* QoS, retain, color, and size in grid cells.

The three measuring widgets (analog meter, LCD, LED bar) have a **unit** (V, A, W…).
Optional **auto prefix** shows 0.0123 A as 12.3 mA and 1530 W as 1.53 kW.
**Zones** color ranges of values, one per line, for example a 12 V battery:

```
..11.5=red
11.5..12.2=yellow
12.2..14.4=green
14.4..=red
```

Colors can be red, orange, yellow, green, blue, cyan, gray or `#rrggbb`.

A send template such as `{"brightness":{value}}` wraps the value before it is sent.
The dashboard subscribes to widget topics automatically, in addition to your own subscriptions.

**Editing a dashboard:** click **Edit layout**.

* **Add widget** places a new widget in the first free cell. The widgets are grouped into Controls, Meters, Indicators, Data and media, and Layout.
* Drag a card to move it. Drag its bottom-right corner to resize it.
* Use the ✏ 📋 ⧉ 🗑 buttons to edit, copy, duplicate or delete a card. Double-clicking a card also edits it.
* Set the number of columns and the row height in the toolbar.
* **Colors** picks a color scheme for the dashboard (Ocean, Forest, Sunset, Graphite, Neon, High contrast). Widgets left in the default blue take the scheme's color.
* **Selecting:** click a card to select it; Ctrl+click adds more. With a selection:
  * **Copy** (Ctrl+C), **Cut**, **Delete**.
  * **Paste** (Ctrl+V) adds copied widgets to the dashboard shown, keeping their arrangement, at the first place they fit. Widgets copied here can be pasted into another dashboard, or into another copy of the program on another computer: the clipboard holds them as JSON.
  * **Move to ▸** another dashboard.
  * **Group**: grouped widgets are selected and moved together, show a frame with the group's name, and scripts reach them all as `widgets.<group>` (e.g. `widgets.group1.visible = false`).

**Free layout** (a toolbar checkbox, per dashboard) lets widgets sit anywhere and in any size, in steps of a quarter cell by default (**Snap**; 0 turns snapping off). Widgets may overlap: **To front** and **To back** set which is drawn on top. The grid positions are kept, so turning free layout off brings the grid back.
Each widget has an **Opacity**; Image widgets can also be **rotated**. Other widgets can't be rotated (egui can only rotate pictures and text, not controls you click).

**Pop-up dashboards:** a push button can open another dashboard, as a window or as a panel at the bottom, instead of sending a message (**Opens dashboard** in its settings). Its **Parameters** (`name=value`, one per line) fill in `{name}` in that dashboard's topics, titles and scripts, so one "Room" dashboard with `home/{room}/temp` serves every room. Scripts can do the same: `app.openDashboard('Room', {room: 'kitchen'})`, `app.openDashboard('Room', {room: 'hall'}, true)` for a bottom panel, and `app.closeDashboard('Room')` (or `app.closeDashboard()` for all). Opening the same dashboard with the same parameters again reuses the open one. Pop-up widgets don't keep chart history.

**Snapshots…** saves all dashboards under a name and restores them later.
Restoring first takes a snapshot of the current dashboards, so it can be undone.
Snapshots are also taken automatically when the program starts (if anything changed) and before a dashboard is deleted or replaced; the newest 8 automatic ones are kept, in `~/.config/mqtt-explorer/snapshots/`.
The settings file itself is copied to `config.last-good.json` each time it loads correctly; if it is ever damaged, that copy is loaded instead.

On an empty dashboard, **Add example widgets** creates a demo on `demo/…` topics. To try it out:

```sh
../pub demo/temperature 21.5      # gauge, text, chart
../pub demo/light ON              # LED (the switch also sends here)
```

### Energy meter

The energy meter shows a total such as a smart meter's kWh reading, on rolling number drums like an old electricity meter.
Its digit count, red decimal drums and unit are configurable.

* **Disc:** a spinning disc whose speed follows the current power, which is also shown as text.
  * If the message carries the actual power, set **Power JSON path** (e.g. `power`) and its unit (W, kW or MW).
  * Otherwise the power is estimated from how fast the total rises (kWh gives kW, Wh gives W) and shown with "≈".
* **Extra readings:** other fields of the same message, shown on a strip under the disc. One per line, `field=unit` or `field=text with {value}`, for example:
  ```
  volts=V
  current=A
  freq=Hz
  pf=PF {value}
  ```
* **This month:** a second, smaller counter.
  * With a **month topic**, and optionally a JSON path, it shows that value.
  * Without one, it counts from the total at the start of the month, which is saved in the settings.
  * In the first month the program watches a meter, it counts from the first reading it saw; the label says "since …". From the next month on the figure is complete, including after restarts.

## Video (RTSP cameras)

The **Video stream** widget shows an IP camera, an MJPEG stream, or anything else [ffmpeg](https://ffmpeg.org) can open.

* **Built in, no ffmpeg needed:** RTSP cameras sending H.264 (decoded with [OpenH264](https://www.openh264.org)) or MJPEG, read with [retina](https://github.com/scottlamb/retina); MJPEG streams over HTTP; and JPEG snapshots over HTTP (`http://camera/snapshot.jpg`, fetched again for every frame). This covers the second ("sub") stream of most IP cameras.
* **With ffmpeg** (`sudo apt install ffmpeg`): H.265 (HEVC), HLS, MPEG-TS, HTTPS, digest logins over HTTP, and video files (played in a loop). The widget hands such streams to ffmpeg by itself, and also when the built-in decoder fails three times in a row for other reasons; without ffmpeg, the card says what is missing. Under **Decoder** you can also choose ffmpeg for every stream.

* The URL usually looks like `rtsp://user:password@192.168.1.20:554/stream2`. Cameras often offer a smaller second stream (`stream2`, `subtype=1`, …): use it on dashboards, it costs much less to decode.
* **Find streams…** (in the widget's settings) helps find that URL:
  * **Scan the network** lists the cameras that answer ONVIF discovery and the hosts of your local network (`x.y.z.1–254`) with an open RTSP port (554 or 8554).
  * Click a camera (or type its address and press **Find streams**) to list its streams with codec, size, frame rate and bitrate. ONVIF cameras say which streams they have; for others, the usual addresses of common brands are tried (Hikvision, Dahua/Amcrest, Reolink, Tapo, Axis, Foscam, …). If the camera rejects the password, it stops at once, so the camera doesn't lock the account.
  * ★ marks the stream suggested for a card (the smallest H.264 one). **Preview** shows it live, **Use this stream** puts it in the widget, with the user and password.
  * The same checks work from a terminal: `mqtt-explorer --scan-cameras`, and `CAMERA_PASSWORD=… mqtt-explorer --find-streams 192.168.1.20[:554] admin`.
* The picture is scaled to the card, at up to the chosen **frame rate** (10 fps by default). **Whole picture** shows it all with black bars, **Fill** crops the edges to fill the card, and the **crop** slider goes anywhere in between; **Stretch** fills the card with the whole picture, distorted. Live streams are timed by arrival, so cameras with erratic timestamps don't stutter or repeat frames.
* Click the picture to watch it large in a window (the stream is then decoded at the window's size).
* Each card has an **on/off switch** (bottom left; off when the app starts). Off, nothing runs for that card: no connection to the camera, no decoder, no ffmpeg, and no picture kept in memory. **Grab frame** then connects, shows a single frame and disconnects again; the frame stays on the card until the next grab or until the feed is switched on. While the feed runs, the switch shows when the pointer is over the card.
* A stream runs only while its card is shown: switching dashboards or tabs, hiding the card or the window stops it. If the camera stops answering, the card says why and retries, waiting longer each time (up to 30 s).
* With ffmpeg, starting takes a few seconds (ffmpeg itself needs about 4 s to start on a Raspberry Pi 3); the built-in decoder starts at once. Either way, H.264 pictures appear with the camera's next key frame.
* **Hardware H.264 decoder** (with the ffmpeg decoder; off by default) uses the Raspberry Pi's decoder. On a Pi 3, copying frames out of it can cost more CPU than decoding a small stream in software; try it with big streams and compare in `top`. If the stream can't use it, the widget switches to software decoding by itself. Hovering over the card tells which decoder is in use.
* The camera password is kept in the settings file (readable only by you), but left out when the dashboard is exported, copied to the clipboard or shared over MQTT. When ffmpeg plays the stream, it is visible to other users of the same computer in the ffmpeg command line (`ps`); the built-in decoder doesn't expose it.
* Scripts can switch cameras: `widgets.cam.url = 'rtsp://…'`.
* No sound.

## Scripts (JavaScript)

Like MQTT Dash, every widget can have small JavaScript programs.
Find them under **Scripts** in the widget editor; the **Insert example** button gives a starting point.
They run in the embedded QuickJS engine, sandboxed: no file or network access, a memory limit, and 250 ms per run.

| Event | When | `event.payload` | What the script can do |
|---|---|---|---|
| On receive | every incoming message | the message (text); `event.topic` | change `event.payload` to transform it; `event.preventDefault = true` ignores the message |
| On display | after a value arrived | the current value | set `event.text` (text and LED widgets) and/or `event.color` (`"#rrggbb"` or a color name) |
| On tap / send | before the widget publishes | what would be sent; `event.topic` | change payload or topic; `event.preventDefault = true` sends nothing |
| On timer | every N seconds | the current value | anything below, e.g. publish a heartbeat |
| On long press | a push button held down (600 ms by default) | the button's long-press payload | like "on tap"; nothing is sent if there is neither a topic nor a payload |

These work in all four events:

* `event.data` is an object kept between calls, per widget.
* `app.publish(topic, payload, retain, qos)` sends. Objects are sent as JSON.
* `app.log(...)` writes to the status bar and the Live log.
* `app.lastPayload(topic)` returns the latest payload received on any topic, or `null`.
* `app.vars` is shared by every script and binding, e.g. `app.vars.mode = 'away'`. It is not saved.
* `widgets.<name>` reaches another widget by its **Script name** (or by its title, e.g. `widgets['Living room']`).
  Read `.value`, or set `.visible`, `.disabled`, `.title`, `.text`, `.color`, `.value` (as if that value had arrived) or, for a video widget, `.url`.
  The changes last until the program is restarted.

Examples:

```js
// On receive: Celsius in a JSON payload -> Fahrenheit
var j = JSON.parse(event.payload);
event.payload = (j.temp * 9 / 5 + 32).toFixed(1);

// On display: color by value
var v = Number(event.payload);
event.color = v > 30 ? 'red' : (v < 5 ? 'blue' : 'green');

// On timer (every 1 s): power from two other topics
var w = Number(app.lastPayload('power/volts')) * Number(app.lastPayload('power/amps'));
if (!isNaN(w)) app.publish('power/watts', w.toFixed(1));
```

### Bindings

Under **Bindings** in the widget editor, single expressions set how a widget looks:

| Binding | Example |
|---|---|
| Color | `value.temp > 30 ? 'red' : 'green'` |
| Visible | `vars.mode == 'expert'` |
| Disabled | `widgets.power.value == 'OFF'` |
| Title | `'Pump ' + (value == 'ON' ? 'running' : 'stopped')` |
| Text | `(value * 1.8 + 32).toFixed(1) + ' °F'` (text and LED widgets) |

`value` is the widget's value (JSON is parsed, so `value.temp` works), `msg` the whole message, `topic`, `vars` (= `app.vars`) and `widgets`.
They are worked out again for every message and whenever `app.vars` changes.
Hidden widgets still show, faintly, in edit mode.

### Sending: debounce, long press, connecting

* **Debounce** (widgets that send): waits until the value has stopped changing for that long and sends only the last one.
  Useful for sliders with "send while dragging".
* **Long-press payload** (push buttons): holding the button sends this payload instead of the normal one; a bar shows the hold time.
* **After connecting, send** (Connection tab): `topic=payload` lines sent every time the connection is made, e.g. `home/explorer/status=online`, optionally retained.

A widget whose script or binding fails shows "⚠ script error"; hover over it for the message.
Timers run while the program is open.
Some desktops pause programs whose window is minimized, which also pauses their timers.

## Alerts and rules

The **Rules** tab holds alert rules. In the Explorer, **New alert rule…** starts one for the selected topic.

* **When:** a topic, or a filter with `+` and `#` (each matching topic is then watched on its own: `sensors/+/battery` below 20 raises one alert per sensor). For JSON payloads, a **JSON field** picks the value (`temp`, `sensor.value`, `list[0]`).
* **Conditions:**
  * above, below, between or outside numbers; is, is not, or contains a text;
  * **the value changes**, or **any message arrives** (a doorbell, a motion sensor);
  * **no message arrives for** a while: a sensor whose battery died, a device that crashed. Silence is only counted while connected, and starts again after a reconnection;
  * **a script says so**: a JavaScript expression such as `value.temp > 30 && value.hum > 80` (`value`, `msg`, `topic` and `vars`, as in [bindings](#bindings)).
* A condition alerts once when it becomes true and is **back to normal** when it becomes false; it does not repeat on every message while it holds. **Only after it has held** waits before alerting, so short spikes are ignored. **At most once every** sets a quiet time after each alert. Rules on "any message" and "changes" alert on every matching message, within that quiet time.
* **Alerts** appear in a banner under the tabs, as a red counter next to the connection status, in the Rules tab, and in the **alert log** (kept 180 days in the history database). **Acknowledge** dismisses an alert; one whose condition still holds stays listed, greyed.
* **Actions**, each optional:
  * a **desktop notification**, also when the alert clears if you like (sent through the desktop's notification service with `busctl`);
  * **publish** a message, and another when it clears, e.g. switch a fan on and off. `{rule}`, `{topic}`, `{value}` and `{time}` are filled in, in the topic and the message;
  * **run a command** with `sh`. The alert comes in environment variables: `MQTT_RULE`, `MQTT_TOPIC`, `MQTT_VALUE`, `MQTT_MESSAGE` and `MQTT_EVENT` (`fired`, `cleared` or `test`), for example `espeak "$MQTT_MESSAGE"` or `curl -d "$MQTT_MESSAGE" ntfy.sh/my-topic`. Values are never pasted into the command line, so a payload can't inject commands; quote the variables. A command still running after 60 s is stopped; failures are written to the alert log.
* **Test the actions** carries out a rule's actions once, as if it had fired.
* Rules run in the background, whatever tab is shown and while the window is minimised, as long as the program runs and is connected. A rule that fires more than 20 times a minute pauses its actions for a minute (for instance a rule that publishes to the topic it watches).
* Rules live in the settings file, not in dashboards, so sharing or importing a dashboard never brings commands with it.

## History

The **History** tab records chosen topics to a database, `~/.local/share/mqtt-explorer/history.db` (SQLite; other programs can read it too).

* Add topics or filters to the **Recording** list, or press **Record history** in the Explorer's details. For each line you can set a **JSON field** to record, how many days to **keep** (30 by default; 0 keeps everything) and **at most one value every** N seconds, for chatty sensors.
* Numbers are stored as numbers, anything else as text. Retained messages are not recorded: the broker sends them again on every connection.
* Select a recorded topic to see it over the last hour, 6 or 24 hours, 7 or 30 days, or a year: a chart (over long spans, the mean with a band from minimum to maximum), the minimum, mean and maximum, and the newest values. Hover over the chart to read a point. **Export CSV** saves the shown span to your Downloads folder.
* To spare the SD card, values are written in batches every 5 seconds, and once more when the program closes. Old values are deleted once an hour; **Compact** gives their space back to the disk.
* Recording runs in the background like the rules, whatever tab is shown.

## Sharing dashboards over MQTT

**Share via MQTT…** publishes the current dashboard to a topic as JSON: layout, widgets and their scripts.
The default topic is `mqtt-explorer/dashboard/<name>`, retained by default.
**Remove shared copy** clears it from the broker.

On another terminal, **Load from MQTT…** subscribes to a filter (default `mqtt-explorer/dashboard/#`) and lists the dashboards it finds.

* **Add** loads one as a new dashboard.
* With **Follow** ticked, the dashboard replaces itself whenever a new version is published on its topic.
* Dashboards that contain scripts are marked. Scripts can publish to any topic, so only load dashboards from sources you trust.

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

The settings file is `~/.config/mqtt-explorer/config.json`. It holds connection, subscriptions, dashboards, alert rules and the recording list.
On first start, the settings of the Python version (`~/.config/mqtt_explorer.json`) are imported.

* Broker settings are on the **Connection** tab; the dot at the right of the tab row shows the connection state, and clicking it opens that tab.
* **Animations** (Connection tab, under Appearance): Smooth, Economy (the default) or Off.
  * Every redraw costs CPU twice: the program draws the frame on the GPU, and on a Raspberry Pi 3 the desktop's software compositor then copies the whole window.
  * Measured on a Pi 3 with three spinning meter discs: Smooth uses about one core, Economy about a third, and Off nothing between messages.
  * The program only redraws when something changed. Incoming messages refresh the window at most 20 (Economy: 10) times a second, and animations stop while a widget is scrolled out of view or the window is minimized.
* **Open pop-ups as separate windows** (Appearance, on by default): the widget editor, dialogs, large videos and pop-up dashboards open as desktop windows of their own, which can be moved anywhere, even to another screen. Each one costs a little memory and drawing time; untick it to keep them inside the main window.
* **Theme**: dark, light or following the system. The look (the Inter font, layered surfaces, soft corners, one accent color) is modeled on the [Rerun viewer](https://rerun.io), another egui program, so it costs no more to draw than egui's plain look.
* The password is stored only if **Remember password** is ticked. The file is created with mode 0600.
* TLS checks the server against the system CA certificates. For a broker with a self-generated certificate, tick **Accept self-signed certificate**, which appears when TLS is on. The traffic is still encrypted, but the server's identity is not checked, so use this only on a network you trust.
* Ctrl + / Ctrl − zooms the interface. The zoom level is saved.
* Chart points (when **Keep history across restarts** is ticked) and the energy meter's daily readings are kept in `~/.local/share/mqtt-explorer/history/`, one small file per widget. They are written every two minutes and when the window is closed, so a power cut loses at most the last two minutes. **Clear history** in the widget editor forgets them; deleting the widget removes its file.

## Limits

These limits keep memory use low on small boards:

* 5000 topics
* 25 history entries per topic
* 100 kB stored per payload
* 2000 live-log lines

Messages are processed in batches. If the GUI falls behind, extra messages are dropped and counted in the status bar.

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
