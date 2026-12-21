# Alerts and rules

The **Rules** tab watches topics for you and raises an alert when something is wrong: a freezer
that warms up, a battery running low, a sensor that went quiet. An alert can show a desktop
notification, publish a message or run a command.

Rules run in the background, whatever tab is shown and while the window is minimised, as long as
the program runs and is connected.

## Making a rule

Press **New rule**, or select a topic in the Explorer and press **New alert rule…**, which fills
in the topic and a likely condition.

### When

* **Topic**: one topic, or a filter with `+` and `#`. With a filter, each matching topic is
  watched on its own: `sensors/+/battery` below 20 raises a separate alert for each sensor.
* **JSON field**: for JSON messages, the value to look at: `temp`, `sensor.value`, `list[0]`.
  The Explorer's [JSON viewer](explorer.md#the-json-viewer) copies these paths.
* **Alert when**: the condition.

| Condition | Alerts when |
|---|---|
| is above / is below | the number is above (below) the limit |
| is between / is outside | the number is inside (outside) two limits |
| is / is not | the value is (isn't) this text or number (`1` and `1.0` count as equal) |
| contains | the text contains this |
| the value changes | a message differs from the one before |
| any message arrives | any message arrives: a doorbell, a motion sensor |
| no message for | nothing arrived for so many seconds: a dead battery, a crashed device |
| a script says so | a JavaScript expression is true, e.g. `value.temp > 30 && value.hum > 80` (see [Scripts](scripting.md#script-conditions-in-alert-rules)) |

* **Only after it has held for**: waits before alerting, so short spikes are ignored. A freezer
  door opened for a minute shouldn't wake anyone.
* **At most once every**: a quiet time after each alert.
* **React to retained messages**: whether the retained message the broker sends on connecting
  counts. Usually yes (you want to know the battery is low even if that was reported before the
  program started); turn it off for momentary events.

Silence ("no message for") is only counted while connected, and starts again after a
reconnection, so a network outage doesn't raise alerts for every sensor.

### How alerts behave

A condition alerts **once** when it becomes true, and the alert is **back to normal** when the
condition becomes false again. It doesn't repeat on every message while it holds.

"The value changes" and "any message arrives" have no "normal" state: they alert on every
matching message, but not more often than the quiet time allows.

### Alert text

What the alert says. `{rule}`, `{topic}`, `{value}`, `{time}` and `{seconds}` (for silence) are
filled in. Empty uses a sensible text, shown as a hint in the box.

### Then: actions

Each one is optional.

* **Desktop notification**: a notification on the desktop, and optionally another when the alert
  clears. It goes through the desktop's notification service (with `busctl`), so it works on
  Raspberry Pi OS, GNOME, KDE and others.
* **Publish to**: a topic and a **Message**, and optionally another message **When normal**, for
  example to switch a fan on and off again. `{rule}`, `{topic}`, `{value}` and `{time}` are filled
  in, in the topic and the message. **Retain** and QoS as usual. Be careful not to publish to the
  topic the rule watches: that makes a loop.
* **Run a command**: a shell command (run with `sh`), and optionally another when the alert
  clears. The alert arrives in environment variables:

  | Variable | Contains |
  |---|---|
  | `MQTT_RULE` | the rule's name |
  | `MQTT_TOPIC` | the topic |
  | `MQTT_VALUE` | the value |
  | `MQTT_MESSAGE` | the alert text |
  | `MQTT_EVENT` | `fired`, `cleared` or `test` |

  For example:

  ```sh
  espeak "$MQTT_MESSAGE"
  curl -d "$MQTT_MESSAGE" ntfy.sh/my-alerts
  echo "$(date) $MQTT_EVENT $MQTT_TOPIC=$MQTT_VALUE" >> ~/alerts.log
  ```

  Values are never pasted into the command itself, so a message can't sneak in commands of its
  own; quote the variables as above. A command still running after 60 seconds is stopped,
  together with anything it started. If it fails, the alert log says why.

**Test the actions** carries out the rule's actions once, as if it had fired (with
`MQTT_EVENT=test`).

## Alerts

* A **banner** under the tabs shows the newest alert, with **Acknowledge** and a button to see
  them all.
* A **red counter** next to the connection status says how many alerts haven't been acknowledged.
  Click it to open the Rules tab.
* The Rules tab lists the active alerts at the top. **Acknowledge** dismisses one; an alert whose
  condition still holds stays listed, greyed, until it clears.
* Each rule in the list has a light: green when all is well, red while alerting, orange while
  the condition holds but the rule is still waiting (**Only after it has held for**) or when the
  rule has a problem (an unfinished setting, a script error), grey when disabled or nothing has
  arrived yet. Hover over the light to read why. Its **Status** (below the settings) shows the last value,
  when it arrived and when the rule last fired.

## The alert log

The bottom of the Rules tab lists what happened: alerts fired, cleared and tested, and failed
actions. It is kept in the history database for 180 days. **Clear** empties it.

## Limits and safety

* A rule that fires more than 20 times a minute pauses its actions (and log entries) for a
  minute; its alert still shows. This stops a mistake, such as a rule that publishes to the topic
  it watches, from flooding the broker or the disk.
* Rules live in the settings file, not in dashboards. Sharing or importing a dashboard never
  brings rules, and so never brings commands, with it.
* Commands run as you, with your permissions. Only put commands there you would type yourself.
