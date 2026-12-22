# Settings and files

## The Connection tab

### Broker

* **Host**, **Port**, **TLS**: where the broker is. TLS checks the broker's certificate against
  the system's certificate authorities. **Accept self-signed certificate** (shown when TLS is on)
  skips that check: the connection is still encrypted, but anyone on the network could pretend to
  be the broker, so use it only on a network you trust.
* **Client ID**: how the program introduces itself. **New** makes a random one. Two clients with
  the same ID throw each other off the broker, so give each computer its own.
* **User**, **Password**, **Remember password**: without the tick, the password is forgotten when
  the program closes.
* **Connect when the program starts**.
* **Connect** / **Disconnect**. The settings above can only be changed while disconnected.

When the connection drops, the program reconnects by itself, waiting a little longer after each
failed attempt.

### After connecting, send

`topic=payload` lines sent every time the connection is made (QoS 1), for example
`home/explorer/status=online`. Tick **Retain these messages** to have the broker keep them.

### Appearance

* **Theme**: dark, light, or following the system.
* **Open pop-ups as separate windows** (on by default): the widget settings, dialogs, large videos
  and pop-up dashboards open as windows of their own, which you can move anywhere, even to another
  screen. Each costs a little memory and drawing time; untick it to keep everything inside the main
  window.
* **Animations**: how much things move, which matters for the processor.
  * **Smooth**: fluid needles, rolling number drums, a meter disc turning 20 times a second.
  * **Economy** (the default): fewer frames, short animations, at most 10 screen updates a second
    from messages.
  * **Off**: values jump into place, meter discs stand still. Least work.

  Every redraw costs processor time twice: the program draws the window, and on a Raspberry Pi 3
  the desktop then copies the whole window again in software. Measured on a Pi 3 with three
  spinning meter discs: Smooth uses about one core, Economy about a third, Off nothing between
  messages. The program redraws only when something changed, and animations stop while a widget is
  scrolled out of view or the window is minimised.
* **Zoom**: makes everything bigger or smaller; also **Ctrl +**, **Ctrl −** and **Ctrl 0**. It is
  saved.

## Keyboard

| Keys | Do |
|---|---|
| F1 | open the Help tab |
| Ctrl + / Ctrl − / Ctrl 0 | zoom in, out, reset |
| Ctrl+Enter | publish (in the Explorer's payload box) |
| ↑ ↓ ← → | move through the topic tree, close and open branches |
| Ctrl+C / Ctrl+V | copy and paste widgets (dashboard edit mode) |
| Ctrl+click | select several widgets (edit mode) |

## Where things are kept

| What | Where |
|---|---|
| Settings: connection, subscriptions, dashboards, rules, the recording list | `~/.config/mqtt-explorer/config.json` (readable only by you) |
| The last settings that loaded correctly | `~/.config/mqtt-explorer/config.last-good.json` |
| Dashboard snapshots | `~/.config/mqtt-explorer/snapshots/` |
| History database and alert log | `~/.local/share/mqtt-explorer/history.db` |
| The background recorder's status | `~/.local/share/mqtt-explorer/recorder.lock` |
| The background recorder's service file | `~/.config/systemd/user/mqtt-explorer-recorder.service` |
| Chart points kept across restarts | `~/.local/share/mqtt-explorer/history/<widget>.json` |
| This manual | `~/.local/share/doc/mqtt-explorer/` |

If the settings file is ever damaged, it is set aside as `config.json.broken` and the last good
copy is loaded instead, with a message saying so.

On the first start, settings of the earlier Python version (`~/.config/mqtt_explorer.json`) are
brought over.

`XDG_CONFIG_HOME` and `XDG_DATA_HOME` move these folders, as usual on Linux.

### Chart points on disk

Charts with **Keep history across restarts** keep their points in a small file each. The files
are written every two minutes and when the window closes, so a power cut loses at most two
minutes. **Clear history** in the widget's settings forgets them; deleting the widget removes its
file. For long-term records, use the [history database](history.md) instead.

## Limits

These keep memory use low on small boards:

* 5000 topics in the Explorer (and as many more for dashboards, rules and history);
* 25 messages kept per topic;
* 100 kB kept per message (longer ones are cut, and say so);
* 2000 lines in the Live log.

Messages are handled in batches. If the window falls behind a very busy broker, extra messages are
dropped and counted in the status bar; alert rules and recording, which run apart, then keep up
first.

## Command line

| Command | Does |
|---|---|
| `mqtt-explorer` | starts the program |
| `mqtt-explorer --recorder` | records the History tab's topics without a window (the [background recorder](history.md#the-background-recorder)) |
| `mqtt-explorer --recorder-service ACTION` | controls the background recorder's service: `start`, `stop`, `restart`, `enable` (start with the system), `disable`, `status` |
| `mqtt-explorer --docs-html DIR` | writes this manual as web pages into `DIR` |
| `mqtt-explorer --scan-cameras` | lists cameras and RTSP servers on the local network |
| `CAMERA_PASSWORD=… mqtt-explorer --find-streams HOST[:PORT] USER` | lists a camera's streams |
