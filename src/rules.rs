// SPDX-License-Identifier: GPL-3.0-or-later
//! Alert rules: what they are, and the state machine that decides when one
//! fires and clears. No threads or I/O here; watch.rs feeds it messages and
//! clock ticks and carries out what it returns.
//!
//! Two kinds of rule:
//! * momentary ("any message", "value changed"): every matching message
//!   fires, at most once per cooldown;
//! * conditions (above, equals, no message for N s, a script, …): fire when
//!   the condition becomes true (and has held for `hold_s`), clear when it
//!   is false again, so a value sitting above a limit alerts once, not on
//!   every message. A wildcard topic keeps one state per matching topic.

use crate::util::{json_extract, parse_number, topic_matches, valid_filter};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Cond {
    #[default]
    Any,
    Changed,
    Equals,
    NotEquals,
    Contains,
    Above,
    Below,
    Between,
    Outside,
    Silent,
    Script,
}

impl Cond {
    pub const ALL: [Cond; 11] = [
        Cond::Above,
        Cond::Below,
        Cond::Between,
        Cond::Outside,
        Cond::Equals,
        Cond::NotEquals,
        Cond::Contains,
        Cond::Changed,
        Cond::Any,
        Cond::Silent,
        Cond::Script,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Cond::Any => "any message arrives",
            Cond::Changed => "the value changes",
            Cond::Equals => "the value is",
            Cond::NotEquals => "the value is not",
            Cond::Contains => "the value contains",
            Cond::Above => "the value is above",
            Cond::Below => "the value is below",
            Cond::Between => "the value is between",
            Cond::Outside => "the value is outside",
            Cond::Silent => "no message arrives for",
            Cond::Script => "a script says so",
        }
    }

    /// Fires on messages, without a state that clears.
    pub fn momentary(self) -> bool {
        matches!(self, Cond::Any | Cond::Changed)
    }

    pub fn numeric(self) -> bool {
        matches!(self, Cond::Above | Cond::Below | Cond::Between | Cond::Outside)
    }

    pub fn uses_a(self) -> bool {
        !matches!(self, Cond::Any | Cond::Changed | Cond::Silent | Cond::Script)
    }

    pub fn uses_b(self) -> bool {
        matches!(self, Cond::Between | Cond::Outside)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Rule {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    /// Topic or filter (+ and # wildcards).
    pub topic: String,
    /// Look at this field of JSON payloads ("" = the whole payload).
    pub json_path: String,
    pub cond: Cond,
    pub a: String,
    pub b: String,
    /// JavaScript expression for Cond::Script (`value`, `msg`, `topic`).
    pub script: String,
    /// The condition must hold this long before the rule fires (s).
    pub hold_s: f64,
    /// Cond::Silent: how long without a message (s).
    pub silent_s: f64,
    /// At most one firing per topic this often (s).
    pub cooldown_s: f64,
    /// React to retained messages (the broker's stored last value).
    pub retained: bool,
    /// Alert text; {rule} {topic} {value} {time} {seconds} are filled in.
    pub message: String,
    // ---- actions ----
    pub notify: bool,
    pub notify_clear: bool,
    pub pub_topic: String,
    pub pub_payload: String,
    /// Published when the alert clears ("" = nothing).
    pub pub_clear_payload: String,
    pub pub_qos: u8,
    pub pub_retain: bool,
    /// Shell command; the details come in MQTT_* environment variables.
    pub command: String,
    pub command_clear: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            id: 0,
            name: "New rule".into(),
            enabled: true,
            topic: String::new(),
            json_path: String::new(),
            cond: Cond::Above,
            a: String::new(),
            b: String::new(),
            script: String::new(),
            hold_s: 0.0,
            silent_s: 600.0,
            cooldown_s: 60.0,
            retained: true,
            message: String::new(),
            notify: true,
            notify_clear: false,
            pub_topic: String::new(),
            pub_payload: String::new(),
            pub_clear_payload: String::new(),
            pub_qos: 0,
            pub_retain: false,
            command: String::new(),
            command_clear: false,
        }
    }
}

