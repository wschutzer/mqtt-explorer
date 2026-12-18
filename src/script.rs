// SPDX-License-Identifier: GPL-3.0-or-later
//! Widget scripts (JavaScript, run by the embedded QuickJS engine).
//!
//! Modelled on MQTT Dash: every widget may have small scripts that run on
//! certain events and see an `event` object plus an `app` object:
//!
//! * on receive   - `event.payload` / `event.topic` of an incoming message;
//!                  change `event.payload` to transform it, or set
//!                  `event.preventDefault = true` to ignore the message.
//! * on display   - `event.payload` is the current value; set `event.text`
//!                  and/or `event.color` ("#rrggbb") to change how it is shown.
//! * on tap/send  - runs before the widget publishes `event.payload` to
//!                  `event.topic`; change them, or cancel with preventDefault.
//! * on timer     - runs every N seconds; `event.payload` is the current value.
//!
//! * on long press - a push button held down; `event.payload` is its
//!                  long-press payload.
//!
//! `event.data` is an object kept between calls (per widget).
//! `app.publish(topic, payload, retain, qos)`, `app.log(...)` and
//! `app.lastPayload(topic)` talk to the rest of the program.
//! `app.vars` is shared by all scripts and expressions (not saved).
//! `widgets.<name>` reaches another widget: read `.value`, set `.visible`,
//! `.disabled`, `.title`, `.text`, `.color` or `.value` (until restart).
//!
//! Expressions (bindings) are one-liners such as
//! `value.temp > 30 ? "red" : "green"`, with `value` (the widget's value,
//! parsed as JSON when it is JSON), `msg` (the whole message), `topic`,
//! `vars` and `widgets`.
//!
//! Scripts are sandboxed: no files, no network, a memory limit and a time
//! limit per run, so a mistake cannot hang the program.

