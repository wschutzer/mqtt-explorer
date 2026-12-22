# Dashboards

A dashboard is a page of widgets laid out on a grid. You can have as many dashboards as you
like; the list at the top left of the Dashboard tab switches between them.

**Rest the pointer on a widget** to see its topic and how long ago its last message came
("Last message 12 s ago (14:03:07)"): a quick way to spot a sensor that went quiet.

## The toolbar

* **New**, **Rename**, **Delete** manage dashboards. Deleting first takes a
  [snapshot](#snapshots), so it can be undone.
* **Edit layout** switches to edit mode (below). **Done** leaves it.
* **Export** saves the dashboard to a JSON file; **Import…** loads one. Camera passwords are left
  out of exported files.
* **Snapshots…** saves and restores all dashboards (see [Snapshots](#snapshots)).
* **Share via MQTT…** and **Load from MQTT…** pass dashboards between computers through the
  broker (see [Sharing over MQTT](#sharing-over-mqtt)).

## Editing

Click **Edit layout**. Then:

* **Add widget** places a new widget in the first free space. Widgets are grouped into
  *Controls*, *Meters*, *Indicators*, *Data and media* and *Layout*. Its settings open at once.
* **Drag** a card to move it; drag its **bottom-right corner** to resize it.
* The buttons on a card **✏ 📋 ⧉ 🗑** edit, copy, duplicate and delete it. Double-clicking a card
  also opens its settings.
* **Columns** and **Row height** set the grid.
* **Colors** gives the dashboard a color scheme (Ocean, Forest, Sunset, Graphite, Neon, High
  contrast). Widgets left in the default blue take the scheme's color.

### Selecting several widgets

Click a card to select it; **Ctrl+click** adds or removes more. With a selection:

* **Copy** (Ctrl+C), **Cut**, **Delete**.
* **Paste** (Ctrl+V) adds the copied widgets to the dashboard shown, in the same arrangement, at
  the first place they fit. The clipboard holds them as JSON, so you can paste them into another
  dashboard, or into the program on another computer.
* **Move to ▸** moves them to another dashboard.
* **Group** ties them together: grouped widgets are selected and moved as one, show a frame with
  the group's name, and scripts reach them all at once as `widgets.<group>` (for example
  `widgets.group1.visible = false`).

### Free layout

**Free layout** (a checkbox in the toolbar, per dashboard) lets widgets sit anywhere, in any size
and overlapping. They move in steps of a quarter cell; **Snap** changes the step, and 0 turns
snapping off. **To front** and **To back** decide which widget is drawn on top. The grid positions
are kept, so turning free layout off brings the grid back.

Every widget has an **Opacity**. Image widgets can also be rotated.

## Widget settings

The settings window has the same parts for every widget:

* **Type** and **Title**.
* **State topic**: where the widget's value comes from. Wildcards are allowed for widgets that
  show many topics (charts, logs).
* **JSON path**: picks one value out of a JSON message, such as `sensor.temp` or `values[0]`.
  Use the Explorer's [JSON viewer](explorer.md#the-json-viewer) to copy the right path.
* **Command topic**: where the widget sends. Empty means the state topic.
* **QoS**, **Retain sent messages**, **Debounce** (send only the last value once it settles).
* **Script name**: the name scripts use to reach this widget (`widgets.pump`), and **Group**.
* The settings particular to the widget type: see [Widgets](widgets.md). The **?** button at the
  top of the window opens the help for the type chosen.
* **Scripts** and **Bindings**: see [Scripts and bindings](scripting.md).
* **Size (cells)**, **Color**, **Opacity**.

The dashboard subscribes to every widget's topics by itself.

## Pop-up dashboards

A push button can open another dashboard instead of sending a message: fill in **Opens
dashboard** in its settings. It opens as a window, or as a panel at the bottom of the main window.

**Parameters** (`name=value`, one per line) fill in `{name}` in that dashboard's topics, titles
and scripts. One "Room" dashboard using `home/{room}/temperature` can then serve every room: a
"Kitchen" button opens it with `room=kitchen`, a "Hall" button with `room=hall`.

Scripts can do the same: `app.openDashboard('Room', {room: 'kitchen'})`, or with `true` as a
third argument for a bottom panel; `app.closeDashboard('Room')` closes it, and
`app.closeDashboard()` closes every pop-up. Opening the same dashboard with the same parameters
again shows the one already open. Pop-up widgets don't keep chart history.

## Snapshots

**Snapshots…** saves all dashboards under a name, and restores them later. Restoring first takes
a snapshot of the current dashboards, so a restore can be undone too.

Snapshots are also taken by themselves when the program starts (if anything changed since the
last one) and before a dashboard is deleted or replaced. The newest 8 automatic snapshots are
kept, in `~/.config/mqtt-explorer/snapshots/`.

## Sharing over MQTT

**Share via MQTT…** publishes the dashboard shown, as JSON, to a topic: its layout, widgets and
scripts (but not camera passwords). The default topic is `mqtt-explorer/dashboard/<name>`,
retained so that it stays on the broker. **Remove shared copy** deletes it from the broker.

On another computer, **Load from MQTT…** subscribes to a filter (by default
`mqtt-explorer/dashboard/#`) and lists the dashboards found.

* **Add** loads one as a new dashboard.
* With **Follow** ticked, the dashboard replaces itself whenever a new version is published.
* Dashboards that contain scripts are marked. Scripts can publish to any topic, so load only
  dashboards from people you trust.

Alert rules are never part of a dashboard, so a shared or imported dashboard can't bring shell
commands with it.