impl Rule {
    /// Does the rule have what it needs to run? (Why not, otherwise.)
    pub fn problem(&self) -> Option<String> {
        let t = self.topic.trim();
        if t.is_empty() {
            return Some("Set a topic".into());
        }
        if !valid_filter(t) {
            return Some("The topic is not a valid topic or filter".into());
        }
        let num = |s: &str| parse_number(s.trim()).is_some();
        match self.cond {
            c if c.numeric() && !num(&self.a) => Some("Enter a number to compare with".into()),
            c if c.uses_b() && !num(&self.b) => Some("Enter both ends of the range".into()),
            Cond::Contains if self.a.is_empty() => Some("Enter the text to look for".into()),
            Cond::Silent if self.silent_s < 1.0 => Some("The silence must last at least 1 s".into()),
            Cond::Script if self.script.trim().is_empty() => Some("Write the script".into()),
            _ => None,
        }
    }

    /// Short description of the condition, e.g. "above 30".
    pub fn describe(&self) -> String {
        let a = self.a.trim();
        let b = self.b.trim();
        match self.cond {
            Cond::Any => "any message".into(),
            Cond::Changed => "changes".into(),
            Cond::Equals => format!("= {a}"),
            Cond::NotEquals => format!("\u{2260} {a}"),
            Cond::Contains => format!("contains \u{201c}{}\u{201d}", self.a),
            Cond::Above => format!("> {a}"),
            Cond::Below => format!("< {a}"),
            Cond::Between => format!("between {a} and {b}"),
            Cond::Outside => format!("outside {a}\u{2026}{b}"),
            Cond::Silent => format!("silent for {}", fmt_secs(self.silent_s)),
            Cond::Script => "script".into(),
        }
    }

    /// Fields that decide when the rule fires: changing one resets its state.
    fn trigger_key(&self) -> String {
        format!(
            "{}|{}|{:?}|{}|{}|{}|{}|{}|{}",
            self.topic.trim(),
            self.json_path.trim(),
            self.cond,
            self.a,
            self.b,
            self.script,
            self.hold_s,
            self.silent_s,
            self.retained
        )
    }

    /// The alert text with its placeholders.
    pub fn template(&self) -> &str {
        if !self.message.trim().is_empty() {
            return &self.message;
        }
        match self.cond {
            Cond::Silent => "{rule}: nothing from {topic} for {seconds}",
            _ => "{rule}: {topic} = {value}",
        }
    }

    /// The alert text for this rule.
    pub fn text(&self, topic: &str, value: &str, ts: f64, seconds: f64) -> String {
        fill(self.template(), self, topic, value, ts, seconds)
    }
}

/// Fill in {rule} {topic} {value} {time} {seconds}.
pub fn fill(template: &str, rule: &Rule, topic: &str, value: &str, ts: f64, seconds: f64) -> String {
    template
        .replace("{rule}", &rule.name)
        .replace("{topic}", topic)
        .replace("{value}", value)
        .replace("{time}", &crate::util::fmt_hms(ts))
        .replace("{seconds}", &fmt_secs(seconds))
}

pub fn fmt_secs(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    match s {
        0..=119 => format!("{s} s"),
        120..=7199 => format!("{} min", s / 60),
        _ => format!("{:.1} h", s as f64 / 3600.0),
    }
}

/// What the engine decided.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub kind: Kind,
    pub rule: u64,
    pub topic: String,
    pub value: String,
    pub message: String,
    pub ts: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fired,
    Cleared,
    /// A script failed; `message` says why.
    Error,
}

#[derive(Default, Clone, Debug)]
struct TopicState {
    /// The condition holds (since `since`).
    holds: bool,
    since: f64,
    /// Fired and not cleared.
    active: bool,
    last_fire: f64,
    /// Last live message (Cond::Silent).
    last_msg: f64,
    /// Hash of the previous value (Cond::Changed): payloads can be large.
    prev: Option<u64>,
    /// The value, cut short, for alert texts.
    value: String,
}

/// Longest value kept per topic for alert texts.
const MAX_VALUE: usize = 1000;

fn short(v: &str) -> String {
    if v.len() <= MAX_VALUE {
        return v.to_string();
    }
    let mut cut = MAX_VALUE;
    while !v.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\u{2026}", &v[..cut])
}