use rquickjs::{Context, Ctx, Function, Object, Runtime, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long one script run may take.
const TIME_LIMIT: Duration = Duration::from_millis(250);
const MEMORY_LIMIT: usize = 32 * 1024 * 1024;
/// Payload text kept per topic for `app.lastPayload()`.
const MAX_LAST: usize = 16 * 1024;
const MAX_LAST_TOPICS: usize = 5000;

/// Things a script asked the program to do.
pub enum ScriptAction {
    Publish { topic: String, payload: String, retain: bool, qos: u8 },
    Log(String),
    /// `app.openDashboard(name, {param: value}, asPanel)`
    Open { name: String, params: Vec<(String, String)>, panel: bool },
    /// `app.closeDashboard(name)` ("" = all pop-ups)
    Close(String),
}

/// Input and output of one script run.
#[derive(Default, Clone)]
pub struct Event {
    pub payload: String,
    pub topic: String,
    pub text: Option<String>,
    pub color: Option<String>,
    pub prevent: bool,
}

#[derive(Default)]
struct Shared {
    actions: Vec<ScriptAction>,
    last: HashMap<String, String>,
    /// Widget name -> current value, for `widgets.x.value`.
    values: HashMap<String, String>,
    /// `widgets.x.prop = value` assignments: (name, prop, JSON value).
    overrides: Vec<(String, String, String)>,
    vars_changed: bool,
}

pub struct Engine {
    _rt: Runtime,
    ctx: Context,
    shared: Rc<RefCell<Shared>>,
    deadline: Rc<Cell<Instant>>,
}

const PRELUDE: &str = r#"
globalThis.__data = {};
globalThis.app = {
    publish: function (topic, payload, retain, qos) {
        if (payload === undefined || payload === null) payload = "";
        else if (typeof payload === "object") payload = JSON.stringify(payload);
        else payload = String(payload);
        __publish(String(topic), payload, !!retain, (qos | 0));
    },
    log: function () {
        __log(Array.prototype.map.call(arguments, function (a) {
            return (typeof a === "object") ? JSON.stringify(a) : String(a);
        }).join(" "));
    },
    lastPayload: function (topic) {
        var p = __last(String(topic));
        return p === undefined ? null : p;
    },
    vars: new Proxy({}, {
        set: function (t, k, v) { t[k] = v; __varsChanged(); return true; },
        deleteProperty: function (t, k) { delete t[k]; __varsChanged(); return true; }
    }),
    setVar: function (k, v) { app.vars[k] = v; },
    openDashboard: function (name, params, asPanel) {
        var p = {};
        if (params && typeof params === "object") {
            for (var k in params) p[k] = (typeof params[k] === "object") ? JSON.stringify(params[k]) : String(params[k]);
        }
        __open(String(name), JSON.stringify(p), !!asPanel);
    },
    closeDashboard: function (name) { __close(name === undefined ? "" : String(name)); }
};
globalThis.__parse = function (s) {
    if (s === undefined || s === null) return null;
    try { return JSON.parse(s); } catch (e) { return s; }
};
globalThis.widgets = new Proxy({}, {
    get: function (t, name) {
        if (typeof name !== "string") return undefined;
        if (!t[name]) {
            t[name] = new Proxy({}, {
                get: function (o, prop) {
                    if (prop === "value") return __parse(__value(name));
                    return o[prop];
                },
                set: function (o, prop, v) {
                    o[prop] = v;
                    __setProp(name, String(prop), JSON.stringify(v === undefined ? null : v));
                    return true;
                }
            });
        }
        return t[name];
    }
});
globalThis.__exprCache = {};
globalThis.__expr = function (code, value, raw, topic, asBool) {
    var f = __exprCache[code];
    if (!f) {
        f = __exprCache[code] = new Function("value", "msg", "payload", "topic", "vars", "widgets", "app",
            "return (" + code + "\n);");
    }
    var r = f(__parse(value), __parse(raw), value, topic, app.vars, widgets, app);
    if (asBool) return !!r;
    if (r === undefined || r === null) return null;
    return (typeof r === "object") ? JSON.stringify(r) : String(r);
};
"#;

impl Engine {
    pub fn new() -> Result<Self, String> {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(MEMORY_LIMIT);
        // Generous limit for setting up; each run() sets its own deadline.
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(5)));
        let d = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > d.get())));
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let result: rquickjs::Result<()> = ctx.with(|ctx| {
            let g = ctx.globals();
            let s = shared.clone();
            g.set(
                "__publish",
                Function::new(ctx.clone(), move |topic: String, payload: String, retain: bool, qos: i32| {
                    s.borrow_mut().actions.push(ScriptAction::Publish {
                        topic,
                        payload,
                        retain,
                        qos: qos.clamp(0, 2) as u8,
                    });
                })?,
            )?;
            let s = shared.clone();
            g.set(
                "__log",
                Function::new(ctx.clone(), move |text: String| {
                    s.borrow_mut().actions.push(ScriptAction::Log(text));
                })?,
            )?;
            let s = shared.clone();
            g.set(
                "__last",
                Function::new(ctx.clone(), move |topic: String| -> Option<String> {
                    s.borrow().last.get(&topic).cloned()
                })?,
            )?;
            let s = shared.clone();
            g.set(
                "__value",
                Function::new(ctx.clone(), move |name: String| -> Option<String> { s.borrow().values.get(&name).cloned() })?,
            )?;
            let s = shared.clone();
            g.set(
                "__setProp",
                Function::new(ctx.clone(), move |name: String, prop: String, json: String| {
                    let mut sh = s.borrow_mut();
                    if sh.overrides.len() < 10_000 {
                        sh.overrides.push((name, prop, json));
                    }
                })?,
            )?;
            let s = shared.clone();
            g.set(
                "__open",
                Function::new(ctx.clone(), move |name: String, params: String, panel: bool| {
                    let params: Vec<(String, String)> = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&params)
                        .map(|m| m.into_iter().map(|(k, v)| (k, v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))).collect())
                        .unwrap_or_default();
                    s.borrow_mut().actions.push(ScriptAction::Open { name, params, panel });
                })?,
            )?;
            let s = shared.clone();
            g.set(
                "__close",
                Function::new(ctx.clone(), move |name: String| {
                    s.borrow_mut().actions.push(ScriptAction::Close(name));
                })?,
            )?;
            let s = shared.clone();
            g.set(
                "__varsChanged",
                Function::new(ctx.clone(), move || {
                    s.borrow_mut().vars_changed = true;
                })?,
            )?;
            ctx.eval::<(), _>(PRELUDE)?;
            Ok(())
        });
        if let Err(e) = result {
            return Err(ctx.with(|c| describe_error(&c, e)));
        }
        Ok(Engine { _rt: rt, ctx, shared, deadline })
    }

    /// Remember the latest payload of every topic for `app.lastPayload()`.
    pub fn note_message(&self, topic: &str, payload: &[u8]) {
        let mut s = self.shared.borrow_mut();
        if !s.last.contains_key(topic) && s.last.len() >= MAX_LAST_TOPICS {
            return;
        }
        let cut = &payload[..payload.len().min(MAX_LAST)];
        s.last.insert(topic.to_string(), String::from_utf8_lossy(cut).into_owned());
    }

    /// Everything scripts asked for since the last call.
    pub fn take_actions(&self) -> Vec<ScriptAction> {
        std::mem::take(&mut self.shared.borrow_mut().actions)
    }

    /// The value `widgets.<name>.value` returns.
    pub fn set_widget_value(&self, name: &str, value: &str) {
        let mut s = self.shared.borrow_mut();
        if s.values.get(name).map(String::as_str) != Some(value) {
            s.values.insert(name.to_string(), value.to_string());
        }
    }

    /// `widgets.x.prop = v` assignments since the last call.
    pub fn take_overrides(&self) -> Vec<(String, String, String)> {
        std::mem::take(&mut self.shared.borrow_mut().overrides)
    }

    /// Did a script change `app.vars` since the last call?
    pub fn take_vars_changed(&self) -> bool {
        std::mem::take(&mut self.shared.borrow_mut().vars_changed)
    }

    /// Evaluate a binding expression. Text result (None for null/undefined),
    /// or "true"/"false" when `as_bool`.
    pub fn eval_expr(&self, code: &str, value: &str, raw: &str, topic: &str, as_bool: bool) -> Result<Option<String>, String> {
        if code.trim().is_empty() {
            return Ok(None);
        }
        self.deadline.set(Instant::now() + TIME_LIMIT);
        self.ctx.with(|ctx| {
            let res: rquickjs::Result<Option<String>> = (|| {
                let f: Function = ctx.globals().get("__expr")?;
                let v: Value = f.call((code, value, raw, topic, as_bool))?;
                Ok(to_text(&ctx, v))
            })();
            res.map_err(|e| describe_error(&ctx, e))
        })
    }

    /// Forget a widget's `event.data` (e.g. after its scripts were edited).
    pub fn reset_data(&self, widget: u64) {
        self.ctx.with(|ctx| {
            let _ = ctx.eval::<(), _>(format!("delete globalThis.__data[{widget}];"));
        });
    }

    /// Run `code` for widget `widget`; `ev` is updated with what the script set.
    pub fn run(&self, widget: u64, code: &str, ev: &mut Event) -> Result<(), String> {
        if code.trim().is_empty() {
            return Ok(());
        }
        self.deadline.set(Instant::now() + TIME_LIMIT);
        // The user's code becomes the body of a function(event, app).
        let src = format!(
            "(function (event) {{\n\
             var __d = globalThis.__data;\n\
             event.data = __d[{widget}] || (__d[{widget}] = {{}});\n\
             try {{ (function (event, app) {{\n{code}\n}})(event, globalThis.app); }}\n\
             finally {{ __d[{widget}] = event.data; }}\n\
             return event; }})"
        );
        self.ctx.with(|ctx| {
            let res: rquickjs::Result<()> = (|| {
                let f: Function = ctx.eval(src.as_bytes().to_vec())?;
                let input = Object::new(ctx.clone())?;
                input.set("payload", ev.payload.as_str())?;
                input.set("topic", ev.topic.as_str())?;
                input.set("preventDefault", false)?;
                let out: Object = f.call((input,))?;
                ev.payload = to_text(&ctx, out.get::<_, Value>("payload")?).unwrap_or_default();
                ev.topic = to_text(&ctx, out.get::<_, Value>("topic")?).unwrap_or_default();
                ev.text = to_text(&ctx, out.get::<_, Value>("text")?);
                ev.color = to_text(&ctx, out.get::<_, Value>("color")?);
                ev.prevent = out.get::<_, Option<bool>>("preventDefault")?.unwrap_or(false);
                Ok(())
            })();
            res.map_err(|e| describe_error(&ctx, e))
        })
    }
}

