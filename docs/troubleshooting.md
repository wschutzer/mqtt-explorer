# Troubleshooting

## Connecting

**The dot stays red or orange.** Hover over it, or open the Connection tab: the reason is shown
there ("connection refused", "not authorized", a certificate problem…).

* *Connection refused*: wrong host or port, or the broker isn't running. Try
  `mosquitto_sub -h HOST -p PORT -t '#' -v` from a terminal.
* *Not authorized*: wrong user or password, or the broker doesn't allow this user.
* *Certificate* errors with TLS: the broker's certificate isn't signed by a known authority. For
  your own broker, tick **Accept self-signed certificate**.
* *Keeps connecting and disconnecting*: another client uses the same **Client ID**. Press
  **New** next to it.

## The Explorer

**The tree is empty.** You have to subscribe to something: type `#` and press **Subscribe**.
Topics used only by dashboards, rules and the history are not shown.

**I see topics I didn't subscribe to.** One of your subscriptions covers them; `#` covers
everything.

**"Topic limit reached".** More than 5000 topics arrived. Subscribe to something narrower than
`#`.

## Dashboards

**A widget shows "—" or nothing.**

* Check the **State topic** for typing mistakes: select the topic in the Explorer, press **Copy
  topic** and paste it.
* With a **JSON path**, check it in the Explorer's [JSON viewer](explorer.md#the-json-viewer):
  click the field and press **Copy path**.
* The device may publish only on changes. Retained messages show at once; others only appear with
  the next message.

**A switch flips back.** It shows the state the device reports. Check that **State "on"** /
**"off"** match what arrives (case matters: `ON` is not `on`), and that the device reports its
state on the state topic.

**"⚠ script error" on a card.** Hover over it for the message. See
[Writing scripts that work well](scripting.md#writing-scripts-that-work-well).

**I deleted or changed a dashboard by mistake.** **Snapshots…** has a copy from before the
change, and from every start of the program.

## Rules

**A rule never fires.** Look at its light and **Status** in the Rules tab.

* "No message yet": the topic or filter doesn't match anything that arrives.
* The last value is there but the rule waits: **Only after it has held for** is still counting.
* "is above" compares numbers: with a JSON message, set the **JSON field**.

**No desktop notification appears.** The desktop must offer a notification service. Try
`notify-send test` in a terminal. On Raspberry Pi OS, the panel provides it.

**A command action fails.** The alert log says how ("failed (exit code 127)" means the command
wasn't found). Commands run with `sh` without your terminal's settings: use full paths, such as
`/usr/bin/espeak`.

## History

**A topic I record doesn't show up.** Values are written every 5 seconds; press **Refresh**.
Retained messages aren't recorded, so a topic that only ever sends one retained message never
appears: record a topic that sends regularly.

**A field series is missing.** Check the path: **Pick from the last message ▾** lists the fields
of the newest message. Each field only appears once a message containing it has arrived.

**The database is getting big.** Lower **Keep** or raise **Save at most one value every** on busy
lines, then press **Compact**.

## Energy meters

**This month shows 0.** The month is worked out from the meter's readings in the database. Right
after the first start with this version, only the days the meter has been seen are known; the
label says "(since the …)". A meter whose total hasn't moved this month shows 0 correctly.

## Speed and memory

**The program uses a lot of CPU.** Set **Animations** to *Economy* or *Off* (Connection tab).
Spinning energy meter discs and video streams cost most; switch video cards off when not needed.
Very busy subscriptions (`#` on a big broker) cost too.

**The window looks blurry or tiny.** Use **Ctrl +** / **Ctrl −** to zoom.

## Getting help

Report problems at <https://github.com/wschutzer/mqtt-explorer/issues>. Say which version you run
(at the bottom of the Help tab's page list, or `mqtt-explorer --version`), what you did and what
happened.
Leave out passwords and private topic names.