fn hash(v: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Per-rule status for the editor.
#[derive(Default, Clone, Debug)]
pub struct Status {
    pub last_topic: String,
    pub last_value: String,
    pub last_seen: f64,
    pub last_fired: f64,
    pub active: usize,
    /// Topics whose condition holds but which wait for `hold_s` or the cooldown.
    pub waiting: usize,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Engine {
    rules: Vec<Rule>,
    keys: HashMap<u64, String>,
    states: HashMap<(u64, String), TopicState>,
    pub status: HashMap<u64, Status>,
    connected: bool,
}

/// Script conditions are evaluated by the caller: (code, value, payload, topic).
pub type ScriptFn<'a> = &'a mut dyn FnMut(&str, &str, &str, &str) -> Result<bool, String>;

impl Engine {
    /// New rule list. Rules whose trigger didn't change keep their state;
    /// returns the ids of rules whose alerts should be withdrawn.
    pub fn set_rules(&mut self, rules: Vec<Rule>, now: f64) -> Vec<u64> {
        let mut dropped = Vec::new();
        let mut keys = HashMap::new();
        for r in &rules {
            let key = r.trigger_key();
            let usable = r.enabled && r.problem().is_none();
            if self.keys.get(&r.id) != Some(&key) || !usable {
                self.states.retain(|(id, _), _| *id != r.id);
                self.status.remove(&r.id);
                if self.keys.contains_key(&r.id) {
                    dropped.push(r.id);
                }
            }
            if usable {
                keys.insert(r.id, key);
            }
        }
        for id in self.keys.keys() {
            if !rules.iter().any(|r| r.id == *id) {
                dropped.push(*id);
            }
        }
        self.states.retain(|(id, _), _| keys.contains_key(id));
        self.status.retain(|id, _| keys.contains_key(id));
        self.keys = keys;
        self.rules = rules;
        // Exact-topic silence rules start counting now.
        for r in self.rules.iter().filter(|r| self.keys.contains_key(&r.id) && r.cond == Cond::Silent) {
            let t = r.topic.trim();
            if !t.contains(['+', '#']) {
                self.states.entry((r.id, t.to_string())).or_insert_with(|| TopicState { last_msg: now, ..Default::default() });
            }
        }
        dropped.sort_unstable();
        dropped.dedup();
        dropped
    }

    /// The broker connection came up or went down. Silence is only counted
    /// while connected: after a reconnection, it starts again.
    pub fn connection(&mut self, up: bool, now: f64) {
        if up && !self.connected {
            for s in self.states.values_mut() {
                s.last_msg = now;
            }
        }
        self.connected = up;
    }

    pub fn message(&mut self, topic: &str, payload: &[u8], retained: bool, ts: f64, script: ScriptFn) -> Vec<Event> {
        let mut out = Vec::new();
        let text = String::from_utf8_lossy(payload);
        for i in 0..self.rules.len() {
            let r = &self.rules[i];
            if !self.keys.contains_key(&r.id) || !topic_matches(r.topic.trim(), topic) {
                continue;
            }
            let r = r.clone();
            let key = (r.id, topic.to_string());
            if r.cond == Cond::Silent {
                // A retained message only says the topic exists: start watching it.
                let st = self.states.entry(key).or_insert_with(|| TopicState { last_msg: ts, ..Default::default() });
                if !retained {
                    st.last_msg = ts;
                    st.value = short(text.trim());
                    if st.active {
                        st.active = false;
                        out.push(Event { kind: Kind::Cleared, rule: r.id, topic: topic.into(), value: st.value.clone(), message: r.text(topic, &st.value, ts, 0.0), ts });
                    }
                }
                self.note(&r, topic, &text, ts);
                continue;
            }
            if retained && !r.retained {
                continue;
            }
            let full = if r.json_path.trim().is_empty() {
                text.trim().to_string()
            } else {
                match json_extract(&text, r.json_path.trim()) {
                    Some(v) => v,
                    None => continue,
                }
            };
            let value = short(&full);
            self.note(&r, topic, &value, ts);
            let st = self.states.entry(key).or_default();
            st.value = value.clone();
            match r.cond {
                Cond::Any | Cond::Changed => {
                    let h = hash(&full);
                    let changed = st.prev.is_some_and(|p| p != h);
                    st.prev = Some(h);
                    let hit = r.cond == Cond::Any || changed;
                    if hit && (st.last_fire == 0.0 || ts - st.last_fire >= r.cooldown_s) {
                        st.last_fire = ts;
                        out.push(Event { kind: Kind::Fired, rule: r.id, topic: topic.into(), value: value.clone(), message: r.text(topic, &value, ts, 0.0), ts });
                    }
                }
                _ => {
                    let holds = match r.cond {
                        Cond::Script => match script(&r.script, &full, &text, topic) {
                            Ok(b) => {
                                if let Some(s) = self.status.get_mut(&r.id) {
                                    s.error = None;
                                }
                                Some(b)
                            }
                            Err(e) => {
                                let s = self.status.entry(r.id).or_default();
                                if s.error.as_deref() != Some(e.as_str()) {
                                    s.error = Some(e.clone());
                                    out.push(Event { kind: Kind::Error, rule: r.id, topic: topic.into(), value: value.clone(), message: format!("{}: script error: {e}", r.name), ts });
                                }
                                None
                            }
                        },
                        c => check(c, &full, &r.a, &r.b),
                    };
                    let st = self.states.get_mut(&(r.id, topic.to_string())).expect("inserted above");
                    match holds {
                        Some(true) => {
                            if !st.holds {
                                st.holds = true;
                                st.since = ts;
                            }
                            // At once when no hold time is due; the clock (tick) does the rest.
                            let rested = st.last_fire == 0.0 || ts - st.last_fire >= r.cooldown_s;
                            if !st.active && ts - st.since >= r.hold_s && rested {
                                st.active = true;
                                st.last_fire = ts;
                                out.push(Event { kind: Kind::Fired, rule: r.id, topic: topic.into(), value: value.clone(), message: r.text(topic, &value, ts, 0.0), ts });
                            }
                        }
                        Some(false) => {
                            st.holds = false;
                            if st.active {
                                st.active = false;
                                out.push(Event { kind: Kind::Cleared, rule: r.id, topic: topic.into(), value: value.clone(), message: r.text(topic, &value, ts, 0.0), ts });
                            }
                        }
                        None => {}
                    }
                }
            }
        }
        // Only what fired here: the whole state is gone through once a second, in tick().
        for e in &out {
            if e.kind == Kind::Fired {
                self.status.entry(e.rule).or_default().last_fired = e.ts;
            }
        }
        out
    }

    fn note(&mut self, r: &Rule, topic: &str, value: &str, ts: f64) {
        let s = self.status.entry(r.id).or_default();
        s.last_topic = topic.to_string();
        s.last_value = value.chars().take(200).collect();
        s.last_seen = ts;
    }

    /// Time passes: conditions that have held long enough fire, silences are noticed.
    pub fn tick(&mut self, now: f64) -> Vec<Event> {
        let mut out = Vec::new();
        let rules: HashMap<u64, &Rule> = self.rules.iter().filter(|r| self.keys.contains_key(&r.id)).map(|r| (r.id, r)).collect();
        let mut keys: Vec<&(u64, String)> = self.states.keys().collect();
        keys.sort();
        let keys: Vec<(u64, String)> = keys.into_iter().cloned().collect();
        let mut counts: HashMap<u64, (usize, usize)> = HashMap::new();
        for key in keys {
            let Some(r) = rules.get(&key.0) else { continue };
            let st = self.states.get_mut(&key).expect("listed");
            let c = counts.entry(r.id).or_default();
            if r.cond == Cond::Silent {
                if self.connected && !st.active && now - st.last_msg >= r.silent_s {
                    st.active = true;
                    st.last_fire = now;
                    let quiet = now - st.last_msg;
                    out.push(Event { kind: Kind::Fired, rule: r.id, topic: key.1.clone(), value: st.value.clone(), message: r.text(&key.1, &st.value, now, quiet), ts: now });
                }
            } else if !r.cond.momentary() && st.holds && !st.active {
                let held = now - st.since >= r.hold_s;
                let rested = st.last_fire == 0.0 || now - st.last_fire >= r.cooldown_s;
                if held && rested {
                    st.active = true;
                    st.last_fire = now;
                    out.push(Event { kind: Kind::Fired, rule: r.id, topic: key.1.clone(), value: st.value.clone(), message: r.text(&key.1, &st.value, now, 0.0), ts: now });
                } else {
                    c.1 += 1;
                }
            }
            if st.active {
                c.0 += 1;
            }
        }
        for (id, s) in self.status.iter_mut() {
            let (active, waiting) = counts.get(id).copied().unwrap_or_default();
            s.active = active;
            s.waiting = waiting;
        }
        for e in &out {
            if e.kind == Kind::Fired {
                self.status.entry(e.rule).or_default().last_fired = e.ts;
            }
        }
        out
    }

    pub fn rule(&self, id: u64) -> Option<&Rule> {
        self.rules.iter().find(|r| r.id == id)
    }
}

/// Does `value` meet the condition? None: can't tell (not a number, …).
pub fn check(c: Cond, value: &str, a: &str, b: &str) -> Option<bool> {
    let v = value.trim();
    let num = |s: &str| parse_number(s.trim());
    let same = |x: &str, y: &str| match (num(x), num(y)) {
        (Some(p), Some(q)) => p == q,
        _ => x.trim() == y.trim(),
    };
    Some(match c {
        Cond::Equals => same(v, a),
        Cond::NotEquals => !same(v, a),
        Cond::Contains => !a.is_empty() && v.contains(a),
        Cond::Above => num(v)? > num(a)?,
        Cond::Below => num(v)? < num(a)?,
        Cond::Between | Cond::Outside => {
            let (x, y) = (num(a)?, num(b)?);
            let inside = (x.min(y)..=x.max(y)).contains(&num(v)?);
            inside == (c == Cond::Between)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(cond: Cond, a: &str) -> Rule {
        Rule { id: 1, name: "R".into(), topic: "s/+/t".into(), cond, a: a.into(), cooldown_s: 0.0, ..Default::default() }
    }

    fn no_js(_: &str, _: &str, _: &str, _: &str) -> Result<bool, String> {
        Err("no".into())
    }

    fn kinds(ev: &[Event]) -> Vec<(Kind, &str)> {
        ev.iter().map(|e| (e.kind, e.topic.as_str())).collect()
    }

    #[test]
    fn checks() {
        assert_eq!(check(Cond::Above, "30.5", "30", ""), Some(true));
        assert_eq!(check(Cond::Above, "abc", "30", ""), None);
        assert_eq!(check(Cond::Equals, "1.0", "1", ""), Some(true));
        assert_eq!(check(Cond::Equals, "ON", "on", ""), Some(false));
        assert_eq!(check(Cond::Between, "5", "10", "0"), Some(true));
        assert_eq!(check(Cond::Outside, "11", "0", "10"), Some(true));
        assert_eq!(check(Cond::Contains, "door open", "open", ""), Some(true));
    }

    #[test]
    fn state_fires_once_per_topic_and_clears() {
        let mut e = Engine::default();
        e.set_rules(vec![rule(Cond::Above, "30")], 0.0);
        let mut js = no_js;
        assert_eq!(kinds(&e.message("s/a/t", b"31", false, 1.0, &mut js)), [(Kind::Fired, "s/a/t")]);
        assert!(e.message("s/a/t", b"35", false, 2.0, &mut js).is_empty(), "no repeat while it holds");
        assert_eq!(kinds(&e.message("s/b/t", b"40", false, 3.0, &mut js)), [(Kind::Fired, "s/b/t")]);
        assert!(e.message("s/a/t", b"oops", false, 4.0, &mut js).is_empty(), "not a number: no change");
        assert_eq!(kinds(&e.message("s/a/t", b"20", false, 5.0, &mut js)), [(Kind::Cleared, "s/a/t")]);
        e.tick(5.0);
        assert_eq!(e.status[&1].active, 1);
        let ev = e.message("s/a/t", b"31", false, 6.0, &mut js);
        assert_eq!(ev[0].message, "R: s/a/t = 31");
        assert!(e.message("x/a/t", b"99", false, 7.0, &mut js).is_empty(), "other topics");
    }

    #[test]
    fn hold_cooldown_and_retained() {
        let mut e = Engine::default();
        let mut r = rule(Cond::Above, "30");
        r.hold_s = 10.0;
        r.cooldown_s = 100.0;
        r.retained = false;
        e.set_rules(vec![r], 0.0);
        let mut js = no_js;
        assert!(e.message("s/a/t", b"31", true, 0.0, &mut js).is_empty(), "retained ignored");
        assert!(e.message("s/a/t", b"31", false, 1.0, &mut js).is_empty(), "must hold 10 s");
        assert!(e.tick(1.0).is_empty());
        assert_eq!(e.status[&1].waiting, 1);
        assert!(e.tick(10.0).is_empty());
        assert_eq!(e.tick(11.0).len(), 1);
        e.message("s/a/t", b"20", false, 12.0, &mut js);
        e.message("s/a/t", b"31", false, 13.0, &mut js);
        assert!(e.tick(50.0).is_empty(), "cooldown");
        assert_eq!(e.tick(111.0).len(), 1);
        e.message("s/a/t", b"20", false, 112.0, &mut js);
        e.message("s/a/t", b"31", false, 113.0, &mut js);
        assert!(e.tick(120.0).is_empty(), "a short spike does not fire");
        e.message("s/a/t", b"20", false, 121.0, &mut js);
        assert!(e.tick(300.0).is_empty());
    }

    #[test]
    fn momentary() {
        let mut e = Engine::default();
        let mut r = rule(Cond::Changed, "");
        r.cooldown_s = 5.0;
        e.set_rules(vec![r], 0.0);
        let mut js = no_js;
        assert!(e.message("s/a/t", b"on", false, 1.0, &mut js).is_empty(), "first value");
        assert!(e.message("s/a/t", b"on", false, 2.0, &mut js).is_empty());
        assert_eq!(e.message("s/a/t", b"off", false, 3.0, &mut js).len(), 1);
        assert!(e.message("s/a/t", b"on", false, 4.0, &mut js).is_empty(), "cooldown");
        assert_eq!(e.message("s/a/t", b"off", false, 9.0, &mut js).len(), 1);
        let mut r = rule(Cond::Any, "");
        r.json_path = "btn".into();
        e.set_rules(vec![r], 10.0);
        assert!(e.message("s/a/t", b"{}", false, 11.0, &mut js).is_empty(), "path missing");
        assert_eq!(e.message("s/a/t", br#"{"btn":"x"}"#, false, 12.0, &mut js)[0].value, "x");
    }

    #[test]
    fn silence() {
        let mut e = Engine::default();
        let mut exact = rule(Cond::Silent, "");
        exact.topic = "dev/x".into();
        exact.silent_s = 60.0;
        let mut wild = exact.clone();
        wild.id = 2;
        wild.topic = "dev/+/alive".into();
        e.set_rules(vec![exact, wild], 0.0);
        assert!(e.tick(100.0).is_empty(), "not connected: no silence");
        e.connection(true, 100.0);
        let mut js = no_js;
        e.message("dev/y/alive", b"1", true, 101.0, &mut js);
        let ev = e.tick(161.0);
        assert_eq!(kinds(&ev), [(Kind::Fired, "dev/x"), (Kind::Fired, "dev/y/alive")]);
        assert_eq!(ev[0].message, "R: nothing from dev/x for 61 s");
        assert_eq!(kinds(&e.message("dev/x", b"hi", false, 170.0, &mut js)), [(Kind::Cleared, "dev/x")]);
        e.connection(false, 180.0);
        e.connection(true, 500.0);
        assert!(e.tick(559.0).is_empty(), "reconnecting restarts the count");
        assert_eq!(e.tick(561.0).len(), 1, "dev/x again; dev/y still active");
    }

    #[test]
    fn scripts_and_edits() {
        let mut e = Engine::default();
        let mut r = rule(Cond::Script, "");
        r.script = "value > 3".into();
        e.set_rules(vec![r.clone()], 0.0);
        let mut calls = 0;
        let mut js = |code: &str, v: &str, _: &str, _: &str| {
            calls += 1;
            if v == "bad" { Err(format!("{code}: oops")) } else { Ok(v.parse::<f64>().unwrap() > 3.0) }
        };
        assert_eq!(e.message("s/a/t", b"5", false, 1.0, &mut js).len(), 1);
        let ev = e.message("s/a/t", b"bad", false, 2.0, &mut js);
        assert_eq!(ev[0].kind, Kind::Error);
        assert!(e.message("s/a/t", b"bad", false, 3.0, &mut js).is_empty(), "same error reported once");
        assert_eq!(calls, 3);
        // Renaming keeps the state; changing the condition drops it.
        r.name = "S".into();
        assert!(e.set_rules(vec![r.clone()], 4.0).is_empty());
        e.tick(4.0);
        assert_eq!(e.status[&1].active, 1);
        r.script = "value > 4".into();
        assert_eq!(e.set_rules(vec![r.clone()], 5.0), [1]);
        assert_eq!(e.set_rules(vec![], 6.0), [1]);
        assert!(Rule { topic: "a/#/b".into(), ..Default::default() }.problem().is_some());
    }
}
