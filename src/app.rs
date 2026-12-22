// SPDX-License-Identifier: GPL-3.0-or-later
//! Main window: connection bar, Explorer tab and Dashboard tab.

mod help_ui;
mod history_ui;
mod rules_ui;

use crate::config::{self, Config};
use crate::history::{History, RecordCfg};
use crate::rules::Rule;
use crate::watch::Watch;
use crate::dashboard::{self, named_color, DashAction, DashCtx, DashUi, Dashboard, Editor, Kind, WState, WidgetCfg};
use crate::script::{Engine, Event, ScriptAction};
use crate::mqtt::{ConnectParams, Link, LinkState, NetEvent};
use crate::topics::{Msg, TopicTree};
use crate::util::*;
use egui::{pos2, vec2, Align, Align2, Color32, FontId, Id, Key, Layout, Modifiers, Rect, RichText, Sense, Stroke, TextEdit};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::time::Duration;

const MAX_PER_FRAME: usize = 2000;
const MAX_TOPICS: usize = 5000;
const MAX_LOG_LINES: usize = 2000;
const LOG_PREVIEW: usize = 200;
const ROW_H: f32 = 20.0;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Explorer,
    Dashboard,
    Rules,
    History,
    Connection,
    Help,
}

#[derive(PartialEq, Clone, Copy)]
enum SideTab {
    Details,
    Log,
}

pub struct App {
    cfg: Config,
    port_text: String,
    link: Link,
    rx: Receiver<NetEvent>,
    /// The user asked for a connection (it may still be connecting).
    active: bool,
    state: LinkState,
    status: String,
    tab: Tab,

    // Explorer
    tree: TopicTree,
    /// Topics that only dashboards, rules or history asked for: kept out of
    /// the Explorer, but remembered so new widgets get their last value.
    others: TopicTree,
    selected: Option<usize>,
    tree_filter: String,
    sub_input: String,
    sub_qos: u8,
    pub_payload: String,
    side_tab: SideTab,
    detail_cache: Option<(usize, u64, crate::jsonview::JsonDoc)>,
    /// Which message of the selected topic is shown: (topic, receive time);
    /// None = the newest.
    detail_pick: Option<(usize, f64)>,
    log: VecDeque<String>,
    log_pause: bool,
    log_scroll: bool,
    log_filter: String,
    confirm_clear: Option<String>,

    // Dashboard
    states: HashMap<u64, WState>,
    dui: DashUi,
    next_id: u64,
    engine: Option<Engine>,
    /// Topic column width for the current set of visible rows.
    name_w_cache: (u64, f32),
    frames: u64,
    /// Next run time of each widget's timer script.
    timers: HashMap<u64, f64>,
    /// Debounced sends waiting for their time.
    pending: HashMap<u64, (dashboard::Publish, f64)>,
    /// Dashboards open as pop-ups or bottom panels.
    popups: Vec<Popup>,
    popup_seq: u64,
    share_open: bool,
    share_topic: String,
    share_retain: bool,
    load_open: bool,
    load_filter: String,
    load_follow: bool,
    /// Dashboards seen on the load filter: topic -> dashboard.
    found: BTreeMap<String, Dashboard>,

    // Status bar
    info: String,
    total: u64,
    rate_count: u64,
    rate_t0: f64,
    rate: f64,
    limit_warned: bool,

    dirty: bool,
    last_save: f64,
    last_history_save: f64,

