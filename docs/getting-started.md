# Getting started

## Installing

A prebuilt program for 64-bit ARM Linux (Raspberry Pi 3, 4 and 5 with a 64-bit system, and
similar boards) is on the
[Releases](https://github.com/wschutzer/mqtt-explorer/releases) page. It needs Raspberry Pi
OS or Debian 11 or newer, or Ubuntu 20.04 or newer.

```sh
tar xzf mqtt-explorer-*-aarch64-linux.tar.gz
cd mqtt-explorer-*-aarch64-linux
./install.sh
```

`install.sh` puts the program in `~/.local/bin`, this manual in `~/.local/share/doc/mqtt-explorer`
and an entry in the desktop menu (Internet, or Programming). `./install.sh --uninstall` removes
them again; your settings stay.

On other computers, build it from the source code: install Rust from <https://rustup.rs> and a C
compiler (`sudo apt install build-essential`), then run `./install.sh` in the source folder. On a
Raspberry Pi 3 the first build takes long (most of an hour) and needs some swap space.

## Connecting to a broker

Open the **Connection** tab.

1. **Host:** the broker's name or address, for example `192.168.1.10` or `mqtt.lan`.
2. **Port:** usually 1883, or 8883 with **TLS** (encrypted). Ticking TLS changes the port for you.
3. **User** and **Password**, if the broker asks for them. Tick **Remember password** to keep
   it in the settings file (only you can read that file).
4. Press **Connect**.

The dot at the right of the tab row turns green when connected. Click it at any time to come
back to the Connection tab. Tick **Connect when the program starts** to skip this step next time.

If the broker uses a certificate you made yourself, tick **Accept self-signed certificate**. The
connection is still encrypted, but the program no longer checks who it is talking to, so only
do this on your own network.

## Seeing messages

The **Explorer** tab shows only what you subscribe to.

1. Type `#` in the box under **Subscriptions** and press **Subscribe**. `#` means "everything".
   On a busy broker, subscribe to a narrower filter instead, such as `home/#`.
2. Topics appear in the tree on the left as messages arrive. Click one to see its latest message
   on the right.
3. **Live log** (right side, top) shows every message as it comes in.

Dashboards, rules and the history subscribe to their own topics by themselves; those topics
don't appear in the Explorer unless one of your subscriptions covers them.

## A first dashboard

1. Open the **Dashboard** tab and click **Edit layout**.
2. Click **Add widget** and choose, for example, **Gauge** under *Meters*.
3. In the settings that open, set **State topic** to a topic that carries a number, for example
   `home/kitchen/temperature`, and **min**/**max** to a sensible range.
4. Click **OK**, then **Done** to leave edit mode.

A quicker way: select a topic in the Explorer and use **Add to dashboard ▸**.

On an empty dashboard, **Add example widgets** builds a demo on `demo/…` topics that you can play
with by publishing to them (from the Explorer's publish bar, for example `demo/temperature` with
`21.5`).

## What next

* Learn what every widget does in [Widgets](widgets.md).
* Make widgets smarter with [scripts and bindings](scripting.md).
* Get warned when something goes wrong: [Alerts and rules](rules.md).
* Keep a record of your sensors: [History](history.md).
