# Widgets

Every widget is tied to MQTT topics: it shows what arrives on its **state topic** and, if it is a
control, sends to its **command topic** (or the state topic when that is empty). The settings
every widget shares are described in [Dashboards › Widget settings](dashboards.md#widget-settings).
This page describes each type.

Quick reference:

| Group | Widgets |
|---|---|
| Controls | [Push button](#push-button), [Switch](#switch), [Checkbox](#checkbox), [Slider](#slider), [Knob](#knob), [Circular slider](#circular-slider), [Range](#range), [Number stepper](#number-stepper), [Joystick](#joystick), [Date picker](#date-picker), [Time picker](#time-picker), [Text input](#text-input), [Combo box](#combo-box), [Multi-choice buttons](#multi-choice-buttons), [Color picker](#color-picker) |
| Meters | [Gauge](#gauge), [Thermometer](#thermometer), [Analog meter](#analog-meter), [Digital readout](#digital-readout), [LED bar meter](#led-bar-meter), [Energy meter](#energy-meter), [Light meter](#light-meter), [Progress bar](#progress-bar), [Circular progress](#circular-progress) |
| Indicators | [Text and value](#text-and-value), [LED indicator](#led-indicator), [Alarm banner](#alarm-banner), [Status dot](#status-dot), [Badge](#badge), [Icon and shape](#icon-and-shape), [Busy spinner](#busy-spinner), [Clock](#clock) |
| Data and media | [Chart](#chart), [Message log](#message-log), [Data table](#data-table), [Timeline](#timeline), [Image](#image), [QR code](#qr-code), [Video stream](#video-stream), [Code editor](#code-editor), [Markdown text](#markdown-text) |
| Layout | [Panel and heading](#panel-and-heading), [Divider](#divider) |

## Values, templates and names

A few ideas come back in many widgets:

* **JSON path.** With a JSON message, the widget uses only the value at this path. Without one,
  the whole message is the value.
* **Send template.** What a control sends, with `{value}` replaced by its value: `{value}` sends
  the bare value, `{"brightness":{value}}` wraps it in JSON. Text is sent exactly as typed.
* **Value names.** `received=shown` lines that replace what arrives with friendlier words, for
  example `1=Open` and `0=Closed`.
* **Display format.** Text around the value, such as `{value} °C`, and the number of decimals
  (-1 shows the number as received).
* **Zones.** Colors for ranges of values, one per line, `from..to=color`. Either end may be left
  out. For a 12 V battery:

  ```
  ..11.5=red
  11.5..12.2=yellow
  12.2..14.4=green
  14.4..=red
  ```

  Colors are `red`, `orange`, `yellow`, `green`, `blue`, `cyan`, `gray` or `#rrggbb`.
* **Unit** and **Auto prefix.** Meters show a unit (V, A, W, Hz…). With auto prefix, 0.0123 A
  shows as 12.3 mA and 1530 W as 1.53 kW.

---

## Push button

Sends a message when clicked.

* **Caption**: the text on the button. Choose an **icon** to make it a round icon button with
  the caption below.
* **Payload**: what is sent.
* **Momentary**: sends **Payload** when pressed and **Release payload** when let go, like a
  doorbell button or a jog control.
* **Long-press payload**: sent instead when the button is held down (600 ms by default, set with
  **Long press**). A bar shows the hold time. The *on long press* script runs too.
* **Opens dashboard**: instead of sending, opens another dashboard as a pop-up, with
  **Parameters** (see [Pop-up dashboards](dashboards.md#pop-up-dashboards)).

Example: a garage door: command topic `garage/door/set`, payload `toggle`.

## Switch

An on/off switch that follows the device's state.

* **State "on"** / **State "off"**: the values that mean on and off when they arrive on the state
  topic (after the JSON path). `ON` and `OFF` by default.
* **Send when on** / **Send when off**: what is sent when you flip it, exactly as typed:
  `1`, `set light on` or `{"power":true}`. Empty sends the state value.

The switch shows the state that arrives, not the one you clicked: if the device doesn't confirm,
the switch goes back. Devices that don't report their state can use the command topic as state
topic too, with **Retain** on.

Example (Tasmota): state topic `stat/lamp/POWER`, command topic `cmnd/lamp/POWER`.

## Checkbox

Like the [switch](#switch), drawn as a box with a **Caption**; it has its own **Send when ticked**
and **Send when cleared** payloads.

## Slider

A scale to set a number.

* **Range**: min, max and step.
* **Vertical**: stands upright.
* **Send while dragging**: sends continuously; otherwise only when you let go. Combine with
  **Debounce** to limit the messages.
* **Send template**: `{value}` or JSON such as `{"brightness":{value}}`.

## Knob

A rotary knob for a number: drag up or down, or use the mouse wheel. Settings like the
[slider](#slider), plus a **Unit** shown after the value and **Send while turning**.

## Circular slider

A slider bent into an arc. **Arc**: where it starts (0° = right, clockwise) and how far it runs.
Otherwise like the [knob](#knob).

## Range

A slider with two handles, for a low and a high limit (a thermostat band, say).

* It reads the first two numbers of the message that arrives: `18.5,22`, `[18.5, 22]` and
  `{"min":18.5,"max":22}` all work.
* **Send template**: `{lo},{hi}` or `{"min":{lo},"max":{hi}}`.

## Number stepper

A number with − and + buttons. Sends the new value after each press. Range: min, max and step.

## Joystick

A stick to drag, sending the position: x and y from −1 to 1, right and up positive.

* **Axes**: x and y, x only or y only.
* **Sending**: at most every so many milliseconds while held, with a number of decimals.
* **Send template**: such as `{"x":{x},"y":{y}}`.

Letting go sends 0, 0. Useful for pan-and-tilt cameras and robots.

## Date picker

Shows and sets a date, `yyyy-mm-dd`. **Years offered** limits the calendar's year list.

## Time picker

Shows and sets a time, `HH:MM` (also found inside JSON). **Minutes** sets the step, for example
15 for quarter hours.

## Text input

A text box; what you type is sent when you press Enter, through the **Send template**.
**Options**: hide the text (passwords), a clear button, a maximum length.

## Combo box

A drop-down list. **Choices** are `label=payload` lines:

```
Low=1
Medium=2
High=3
```

Choosing an entry sends its payload; a payload arriving on the state topic selects the matching
entry.

## Multi-choice buttons

The same **Choices** as the [combo box](#combo-box), shown as segmented buttons or as a list of
radio buttons, across or down.

## Color picker

Shows and sends a color. **Color format**: `#rrggbb`, `r,g,b` or JSON (`{"r":255,"g":128,"b":0}`),
through a send template. It understands any of these when they arrive.

---

## Gauge

A 240° dial with a colored arc up to the value and a pointer.

* **Range**: min and max.
* **Tick marks**: numbered divisions, and minor ticks between them (0 = none).
* **Colors**: **Cold → hot** colors the arc from blue to red along the range.

## Thermometer

A tube with a colored column and a scale; −10 to 40 °C with cold-to-hot colors by default.

* **Classic** style: an ivory plate in a brass rim with red spirit, and optionally a **°F scale**
  next to the °C one (values must then be in °C).
* **Horizontal**: lying down, bulb on the left; make the card wide.

## Analog meter

A moving-coil panel meter, like the voltmeters and ammeters on old instrument panels.

* A cream scale plate behind glass in a dark case, a mirror strip under the scale, stop pins at
  both ends, and a tapered black needle under a cover with its zero-adjust screw.
* **The needle moves like a real one**: it swings to the new value, overshoots a little and
  settles, and bounces off the stop pins when the value is off the scale. (With
  **Animations** set to *Economy* it settles without overshooting; with *Off* it jumps.)
* **Range**: min and max. Ranges that cross zero (−5…+5 A, a battery charging and discharging)
  get a bold zero mark, and the needle rests there before the first value arrives.
* **Scale**: the number of **divisions** and **minor** ticks between them; when the minor ticks
  split a division in two equal halves, the middle one is longer. **Whole numbers** labels the
  scale at round values; turn it off to split the range exactly into the divisions.
* **Unit**: printed large on the dial.
* **Zones**: colored bands along the scale.
* The exact value is shown under the meter, beside it on wide low cards, or in the corner of the
  dial on small ones.

Tips: a card 2 cells wide and 2 high looks best. For a 230 V mains meter use 0…300 with 6
divisions and 4 minor ticks; for a 12 V battery 10…15 with zones as in
[Values, templates and names](#values-templates-and-names).

## Digital readout

A 7-segment display, like a multimeter's. Optionally shows the minimum and maximum since the
program started. **Unit**, **decimals**, **auto prefix** and **zones** (which color the digits).

## LED bar meter

A row (or column) of lit segments, green to yellow to red, like an audio level meter.

* **Bar**: number of segments, **Vertical**, **Peak hold** (keeps the highest segment lit for 3 s).
* **Logarithmic**: for values that span several powers of ten (light, sound, radio signal). Min
  must then be above 0.

## Energy meter

An electricity (or water, or gas) meter with rolling number drums, for a total that only goes up,
such as a smart plug's kWh.

* **Unit** (kWh, Wh, m³…) and **Drums**: how many whole drums, and how many red decimal drums.
* **Disc**: a spinning disc whose speed follows the power, shown as text too. If the message
  carries the power, set **Power JSON path** and its **Power unit**; otherwise the power is
  estimated from how fast the total rises (kWh gives kW) and shown with "≈".
* **Extra readings**: other fields of the same message, on a strip under the disc, one per line
  as `field=unit` or `field=text with {value}`:

  ```
  volts=V
  current=A
  pf=PF {value}
  ```

* **This month**: a second, smaller counter with this month's use.
  * With a **month topic** (and JSON path), it shows that value.
  * Otherwise it is worked out from the meter's readings: the use of every day of the month,
    each day from its first reading to the first reading of the next day. If the readings only
    start after the 1st, the label says "(since the 14th)", for example.
* **Use bars**: bars of the use per day or per month under the counter (make the card 3 rows
  tall). Click them to switch.

**The bar-chart button** in the meter's top right corner opens its use in a window of its own:
the last 31 days or 13 months as large bars (**Per day** / **Per month**), with today's or this
month's use so far, the average and the total. Hover over a bar to read it. It works whatever the
card's size, also without use bars on the card.

**Readings are kept in the history database.** Every energy meter on a dashboard (with a plain
topic, not a wildcard) is recorded by itself: at most one reading every 5 minutes, kept 400 days.
They are listed in the History tab with a ⚡, where **Use per day** and **Use per month** show the
same figures, with averages. Older versions kept the readings in a file per widget; those are moved
into the database the first time the program starts. A meter with an *on receive* script keeps its
readings in its own file instead, since the database can't know what the script does to the value.

## Light meter

A logarithmic scale from night to sunlight, for a light level in lux, with a pointer and a
description of the level such as "Office lighting". **Levels** are `lux=description` lines you can
change; **Auto prefix** shows klx.

## Progress bar

A horizontal bar filled from min to max.

## Circular progress

A ring filled from min to max, with the value in the middle. **Colors** are zones
(`..20=red`, `20..50=orange`).

---

## Text and value

Shows the value as text: a temperature, a status, anything.

* **Display format** (`{value} °C`) and **Decimals**.
* **Value names** (`ON=Running`).
* **Font size**.
* An *on display* script or a **Text** binding can compute what is shown (see
  [Scripts](scripting.md)).

## LED indicator

A lamp: lit for the **on** value, dark for **off**. With **Value names** it also shows a label.

## Alarm banner

A red banner that appears while a condition holds; otherwise "All clear" (or what you write in
**When clear**).

* **Alarm when**: a condition such as `> 30`, `< 5`, `== ALARM`, `!= OK`. A JSON path in the
  condition reads another field of the same message: `pf < 0.9`.
* **Message**: shown in the banner; `{value}` is replaced (`Freezer at {value} °C`).
* **Blink**: flashes while active.

For alarms that must reach you when the dashboard isn't open, use [alert rules](rules.md).

## Status dot

Green while messages keep coming, orange when the topic has been silent longer than **Silent
after** seconds, red on an **offline** value. Shows "last seen … ago". Point it at a device's
last-will topic (`tele/plug/LWT`, say). **Online value** / **Offline value**: online, connected,
true and 1 (and their opposites) are understood anyway.

## Badge

A colored chip showing the value; the color is chosen by the text or by numeric ranges (zones).

## Icon and shape

A shape colored, turned or filled by the value: circle, square, triangle, star, heart, drop,
light bulb, an **arrow** turned by the value in degrees (wind direction), a **gear** that turns
while on, a **pie** filled by the value. Without a matching color, "yes" values use the widget
color and "no" values grey.

## Busy spinner

Spins while a condition (**Busy when**) holds, for example while a backup runs, then shows a tick
and the **Idle text** ("Done").

## Clock

A digital or analog clock: 12 or 24 hours, seconds, date. **Time zone**: empty for this
computer's, or an offset such as `+05:30` or `UTC-3`. Needs no topic.

---

## Chart

Plots numbers over time.

* **Chart type**: line, area, bars over time, bars of the latest value of each series, or pie.
* **Series**: which lines to draw.
  * Empty: one series per topic (when the state topic has wildcards), or one per number field of
    a JSON message, or the value itself.
  * Or a list of `Label=JSON path[=color]` lines:

    ```
    Kitchen=kitchen.temp
    Hall=hall.temp=orange
    ```

* **Y axis**: min and max (equal = automatic). **Axis titles**. **Legend**.
* **Points**: how many to keep, and how many minutes to show (0 = all).
* **Keep history across restarts**: keeps the points in a small file.
* **Start with the recorded values**: fills the chart from the [history](history.md) database
  when the program starts, over the time shown (or 24 hours). The topic must be recorded. For
  charts with a Series list, each JSON path must be recorded as a field of the topic.

Hover over the chart to read the values.

## Message log

The latest messages of a topic or filter, newest first. **Lines kept** sets how many.

## Data table

Shows JSON as a table: an array of objects or arrays, an object of objects, or a flat object.

* **Columns**: `path=Header` lines (empty = all fields); `@key` is the object key.
* **Options**: header, stripes, maximum rows, decimals.

Click a header to sort by that column.

## Timeline

A list of events with times. It understands JSON with `event`/`title`, `time`/`ts`,
`detail`/`description` and `level`/`color` fields; **Fields** maps other names
(`title=event`, `time=ts`…). Plain text becomes the title, with the arrival time. **Events kept**
sets how many.

## Image

Shows a PNG or JPEG picture that arrives as the message: raw bytes, base64 text, or a `data:` URI.
Large pictures are scaled down to 1280 pixels. Can be rotated.

## QR code

Turns the value (or a fixed text, **Without a topic**) into a QR code. With a **Display format**
such as `WIFI:T:WPA;S:home;P:{value};;` it makes a Wi-Fi login code.

## Video stream

An IP camera or other video stream on the dashboard. See [Video](video.md).

## Code editor

Edits text or JSON with line numbers and JSON coloring; **Format** and **Compact** buttons; sends
the text through the **Send template**. A message on the state topic replaces the text unless you
are editing it. Handy for device configuration messages.

## Markdown text

Formatted text: headings, **bold**, *italic*, `code`, lists, links. `{value}` is replaced by the
latest message; with no text at all, the message itself is shown as Markdown.

---

## Panel and heading

A heading card with an icon and Markdown text, to label a part of the dashboard.

## Divider

A line with a section title, drawn without a card. **Vertical** draws it upright.