    // Rules and history
    history: History,
    watch: Watch,
    /// What the watcher was last given.
    pushed: (Vec<Rule>, Vec<RecordCfg>),
    /// Last change to the rules or recording list not given to the watcher
    /// yet: when, and what they were then.
    edited_since: Option<(f64, Vec<Rule>, Vec<RecordCfg>)>,
    rules_ui: rules_ui::RulesUi,
    hist_ui: history_ui::HistUi,
    help_ui: help_ui::HelpUi,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (mut cfg, warning) = config::load();
        cfg.records.iter_mut().for_each(RecordCfg::upgrade);
        if warning.is_none() && cfg.dashboards.iter().any(|d| !d.widgets.is_empty()) {
            let _ = dashboard::save_snapshot(&cfg.dashboards, "Start of session", true);
        }
        crate::theme::apply(&cc.egui_ctx);
        if !cfg.separate_windows {
            cc.egui_ctx.set_embed_viewports(true);
        }
        let (mut link, rx) = Link::new(cc.egui_ctx.clone());
        let history = History::start(cc.egui_ctx.clone(), crate::history::db_path());
        let watch = Watch::start(cc.egui_ctx.clone(), history.sender());
        link.set_tap(crate::mqtt::Tap { tx: watch.tx.clone(), board: watch.board.clone(), wanted: watch.wanted.clone(), outbox: watch.outbox.clone() });
        let records = history_ui::all_records(&cfg);
        watch.configure(&cfg.rules, &records);
        let pushed = (cfg.rules.clone(), records);
        if cfg.zoom > 0.3 && cfg.zoom < 4.0 {
            cc.egui_ctx.set_zoom_factor(cfg.zoom);
        }
        let next_id = cfg
            .dashboards
            .iter()
            .flat_map(|d| d.widgets.iter().map(|w| w.id))
            .max()
            .unwrap_or(0)
            + 1;
        let start_tab = match cfg.last_tab.as_str() {
            "dashboard" => Tab::Dashboard,
            "rules" => Tab::Rules,
            "history" => Tab::History,
            "help" => Tab::Help,
            "connection" => Tab::Connection,
            _ => Tab::Explorer,
        };
        let (engine, engine_error) = match Engine::new() {
            Ok(e) => (Some(e), None),
            Err(e) => (None, Some(format!("Scripts are disabled: {e}"))),
        };
        let mut app = App {
            port_text: cfg.port.to_string(),
            cfg,
            link,
            rx,
            active: false,
            state: LinkState::Disconnected,
            status: "Disconnected".into(),
            tab: start_tab,
            tree: TopicTree::default(),
            others: TopicTree::default(),
            selected: None,
            tree_filter: String::new(),
            sub_input: "#".into(),
            sub_qos: 0,
            pub_payload: String::new(),
            side_tab: SideTab::Details,
            detail_cache: None,
            detail_pick: None,
            log: VecDeque::new(),
            log_pause: false,
            log_scroll: true,
            log_filter: String::new(),
            confirm_clear: None,
            states: HashMap::new(),
            dui: DashUi::default(),
            next_id,
            engine,
            name_w_cache: (u64::MAX, 0.0),
            frames: 0,
            timers: HashMap::new(),
            pending: HashMap::new(),
            popups: Vec::new(),
            popup_seq: 0,
            share_open: false,
            share_topic: String::new(),
            share_retain: true,
            load_open: false,
            load_filter: "mqtt-explorer/dashboard/#".into(),
            load_follow: true,
            found: BTreeMap::new(),
            info: warning.or(engine_error).unwrap_or_default(),
            total: 0,
            rate_count: 0,
            rate_t0: now(),
            rate: 0.0,
            limit_warned: false,
            dirty: false,
            last_save: now(),
            last_history_save: now(),
            history,
            watch,
            pushed,
            edited_since: None,
            rules_ui: Default::default(),
            hist_ui: Default::default(),
            help_ui: Default::default(),
        };
        // Make sure widget ids are unique (hand-edited files, imports).
        let mut seen = std::collections::HashSet::new();
        for d in &mut app.cfg.dashboards {
            for w in &mut d.widgets {
                if w.id == 0 || !seen.insert(w.id) {
                    w.id = app.next_id;
                    app.next_id += 1;
                    seen.insert(w.id);
                }
            }
        }
        app.sync_subscriptions();
        if app.cfg.auto_connect {
            app.connect();
        }
        app
    }

    // ---------------------------------------------------------- connection --

    fn connect(&mut self) {
        let host = self.cfg.host.trim().to_string();
        let port = match self.port_text.trim().parse::<u16>() {
            Ok(p) if p > 0 => p,
            _ => {
                self.info = "Port must be a number from 1 to 65535.".into();
                return;
            }
        };
        if host.is_empty() {
            self.info = "Please enter a host.".into();
            return;
        }
        if self.cfg.client_id.trim().is_empty() {
            self.cfg.client_id = config::random_client_id();
        }
        self.cfg.port = port;
        let params = ConnectParams {
            host: host.clone(),
            port,
            client_id: self.cfg.client_id.clone(),
            username: self.cfg.username.clone(),
            password: self.cfg.password.clone(),
            tls: self.cfg.tls,
            tls_accept_any: self.cfg.tls_accept_any,
        };
        match self.link.connect(params) {
            Ok(()) => {
                self.active = true;
                self.set_status(LinkState::Connecting, format!("Connecting to {host}:{port}\u{2026}"));
                self.dirty = true;
            }
            Err(e) => {
                self.link.disconnect();
                self.set_status(LinkState::Error, format!("Could not start connection: {e}"));
            }
        }
    }

    fn disconnect(&mut self) {
        self.link.disconnect();
        self.active = false;
        self.set_status(LinkState::Disconnected, "Disconnected".into());
    }

    fn set_status(&mut self, state: LinkState, text: String) {
        self.state = state;
        self.status = text;
    }

    /// Broker subscriptions = the user's filters + every widget's state topic.
    fn sync_subscriptions(&mut self) {
        let mut want: BTreeMap<String, u8> = self.cfg.subscriptions.clone();
        for d in self.cfg.dashboards.iter().chain(self.popups.iter().map(|p| &p.dash)) {
            for w in &d.widgets {
                let t = w.sub_topic.trim();
                if w.kind.subscribes() && valid_filter(t) {
                    let q = want.entry(t.to_string()).or_insert(w.qos);
                    *q = (*q).max(w.qos);
                }
                if let Some(t) = w.extra_topic().filter(|t| valid_filter(t)) {
                    let q = want.entry(t.to_string()).or_insert(w.qos);
                    *q = (*q).max(w.qos);
                }
            }
            if d.follow && valid_filter(&d.source_topic) {
                want.entry(d.source_topic.clone()).or_insert(1);
            }
        }
        if self.load_open && valid_filter(self.load_filter.trim()) {
            want.entry(self.load_filter.trim().to_string()).or_insert(1);
        }
        for r in self.cfg.rules.iter().filter(|r| r.enabled && r.problem().is_none()) {
            want.entry(r.topic.trim().to_string()).or_insert(0);
        }
        for r in self.cfg.records.iter().filter(|r| r.enabled && valid_filter(r.filter.trim())) {
            want.entry(r.filter.trim().to_string()).or_insert(0);
        }
        self.link.set_subscriptions(want);
        self.sort_topics();
    }

    /// Does one of the Explorer's own subscriptions cover this topic?
    fn explorer_wants(&self, topic: &str) -> bool {
        self.cfg.subscriptions.keys().any(|f| topic_matches(f, topic))
    }

    /// After the Explorer's subscriptions change, move topics between the
    /// Explorer tree and the hidden one so each shows only what it should.
    fn sort_topics(&mut self) {
        let subs: Vec<String> = self.cfg.subscriptions.keys().cloned().collect();
        let wanted = |t: &str| subs.iter().any(|f| topic_matches(f, t));
        let sel = self.selected.and_then(|i| self.tree.nodes.get(i)).map(|n| n.path.clone());
        let out = self.tree.split_off(|t| !wanted(t));
        let back = self.others.split_off(|t| wanted(t));
        if out.is_empty() && back.is_empty() {
            return;
        }
        for m in out {
            self.others.put(m);
        }
        for m in back {
            self.tree.put(m);
        }
        self.selected = sel.and_then(|p| self.tree.find(&p));
        self.detail_cache = None;
    }

    // ------------------------------------------------------------ messages --

    fn poll_network(&mut self, ctx: &egui::Context) {
        let mut handled = 0;
        while handled < MAX_PER_FRAME {
            let Ok(ev) = self.rx.try_recv() else { break };
            handled += 1;
            match ev {
                NetEvent::Status { gen, state, text } => {
                    if self.link.is_current(gen) {
                        let now_connected = state == LinkState::Connected && self.state != LinkState::Connected;
                        self.link.connected = state == LinkState::Connected;
                        self.set_status(state, text);
                        if now_connected {
                            self.connected_publishes();
                        }
                    }
                }
                NetEvent::Msg { gen, topic, payload, qos, retain, ts, size } => {
                    if self.link.is_current(gen) {
                        self.on_message(topic, payload, qos, retain, ts, size);
                    }
                }
            }
        }
        if handled == MAX_PER_FRAME {
            ctx.request_repaint(); // more waiting
        }
        let t = now();
        if t - self.rate_t0 >= 1.0 {
            self.rate = self.rate_count as f64 / (t - self.rate_t0);
            self.rate_count = 0;
            self.rate_t0 = t;
        }
        // Refresh the message rate once a second while messages arrive,
        // once more to show it fall to zero, then not at all.
        if self.active && (self.rate_count > 0 || self.rate > 0.0) {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// The "after connecting, send" list of the Connection tab.
    fn connected_publishes(&mut self) {
        let retain = self.cfg.on_connect_retain;
        let list: Vec<(String, String)> = self
            .cfg
            .on_connect
            .lines()
            .filter_map(|l| {
                let (t, p) = l.split_once('=')?;
                Some((t.trim().to_string(), p.trim_start().to_string()))
            })
            .filter(|(t, _)| valid_topic(t))
            .collect();
        for (t, p) in list {
            self.publish(&t, p.as_bytes(), 1, retain);
        }
    }

    /// Bindings, `app.vars` changes and `widgets.x...` assignments.
    fn script_effects(&mut self, ctx: &egui::Context) {
        let Some(e) = &self.engine else { return };
        let vars = e.take_vars_changed();
        let overrides = e.take_overrides();
        let mut changed = !overrides.is_empty();
        for w in all_widgets(&self.cfg.dashboards, &self.popups) {
            if w.has_bindings() {
                let st = self.states.entry(w.id).or_default();
                if vars || !st.bind_init {
                    eval_bindings(e, w, st);
                    changed = true;
                }
            }
        }
        for (name, prop, json) in overrides {
            let v: serde_json::Value = serde_json::from_str(&json).unwrap_or(serde_json::Value::Null);
            let text = match &v {
                serde_json::Value::Null => None,
                serde_json::Value::String(s) => Some(s.clone()),
                other => Some(other.to_string()),
            };
            let truthy = match &v {
                serde_json::Value::Bool(b) => *b,
                serde_json::Value::Null => false,
                serde_json::Value::Number(n) => n.as_f64() != Some(0.0),
                serde_json::Value::String(s) => !s.is_empty(),
                _ => true,
            };
            let targets: Vec<&WidgetCfg> =
                all_widgets(&self.cfg.dashboards, &self.popups).filter(|w| w.script_names().any(|n| n == name)).collect();
            if targets.is_empty() {
                self.info = format!("Script: no widget called \u{201c}{name}\u{201d}");
            }
            for w in targets {
                let st = self.states.entry(w.id).or_default();
                match prop.as_str() {
                    "visible" => st.b_visible = Some(truthy),
                    "disabled" => st.b_disabled = Some(truthy),
                    "title" => st.b_title = text.clone(),
                    "text" => st.disp_text = text.clone(),
                    "url" => st.url_override = text.clone(),
                    "color" => st.disp_color = text.as_deref().and_then(named_color),
                    "value" => deliver(Some(e), w, st, w.sub_topic.trim(), text.clone().unwrap_or_default().as_bytes(), now()),
                    _ => {}
                }
            }
        }
        if changed {
            ctx.request_repaint();
        }
    }

    /// Show a dashboard as a pop-up with its `{params}` filled in.
    fn open_popup(&mut self, name: &str, params: Vec<(String, String)>, panel: bool) {
        let Some(template) = self.cfg.dashboards.iter().find(|d| d.name.trim().eq_ignore_ascii_case(name.trim())).cloned() else {
            self.info = format!("No dashboard called \u{201c}{name}\u{201d} to open");
            return;
        };
        let key = format!("{}|{:?}", template.name, params);
        if let Some(i) = self.popups.iter().position(|p| p.key == key) {
            self.popups[i].panel = panel;
            return;
        }
        if self.popups.len() >= 8 {
            let old = self.popups.remove(0);
            self.drop_popup_states(&old);
        }
        self.popup_seq += 1;
        let base = dashboard::POPUP_BASE + self.popup_seq * 10_000;
        let dash = dashboard::instantiate(&template, &params, base);
        let values: Vec<&str> = params.iter().map(|(_, v)| v.as_str()).collect();
        let title = if values.is_empty() { template.name.clone() } else { format!("{} \u{2013} {}", template.name, values.join(", ")) };
        let ids: Vec<u64> = dash.widgets.iter().map(|w| w.id).collect();
        self.popups.push(Popup { key, name: template.name.clone(), title, dash, panel, seq: self.popup_seq });
        self.sync_subscriptions();
        for id in ids {
            self.seed_widget(id);
        }
    }

    fn close_popups(&mut self, name: &str) {
        let (gone, keep): (Vec<Popup>, Vec<Popup>) =
            std::mem::take(&mut self.popups).into_iter().partition(|p| name.is_empty() || p.name.eq_ignore_ascii_case(name.trim()));
        self.popups = keep;
        for p in &gone {
            self.drop_popup_states(p);
        }
        if !gone.is_empty() {
            self.sync_subscriptions();
        }
    }

    fn drop_popup_states(&mut self, p: &Popup) {
        for w in &p.dash.widgets {
            self.states.remove(&w.id);
            self.pending.remove(&w.id);
        }
    }

    /// Bottom panels (before the central panel) or windows (after it).
    fn show_popups(&mut self, ctx: &egui::Context, panels: bool) {
        let mut actions = Vec::new();
        let mut close = Vec::new();
        for (i, pp) in self.popups.iter_mut().enumerate().filter(|(_, p)| p.panel == panels) {
            let (cols, height) = dashboard::extent(&pp.dash);
            let title = pp.title.clone();
            if panels {
                egui::TopBottomPanel::bottom(egui::Id::new(("popup", pp.seq)))
                    .resizable(true)
                    .default_height((height + 34.0).min(ctx.screen_rect().height() * 0.5))
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&title);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("\u{2716}").on_hover_text("Close").clicked() {
                                    close.push(i);
                                }
                            });
                        });
                        dashboard::show_popup(ui, &mut pp.dash, &mut self.states, &mut actions);
                    });
            } else {
                let mut open = true;
                crate::popwin::Win::new(("popup", pp.seq), title)
                    .size(cols * 170.0 + 24.0, height + 34.0)
                    .fixed_height()
                    .open(&mut open)
                    .show(ctx, |ui| dashboard::show_popup(ui, &mut pp.dash, &mut self.states, &mut actions));
                if !open {
                    close.push(i);
                }
            }
        }
        for i in close.into_iter().rev() {
            let p = self.popups.remove(i);
            self.drop_popup_states(&p);
            self.sync_subscriptions();
        }
        self.handle_actions(actions);
    }

    /// Send debounced values whose time has come.
    fn flush_pending(&mut self, ctx: &egui::Context) {
        if self.pending.is_empty() {
            return;
        }
        let t = now();
        let due: Vec<u64> = self.pending.iter().filter(|(_, (_, at))| *at <= t).map(|(id, _)| *id).collect();
        let mut actions = Vec::new();
        for id in due {
            if let Some((mut p, _)) = self.pending.remove(&id) {
                p.due = true;
                actions.push(DashAction::Publish(p));
            }
        }
        self.handle_actions(actions);
        if let Some(next) = self.pending.values().map(|(_, at)| *at).reduce(f64::min) {
            ctx.request_repaint_after(Duration::from_secs_f64((next - t).max(0.01)));
        }
    }

    fn on_message(&mut self, topic: String, payload: Vec<u8>, qos: u8, retain: bool, ts: f64, size: usize) {
        self.total += 1;
        self.rate_count += 1;
        if let Some(e) = &self.engine {
            e.note_message(&topic, &payload);
        }
        for d in self.cfg.dashboards.iter().chain(self.popups.iter().map(|p| &p.dash)) {
            for w in &d.widgets {
                let f = w.sub_topic.trim();
                if !f.is_empty() && w.kind.subscribes() && topic_matches(f, &topic) {
                    let st = self.states.entry(w.id).or_default();
                    deliver(self.engine.as_ref(), w, st, &topic, &payload, ts);
                }
                if w.extra_topic().is_some_and(|f| topic_matches(f, &topic)) {
                    self.states.entry(w.id).or_default().on_month_message(w, &payload);
                }
            }
        }
        self.flush_script_actions();
        self.shared_dashboard_message(&topic, &payload, size);
        if !self.explorer_wants(&topic) {
            let msg = Msg { ts, payload, qos, retain, size };
            self.others.add(&topic, msg, MAX_TOPICS);
            return;
        }
        if !self.log_pause {
            let f = self.log_filter.trim().to_lowercase();
            if f.is_empty() || topic.to_lowercase().contains(&f) {
                self.log.push_back(format!(
                    "{}  {}{}  {}",
                    fmt_time(ts),
                    topic,
                    if retain { " [R]" } else { "" },
                    preview(&payload, LOG_PREVIEW)
                ));
                while self.log.len() > MAX_LOG_LINES {
                    self.log.pop_front();
                }
            }
        }
        let msg = Msg { ts, payload, qos, retain, size };
        if self.tree.add(&topic, msg, MAX_TOPICS).is_none() && !self.limit_warned {
            self.limit_warned = true;
            self.info = format!(
                "Topic limit ({MAX_TOPICS}) reached \u{2013} new topics are ignored. Use a narrower subscription."
            );
        }
    }

    /// Give a widget the last value already received on its topic.
    fn seed_widget(&mut self, id: u64) {
        let Some(w) = all_widgets(&self.cfg.dashboards, &self.popups).find(|w| w.id == id) else {
            return;
        };
        let filter = w.sub_topic.trim();
        if filter.is_empty() || !w.kind.subscribes() {
            return;
        }
        let st = self.states.entry(id).or_default();
        let mut msgs: Vec<(&str, &Msg)> = Vec::new();
        for node in self.tree.nodes.iter().chain(&self.others.nodes) {
            if node.count > 0 && topic_matches(filter, &node.path) {
                let take = if matches!(w.kind, Kind::Chart | Kind::Log) { node.history.len() } else { 1 };
                for m in node.history.iter().rev().take(take) {
                    msgs.push((&node.path, m));
                }
            }
        }
        msgs.sort_by(|a, b| a.1.ts.total_cmp(&b.1.ts));
        for (topic, m) in msgs {
            deliver(self.engine.as_ref(), w, st, topic, &m.payload, m.ts);
        }
        if let Some(f) = w.extra_topic() {
            for node in self.tree.nodes.iter().chain(&self.others.nodes) {
                if let Some(m) = node.history.back().filter(|_| topic_matches(f, &node.path)) {
                    st.on_month_message(w, &m.payload);
                }
            }
        }
        // Replaying old messages must not make scripts publish again.
        if let Some(e) = &self.engine {
            e.take_actions();
        }
    }

    /// Carry out what scripts asked for (publish, log).
    fn flush_script_actions(&mut self) {
        let Some(e) = &self.engine else { return };
        for a in e.take_actions() {
            match a {
                ScriptAction::Publish { topic, payload, retain, qos } => {
                    if valid_topic(&topic) {
                        self.publish(&topic, payload.as_bytes(), qos, retain);
                    } else {
                        self.info = format!("Script tried to publish to an invalid topic \u{201c}{topic}\u{201d}");
                    }
                }
                ScriptAction::Open { name, params, panel } => self.open_popup(&name, params, panel),
                ScriptAction::Close(name) => self.close_popups(&name),
                ScriptAction::Log(text) => {
                    self.log.push_back(format!("{}  [script]  {}", fmt_time(now()), text));
                    while self.log.len() > MAX_LOG_LINES {
                        self.log.pop_front();
                    }
                    self.info = format!("Script: {text}");
                }
            }
        }
    }

    /// Run due "on timer" scripts and schedule the next wake-up.
    fn run_timers(&mut self, ctx: &egui::Context) {
        let Some(e) = &self.engine else { return };
        let t = now();
        let mut next_wake = f64::MAX;
        let mut alive = HashSet::new();
        for d in self.cfg.dashboards.iter().chain(self.popups.iter().map(|p| &p.dash)) {
            for w in &d.widgets {
                if w.on_timer.trim().is_empty() {
                    continue;
                }
                alive.insert(w.id);
                let interval = w.timer_secs.max(0.2);
                let due = self.timers.entry(w.id).or_insert(t + interval);
                if t >= *due {
                    *due = t + interval;
                    let st = self.states.entry(w.id).or_default();
                    let mut ev = Event {
                        payload: st.value.clone().unwrap_or_default(),
                        topic: w.publish_topic().to_string(),
                        ..Default::default()
                    };
                    let res = e.run(w.id, &w.on_timer, &mut ev);
                    if res.is_ok() {
                        if ev.text.is_some() {
                            st.disp_text = ev.text.clone();
                        }
                        if let Some(c) = ev.color.as_deref().and_then(named_color) {
                            st.disp_color = Some(c);
                        }
                    }
                    record(st, "on timer", res);
                }
                next_wake = next_wake.min(*due);
            }
        }
        self.timers.retain(|id, _| alive.contains(id));
        self.flush_script_actions();
        if next_wake < f64::MAX {
            ctx.request_repaint_after(Duration::from_secs_f64((next_wake - t).max(0.01)));
        }
    }

    // ------------------------------------------------- shared dashboards --

    fn shared_dashboard_message(&mut self, topic: &str, payload: &[u8], size: usize) {
        let filter = self.load_filter.trim();
        if self.load_open && valid_filter(filter) && topic_matches(filter, topic) {
            if payload.is_empty() {
                self.found.remove(topic);
            } else if let Some(d) = parse_shared(payload, size) {
                self.found.insert(topic.to_string(), d);
            }
        }
        let following: Vec<usize> = self
            .cfg
            .dashboards
            .iter()
            .enumerate()
            .filter(|(_, d)| d.follow && d.source_topic == topic)
            .map(|(i, _)| i)
            .collect();
        if following.is_empty() || payload.is_empty() {
            return;
        }
        if let Some(new) = parse_shared(payload, size) {
            for i in following {
                let old_ids: Vec<u64> = self.cfg.dashboards[i].widgets.iter().map(|w| w.id).collect();
                for id in old_ids {
                    self.states.remove(&id);
                    dashboard::clear_history(id, None);
                }
                let mut d = new.clone();
                self.renumber(&mut d);
                d.source_topic = topic.to_string();
                d.follow = true;
                let ids: Vec<u64> = d.widgets.iter().map(|w| w.id).collect();
                self.info = format!("Dashboard \u{201c}{}\u{201d} updated from {topic}", d.name);
                self.cfg.dashboards[i] = d;
                for id in ids {
                    self.seed_widget(id);
                }
            }
            self.dirty = true;
            self.sync_subscriptions();
        }
    }

    /// Give every widget of `d` a fresh id.
    fn renumber(&mut self, d: &mut Dashboard) {
        for w in &mut d.widgets {
            w.id = self.next_id;
            self.next_id += 1;
        }
    }

    fn share_window(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.dui.share_request) {
            let d = &self.cfg.dashboards[self.cfg.current_dashboard.min(self.cfg.dashboards.len() - 1)];
            self.share_topic = if d.source_topic.is_empty() {
                format!("mqtt-explorer/dashboard/{}", slug(&d.name))
            } else {
                d.source_topic.clone()
            };
            self.share_open = true;
        }
        if !self.share_open {
            return;
        }
        let idx = self.cfg.current_dashboard.min(self.cfg.dashboards.len() - 1);
        let mut open = true;
        let mut publish = false;
        let mut remove = false;
        let (name, scripts) = {
            let d = &self.cfg.dashboards[idx];
            (d.name.clone(), d.widgets.iter().filter(|w| w.has_scripts()).count())
        };
        crate::popwin::Win::new("Share dashboard via MQTT", "Share dashboard via MQTT").size(460.0, 400.0).open(&mut open).show(ctx, |ui| {
            ui.label(format!("Publishes \u{201c}{name}\u{201d} (layout, widgets and their scripts) as JSON."));
            ui.label("Other terminals load it with \u{201c}Load from MQTT\u{2026}\u{201d} and can follow later changes.");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Topic");
                ui.add(TextEdit::singleline(&mut self.share_topic).desired_width(320.0));
            });
            ui.checkbox(&mut self.share_retain, "Retain (so terminals that connect later still get it)");
            if scripts > 0 {
                ui.label(RichText::new(format!("{scripts} widget(s) have scripts; they are shared too.")).weak());
            }
            if !self.link.connected {
                ui.colored_label(ui.visuals().warn_fg_color, "Not connected to a broker.");
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ok = valid_topic(self.share_topic.trim()) && self.link.connected;
                if ui.add_enabled(ok, egui::Button::new("Publish")).clicked() {
                    publish = true;
                }
                if ui
                    .add_enabled(ok, egui::Button::new("Remove shared copy"))
                    .on_hover_text("Publish an empty retained message, so the broker forgets the dashboard")
                    .clicked()
                {
                    remove = true;
                }
            });
        });
        let topic = self.share_topic.trim().to_string();
        if publish {
            let mut d = self.cfg.dashboards[idx].clone();
            d.source_topic.clear();
            d.follow = false;
            dashboard::without_secrets(&mut d.widgets);
            let doc = serde_json::json!({ "mqtt_explorer_dashboard": 1, "dashboard": d });
            let payload = serde_json::to_vec(&doc).unwrap_or_default();
            if self.publish(&topic, &payload, 1, self.share_retain) {
                self.info = format!("Dashboard \u{201c}{name}\u{201d} shared on {topic} ({} bytes)", payload.len());
                let d = &mut self.cfg.dashboards[idx];
                d.source_topic = topic;
                d.follow = false;
                self.dirty = true;
            }
        } else if remove && self.publish(&topic, b"", 1, true) {
            self.info = format!("Shared dashboard on {topic} removed from the broker");
        }
        self.share_open = open;
    }

    fn load_window(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.dui.load_request) && !self.load_open {
            self.load_open = true;
            self.found.clear();
            self.sync_subscriptions();
        }
        if !self.load_open {
            return;
        }
        let mut open = true;
        let mut add: Option<String> = None;
        let mut refilter = false;
        crate::popwin::Win::new("Load dashboard from MQTT", "Load dashboard from MQTT").size(520.0, 400.0).open(&mut open).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Topic filter");
                let r = ui.add(TextEdit::singleline(&mut self.load_filter).desired_width(300.0));
                if r.lost_focus() || ui.button("Look").clicked() {
                    refilter = true;
                }
            });
            ui.checkbox(&mut self.load_follow, "Follow: update automatically when a new version is published");
            if !self.link.connected {
                ui.colored_label(ui.visuals().warn_fg_color, "Not connected to a broker.");
            }
            ui.separator();
            if self.found.is_empty() {
                ui.label(RichText::new("Waiting for shared dashboards\u{2026} (retained ones arrive right away)").weak());
            }
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (topic, d) in &self.found {
                    let scripts = d.widgets.iter().filter(|w| w.has_scripts()).count();
                    ui.horizontal(|ui| {
                        if ui.button("Add").clicked() {
                            add = Some(topic.clone());
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&d.name).strong());
                            ui.label(RichText::new(format!("{topic}  \u{b7}  {} widgets", d.widgets.len())).weak().size(11.5));
                            if scripts > 0 {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    format!("\u{26a0} {scripts} widget(s) run scripts, which can publish to any topic. Only add dashboards you trust."),
                                );
                            }
                        });
                    });
                    ui.separator();
                }
            });
        });
        if refilter {
            self.found.clear();
            self.sync_subscriptions();
        }
        if let Some(topic) = add {
            if let Some(mut d) = self.found.get(&topic).cloned() {
                self.renumber(&mut d);
                d.source_topic = topic.clone();
                d.follow = self.load_follow;
                let ids: Vec<u64> = d.widgets.iter().map(|w| w.id).collect();
                self.info = format!("Dashboard \u{201c}{}\u{201d} loaded from {topic}", d.name);
                self.cfg.dashboards.push(d);
                self.cfg.current_dashboard = self.cfg.dashboards.len() - 1;
                for id in ids {
                    self.seed_widget(id);
                }
                self.dirty = true;
                open = false;
            }
        }
        if !open {
            self.load_open = false;
            self.found.clear();
            self.sync_subscriptions();
        }
    }

    fn publish(&mut self, topic: &str, payload: &[u8], qos: u8, retain: bool) -> bool {
        match self.link.publish(topic, payload.to_vec(), qos, retain) {
            Ok(()) => {
                self.info = format!("Published {} bytes to {} at {}", payload.len(), topic, fmt_time(now()));
                true
            }
            Err(e) => {
                self.info = format!("Publish to {topic} failed: {e}");
                false
            }
        }
    }

    fn save(&mut self, ctx: &egui::Context) {
        self.cfg.zoom = ctx.zoom_factor();
        if let Err(e) = config::save(&self.cfg) {
            self.info = format!("Could not save settings: {e}");
        }
        self.dirty = false;
        self.last_save = now();
    }

    // ------------------------------------------------------------------ UI --

    fn state_color(&self) -> Color32 {
        match self.state {
            LinkState::Disconnected => Color32::from_gray(136),
            LinkState::Connecting => Color32::from_rgb(0xe6, 0x95, 0x00),
            LinkState::Connected => Color32::from_rgb(0x2e, 0x9e, 0x3f),
            LinkState::Error => Color32::from_rgb(0xd0, 0x30, 0x30),
        }
    }

    /// Tab row, with the connection indicator on the right.
    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for (tab, name) in [(Tab::Explorer, "Explorer"), (Tab::Dashboard, "Dashboard"), (Tab::Rules, "Rules"), (Tab::History, "History"), (Tab::Connection, "Connection"), (Tab::Help, "Help")] {
                ui.selectable_value(&mut self.tab, tab, RichText::new(format!("  {name}  ")).size(15.0));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let short = match self.state {
                    LinkState::Connected => format!("Connected \u{b7} {}", self.cfg.host.trim()),
                    LinkState::Connecting => "Connecting\u{2026}".to_string(),
                    LinkState::Error => "Connection problem".to_string(),
                    LinkState::Disconnected => "Disconnected".to_string(),
                };
                // Dot + text as one clickable item (laid out right to left).
                let resp = ui
                    .add(egui::Label::new(RichText::new(short).size(13.0)).sense(Sense::click()).truncate())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (r, dot) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::click());
                ui.painter().circle_filled(r.center(), 6.0, self.state_color());
                let tip = format!("{}\nClick to open the Connection tab", self.status);
                if resp.on_hover_text(&tip).clicked() || dot.on_hover_text(&tip).clicked() {
                    self.tab = Tab::Connection;
                }
                self.alert_badge(ui);
            });
        });
        ui.add_space(2.0);
    }

    fn connection_tab(&mut self, ui: &mut egui::Ui) {
        let editable = !self.active;
        let mut go = false;
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(560.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.heading("Broker");
                    ui.add_space(6.0);
                    egui::Grid::new("connection-form").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                        let field = |ui: &mut egui::Ui, label: &str, value: &mut String, width: f32, password: bool| {
                            ui.label(label);
                            let r = ui.add_enabled(
                                editable,
                                TextEdit::singleline(value).password(password).desired_width(width),
                            );
                            ui.end_row();
                            r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                        };
                        go |= field(ui, "Host", &mut self.cfg.host, 300.0, false);
                        go |= field(ui, "Port", &mut self.port_text, 80.0, false);

                        ui.label("Security");
                        ui.add_enabled_ui(editable, |ui| {
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut self.cfg.tls, "TLS").changed() {
                                    match (self.cfg.tls, self.port_text.trim()) {
                                        (true, "1883") => self.port_text = "8883".into(),
                                        (false, "8883") => self.port_text = "1883".into(),
                                        _ => {}
                                    }
                                }
                                if self.cfg.tls {
                                    ui.checkbox(&mut self.cfg.tls_accept_any, "Accept self-signed certificate").on_hover_text(
                                        "Accept any server certificate, e.g. a self-generated one.\n\
                                         Traffic is still encrypted, but the server's identity is not checked.",
                                    );
                                }
                            });
                        });
                        ui.end_row();

                        ui.label("Client ID");
                        ui.horizontal(|ui| {
                            let r = ui.add_enabled(editable, TextEdit::singleline(&mut self.cfg.client_id).desired_width(220.0));
                            go |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                            if ui.add_enabled(editable, egui::Button::new("New")).on_hover_text("Generate a random client ID").clicked() {
                                self.cfg.client_id = config::random_client_id();
                            }
                        });
                        ui.end_row();

                        go |= field(ui, "User", &mut self.cfg.username, 220.0, false);
                        go |= field(ui, "Password", &mut self.cfg.password, 220.0, true);

                        ui.label("");
                        ui.vertical(|ui| {
                            ui.checkbox(&mut self.cfg.remember_password, "Remember password")
                                .on_hover_text("Store the password in the settings file (readable only by you)");
                            ui.checkbox(&mut self.cfg.auto_connect, "Connect when the program starts");
                        });
                        ui.end_row();
                    });

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let label = if self.active { "Disconnect" } else { "Connect" };
                        if ui.add(egui::Button::new(RichText::new(label).strong().size(15.0)).min_size(vec2(120.0, 30.0))).clicked() {
                            go = true;
                        }
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 6.0, self.state_color());
                        ui.add(egui::Label::new(&self.status).wrap());
                    });
                    if self.active {
                        ui.label(RichText::new("Disconnect to change the settings above.").weak().size(11.5));
                    }

                    ui.add_space(18.0);
                    ui.separator();
                    ui.heading("After connecting, send");
                    ui.label(
                        RichText::new("One message per line as topic=payload, sent every time the connection is made (QoS 1), e.g. home/explorer/status=online")
                            .weak()
                            .size(11.5),
                    );
                    let r = ui.add(TextEdit::multiline(&mut self.cfg.on_connect).code_editor().desired_rows(3).desired_width(f32::INFINITY).hint_text("home/explorer/status=online"));
                    if crate::util::hint_menu(&r, &mut self.cfg.on_connect, "home/explorer/status=online") || r.changed() {
                        self.dirty = true;
                    }
                    if ui.checkbox(&mut self.cfg.on_connect_retain, "Retain these messages").changed() {
                        self.dirty = true;
                    }
                    let bad = self.cfg.on_connect.lines().filter(|l| !l.trim().is_empty()).filter(|l| l.split_once('=').is_none_or(|(t, _)| !valid_topic(t.trim()))).count();
                    if bad > 0 {
                        ui.colored_label(ui.visuals().error_fg_color, format!("{bad} line(s) are not topic=payload and will be skipped."));
                    }

                    ui.add_space(18.0);
                    ui.separator();
                    ui.heading("Appearance");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Theme");
                        egui::widgets::global_theme_preference_buttons(ui);
                    });
                    if ui
                        .checkbox(&mut self.cfg.separate_windows, "Open pop-ups as separate windows")
                        .on_hover_text(
                            "The widget editor, dialogs, large videos and pop-up dashboards get windows of their own,\n\
                             which can be moved anywhere on the desktop. Each one costs a little memory and drawing time;\n\
                             without this they open inside the main window.",
                        )
                        .changed()
                    {
                        ui.ctx().set_embed_viewports(!self.cfg.separate_windows);
                        self.dirty = true;
                    }
                    ui.horizontal(|ui| {
                        ui.label("Animations");
                        for (key, name, tip) in [
                            ("smooth", "Smooth", "Fluid needles, rolling drums and a 20 fps meter disc"),
                            ("economy", "Economy", "Fewer frames: the meter disc steps 4 times a second, short animations, at most 10 updates a second from messages"),
                            ("off", "Off", "No movement: values jump to their place, meter discs stand still. Least CPU."),
                        ] {
                            if ui.selectable_label(self.cfg.animations == key, name).on_hover_text(tip).clicked() {
                                self.cfg.animations = key.into();
                                self.dirty = true;
                            }
                        }
                    });
                    ui.label(
                        RichText::new(
                            "Each redraw costs CPU; with a software compositor (Raspberry Pi 3) the whole window is copied for every frame.",
                        )
                        .weak()
                        .size(11.0),
                    );
                    ui.horizontal(|ui| {
                        ui.label(format!("Zoom {:.0} %", ui.ctx().zoom_factor() * 100.0));
                        if ui.button("\u{2212}").clicked() {
                            ui.ctx().set_zoom_factor((ui.ctx().zoom_factor() - 0.1).max(0.5));
                        }
                        if ui.button("+").clicked() {
                            ui.ctx().set_zoom_factor((ui.ctx().zoom_factor() + 0.1).min(3.0));
                        }
                        if ui.button("Reset").clicked() {
                            ui.ctx().set_zoom_factor(1.0);
                        }
                        ui.label(RichText::new("(also Ctrl + / Ctrl \u{2212} / Ctrl 0)").weak().size(11.5));
                    });
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("Settings are saved in {}", config::config_path().display()))
                            .weak()
                            .size(11.5),
                    );
                });
            });
        });
        if go {
            if self.active {
                self.disconnect();
            } else {
                self.connect();
            }
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(&self.info).truncate());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut s = format!(
                    "Topics: {}   Messages: {}   {:.1} msg/s",
                    self.tree.topic_count, self.total, self.rate
                );
                let dropped = self.link.dropped.load(Ordering::Relaxed);
                if dropped > 0 {
                    s.push_str(&format!("   Dropped: {dropped}"));
                }
                let skipped = self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).dropped;
                if skipped > 0 {
                    s.push_str(&format!("   Not checked by rules: {skipped}"));
                }
                ui.label(s);
                if self.watch.recorder_runs.load(Ordering::Relaxed) {
                    let r = ui
                        .add(egui::Label::new(RichText::new("\u{25cf} Recorder").color(Color32::from_rgb(80, 190, 110))).sense(Sense::click()))
                        .on_hover_text("The background recorder is saving the History tab's topics (click for the History tab)");
                    if r.clicked() {
                        self.tab = Tab::History;
                    }
                }
            });
        });
    }

    fn explorer(&mut self, ui: &mut egui::Ui) {
        egui::TopBottomPanel::bottom("publish").resizable(false).show_inside(ui, |ui| self.publish_bar(ui));
        let width = ui.available_width();
        let panel = egui::SidePanel::left("tree-panel")
            .resizable(true)
            .default_width(width * self.cfg.split.clamp(0.2, 0.8))
            .width_range(260.0..=(width - 220.0).max(260.0))
            .show_inside(ui, |ui| self.tree_panel(ui));
        let frac = panel.response.rect.width() / width.max(1.0);
        if (frac - self.cfg.split).abs() > 0.01 {
            self.cfg.split = frac;
            self.dirty = true;
        }
        egui::CentralPanel::default().show_inside(ui, |ui| self.side_panel(ui));
    }

    fn tree_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.strong("Subscriptions");
        ui.horizontal(|ui| {
            // Right to left: the button and QoS first, the text field takes the
            // rest. (A fixed allowance for them made the row a little wider than
            // the panel, and the panel then grew on every repaint.)
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clicked = ui.button("Subscribe").clicked();
                egui::ComboBox::from_id_salt("sub-qos")
                    .width(56.0)
                    .selected_text(format!("QoS {}", self.sub_qos))
                    .show_ui(ui, |ui| {
                        for q in 0..=2u8 {
                            ui.selectable_value(&mut self.sub_qos, q, format!("QoS {q}"));
                        }
                    });
                let w = ui.available_width().max(40.0);
                let r = ui.add(TextEdit::singleline(&mut self.sub_input).desired_width(w).hint_text("# or sensors/+/temp"));
                crate::util::hint_menu(&r, &mut self.sub_input, "# or sensors/+/temp");
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if clicked || enter {
                    let f = self.sub_input.trim().to_string();
                    if valid_filter(&f) {
                        self.cfg.subscriptions.insert(f.clone(), self.sub_qos);
                        self.sync_subscriptions();
                        self.dirty = true;
                        self.info = if self.link.connected {
                            format!("Subscribed to {f}")
                        } else {
                            format!("Will subscribe to {f} once connected")
                        };
                    } else {
                        self.info = "Not a valid topic filter. Examples:  #    sensors/#    home/+/temperature".into();
                    }
                }
            });
        });
        let mut remove = None;
        egui::ScrollArea::vertical().id_salt("subs").max_height(70.0).auto_shrink([false, true]).show(ui, |ui| {
            if self.cfg.subscriptions.is_empty() {
                ui.label(RichText::new("No subscriptions yet \u{2013} add \u{201c}#\u{201d} to see everything.").weak());
            }
            for (f, q) in &self.cfg.subscriptions {
                ui.horizontal(|ui| {
                    if ui.small_button("\u{2716}").on_hover_text("Unsubscribe").clicked() {
                        remove = Some(f.clone());
                    }
                    ui.label(RichText::new(f).monospace());
                    ui.label(RichText::new(format!("QoS {q}")).weak());
                });
            }
        });
        if let Some(f) = remove {
            self.cfg.subscriptions.remove(&f);
            self.sync_subscriptions();
            self.dirty = true;
            self.info = format!("Unsubscribed from {f}");
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Topics");
            if ui.button("Expand all").clicked() {
                self.tree.set_all_open(true);
            }
            if ui.button("Collapse all").clicked() {
                self.tree.set_all_open(false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Clear").on_hover_text("Forget all received topics").clicked() {
                    self.tree.clear();
                    self.selected = None;
                    self.detail_cache = None;
                    self.limit_warned = false;
                }
                let r = ui.add(TextEdit::singleline(&mut self.tree_filter).hint_text("filter").desired_width(ui.available_width().min(200.0).max(20.0)));
                if r.changed() {
                    self.tree.set_filter(&self.tree_filter);
                }
            });
        });
        self.tree_view(ui);
    }

    fn tree_view(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        // Narrow panel: drop "Last seen", then "Msgs" (both are in Details).
        let show_time = full.width() >= 420.0;
        let show_count = full.width() >= 300.0;
        let count_w = if show_count { 56.0 } else { 0.0 };
        let time_w = if show_time { 108.0 } else { 0.0 };
        let font = FontId::proportional(14.0);
        // Topic column: as wide as the widest visible name (with its indent),
        // at least 80 px, leaving 70 px for the value.
        let gen = self.tree.rows_gen.wrapping_add(self.tree.rows().len() as u64);
        if self.name_w_cache.0 != gen {
            let rows = self.tree.rows().to_vec();
            let widest = ui.fonts(|f| {
                rows.iter()
                    .map(|&i| {
                        let n = &self.tree.nodes[i];
                        4.0 + 16.0 * n.depth as f32 + 16.0
                            + f.layout_no_wrap(n.name.clone(), font.clone(), Color32::WHITE).size().x
                    })
                    .fold(0.0f32, f32::max)
            });
            self.name_w_cache = (gen, widest + 10.0);
        }
        // Names are never cut and values get the room they need: when that
        // is wider than the panel, the list scrolls sideways.
        let name_w = self.name_w_cache.1.max(80.0);
        let mono = FontId::monospace(12.5);
        let glyph = ui.fonts(|f| f.glyph_width(&mono, 'M'));
        let rows_now = self.tree.rows().to_vec();
        let longest = rows_now.iter().map(|&i| self.tree.nodes[i].preview.len()).max().unwrap_or(0);
        let value_w = (longest as f32 * glyph + 12.0).clamp(76.0, 6000.0);
        let content_w = full.width().max(name_w + 6.0 + value_w + 6.0 + count_w + time_w);
        let cols = move |r: Rect| {
            let a = r.left();
            let n = Rect::from_min_max(pos2(a, r.top()), pos2(a + name_w, r.bottom()));
            let v = Rect::from_min_max(pos2(n.right() + 6.0, r.top()), pos2(r.right() - count_w - time_w - 6.0, r.bottom()));
            let c = Rect::from_min_max(pos2(r.right() - count_w - time_w, r.top()), pos2(r.right() - time_w - 8.0, r.bottom()));
            let t = Rect::from_min_max(pos2(r.right() - time_w, r.top()), r.right_bottom());
            (n, v, c, t)
        };
        // Header (drawn after the list, which says how far it is scrolled).
        let (hr, _) = ui.allocate_exact_size(vec2(full.width(), ROW_H), Sense::hover());

        let n_rows = self.tree.rows().len();
        let mut toggle = None;
        let mut select = None;
        let mut use_topic = None;
        let tree = &mut self.tree;
        let rows = tree.rows().to_vec();
        let selected = self.selected;
        let scrolled = egui::ScrollArea::both().id_salt("tree").auto_shrink([false; 2]).show_rows(ui, ROW_H, n_rows, |ui, range| {
            let vis = ui.visuals().clone();
            for &idx in &rows[range] {
                let node = &tree.nodes[idx];
                let (rect, resp) = ui.allocate_exact_size(vec2(content_w, ROW_H), Sense::click());
                let p = ui.painter_at(rect);
                if selected == Some(idx) {
                    p.rect_filled(rect, 2.0, vis.selection.bg_fill);
                } else if resp.hovered() {
                    p.rect_filled(rect, 2.0, vis.widgets.hovered.weak_bg_fill);
                }
                let (n, v, c, t) = cols(rect);
                let indent = 4.0 + 16.0 * node.depth as f32;
                let arrow = Rect::from_center_size(pos2(n.left() + indent + 6.0, n.center().y), vec2(12.0, 12.0));
                let fg = if selected == Some(idx) { vis.selection.stroke.color } else { vis.text_color() };
                if !node.children.is_empty() {
                    let ac = arrow.center();
                    let pts = if node.open {
                        vec![ac + vec2(-4.5, -2.5), ac + vec2(4.5, -2.5), ac + vec2(0.0, 3.5)]
                    } else {
                        vec![ac + vec2(-2.5, -4.5), ac + vec2(3.5, 0.0), ac + vec2(-2.5, 4.5)]
                    };
                    p.add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));
                }
                let name_color = if node.count > 0 { fg } else { fg.gamma_multiply(0.7) };
                // Names that do not fit end in "…", never silently cut.
                let x0 = arrow.right() + 4.0;
                let mut job = egui::text::LayoutJob::simple_singleline(node.name.clone(), font.clone(), name_color);
                job.wrap = egui::text::TextWrapping::truncate_at_width((n.right() - x0 - 2.0).max(8.0));
                let galley = ui.fonts(|f| f.layout_job(job));
                p.galley(pos2(x0, n.center().y - galley.size().y / 2.0), galley, name_color);
                let resp = resp.on_hover_text_at_pointer(&node.path);
                if node.count > 0 {
                    let mono = FontId::monospace(12.5);
                    let weak = if selected == Some(idx) { fg } else { vis.weak_text_color() };
                    p.with_clip_rect(v).text(pos2(v.left(), v.center().y), Align2::LEFT_CENTER, &node.preview, mono.clone(), fg);
                    if show_count {
                        p.text(pos2(c.right(), c.center().y), Align2::RIGHT_CENTER, node.count.to_string(), mono.clone(), weak);
                    }
                    if show_time {
                        p.with_clip_rect(t).text(pos2(t.left(), t.center().y), Align2::LEFT_CENTER, &node.time, mono, weak);
                    }
                }
                if resp.clicked() {
                    let on_arrow = resp.interact_pointer_pos().is_some_and(|q| q.x <= arrow.right() + 2.0);
                    if on_arrow && !node.children.is_empty() {
                        toggle = Some(idx);
                    } else {
                        select = Some(idx);
                    }
                }
                if resp.double_clicked() {
                    if node.count > 0 {
                        use_topic = Some(idx);
                    } else {
                        toggle = Some(idx);
                    }
                }
            }
        });
        {
            let dx = scrolled.state.offset.x;
            let (n, v, c, t) = cols(Rect::from_min_size(pos2(hr.left() - dx, hr.top()), vec2(content_w, ROW_H)));
            let hf = FontId::proportional(13.0);
            let hc = ui.visuals().strong_text_color();
            let p = ui.painter_at(hr);
            p.text(pos2(n.left() + 4.0, n.center().y), Align2::LEFT_CENTER, "Topic", hf.clone(), hc);
            p.text(pos2(v.left(), v.center().y), Align2::LEFT_CENTER, "Last value", hf.clone(), hc);
            if show_count {
                p.text(pos2(c.right(), c.center().y), Align2::RIGHT_CENTER, "Msgs", hf.clone(), hc);
            }
            if show_time {
                p.text(pos2(t.left(), t.center().y), Align2::LEFT_CENTER, "Last seen", hf, hc);
            }
            p.line_segment([hr.left_bottom(), hr.right_bottom()], ui.visuals().widgets.noninteractive.bg_stroke);
        }
        if let Some(i) = toggle {
            self.tree.toggle(i);
        }
        if let Some(i) = select {
            self.selected = Some(i);
        }
        if let Some(i) = use_topic {
            self.cfg.publish_topic = self.tree.nodes[i].path.clone();
            self.info = format!("Publish topic set to {}", self.cfg.publish_topic);
        }
        // Keyboard: up/down/left/right through the tree.
        if let Some(sel) = self.selected {
            if !ui.ctx().wants_keyboard_input() {
                let rows = self.tree.rows().to_vec();
                if let Some(pos) = rows.iter().position(|&r| r == sel) {
                    let (up, down, left, right) = ui.input(|i| {
                        (
                            i.key_pressed(Key::ArrowUp),
                            i.key_pressed(Key::ArrowDown),
                            i.key_pressed(Key::ArrowLeft),
                            i.key_pressed(Key::ArrowRight),
                        )
                    });
                    if up && pos > 0 {
                        self.selected = Some(rows[pos - 1]);
                    }
                    if down && pos + 1 < rows.len() {
                        self.selected = Some(rows[pos + 1]);
                    }
                    let node = &self.tree.nodes[sel];
                    if (left && node.open || right && !node.open) && !node.children.is_empty() {
                        self.tree.toggle(sel);
                    }
                }
            }
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.side_tab, SideTab::Details, "Details");
            ui.selectable_value(&mut self.side_tab, SideTab::Log, "Live log");
        });
        ui.separator();
        match self.side_tab {
            SideTab::Details => self.details(ui),
            SideTab::Log => self.live_log(ui),
        }
    }

    fn details(&mut self, ui: &mut egui::Ui) {
        let Some(idx) = self.selected.filter(|&i| i < self.tree.nodes.len()) else {
            ui.label("Select a topic on the left to see its messages.");
            return;
        };
        let path = self.tree.nodes[idx].path.clone();
        let has_msg = !self.tree.nodes[idx].history.is_empty();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Use topic in Publish").clicked() {
                self.cfg.publish_topic = path.clone();
                self.info = format!("Publish topic set to {path}");
            }
            if ui.button("Copy topic").clicked() {
                ui.ctx().copy_text(path.clone());
                self.info = "Topic copied to clipboard".into();
            }
            if ui.add_enabled(has_msg, egui::Button::new("Copy payload")).clicked() {
                if let Some(m) = self.tree.nodes[idx].history.back() {
                    ui.ctx().copy_text(decode_payload(&m.payload));
                    self.info = "Payload copied to clipboard".into();
                }
            }
            ui.menu_button("Add to dashboard \u{25b8}", |ui| {
                for k in Kind::ALL.into_iter().filter(|k| k.subscribes() || *k == Kind::Button) {
                    if ui.button(k.label()).clicked() {
                        let mut ed = Editor::new_widget(k, self.next_id, self.cfg.current_dashboard);
                        self.next_id += 1;
                        ed.cfg.title = path.rsplit('/').next().unwrap_or(&path).to_string();
                        if k == Kind::Button {
                            ed.cfg.pub_topic = path.clone();
                        } else {
                            ed.cfg.sub_topic = path.clone();
                        }
                        self.dui.editor = Some(ed);
                        self.tab = Tab::Dashboard;
                        ui.close();
                    }
                }
            });
            let exact = self.cfg.records.iter().any(|r| r.filter.trim() == path);
            let by_filter = crate::history::recorder_for(&self.cfg.records, &path).filter(|r| r.filter.trim() != path).map(|r| r.filter.clone());
            match by_filter {
                Some(f) if !exact => {
                    ui.add_enabled(false, egui::Button::new("\u{25cf} Recorded")).on_disabled_hover_text(format!("Recorded through {f} (History tab)"));
                }
                _ => {
                    let label = if exact { "\u{25cf} Stop recording" } else { "Record history" };
                    let tip = if exact { "Stop saving this topic's values (what was saved stays)" } else { "Save this topic's values to the history database (History tab)" };
                    if ui.button(label).on_hover_text(tip).clicked() {
                        self.toggle_recording(&path);
                    }
                }
            }
            if ui.button("Show history").clicked() {
                self.show_history_of(&path);
            }
            if ui.button("New alert rule\u{2026}").on_hover_text("Watch this topic and raise an alert (Rules tab)").clicked() {
                let last = self.tree.nodes[idx].history.back().map(|m| decode_payload(&m.payload));
                self.new_rule_for(&path, "", last.as_deref());
            }
            if ui
                .add_enabled(has_msg && self.link.connected, egui::Button::new("Clear retained\u{2026}"))
                .on_hover_text("Publish an empty retained message to delete the broker's retained value")
                .clicked()
            {
                self.confirm_clear = Some(path.clone());
            }
        });
        ui.separator();

        let node = &self.tree.nodes[idx];
        // The message picked in the list below, while it is still kept.
        let picked = self.detail_pick.filter(|p| p.0 == idx).and_then(|(_, ts)| node.history.iter().position(|m| m.ts == ts));
        if picked.is_none() {
            self.detail_pick = None;
        }
        let shown = picked.unwrap_or(node.history.len().saturating_sub(1));
        // While an older message is shown, new ones don't replace it.
        let key = (idx, if picked.is_some() { u64::MAX - shown as u64 } else { node.count });
        if self.detail_cache.as_ref().map(|c| (c.0, c.1)) != Some(key) {
            let text = node.history.get(shown).map(|m| decode_payload(&m.payload)).unwrap_or_default();
            self.detail_cache = Some((key.0, key.1, crate::jsonview::JsonDoc::new(text)));
        }
        let node = &self.tree.nodes[idx];
        let doc = &self.detail_cache.as_ref().expect("filled above").2;
        let mut copied = None;
        let mut pick = None;
        // From the JSON viewer: (record it?, field) - else a rule.
        let mut field_act: Option<(bool, String)> = None;
        let records = self.cfg.records.clone();
        egui::ScrollArea::vertical().id_salt("details").auto_shrink([false; 2]).show(ui, |ui| {
            ui.strong("Topic");
            ui.label(RichText::new(&path).monospace());
            ui.add_space(8.0);
            let Some(last) = node.history.get(shown) else {
                ui.label("No message received on this exact topic yet. It is a branch \u{2013} open it to see the topics below.");
                return;
            };
            ui.horizontal(|ui| {
                if picked.is_some() {
                    ui.strong("Earlier message");
                    if ui.small_button("Show the newest").clicked() {
                        pick = Some(None);
                    }
                } else {
                    ui.strong("Last message");
                }
            });
            ui.label(format!(
                "Received: {}\nQoS: {}    Retained: {}    Size: {} bytes\nMessages seen: {}",
                fmt_datetime(last.ts),
                last.qos,
                if last.retain { "yes" } else { "no" },
                last.size,
                node.count
            ));
            ui.add_space(8.0);
            ui.strong("Payload");
            copied = crate::jsonview::show_with(ui, ("explorer", &path), doc, |ui, field| {
                let recorded = records.iter().any(|r| r.enabled && r.filter.trim() == path && r.fields.iter().any(|f| f.trim() == field));
                if recorded {
                    ui.add_enabled(false, egui::Button::new("\u{25cf} Recorded").small());
                } else if ui.small_button("Record this field").on_hover_text("Save this field's values to the history database (History tab)").clicked() {
                    field_act = Some((true, field.to_string()));
                }
                if ui.small_button("Alert on this field\u{2026}").on_hover_text("A new alert rule watching this field (Rules tab)").clicked() {
                    field_act = Some((false, field.to_string()));
                }
            });
            if last.size > last.payload.len() {
                ui.label(RichText::new(format!("[cut: only the first {} bytes are kept]", last.payload.len())).weak());
            }
            ui.add_space(8.0);
            ui.strong("History (newest first)");
            ui.label(RichText::new("Click a message to show it above.").weak().small());
            for (i, m) in node.history.iter().enumerate().rev() {
                let text = RichText::new(format!("{}  {}", fmt_time(m.ts), preview(&m.payload, 100))).monospace();
                if ui.add(egui::Button::selectable(i == shown, text).truncate()).clicked() {
                    pick = Some((i + 1 < node.history.len()).then_some((idx, m.ts)));
                }
            }
        });
        if let Some(p) = pick {
            self.detail_pick = p;
        }
        if let Some(n) = copied {
            self.info = n;
        }
        if let Some((record, field)) = field_act {
            if record {
                self.record_field(&path, &field);
            } else {
                let last = self.detail_cache.as_ref().and_then(|c| c.2.value.as_ref()).and_then(|v| crate::jsonview::lookup(v, &field)).map(crate::jsonview::value_text);
                self.new_rule_for(&path, &field, last.as_deref());
            }
        }
    }

    fn live_log(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.log_pause, "Pause");
            ui.checkbox(&mut self.log_scroll, "Auto-scroll");
            ui.label("Topic contains");
            ui.add(TextEdit::singleline(&mut self.log_filter).desired_width((ui.available_width() - 60.0).max(60.0)));
            if ui.button("Clear").clicked() {
                self.log.clear();
            }
        });
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + ui.spacing().item_spacing.y;
        egui::ScrollArea::both()
            .id_salt("live-log")
            .auto_shrink([false; 2])
            .stick_to_bottom(self.log_scroll)
            .show_rows(ui, row_h, self.log.len(), |ui, range| {
                for line in self.log.range(range) {
                    ui.add(egui::Label::new(RichText::new(line).monospace()).extend());
                }
            });
    }

    fn publish_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.strong("Publish");
            ui.label("Topic");
            let w = (ui.available_width() - 190.0).max(80.0);
            if ui.add(TextEdit::singleline(&mut self.cfg.publish_topic).desired_width(w)).changed() {
                self.dirty = true;
            }
            egui::ComboBox::from_id_salt("pub-qos")
                .width(56.0)
                .selected_text(format!("QoS {}", self.cfg.publish_qos))
                .show_ui(ui, |ui| {
                    for q in 0..=2u8 {
                        ui.selectable_value(&mut self.cfg.publish_qos, q, format!("QoS {q}"));
                    }
                });
            ui.checkbox(&mut self.cfg.publish_retain, "Retain");
        });
        let id = Id::new("pub-payload");
        let focused = ui.ctx().memory(|m| m.has_focus(id));
        let ctrl_enter = focused && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter));
        let mut go = ctrl_enter;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 120.0).max(80.0);
            ui.add(
                TextEdit::multiline(&mut self.pub_payload)
                    .id(id)
                    .code_editor()
                    .desired_rows(3)
                    .desired_width(w)
                    .hint_text("payload"),
            );
            ui.vertical(|ui| {
                if ui.add(egui::Button::new("Publish\n(Ctrl+Enter)").min_size(vec2(110.0, 44.0))).clicked() {
                    go = true;
                }
                if ui.button("Format JSON").clicked() {
                    match serde_json::from_str::<serde_json::Value>(&self.pub_payload) {
                        Ok(v) => self.pub_payload = serde_json::to_string_pretty(&v).unwrap_or_default(),
                        Err(e) => self.info = format!("Not valid JSON: {e}"),
                    }
                }
            });
        });
        ui.add_space(2.0);
        if go {
            let topic = self.cfg.publish_topic.trim().to_string();
            if !valid_topic(&topic) {
                self.info = "Enter a topic to publish to (no # or + wildcards).".into();
            } else {
                let payload = self.pub_payload.clone().into_bytes();
                self.publish(&topic, &payload, self.cfg.publish_qos, self.cfg.publish_retain);
            }
        }
    }

    fn confirm_clear_dialog(&mut self, ctx: &egui::Context) {
        let Some(topic) = self.confirm_clear.clone() else { return };
        let modal = egui::Modal::new(Id::new("confirm-clear-retained")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading("Clear retained message?");
            ui.label("The broker will forget the retained value of");
            ui.label(RichText::new(&topic).monospace().strong());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Clear it").clicked() {
                    if self.publish(&topic, b"", 0, true) {
                        self.info = format!("Retained message on {topic} cleared");
                    }
                    self.confirm_clear = None;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_clear = None;
                }
            });
        });
        if modal.should_close() {
            self.confirm_clear = None;
        }
    }

    fn dashboard(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        dashboard::show(
            ui,
            &mut self.dui,
            DashCtx {
                dashboards: &mut self.cfg.dashboards,
                current: &mut self.cfg.current_dashboard,
                states: &mut self.states,
                next_id: &mut self.next_id,
                out: &mut actions,
            },
        );
        self.handle_actions(actions);
    }

    fn handle_actions(&mut self, actions: Vec<DashAction>) {
        let mut subs = false;
        for a in actions {
            match a {
                DashAction::Publish(mut p) => {
                    let w = all_widgets(&self.cfg.dashboards, &self.popups).find(|w| w.id == p.widget);
                    let debounce = w.map_or(0, |w| w.debounce_ms);
                    if debounce > 0 && !p.due && !p.long {
                        // Keep only the latest value; send it once things settle.
                        self.pending.insert(p.widget, (p, now() + debounce as f64 / 1000.0));
                        continue;
                    }
                    let code = w.map(|w| if p.long { w.on_long.clone() } else { w.on_tap.clone() }).unwrap_or_default();
                    let event_name = if p.long { "on long press" } else { "on tap" };
                    if let (Some(e), false) = (&self.engine, code.trim().is_empty()) {
                        let mut ev = Event { payload: p.payload.clone(), topic: p.topic.clone(), ..Default::default() };
                        let res = e.run(p.widget, &code, &mut ev);
                        let ok = res.is_ok();
                        let st = self.states.entry(p.widget).or_default();
                        record(st, event_name, res);
                        if let Some(err) = &st.script_error {
                            self.info = err.clone();
                        }
                        if !ok || ev.prevent {
                            self.flush_script_actions();
                            continue;
                        }
                        p.payload = ev.payload;
                        p.topic = ev.topic;
                    }
                    self.flush_script_actions();
                    if valid_topic(&p.topic) {
                        self.publish(&p.topic, p.payload.as_bytes(), p.qos, p.retain);
                    } else if !p.topic.is_empty() {
                        self.info = format!("Not sent: \u{201c}{}\u{201d} is not a valid topic", p.topic);
                    }
                }
                DashAction::SubsChanged => subs = true,
                DashAction::Changed => self.dirty = true,
                DashAction::Seed(id) => {
                    if let Some(e) = &self.engine {
                        e.reset_data(id);
                    }
                    self.timers.remove(&id);
                    self.seed_widget(id);
                }
                DashAction::Info(s) => self.info = s,
                DashAction::Open { name, params, panel } => self.open_popup(&name, params, panel),
            }
        }
        if subs {
            self.sync_subscriptions();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let level = match self.cfg.animations.as_str() {
            "smooth" => 0,
            "off" => 2,
            _ => 1,
        };
        if level != dashboard::animation_level() || self.frames == 0 {
            dashboard::set_animation_level(level);
            // egui's own transitions (switches, collapsing sections).
            ctx.style_mut(|s| s.animation_time = if level == 2 { 0.0 } else { 1.0 / 12.0 });
        }
        self.frames += 1;
        self.poll_network(ctx);
        self.sync_watch(ctx);
        self.poll_recorder();
        self.help_requests(ctx);

        egui::TopBottomPanel::top("tabs").show(ctx, |ui| self.tab_bar(ui));
        self.alert_banner(ctx);
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.status_bar(ui));
        self.show_popups(ctx, true);
        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Explorer => self.explorer(ui),
            Tab::Dashboard => self.dashboard(ui),
            Tab::Rules => self.rules_tab(ui),
            Tab::History => self.history_tab(ui),
            Tab::Connection => self.connection_tab(ui),
            Tab::Help => self.help_tab(ui),
        });

        let mut actions = Vec::new();
        dashboard::editor_window(ctx, &mut self.dui, &mut self.cfg.dashboards, &mut self.states, &mut actions);
        self.handle_actions(actions);
        self.show_popups(ctx, false);
        dashboard::video_sweep(&mut self.states, now());
        self.flush_pending(ctx);
        self.chart_prefill();
        self.script_effects(ctx);
        self.flush_script_actions();
        self.confirm_clear_dialog(ctx);
        self.share_window(ctx);
        self.load_window(ctx);
        self.run_timers(ctx);

        let tab_name = match self.tab {
            Tab::Explorer => "explorer",
            Tab::Dashboard => "dashboard",
            Tab::Rules => "rules",
            Tab::History => "history",
            Tab::Connection => "connection",
            Tab::Help => "help",
        };
        if self.cfg.last_tab != tab_name {
            self.cfg.last_tab = tab_name.into();
            self.dirty = true;
        }
        if (self.cfg.zoom - ctx.zoom_factor()).abs() > 0.001 {
            self.dirty = true;
        }
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing || (self.dirty && now() - self.last_save > 2.0) {
            self.save(ctx);
        }
        if closing {
            // Write the recorded samples still waiting.
            self.history.close();
        }
        // Chart and energy history: every two minutes, and on the way out.
        if closing || now() - self.last_history_save > 120.0 {
            let widgets: Vec<&dashboard::WidgetCfg> = all_widgets(&self.cfg.dashboards, &self.popups).collect();
            dashboard::save_history(&widgets, &mut self.states);
            self.last_history_save = now();
        }
        // Wake up for the next history save even when nothing else happens.
        ctx.request_repaint_after(Duration::from_secs_f64((120.5 - (now() - self.last_history_save)).max(1.0)));
        if self.dirty {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }
}