/// JS value -> text (`undefined`/`null` -> None; objects as JSON).
fn to_text<'js>(ctx: &Ctx<'js>, v: Value<'js>) -> Option<String> {
    if v.is_undefined() || v.is_null() {
        return None;
    }
    if let Some(s) = v.as_string() {
        return s.to_string().ok();
    }
    if v.is_object() {
        if let Ok(Some(s)) = ctx.json_stringify(v.clone()) {
            return s.to_string().ok();
        }
    }
    // Numbers, booleans: let JavaScript format them.
    let string_fn: Function = ctx.globals().get("String").ok()?;
    string_fn.call::<_, String>((v,)).ok()
}

fn describe_error(ctx: &Ctx<'_>, e: rquickjs::Error) -> String {
    if let rquickjs::Error::Exception = e {
        let v = ctx.catch();
        if let Some(ex) = v.as_exception() {
            let msg = ex.message().unwrap_or_default();
            // "interrupted" is what QuickJS says when our time limit stops a script.
            if msg.contains("interrupted") {
                return format!("stopped: took longer than {} ms", TIME_LIMIT.as_millis());
            }
            let line = ex.stack().and_then(|s| s.lines().find(|l| l.contains("<eval>")).map(str::to_string));
            return match line {
                Some(l) => format!("{msg} ({})", l.trim()),
                None => msg,
            };
        }
        if let Some(t) = to_text(ctx, v) {
            return format!("uncaught: {t}");
        }
    }
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(payload: &str) -> Event {
        Event { payload: payload.into(), topic: "t".into(), ..Default::default() }
    }

    #[test]
    fn transforms_and_publishes() {
        let e = Engine::new().unwrap();
        let mut x = ev(r#"{"temp": 20}"#);
        e.run(1, "var j = JSON.parse(event.payload); event.payload = (j.temp * 1.8 + 32).toFixed(1); app.publish('out', {f: event.payload}, true, 1);", &mut x)
            .unwrap();
        assert_eq!(x.payload, "68.0");
        match e.take_actions().as_slice() {
            [ScriptAction::Publish { topic, payload, retain, qos }] => {
                assert_eq!((topic.as_str(), payload.as_str(), *retain, *qos), ("out", r#"{"f":"68.0"}"#, true, 1));
            }
            _ => panic!("expected one publish"),
        }
    }

    #[test]
    fn data_persists_and_prevent_default() {
        let e = Engine::new().unwrap();
        for _ in 0..3 {
            let mut x = ev("1");
            e.run(7, "event.data.n = (event.data.n || 0) + 1; event.text = 'n=' + event.data.n; event.preventDefault = event.data.n < 3;", &mut x)
                .unwrap();
            if x.text.as_deref() == Some("n=3") {
                assert!(!x.prevent);
                return;
            }
            assert!(x.prevent);
        }
        panic!("data did not persist");
    }

    #[test]
    fn errors_and_time_limit() {
        let e = Engine::new().unwrap();
        let err = e.run(1, "nope();", &mut ev("")).unwrap_err();
        assert!(err.contains("nope"), "{err}");
        let err = e.run(1, "while (true) {}", &mut ev("")).unwrap_err();
        assert!(err.contains("stopped"), "{err}");
        // The engine still works afterwards.
        let mut x = ev("2");
        e.run(1, "event.payload = String(Number(event.payload) * 2);", &mut x).unwrap();
        assert_eq!(x.payload, "4");
    }

    #[test]
    fn expressions_vars_widgets() {
        let e = Engine::new().unwrap();
        let c = |code: &str, v: &str| e.eval_expr(code, v, v, "t", false).unwrap();
        assert_eq!(c("value.temp > 30 ? 'red' : 'green'", r#"{"temp":31}"#).as_deref(), Some("red"));
        assert_eq!(c("value > 30 ? 'red' : null", "12"), None);
        assert_eq!(c("value + ' W'", "ON").as_deref(), Some("ON W"));
        assert_eq!(e.eval_expr("value == 'ON'", "ON", "ON", "t", true).unwrap().as_deref(), Some("true"));
        assert!(e.eval_expr("nope(", "1", "1", "t", false).is_err());

        assert!(!e.take_vars_changed());
        e.run(1, "app.vars.mode = 'eco'; widgets.pump.visible = false; widgets['Living room'].title = 'Sala';", &mut ev("")).unwrap();
        assert!(e.take_vars_changed());
        assert_eq!(c("vars.mode", "").as_deref(), Some("eco"));
        let o = e.take_overrides();
        assert_eq!(o[0], ("pump".to_string(), "visible".to_string(), "false".to_string()));
        assert_eq!(o[1].2, "\"Sala\"");
        e.set_widget_value("tank", r#"{"level":40}"#);
        assert_eq!(c("widgets.tank.value.level * 2", "").as_deref(), Some("80"));
        assert_eq!(c("widgets.none.value", ""), None);
    }

    #[test]
    fn last_payload() {
        let e = Engine::new().unwrap();
        e.note_message("power/volts", b"12.5");
        e.note_message("power/amps", b"2");
        let mut x = ev("");
        e.run(1, "event.payload = String(Number(app.lastPayload('power/volts')) * Number(app.lastPayload('power/amps'))); event.color = app.lastPayload('none') === null ? 'ok' : 'bad';", &mut x)
            .unwrap();
        assert_eq!(x.payload, "25");
        assert_eq!(x.color.as_deref(), Some("ok"));
    }
}
