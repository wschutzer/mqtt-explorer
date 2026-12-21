# Scripts and bindings

Widgets can run small JavaScript programs: to transform what arrives, decide how it looks, change
what is sent, act on a timer, or control other widgets. Alert rules can use a JavaScript
condition too.

There are two kinds:

* **Scripts** are a few lines that run on an event (a message arrives, a button is pressed…).
* **Bindings** are single expressions that decide one property of a widget (its color, whether
  it is visible…), worked out again whenever something changes.

They run in the QuickJS engine built into the program. Each run may take at most 250 ms and all
scripts together may use 32 MB of memory; they can't read files or reach the network. A mistake
therefore can't hang or crash the program: the widget shows "⚠ script error", and hovering over
it tells you what went wrong.

## Scripts

Open a widget's settings and unfold **Scripts**. **Insert example** puts a working example in
the box for each event.

| Event | Runs | `event.payload` is | The script can |
|---|---|---|---|
| **On receive** | for every message on the widget's topic | the message, as text (`event.topic` is its topic) | change `event.payload` to change the value; set `event.preventDefault = true` to ignore the message |
| **On display** | after a new value arrived | the widget's current value | set `event.text` and/or `event.color` |
| **On tap / send** | before the widget sends | what would be sent (`event.topic` is where to) | change `event.payload` or `event.topic`; `event.preventDefault = true` sends nothing |
| **On timer** | every N seconds (set next to it) | the current value | anything below |
| **On long press** | a push button held down | the long-press payload | like *on tap* |

### What a script can use

* **`event`**: described in the table above.
* **`event.data`**: an object kept between runs, one per widget. Use it to remember things:
  the previous value, a counter, when something last happened.
* **`app.publish(topic, payload, retain, qos)`**: sends a message. `payload` may be an object;
  it is then sent as JSON. `retain` and `qos` may be left out (not retained, QoS 0).
* **`app.log(…)`**: writes its arguments to the status bar and the Explorer's Live log. Objects
  are written as JSON.
* **`app.lastPayload(topic)`**: the latest message received on any topic the program knows of,
  as text, or `null`.
* **`app.vars`**: an object shared by every script and binding, for example
  `app.vars.mode = 'away'`. Bindings that use `vars` are worked out again when it changes. It is
  not saved when the program closes.
* **`widgets.<name>`**: another widget, by its **Script name** (or its title:
  `widgets['Living room']`). Read `.value` (JSON is parsed for you), or set `.visible`,
  `.disabled`, `.title`, `.text`, `.color`, `.value` (as if that value had arrived), or for a
  video widget `.url`. Grouped widgets are reached all at once by the group's name. These changes
  last until the program restarts.