/// A dashboard shown as a pop-up window or a bottom panel.
struct Popup {
    /// Template name + parameters: opening the same one again reuses it.
    key: String,
    name: String,
    title: String,
    dash: Dashboard,
    panel: bool,
    seq: u64,
}

/// Every widget: the dashboards' and the pop-ups'.
fn all_widgets<'a>(dashboards: &'a [Dashboard], popups: &'a [Popup]) -> impl Iterator<Item = &'a WidgetCfg> {
    dashboards.iter().chain(popups.iter().map(|p| &p.dash)).flat_map(|d| d.widgets.iter())
}

/// Hand a message to a widget, through its "on receive" and "on display" scripts.
fn deliver(engine: Option<&Engine>, w: &WidgetCfg, st: &mut WState, topic: &str, payload: &[u8], ts: f64) {
    dashboard::ensure_history(w, st);
    let mut data: Cow<[u8]> = Cow::Borrowed(payload);
    let mut path = w.json_path.as_str();
    if let Some(e) = engine.filter(|_| !w.on_receive.trim().is_empty()) {
        let mut ev = Event {
            payload: String::from_utf8_lossy(payload).into_owned(),
            topic: topic.to_string(),
            ..Default::default()
        };
        let res = e.run(w.id, &w.on_receive, &mut ev);
        let ok = res.is_ok();
        record(st, "on receive", res);
        if ok {
            if ev.prevent {
                return;
            }
            // The script may have picked the value itself (a plain number from a JSON
            // payload): then the JSON path, which no longer matches, is skipped.
            if !path.trim().is_empty() && ev.payload.as_bytes() != payload && crate::util::json_extract(&ev.payload, path).is_none() {
                path = "";
            }
            data = Cow::Owned(ev.payload.into_bytes());
        }
    }
    st.on_message_path(w, path, topic, &data, ts);
    if let Some(e) = engine.filter(|_| !w.on_display.trim().is_empty()) {
        let mut ev = Event {
            payload: st.value.clone().unwrap_or_default(),
            topic: topic.to_string(),
            ..Default::default()
        };
        let res = e.run(w.id, &w.on_display, &mut ev);
        if res.is_ok() {
            st.disp_text = ev.text;
            st.disp_color = ev.color.as_deref().and_then(named_color);
        }
        record(st, "on display", res);
    }
    if let Some(e) = engine {
        if let Some(v) = &st.value {
            for n in w.script_names() {
                e.set_widget_value(n, v);
            }
        }
        if w.has_bindings() {
            eval_bindings(e, w, st);
        }
    }
}

