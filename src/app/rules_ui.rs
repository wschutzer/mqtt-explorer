// SPDX-License-Identifier: GPL-3.0-or-later
//! The Rules tab (alert rules, the alerts on show, the alert log), the alert
//! badge next to the connection status and the banner under the tabs.

use super::*;
use crate::history::{AlertRow, Pending};
use crate::rules::{fmt_secs, Cond};

const ALERT_RED: Color32 = Color32::from_rgb(0xd6, 0x3a, 0x3a);
const CLEARED_GREEN: Color32 = Color32::from_rgb(0x3c, 0xb0, 0x5a);

#[derive(Default)]
pub struct RulesUi {
    selected: Option<u64>,
    log: Vec<AlertRow>,
    log_pending: Option<Pending<Vec<AlertRow>>>,
    /// Board log version the shown log belongs to.
    log_seen: Option<u64>,
    log_at: f64,
    confirm_delete: Option<u64>,
    confirm_clear_log: bool,
}

impl App {
    /// Give the watcher the rules and recording list when they change, once
    /// typing pauses (so "#" typed on the way to "#/x" is not subscribed).
    pub(super) fn sync_watch(&mut self, ctx: &egui::Context) {
        let records = history_ui::all_records(&self.cfg);
        if self.pushed.0 == self.cfg.rules && self.pushed.1 == records {
            self.edited_since = None;
            return;
        }
        let t = now();
        let changed = self.edited_since.as_ref().is_none_or(|(_, r, c)| *r != self.cfg.rules || *c != records);
        if changed {
            self.edited_since = Some((t, self.cfg.rules.clone(), records.clone()));
        }
        let since = self.edited_since.as_ref().map_or(t, |e| e.0);
        if t - since < 0.8 {
            ctx.request_repaint_after(Duration::from_millis(300));
            return;
        }
        self.edited_since = None;
        self.watch.configure(&self.cfg.rules, &records);
        self.pushed = (self.cfg.rules.clone(), records);
        self.sync_subscriptions();
        self.dirty = true;
    }

    fn next_rule_id(&self) -> u64 {
        self.cfg.rules.iter().map(|r| r.id).max().unwrap_or(0) + 1
    }

    /// A new rule for `topic`, opened in the Rules tab.
    /// `field`: a JSON field of the message to watch ("" = the whole message).
    pub(super) fn new_rule_for(&mut self, topic: &str, field: &str, last: Option<&str>) {
        let mut r = Rule { id: self.next_rule_id(), topic: topic.to_string(), json_path: field.to_string(), ..Default::default() };
        let base = topic.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("New rule");
        r.name = if field.is_empty() { base.to_string() } else { format!("{base} {field}") };
        match last.map(str::trim).and_then(parse_number) {
            Some(v) => {
                r.cond = Cond::Above;
                r.a = fmt_num(v, -1);
            }
            None => r.cond = Cond::Changed,
        }
        self.rules_ui.selected = Some(r.id);
        self.cfg.rules.push(r);
        self.tab = Tab::Rules;
    }

