# The Explorer

The Explorer tab shows the topics you subscribed to as a tree, the messages they carry, and a
bar for publishing.

## Subscriptions

Type a topic or filter in the box at the top left and press **Subscribe** (or Enter). Choose the
QoS first if it matters. Each subscription is listed with a **✖** to remove it. They are saved
and made again on every connection.

* `#` subscribes to everything. Fine on a small home broker; on a busy one it can be thousands
  of messages a second.
* `home/#` everything under `home`.
* `home/+/temperature` the temperature of every room.

**Only your own subscriptions show here.** Dashboards, alert rules and the history subscribe to
the topics they need by themselves, but those messages are kept out of the Explorer unless one
of your subscriptions also covers them. When you add a subscription, topics that the program
already knew of (through a dashboard, say) appear in the tree at once, with their last messages.
When you remove one, its topics leave the tree.

## The topic tree

Each line shows a topic level, its latest payload (shortened), the time it arrived and how many
messages it has had. Click the triangle to open or close a branch. With a topic selected, the up and down arrow keys
move through the tree, and left and right close and open branches.

* **filter** (top right of the tree) shows only topics whose name contains the text.
* **Expand all** / **Collapse all** open or close every branch.
* **Clear** forgets everything received so far.
* Drag the line between the tree and the details to make either side wider; the split is saved.

## Details

Click a topic to see it on the right.

The buttons at the top:

* **Use topic in Publish** puts the topic in the publish bar.
* **Copy topic**, **Copy payload** copy to the clipboard.
* **Add to dashboard ▸** creates a widget for this topic and opens its settings.
* **Record history** saves this topic's values to the history database (see [History](history.md)).
  When a recording filter already covers the topic, the button says **● Recorded** instead.
* **Show history** opens the topic in the History tab.
* **New alert rule…** starts a rule for this topic in the Rules tab, with a sensible
  condition (above the current value for numbers, "changes" for anything else).
* **Clear retained…** publishes an empty retained message, which makes the broker forget the
  retained value of this topic.

Below them: the topic, when the message arrived, its QoS, whether it was retained, its size and
how many messages the topic has had; then the payload in the [JSON viewer](#the-json-viewer).

**History (newest first)** lists the last 25 messages of the topic. Click one to show it in the
viewer above; while you look at an older message, new ones don't replace it. **Show the newest**
goes back to following the latest message.

## The JSON viewer

Messages that are JSON are shown as a tree of their fields. The same viewer is used in the
History tab.

* **Tree** / **Text** switch between the tree and the formatted text.
* Branches (objects `{…}` and lists `[…]`) say how many fields or items they hold. The first two
  levels start open; **Expand all** and **Collapse all** open or close everything.
* **Click a field** to select it. Right under it appear its path, in the form widgets and
  rules use (`sensor.values[0]`), and buttons: **Copy path**, **Copy value**, and more where
  they apply (record it, set an alert, plot it). Click it again to close them.
* In the Explorer, the selected field also has **Record this field**, which saves its values to the
  [history](history.md) as a series of its own, and **Alert on this field…**, which starts an
  [alert rule](rules.md) watching it.
* **Right-click a field** for a menu: **Copy value**, **Copy value, formatted** (for objects and
  lists) and **Copy path**.
* **Copy all** copies the whole message, formatted; **Copy compact** copies it on one line.

Text is green, numbers blue, true/false orange and null grey. Messages that aren't JSON are
shown as text, which you can select and copy with the mouse.

## Live log

The **Live log** tab on the right lists messages as they arrive: time, topic, `[R]` for retained
messages, and the payload. **Pause** stops it, **Auto-scroll** keeps the newest line in view,
**Topic contains** filters it, **Clear** empties it. Scripts write here too, with `app.log()`.
The last 2000 lines are kept.

## Publishing

The bar at the bottom sends a message: topic, payload (several lines are fine), QoS and
**Retain**. **Ctrl+Enter** in the payload publishes. **Format JSON** indents a JSON payload, or
says what is wrong with it.

## The status bar

At the bottom of the window: the number of topics in the tree, the messages received, the
message rate, and notes such as "Subscribed to home/#". When the program can't keep up and has to
drop messages, the number dropped is shown here too.