/// Work out a widget's binding expressions.
fn eval_bindings(e: &Engine, w: &WidgetCfg, st: &mut WState) {
    st.bind_init = true;
    let value = st.value.clone().unwrap_or_default();
    let raw = st.raw.clone().unwrap_or_else(|| value.clone());
    let topic = w.sub_topic.trim();
    let mut err: Option<String> = None;
    let mut run = |code: &str, as_bool: bool| -> Option<Option<String>> {
        if code.trim().is_empty() {
            return None;
        }
        match e.eval_expr(code, &value, &raw, topic, as_bool) {
            Ok(v) => Some(v),
            Err(x) => {
                err.get_or_insert(x);
                Some(None)
            }
        }
    };
    if let Some(v) = run(&w.bind_color, false) {
        st.disp_color = v.as_deref().and_then(named_color);
    }
    if let Some(v) = run(&w.bind_visible, true) {
        st.b_visible = Some(v.as_deref() != Some("false"));
    }
    if let Some(v) = run(&w.bind_disabled, true) {
        st.b_disabled = Some(v.as_deref() == Some("true"));
    }
    if let Some(v) = run(&w.bind_title, false) {
        st.b_title = v;
    }
    if let Some(v) = run(&w.bind_text, false) {
        st.disp_text = v;
    }
    record(st, "binding", err.map_or(Ok(()), Err));
}