* **`app.openDashboard(name, params, asPanel)`** and **`app.closeDashboard(name)`**: open or
  close a [pop-up dashboard](dashboards.md#pop-up-dashboards).
* Everything standard JavaScript has: `JSON`, `Math`, `Date`, `Number`, string and array
  methods, regular expressions.

### Examples

**On receive**: Celsius in a JSON message to Fahrenheit:

```js
var j = JSON.parse(event.payload);
event.payload = (j.temp * 9 / 5 + 32).toFixed(1);
```

**On receive**: ignore impossible readings (a sensor that sometimes reports −127 °C):

```js
var v = Number(event.payload);
if (isNaN(v) || v < -40 || v > 85) event.preventDefault = true;
```

**On receive**: smooth a jumpy value (running average over the last 10):

```js
var d = event.data;
d.list = d.list || [];
d.list.push(Number(event.payload));
if (d.list.length > 10) d.list.shift();
var sum = d.list.reduce(function (a, b) { return a + b; }, 0);
event.payload = (sum / d.list.length).toFixed(2);
```

**On display**: text and color by value:

```js
var v = Number(event.payload);
event.text = v.toFixed(1) + ' °C';
event.color = v > 30 ? 'red' : (v < 5 ? 'blue' : 'green');
```

**On tap**: send JSON instead of the bare value:

```js
event.payload = JSON.stringify({ state: event.payload, at: Date.now() });
```

**On tap**: a button that toggles "away" mode and shows it on another widget, sending nothing:

```js
app.vars.away = !app.vars.away;
widgets.status.text = app.vars.away ? 'Away' : 'Home';
event.preventDefault = true;
```

**On timer** (every 1 s): power from two other topics:

```js
var w = Number(app.lastPayload('power/volts')) * Number(app.lastPayload('power/amps'));
if (!isNaN(w)) app.publish('power/watts', w.toFixed(1));
```

**On timer** (every 60 s): a heartbeat:

```js
app.publish('explorer/heartbeat', new Date().toISOString(), false, 0);
```

**On receive**: count door openings today:

```js
var d = event.data, today = new Date().toDateString();
if (d.day !== today) { d.day = today; d.count = 0; }
if (event.payload === 'open') d.count++;
event.payload = String(d.count);
```

## Bindings

Unfold **Bindings** in a widget's settings. Each one is a single JavaScript expression:

| Binding | Decides | Example |
|---|---|---|
| **Color** | the widget's color | `value.temp > 30 ? 'red' : 'green'` |
| **Visible** | whether it shows | `vars.mode == 'expert'` |
| **Disabled** | whether it can be used | `widgets.power.value == 'OFF'` |
| **Title** | its title | `'Pump ' + (value == 'ON' ? 'running' : 'stopped')` |
| **Text** | the text shown (text and LED widgets) | `(value * 1.8 + 32).toFixed(1) + ' °F'` |

An expression can use:

* `value`: the widget's value; JSON is parsed, so `value.temp` works;
* `msg`: the whole last message, parsed too; `payload`: the value as text;
* `topic`, `vars` (= `app.vars`), `widgets` and `app`.

Bindings are worked out again for every message and whenever `app.vars` changes. Hidden widgets
still show faintly in edit mode, so you can find them.

Colors can be names (`red`, `orange`, `yellow`, `green`, `blue`, `cyan`, `gray`) or `#rrggbb`.

## Script conditions in alert rules

An [alert rule](rules.md) with the condition **a script says so** is a single expression, like a
binding, that is true while the alert should be on:

```js
value.temp > 30 && value.hum > 80
```

It sees `value` (after the rule's JSON field, parsed), `msg` (the whole message), `topic` and
`vars`. Rule scripts run on the program's background thread, apart from the dashboards: `widgets`
and `app.vars` set by widget scripts aren't visible there.

## Writing scripts that work well

Scripts run on the same thread that draws the window. A slow script makes the whole program
sluggish, and on a Raspberry Pi every millisecond counts. Some advice:

**Keep them small and quick.**

* Prefer a **binding** to a script when all you need is a color, a title or visibility: it is one
  line and easier to read later.
* Prefer a **JSON path** to an *on receive* script that only picks a field: it costs nothing.
* Prefer **value names**, **display format** and **zones** to *on display* scripts that only map
  values to words or colors.
* Don't loop over big data on every message. If a script must, keep a summary in `event.data`
  instead of the whole history.

**Mind how often they run.**

* *On receive* runs for every message: on a topic that changes 10 times a second, that is 10
  runs a second. Use **Debounce** on sending widgets and **at most one value every** on recording.
* *On timer* runs whether or not anything changed. Every few seconds is usually plenty; every
  second only when it matters.
* Publishing from *on receive* to a topic the same widget listens to makes a loop. Publish to
  another topic, or check first: `if (event.payload !== event.data.last) { … }`.

**Expect odd messages.**

* Messages are text. Convert: `Number(event.payload)`, and check with `isNaN()`.
* `JSON.parse` throws on anything that isn't JSON. Guard it:

  ```js
  var j;
  try { j = JSON.parse(event.payload); } catch (e) { event.preventDefault = true; return; }
  ```

  (A `return` ends the script early.)
* Fields may be missing: `(j.sensor || {}).temp` instead of `j.sensor.temp`.
* `app.lastPayload()` returns `null` until a message has arrived on that topic.

**Keep state in the right place.**

* `event.data` for one widget's memory; `app.vars` for what several widgets share. Both are lost
  when the program closes. To keep something, publish it retained and read it back with
  `app.lastPayload()`.
* `var` inside a script is local to that run. Don't put things on `globalThis`: every widget
  shares it, and names collide.

**Find mistakes.**

* `app.log('temp is', v)` writes to the status bar and the Live log (Explorer tab).
* "⚠ script error" on a card: hover over it for the message and line.
* A script that takes more than 250 ms is stopped, with the error "stopped: took longer than
  250 ms". An endless loop shows up this way.
* Try the code on a test topic first: publish test messages from the Explorer's publish bar.

**Be careful with what you load.** Scripts can publish to any topic. A dashboard shared over
MQTT or imported from a file can carry scripts; the program marks such dashboards, but load them
only from people you trust. Rules, which can run shell commands, never come with a dashboard.