    /// Red "⚠ 2" next to the connection status while alerts wait to be seen.
    pub(super) fn alert_badge(&mut self, ui: &mut egui::Ui) {
        let open = self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).unacknowledged();
        if open == 0 {
            return;
        }
        ui.add_space(10.0);
        let text = RichText::new(format!(" \u{26a0} {open} ")).color(Color32::WHITE).strong().size(13.0);
        let b = egui::Button::new(text).fill(ALERT_RED).corner_radius(10.0);
        let tip = if open == 1 { "1 alert to look at".to_string() } else { format!("{open} alerts to look at") };
        if ui.add(b).on_hover_text(format!("{tip}\nClick to open the Rules tab")).clicked() {
            self.tab = Tab::Rules;
        }
    }

    /// The newest alert not yet acknowledged, under the tabs (not on the
    /// Rules tab, which lists them all).
    pub(super) fn alert_banner(&mut self, ctx: &egui::Context) {
        if self.tab == Tab::Rules {
            return;
        }
        let (first, open) = {
            let b = self.watch.board.lock().unwrap_or_else(|e| e.into_inner());
            (b.alerts.iter().position(|a| a.open()).map(|i| (i, b.alerts[i].clone())), b.unacknowledged())
        };
        let Some((_, a)) = first else { return };
        let fill = if a.cleared.is_some() { Color32::from_rgb(0x2c, 0x4a, 0x34) } else { Color32::from_rgb(0x6b, 0x1f, 0x1f) };
        egui::TopBottomPanel::top("alert-banner").frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(10, 5))).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(if a.cleared.is_some() { "\u{2714}" } else { "\u{26a0}" }).color(Color32::WHITE).size(15.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if open > 1 && ui.button(format!("All {open} alerts\u{2026}")).clicked() {
                        self.tab = Tab::Rules;
                    }
                    if ui.button("Acknowledge").clicked() {
                        self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).acknowledge_alert(&a);
                    }
                    ui.add_space(6.0);
                    let mut text = format!("{}  {}", fmt_hms(a.since), a.message);
                    if a.count > 1 {
                        text.push_str(&format!("  (\u{d7}{})", a.count));
                    }
                    if a.cleared.is_some() {
                        text.push_str("  \u{2013} back to normal");
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(text).color(Color32::WHITE)).truncate());
                    });
                });
            });
        });
    }

    pub(super) fn rules_tab(&mut self, ui: &mut egui::Ui) {
        // The log in the database: fetched again when the watcher wrote to it.
        let log_version = self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).log_version;
        if let Some(p) = &self.rules_ui.log_pending {
            if let Some(rows) = p.take() {
                self.rules_ui.log = rows;
                self.rules_ui.log_pending = None;
            }
        }
        if self.rules_ui.log_pending.is_none() && self.rules_ui.log_seen != Some(log_version) && now() - self.rules_ui.log_at >= 1.0 {
            self.rules_ui.log_seen = Some(log_version);
            self.rules_ui.log_at = now();
            self.rules_ui.log_pending = Some(self.history.ask(|c| crate::history::alert_log(c, 500).unwrap_or_default()));
        }
        // Rule states change with time (holding, silence).
        ui.ctx().request_repaint_after(Duration::from_secs(1));

        egui::SidePanel::left("rules-list").resizable(true).default_width(280.0).width_range(200.0..=500.0).show_inside(ui, |ui| self.rule_list(ui));
        egui::TopBottomPanel::bottom("alert-log").resizable(true).default_height(170.0).height_range(80.0..=600.0).show_inside(ui, |ui| self.alert_log(ui));
        egui::CentralPanel::default().show_inside(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("rule-editor").auto_shrink([false; 2]).show(ui, |ui| {
                self.active_alerts(ui);
                self.rule_editor(ui);
            });
        });
        self.rule_dialogs(ui.ctx());
    }

    fn rule_list(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("Rules");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("?").on_hover_text("Help on alerts and rules").clicked() {
                    crate::help::request(ui.ctx(), "rules.md");
                }
                if ui.button("New rule").clicked() {
                    let r = Rule { id: self.next_rule_id(), ..Default::default() };
                    self.rules_ui.selected = Some(r.id);
                    self.cfg.rules.push(r);
                }
            });
        });
        ui.separator();
        if self.cfg.rules.is_empty() {
            ui.label(RichText::new("No rules yet.\n\nA rule watches a topic and raises an alert when a value goes out of range, changes, stops arriving, or whatever a script decides. Alerts can show a desktop notification, publish a message or run a command.\n\nTip: in the Explorer, select a topic and choose \u{201c}New alert rule\u{201d}.").weak());
            return;
        }
        let status = self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).status.clone();
        egui::ScrollArea::vertical().id_salt("rules").auto_shrink([false; 2]).show(ui, |ui| {
            for r in &mut self.cfg.rules {
                let st = status.get(&r.id);
                let selected = self.rules_ui.selected == Some(r.id);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut r.enabled, "").on_hover_text("Enabled");
                    let (color, tip) = rule_light(r, st);
                    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.5, color);
                    ui.vertical(|ui| {
                        let resp = ui.add(egui::Button::selectable(selected, RichText::new(&r.name).strong()).truncate());
                        if resp.on_hover_text(tip).clicked() {
                            self.rules_ui.selected = Some(r.id);
                        }
                        let what = if r.topic.trim().is_empty() { "no topic yet".to_string() } else { format!("{}  {}", r.topic.trim(), r.describe()) };
                        ui.add(egui::Label::new(RichText::new(what).weak().small()).truncate());
                    });
                });
            }
        });
    }

    fn active_alerts(&mut self, ui: &mut egui::Ui) {
        let alerts = self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).alerts.clone();
        if alerts.is_empty() {
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong("Alerts");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if alerts.iter().any(|a| a.open()) && ui.button("Acknowledge all").clicked() {
                        self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).acknowledge_all();
                    }
                });
            });
            let mut ack = None;
            for (i, a) in alerts.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (color, what) = if a.cleared.is_some() {
                        (CLEARED_GREEN, "back to normal")
                    } else if a.acknowledged {
                        (Color32::from_gray(140), "acknowledged, still on")
                    } else {
                        (ALERT_RED, if a.test { "test" } else { "new" })
                    };
                    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.5, color);
                    ui.label(RichText::new(fmt_hms(a.since)).monospace().weak());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if a.open() && ui.small_button("Acknowledge").clicked() {
                            ack = Some(i);
                        }
                        if ui.small_button("Rule").on_hover_text("Show this rule").clicked() {
                            self.rules_ui.selected = Some(a.rule);
                        }
                        let mut text = a.message.clone();
                        if a.count > 1 {
                            text.push_str(&format!("  (\u{d7}{})", a.count));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(text).truncate()).on_hover_text(format!("{what}\nRule: {}\nTopic: {}\nValue: {}", a.rule_name, a.topic, a.value));
                        });
                    });
                });
            }
            if let Some(i) = ack {
                self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).acknowledge_alert(&alerts[i]);
            }
        });
        ui.add_space(8.0);
    }

    fn rule_editor(&mut self, ui: &mut egui::Ui) {
        if self.rules_ui.selected.is_none_or(|id| !self.cfg.rules.iter().any(|r| r.id == id)) {
            self.rules_ui.selected = self.cfg.rules.first().map(|r| r.id);
        }
        let Some(idx) = self.rules_ui.selected.and_then(|id| self.cfg.rules.iter().position(|r| r.id == id)) else {
            if !self.cfg.rules.is_empty() {
                ui.label(RichText::new("Select a rule on the left to edit it.").weak());
            }
            return;
        };
        let status = self.watch.board.lock().unwrap_or_else(|e| e.into_inner()).status.get(&self.cfg.rules[idx].id).cloned();
        let connected = self.link.connected;
        let mut test = false;
        let mut duplicate = false;
        let r = &mut self.cfg.rules[idx];
        let id = r.id;

        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut r.name).font(egui::TextStyle::Heading).desired_width(ui.available_width() - 230.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Delete\u{2026}").clicked() {
                    self.rules_ui.confirm_delete = Some(id);
                }
                if ui.button("Duplicate").clicked() {
                    duplicate = true;
                }
                ui.checkbox(&mut r.enabled, "Enabled");
            });
        });
        ui.add_space(6.0);

        section(ui, "When");
        egui::Grid::new(("rule-when", id)).num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("Topic");
            let resp = ui.add(TextEdit::singleline(&mut r.topic).hint_text("sensors/+/temperature").desired_width(320.0))
                .on_hover_text("A topic, or a filter with + and # wildcards: each matching topic is watched on its own. Right-click for the example.");
            crate::util::hint_menu(&resp, &mut r.topic, "sensors/+/temperature");
            ui.end_row();
            if r.cond != Cond::Silent {
                ui.label("JSON field");
                let resp = ui.add(TextEdit::singleline(&mut r.json_path).hint_text("optional, e.g. temp or sensor.value").desired_width(320.0))
                    .on_hover_text("For JSON payloads: look at this field. Messages without it are ignored.");
                crate::util::hint_menu(&resp, &mut r.json_path, "optional, e.g. temp or sensor.value");
                ui.end_row();
            }
            ui.label("Alert when");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("rule-cond", id)).selected_text(r.cond.label()).width(190.0).show_ui(ui, |ui| {
                    for c in Cond::ALL {
                        ui.selectable_value(&mut r.cond, c, c.label());
                    }
                });
                if r.cond.uses_a() {
                    let hint = if r.cond.numeric() { "number" } else { "text" };
                    let resp = ui.add(TextEdit::singleline(&mut r.a).hint_text(hint).desired_width(90.0));
                    crate::util::hint_menu(&resp, &mut r.a, hint);
                }
                if r.cond.uses_b() {
                    ui.label("and");
                    let resp = ui.add(TextEdit::singleline(&mut r.b).hint_text("number").desired_width(90.0));
                    crate::util::hint_menu(&resp, &mut r.b, "number");
                }
                if r.cond == Cond::Silent {
                    ui.add(egui::DragValue::new(&mut r.silent_s).range(1.0..=7.0 * 86400.0).speed(5.0).suffix(" s"));
                    ui.label(RichText::new(format!("({})", fmt_secs(r.silent_s))).weak());
                }
            });
            ui.end_row();
            if r.cond == Cond::Script {
                ui.label("Script");
                ui.vertical(|ui| {
                    let resp = ui.add(TextEdit::multiline(&mut r.script).code_editor().desired_rows(3).desired_width(f32::INFINITY).hint_text("value.temp > 30 && value.hum > 80"));
                    crate::util::hint_menu(&resp, &mut r.script, "value.temp > 30 && value.hum > 80");
                    ui.label(RichText::new("A JavaScript expression; the alert is on while it is true. It sees value (parsed as JSON when it is JSON), msg (the payload text), topic and vars.").weak().small());
                });
                ui.end_row();
            }
            if !r.cond.momentary() && r.cond != Cond::Silent {
                ui.label("Only after");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut r.hold_s).range(0.0..=86400.0).speed(1.0).suffix(" s"));
                    ui.label(RichText::new("it has held this long (0 = at once)").weak());
                });
                ui.end_row();
            }
            if r.cond != Cond::Silent {
                ui.label("At most");
                ui.horizontal(|ui| {
                    ui.label("once every");
                    ui.add(egui::DragValue::new(&mut r.cooldown_s).range(0.0..=86400.0).speed(1.0).suffix(" s"));
                    ui.label(RichText::new("per topic").weak());
                });
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut r.retained, "React to retained messages")
                    .on_hover_text("The broker sends the stored (retained) value of a topic when we subscribe. Untick to react only to new messages.");
                ui.end_row();
            }
        });
        if let Some(p) = r.problem() {
            ui.label(RichText::new(format!("\u{26a0} {p}")).color(ui.visuals().warn_fg_color));
        }

        section(ui, "Alert text");
        let hint = Rule { message: String::new(), ..r.clone() }.template().to_string();
        let resp = ui.add(TextEdit::singleline(&mut r.message).hint_text(hint.as_str()).desired_width(f32::INFINITY));
        crate::util::hint_menu(&resp, &mut r.message, &hint);
        ui.label(RichText::new("{rule}, {topic}, {value}, {time} and {seconds} (how long it was silent) are filled in.").weak().small());

        section(ui, "Then");
        ui.label(RichText::new("Every alert shows here, in the banner and in the log. Also:").weak());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.checkbox(&mut r.notify, "Desktop notification");
            if r.notify && !r.cond.momentary() {
                ui.checkbox(&mut r.notify_clear, "also when it is back to normal");
            }
        });
        ui.add_space(4.0);
        egui::Grid::new(("rule-pub", id)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Publish to");
            ui.horizontal(|ui| {
                let resp = ui.add(TextEdit::singleline(&mut r.pub_topic).hint_text("topic (empty = don't publish)").desired_width(260.0));
                crate::util::hint_menu(&resp, &mut r.pub_topic, "topic (empty = don't publish)");
                egui::ComboBox::from_id_salt(("rule-qos", id)).selected_text(format!("QoS {}", r.pub_qos)).width(60.0).show_ui(ui, |ui| {
                    for q in 0..=2u8 {
                        ui.selectable_value(&mut r.pub_qos, q, format!("QoS {q}"));
                    }
                });
                ui.checkbox(&mut r.pub_retain, "Retain");
            });
            ui.end_row();
            if !r.pub_topic.trim().is_empty() {
                ui.label("Message");
                let resp = ui.add(TextEdit::singleline(&mut r.pub_payload).hint_text("payload, e.g. {value}").desired_width(320.0));
                crate::util::hint_menu(&resp, &mut r.pub_payload, "payload, e.g. {value}");
                ui.end_row();
                if !r.cond.momentary() {
                    ui.label("When normal");
                    let resp = ui.add(TextEdit::singleline(&mut r.pub_clear_payload).hint_text("payload when it clears (empty = nothing)").desired_width(320.0));
                    crate::util::hint_menu(&resp, &mut r.pub_clear_payload, "payload when it clears (empty = nothing)");
                    ui.end_row();
                }
            }
        });
        let pub_t = r.pub_topic.trim();
        if !pub_t.is_empty() && valid_filter(r.topic.trim()) && topic_matches(r.topic.trim(), pub_t) {
            ui.label(RichText::new("\u{26a0} The rule watches the topic it publishes to: it may trigger itself. (A rule that fires more than 20 times a minute pauses its actions.)").color(ui.visuals().warn_fg_color));
        }
        ui.add_space(4.0);
        ui.label("Run a command");
        let resp = ui.add(TextEdit::singleline(&mut r.command).code_editor().hint_text("e.g. espeak \"$MQTT_MESSAGE\"").desired_width(f32::INFINITY));
        crate::util::hint_menu(&resp, &mut r.command, "e.g. espeak \"$MQTT_MESSAGE\"");
        if !r.command.trim().is_empty() {
            if !r.cond.momentary() {
                ui.checkbox(&mut r.command_clear, "also when it is back to normal (MQTT_EVENT=cleared)");
            }
            ui.label(
                RichText::new(
                    "Runs with sh as you. The alert comes in environment variables: MQTT_RULE, MQTT_TOPIC, MQTT_VALUE, MQTT_MESSAGE and MQTT_EVENT (fired, cleared or test). Quote them (\"$MQTT_VALUE\"): never paste values into the command itself. Stopped after 60 s; failures go to the log.",
                )
                .weak()
                .small(),
            );
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let tip = if connected { "Carry out the actions now, as if the rule had fired" } else { "Carry out the actions now, as if the rule had fired (publishing needs a connection)" };
            if ui.button("Test the actions").on_hover_text(tip).clicked() {
                test = true;
            }
        });

        section(ui, "Status");
        let weak = ui.visuals().weak_text_color();
        match &status {
            Some(s) => {
                if s.last_seen > 0.0 {
                    ui.label(format!("Last message: {} = {}   ({})", s.last_topic, s.last_value, fmt_datetime(s.last_seen)));
                } else {
                    ui.label(RichText::new("No message yet.").color(weak));
                }
                if s.last_fired > 0.0 {
                    ui.label(format!("Last alert: {}", fmt_datetime(s.last_fired)));
                }
                if s.active > 0 {
                    ui.label(RichText::new(format!("Alert on for {} topic{}", s.active, if s.active == 1 { "" } else { "s" })).color(ALERT_RED));
                }
                if s.waiting > 0 {
                    ui.label(format!("Condition met, waiting (hold time or cooldown) on {} topic{}", s.waiting, if s.waiting == 1 { "" } else { "s" }));
                }
                if let Some(e) = &s.error {
                    ui.label(RichText::new(format!("Script error: {e}")).color(ui.visuals().error_fg_color));
                }
            }
            None if !r.enabled => {
                ui.label(RichText::new("Disabled.").color(weak));
            }
            None => {
                ui.label(RichText::new(if connected { "No message yet." } else { "Not connected." }).color(weak));
            }
        }
        if test {
            let rule = r.clone();
            self.watch.test(&rule);
        }
        if duplicate {
            let mut copy = self.cfg.rules[idx].clone();
            copy.id = self.next_rule_id();
            copy.name = format!("{} (copy)", copy.name);
            self.rules_ui.selected = Some(copy.id);
            self.cfg.rules.insert(idx + 1, copy);
        }
    }

    fn alert_log(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.strong("Alert log");
            ui.label(RichText::new("(kept for 180 days)").weak());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!self.rules_ui.log.is_empty(), egui::Button::new("Clear\u{2026}")).clicked() {
                    self.rules_ui.confirm_clear_log = true;
                }
            });
        });
        if self.rules_ui.log.is_empty() {
            ui.label(RichText::new("Nothing yet.").weak());
            return;
        }
        egui::ScrollArea::vertical().id_salt("alert-log").auto_shrink([false; 2]).show(ui, |ui| {
            egui::Grid::new("alert-log-grid").num_columns(4).spacing([12.0, 2.0]).striped(true).show(ui, |ui| {
                for a in &self.rules_ui.log {
                    ui.label(RichText::new(fmt_datetime(a.ts)).monospace().weak());
                    let color = match a.event.as_str() {
                        "fired" => ALERT_RED,
                        "cleared" => CLEARED_GREEN,
                        "error" => ui.visuals().warn_fg_color,
                        _ => ui.visuals().text_color(),
                    };
                    let event = match a.event.as_str() {
                        "fired" => "alert",
                        "cleared" => "normal",
                        e => e,
                    };
                    ui.label(RichText::new(event).color(color));
                    ui.label(&a.rule);
                    ui.add(egui::Label::new(&a.message).truncate()).on_hover_text(&a.topic);
                    ui.end_row();
                }
            });
        });
    }

    fn rule_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.rules_ui.confirm_delete {
            let name = self.cfg.rules.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_default();
            let mut keep_open = true;
            let mut done = false;
            egui::Window::new("Delete rule").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut keep_open).show(ctx, |ui| {
                ui.label(format!("Delete the rule \u{201c}{name}\u{201d}? Its alerts go away; the log keeps them."));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        self.cfg.rules.retain(|r| r.id != id);
                        self.rules_ui.selected = None;
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if done || !keep_open {
                self.rules_ui.confirm_delete = None;
            }
        }
        if self.rules_ui.confirm_clear_log {
            let mut keep_open = true;
            let mut done = false;
            egui::Window::new("Clear the alert log").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut keep_open).show(ctx, |ui| {
                ui.label("Delete every entry of the alert log?");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Clear").clicked() {
                        let _ = self.history.ask(|c| crate::history::clear_alert_log(c).ok());
                        self.rules_ui.log.clear();
                        self.rules_ui.log_seen = None;
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if done || !keep_open {
                self.rules_ui.confirm_clear_log = false;
            }
        }
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).strong().size(15.0));
    ui.separator();
}

/// Colour and hover text of a rule's light in the list.
fn rule_light(r: &Rule, st: Option<&crate::rules::Status>) -> (Color32, String) {
    if !r.enabled {
        return (Color32::from_gray(90), "Disabled".into());
    }
    if let Some(p) = r.problem() {
        return (Color32::from_rgb(0xe6, 0x95, 0x00), p);
    }
    match st {
        Some(s) if s.error.is_some() => (Color32::from_rgb(0xe6, 0x95, 0x00), format!("Script error: {}", s.error.as_deref().unwrap_or(""))),
        Some(s) if s.active > 0 => (ALERT_RED, "Alert on".into()),
        Some(s) if s.waiting > 0 => (Color32::from_rgb(0xe6, 0x95, 0x00), "Condition met, waiting".into()),
        Some(s) if s.last_seen > 0.0 => (CLEARED_GREEN, format!("OK \u{2013} last message {}", fmt_hms(s.last_seen))),
        _ => (Color32::from_gray(140), "No message yet".into()),
    }
}