/// Remember a script error on the widget (or clear an old one of the same event).
fn record(st: &mut WState, event: &str, res: Result<(), String>) {
    match res {
        Ok(()) => {
            if st.script_error.as_deref().is_some_and(|e| e.starts_with(event)) {
                st.script_error = None;
            }
        }
        Err(e) => st.script_error = Some(format!("{event}: {e}")),
    }
}

/// A shared dashboard: `{"mqtt_explorer_dashboard":1,"dashboard":{..}}`
/// or a bare exported dashboard.
fn parse_shared(payload: &[u8], size: usize) -> Option<Dashboard> {
    if size > payload.len() {
        return None; // cut by the size limit
    }
    let v: serde_json::Value = serde_json::from_slice(payload).ok()?;
    let d = match v.get("dashboard") {
        Some(inner) if v.get("mqtt_explorer_dashboard").is_some() => inner.clone(),
        _ => v,
    };
    if !d.get("widgets").is_some_and(|w| w.is_array()) {
        return None;
    }
    serde_json::from_value(d).ok()
}

/// "My Dashboard 1" -> "my-dashboard-1"
fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() {
        "dashboard".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_format() {
        let d = Dashboard { name: "Power".into(), ..Default::default() };
        let doc = serde_json::json!({ "mqtt_explorer_dashboard": 1, "dashboard": d });
        let bytes = serde_json::to_vec(&doc).unwrap();
        assert_eq!(parse_shared(&bytes, bytes.len()).unwrap().name, "Power");
        let bare = serde_json::to_vec(&Dashboard::default()).unwrap();
        assert!(parse_shared(&bare, bare.len()).is_some());
        assert!(parse_shared(&bytes, bytes.len() + 1).is_none());
        assert!(parse_shared(b"{\"x\":1}", 7).is_none());
        assert_eq!(slug("  My Dashboard #1 "), "my-dashboard-1");
    }

    #[test]
    fn receive_script_with_json_path() {
        let e = Engine::new().unwrap();
        let mut w = WidgetCfg::new(dashboard::Kind::Thermometer, 1);
        w.sub_topic = "t".into();
        w.json_path = "temp".into();
        let msg = br#"{"temp":20}"#;
        // The script returns a plain number: the JSON path is skipped.
        w.on_receive = "var j = JSON.parse(event.payload);\nevent.payload = (j.temp * 9 / 5 + 32).toFixed(1);".into();
        let mut st = WState::default();
        deliver(Some(&e), &w, &mut st, "t", msg, 1.0);
        assert_eq!(st.value.as_deref(), Some("68.0"));
        assert!(st.script_error.is_none() && st.path_miss.is_none());
        // The script keeps JSON: the path still applies.
        w.id = 2;
        w.on_receive = "var j = JSON.parse(event.payload); j.temp += 1; event.payload = JSON.stringify(j);".into();
        let mut st = WState::default();
        deliver(Some(&e), &w, &mut st, "t", msg, 1.0);
        assert_eq!(st.value.as_deref(), Some("21"));
        // No script and no such field: a visible note instead of silence.
        w.id = 3;
        w.on_receive.clear();
        let mut st = WState::default();
        deliver(Some(&e), &w, &mut st, "t", b"23.5", 1.0);
        assert!(st.value.is_none() && st.path_miss.is_some());
    }
}
