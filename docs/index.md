# MQTT Explorer manual

MQTT Explorer is a desktop program for MQTT, the message protocol many home-automation
devices, sensors and small computers use. With it you can:

* **look around a broker**: see every topic, its latest message and how often it changes;
* **build dashboards**: buttons, switches, sliders, meters, charts, cameras and more, each tied
  to an MQTT topic;
* **be warned**: alert rules that watch topics and notify you, publish a message or run a
  command;
* **keep a history**: record chosen topics, or only some fields of their messages, to a
  database and look back over hours, days or a year.

It is a single program with no web server and no database server, and it runs well on a
Raspberry Pi 3.

## Contents

1. [Getting started](getting-started.md): installing, connecting, the first subscription and
   the first dashboard.
2. [The Explorer](explorer.md): topics, messages, the JSON viewer, publishing.
3. [Dashboards](dashboards.md): editing, layout, groups, pop-ups, snapshots, sharing.
4. [Widgets](widgets.md): every widget, what it shows, what it sends, and its settings.
5. [Scripts and bindings](scripting.md): JavaScript in widgets and rules, with a guide to
   writing scripts that work well.
6. [Alerts and rules](rules.md): conditions, actions, the alert log.
7. [History](history.md): recording, charts, use per day and month, CSV export.
8. [Video](video.md): IP cameras on dashboards.
9. [Settings and files](settings.md): the Connection tab, appearance, where things are kept,
   limits.
10. [Troubleshooting](troubleshooting.md): common questions and problems.

## Reading this manual

* **In the program:** the **Help** tab (or **F1**). The **?** button in a widget's settings
  opens the part about that widget.
* **In a web browser:** **Open in web browser** at the top of the Help tab, or from a terminal:
  `mqtt-explorer --docs-html ~/mqtt-explorer-manual` writes the manual as web pages.
* **As plain files:** the manual is a set of Markdown files, installed in
  `~/.local/share/doc/mqtt-explorer/` (or `/usr/local/share/doc/mqtt-explorer/`) and kept in
  the `docs` folder of the source code. Any text editor shows them, and GitHub shows them
  formatted.

## Words used here

* **Broker:** the server every device talks to (Mosquitto, for example).
* **Topic:** the "address" of a message, such as `home/kitchen/temperature`. Levels are
  separated by `/`.
* **Payload:** the content of a message: a number, a word, JSON, or even a picture.
* **Filter:** a topic with wildcards, for subscribing to many topics at once. `+` stands for
  one level (`home/+/temperature`), `#` for any number of levels at the end (`home/#`).
* **Retained message:** a message the broker keeps and hands to everyone who subscribes later,
  so a dashboard shows the last state at once.
* **QoS:** how hard the broker and client try to deliver a message: 0 (at most once), 1 (at
  least once), 2 (exactly once).
* **JSON path:** where a value sits inside a JSON message. In
  `{"sensor": {"temp": 21.5, "values": [3, 4]}}`, `sensor.temp` is `21.5` and
  `sensor.values[1]` is `4`. The [JSON viewer](explorer.md#the-json-viewer) copies these
  paths for you.
