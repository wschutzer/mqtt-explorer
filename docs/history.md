# History

The **History** tab records the topics you choose to a database, and shows them back as charts,
use per day or month, and tables. The database is
`~/.local/share/mqtt-explorer/history.db`, a standard SQLite file that other programs (`sqlite3`,
Python, spreadsheets with an SQLite driver) can read too.

Recording goes on whatever tab is shown, while the program runs and is connected. To keep
recording with the window closed, turn on the [background recorder](#the-background-recorder).

## What to record

The **Recording** list on the left holds topics and filters (`home/+/temperature`). Add one by
typing it and pressing **Add**, or press **Record history** in the Explorer's details for the
selected topic. To record a single field, select it in the Explorer's
[JSON viewer](explorer.md#the-json-viewer) and press **Record this field**.

Each line has a tick box to pause it and a **✖** to remove it (what was recorded stays). Unfold
its options with the small text under it:

* **JSON fields**: which values of a JSON message to keep. Without any, the whole message is
  saved. With one or more, each field is saved as a series of its own, so a power plug's
  `{"power": 52.1, "voltage": 229.8, "today": 0.84}` can become three series: power, voltage and
  today. Type a path (`power`, `sensor.values[0]`) or press **Pick from the last message ⏷**,
  which lists the fields of the newest message of the topic for you to tick.
* **Keep** so many days (30 by default; 0 keeps everything).
* **Save at most one value every** N seconds, for chatty sensors. A plug that reports every
  second fills 86 400 rows a day; one value a minute is usually enough.

Numbers are stored as numbers, anything else as text. **Retained messages are not recorded**:
the broker sends them again on every connection, which would record the same value over and over.

A series is named after its topic, with the field after a `#`: `plug/1#power`. (`#` can't be
part of a topic, so there is no confusion.) The program shows it as **plug/1 › power**.

### Energy meters

Every [energy meter](widgets.md#energy-meter) on a dashboard is recorded by itself, for its day
and month totals: at most one reading every 5 minutes, kept 400 days. These lines appear under
the Recording list with a ⚡ and can't be edited there; they come and go with the meters.

## Looking at a series

**Recorded** lists everything in the database, with how many values each series has and since
when. Click one.

At the top: its name (and "not being recorded now" if no line records it any more), then the
views:

* **Values**: a chart over the last hour, 6 or 24 hours, 7 or 30 days, or a year. Over long
  spans the line is the mean, with a band from the minimum to the maximum. Hover over the chart to
  read a point. Above the chart: the number of values, the minimum, mean and maximum, and the
  **Plot** menu (see below).
* **Use per day** and **Use per month**: for counters that only go up (energy, water, gas,
  rain), how much each day (the last 31) or month (the last 13) added, as bars, with today's or
  this month's figure so far and the average. Each day counts from its first reading to the first
  reading of the next day, so nothing falls between days. A counter that was reset to zero counts
  from its new value. Energy meters open in this view.

The view refreshes every 15 seconds while it shows "now".

### Plot styles and the logarithmic scale

The **Plot ⏷** menu, to the right of the figures above the chart, chooses how the values are drawn:

* **Line** (the default), **Steps** (each value holds until the next: for set-points, switches and
  counts), **Points** (each value alone: for irregular readings), **Bars** (from zero) or **Area**
  (a line with the area under it filled).
* **Logarithmic scale**: each step up the scale is ten times the one below, so 1, 10, 100 and
  1000 are evenly spaced. It suits values that span several orders of magnitude, such as light:
  a lux sensor reads about 1 at dusk, 500 indoors and 50 000 in sunshine, and on a plain scale
  everything but the sunny hours is a flat line at the bottom. Values of zero or less have no
  place on a log scale and are left out (a line breaks there).
* **Start at zero**: the value axis starts at zero instead of just below the smallest value, so
  changes look as big as they are (plain scale only).

The choice is kept for each series, and for each plotted field, in the settings.

### The values table

Under the chart, the newest values (up to 200) with their times.

* **Drag the line between the column headings** to make a column wider or narrower. The value
  column starts as wide as the longest value; when that is wider than the window, a scroll bar
  at the bottom moves the table sideways.
* **Click a row** to see that value whole in the record viewer below the table: a JSON message
  as a tree of its fields, with copying of the whole record, a value or a field's path (see
  [The JSON viewer](explorer.md#the-json-viewer)). Drag the viewer's top edge to make it taller;
  **✖** closes it.

### Plotting a field of the recorded messages

When a series holds whole JSON messages, click a field in the record viewer and press
**📈 Plot this field**. The chart, the figures, the table and **Export CSV** then show that field
over time, read out of the recorded messages, back to the first one. Numbers are plotted, and
`true`/`false` as 1 and 0; other values are listed in the table. **✖ Whole messages** goes back.

**Record this field** next to it adds the field to the recording list, so from then on it is
also saved as a series of its own.

### Export and delete

* **Export CSV** saves the shown time span to your Downloads folder as
  `topic-yyyymmdd-hhmm.csv`, with the columns `time`, `unix_time` and `value`. Spreadsheets open it
  directly.
* **Delete…** removes everything recorded for the series (after asking).

## The database

Under **Database**: its size on disk and where it is.

* Values are written in batches every 5 seconds, and once more when the program closes, to spare
  the SD card.
* Values older than their line's **Keep** are deleted once an hour (the first time a minute after
  starting). Series that no line records any more are kept until you delete them.
* **Compact** gives the space of deleted values back to the disk. It can take a while on a big
  database.
* **Refresh** reads the list and the shown series again.

The [alert log](rules.md#the-alert-log) lives in the same database.

## The background recorder

While the window is closed, nothing is recorded by it. The **background recorder** records
anyway: a small part of the program without a window (`mqtt-explorer --recorder`) that runs as a
systemd user service. Control it under **Background recorder**, at the bottom of the History
tab's left panel:

* **Start with the system**: the recorder starts when the computer starts, before anyone logs
  in, and keeps running. Ticking it also starts it now. For starting before login, systemd needs
  "lingering" for your user; the program turns it on (`loginctl enable-linger`, which most
  systems allow without a password). Unticking it leaves the recorder running until you stop it.
* **Start**, **Stop**, **Restart**: now. Once started, it keeps running until stopped: if it
  fails or is killed, systemd starts it again within seconds. **Stop** lasts until the next start
  (or the next boot, with **Start with the system** ticked).
* **Log** shows its last messages; they are also in the journal:
  `journalctl --user -u mqtt-explorer-recorder`.

The panel shows whether it runs, its connection state and how many values it has saved. While it
runs, a green **● Recorder** shows in the status bar, and the window stops recording by itself:
each value is saved once.

* It uses the settings of the Connection tab and records the same lines, including the
  [energy meters](#energy-meters). Changes in the window (a new line, a field, a different
  broker) reach it within a few seconds.
* For a broker that needs a password, tick **Remember password** in the Connection tab: the
  recorder can only use a saved password.
* Its service file is `~/.config/systemd/user/mqtt-explorer-recorder.service`, written by the
  program (and brought up to date by newer versions).

Values that arrive while neither the window nor the recorder runs (the computer is off, the
broker is down) are not recorded: MQTT doesn't keep them for later.

## Charts on dashboards

A [chart](widgets.md#chart) widget can start with the recorded values: tick **Start with the
recorded values** in its settings. It then shows the past day (or the time it is set to show)
right after the program starts, instead of starting empty.

## Reading the database elsewhere

```sh
sqlite3 ~/.local/share/mqtt-explorer/history.db \
  "SELECT datetime(s.ts, 'unixepoch', 'localtime'), s.num
   FROM samples s JOIN topics t ON t.id = s.topic
   WHERE t.name = 'plug/1#power' ORDER BY s.ts DESC LIMIT 10;"
```

Tables: `topics(id, name)` (the series), `samples(topic, ts, num, text)` (`ts` in Unix seconds,
`num` for numbers, `text` for anything else), `alerts(ts, rule, topic, event, message)`. Read it
while the program runs if you like; don't write to it then.
