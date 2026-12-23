// SPDX-License-Identifier: GPL-3.0-or-later
//! Dashboard tab: user-defined widgets arranged on a grid.
//!
//! Every widget can listen to a "state" topic (wildcards allowed) and/or
//! send to a "command" topic, in the spirit of IoT MQTT Panel / MQTT Dash.

use crate::util::*;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Id, Key, Label, Layout, Painter,
    Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextEdit, UiBuilder, Vec2,
};
use serde::{Deserialize, Serialize};

mod chart;
mod display;
mod browse;
mod manage;
mod native;
mod video;
pub use video::{sweep as video_sweep, without_secrets};
pub use manage::save_snapshot;
pub use chart::{clear as clear_history, daily_use, round_step, use_plot, db_fill, db_request, merge_days as merge_energy_days, monthly_use, retire_file as retire_energy_file, DB_POINTS, ensure_loaded as ensure_history, save_dirty as save_history};
mod inputs;
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

// ---------------------------------------------------------------------------
// Configuration (saved to disk)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Button,
    Switch,
    Slider,
    Text,
    Gauge,
    Thermometer,
    Meter,
    Digital,
    BarMeter,
    Progress,
    Led,
    TextInput,
    Combo,
    Radio,
    Color,
    Chart,
    Log,
    Energy,
    Light,
    Knob,
    ArcSlider,
    Range,
    Stepper,
    Checkbox,
    Joystick,
    Date,
    Time,
    Clock,
    Alarm,
    Status,
    Badge,
    Shape,
    Image,
    Qr,
    Table,
    Timeline,
    Spinner,
    Ring,
    Divider,
    Panel,
    Markdown,
    Code,
    Video,
}

impl Kind {
    pub const ALL: [Kind; 43] = [
        Kind::Button,
        Kind::Switch,
        Kind::Checkbox,
        Kind::Slider,
        Kind::Knob,
        Kind::ArcSlider,
        Kind::Range,
        Kind::Stepper,
        Kind::Joystick,
        Kind::Date,
        Kind::Time,
        Kind::Text,
        Kind::Gauge,
        Kind::Thermometer,
        Kind::Meter,
        Kind::Digital,
        Kind::BarMeter,
        Kind::Energy,
        Kind::Light,
        Kind::Progress,
        Kind::Led,
        Kind::TextInput,
        Kind::Combo,
        Kind::Radio,
        Kind::Color,
        Kind::Chart,
        Kind::Log,
        Kind::Clock,
        Kind::Alarm,
        Kind::Status,
        Kind::Badge,
        Kind::Shape,
        Kind::Ring,
        Kind::Spinner,
        Kind::Image,
        Kind::Qr,
        Kind::Table,
        Kind::Timeline,
        Kind::Markdown,
        Kind::Code,
        Kind::Video,
        Kind::Panel,
        Kind::Divider,
    ];

    /// Menu group.
    pub fn group(self) -> &'static str {
        match self {
            Kind::Button
            | Kind::Switch
            | Kind::Checkbox
            | Kind::Slider
            | Kind::Knob
            | Kind::ArcSlider
            | Kind::Range
            | Kind::Stepper
            | Kind::Joystick
            | Kind::Date
            | Kind::Time
            | Kind::TextInput
            | Kind::Combo
            | Kind::Radio
            | Kind::Color
            | Kind::Code => "Controls",
            Kind::Gauge
            | Kind::Thermometer
            | Kind::Meter
            | Kind::Digital
            | Kind::BarMeter
            | Kind::Energy
            | Kind::Light
            | Kind::Progress
            | Kind::Ring => "Meters",
            Kind::Text | Kind::Led | Kind::Alarm | Kind::Status | Kind::Badge | Kind::Shape | Kind::Spinner | Kind::Clock => {
                "Indicators"
            }
            Kind::Chart | Kind::Log | Kind::Table | Kind::Timeline | Kind::Image | Kind::Qr | Kind::Markdown | Kind::Video => "Data and media",
            Kind::Panel | Kind::Divider => "Layout",
        }
    }

    pub const GROUPS: [&'static str; 5] = ["Controls", "Meters", "Indicators", "Data and media", "Layout"];

    /// Drawn without the usual card and title.
    pub fn frameless(self) -> bool {
        matches!(self, Kind::Divider)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Button => "Push button",
            Kind::Switch => "Switch",
            Kind::Slider => "Slider (scale)",
            Kind::Text => "Text / value",
            Kind::Gauge => "Gauge",
            Kind::Thermometer => "Thermometer",
            Kind::Meter => "Analog meter (V/A)",
            Kind::Digital => "Digital readout (LCD)",
            Kind::BarMeter => "LED bar meter",
            Kind::Progress => "Progress bar",
            Kind::Led => "LED indicator",
            Kind::TextInput => "Text input",
            Kind::Combo => "Combo box",
            Kind::Radio => "Multi-choice buttons",
            Kind::Color => "Color picker",
            Kind::Chart => "Chart (line, area, bars, pie)",
            Kind::Log => "Message log",
            Kind::Energy => "Energy meter (kWh counter)",
            Kind::Light => "Light meter (lux, logarithmic)",
            Kind::Knob => "Knob",
            Kind::ArcSlider => "Circular slider",
            Kind::Range => "Range (two handles)",
            Kind::Stepper => "Number stepper (\u{2212} / +)",
            Kind::Checkbox => "Checkbox",
            Kind::Joystick => "Joystick",
            Kind::Date => "Date picker",
            Kind::Time => "Time picker",
            Kind::Clock => "Clock",
            Kind::Alarm => "Alarm banner",
            Kind::Status => "Status dot (online / last seen)",
            Kind::Badge => "Badge (colored chip)",
            Kind::Shape => "Icon / shape",
            Kind::Image => "Image (PNG/JPEG from MQTT)",
            Kind::Qr => "QR code",
            Kind::Table => "Data table (JSON)",
            Kind::Timeline => "Timeline (events)",
            Kind::Spinner => "Busy spinner",
            Kind::Ring => "Circular progress",
            Kind::Divider => "Divider",
            Kind::Panel => "Panel / heading",
            Kind::Markdown => "Markdown text",
            Kind::Code => "Code editor (JSON)",
            Kind::Video => "Video stream (RTSP camera)",
        }
    }

    pub fn publishes(self) -> bool {
        matches!(
            self,
            Kind::Button
                | Kind::Switch
                | Kind::Slider
                | Kind::TextInput
                | Kind::Combo
                | Kind::Radio
                | Kind::Color
                | Kind::Knob
                | Kind::ArcSlider
                | Kind::Range
                | Kind::Stepper
                | Kind::Checkbox
                | Kind::Joystick
                | Kind::Date
                | Kind::Time
                | Kind::Code
        )
    }

    pub fn subscribes(self) -> bool {
        !matches!(self, Kind::Button | Kind::TextInput | Kind::Joystick | Kind::Clock | Kind::Divider | Kind::Video)
    }

    fn default_size(self) -> (u32, u32) {
        match self {
            Kind::Chart | Kind::Log | Kind::Energy => (2, 2),
            Kind::Gauge | Kind::Thermometer | Kind::Meter => (1, 2),
            Kind::Radio | Kind::TextInput | Kind::Light | Kind::Range => (2, 1),
            Kind::Joystick | Kind::Image | Kind::Markdown | Kind::Qr | Kind::Video => (2, 2),
            Kind::Clock | Kind::Alarm | Kind::Status | Kind::Panel | Kind::Divider => (2, 1),
            Kind::Table | Kind::Code => (3, 2),
            Kind::Timeline => (2, 3),
            Kind::Ring => (1, 2),
            Kind::ArcSlider | Kind::Knob => (1, 2),
            _ => (1, 1),
        }
    }
}

/// Where this month's consumption is counted from.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct MonthBase {
    /// "2026-12"
    pub month: String,
    /// Meter total at the start of the month.
    pub value: f64,
    /// False when the program first saw the meter after the month began
    /// (the total then counts from `since`).
    pub exact: bool,
    pub since: f64,
    /// Latest reading, so the next month can start from it.
    pub last: f64,
}

/// The history series an energy meter's readings are saved to: its topic
/// and JSON field. None when they can't be (a wildcard topic, or an "on
/// receive" script that changes the value); such a meter keeps its day
/// readings in a file of its own.
pub fn meter_series(cfg: &WidgetCfg) -> Option<String> {
    let t = cfg.sub_topic.trim();
    (cfg.kind == Kind::Energy && cfg.id < POPUP_BASE && crate::util::valid_topic(t) && cfg.on_receive.trim().is_empty())
        .then(|| crate::history::series_name(t, cfg.json_path.trim()))
}

fn month_key(ts: f64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(ts as i64, 0)
        .single()
        .map(|d| d.format("%Y-%m").to_string())
        .unwrap_or_default()
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Json,
}

impl ColorFormat {
    fn format(self, c: [u8; 3]) -> String {
        match self {
            ColorFormat::Hex => format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
            ColorFormat::Rgb => format!("{},{},{}", c[0], c[1], c[2]),
            ColorFormat::Json => format!(r#"{{"r":{},"g":{},"b":{}}}"#, c[0], c[1], c[2]),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct WidgetCfg {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub col: u32,
    pub row: u32,
    pub w: u32,
    pub h: u32,
    /// Topic (filter) the widget listens to.
    pub sub_topic: String,
    /// Topic the widget sends to; empty = same as `sub_topic`.
    pub pub_topic: String,
    pub qos: u8,
    pub retain: bool,
    /// Pick a value out of JSON payloads, e.g. `sensor.temp`.
    pub json_path: String,
    /// Button caption.
    pub label: String,
    pub on_payload: String,
    pub off_payload: String,
    /// Switch: what to send for on / off (empty = the same as the state values).
    /// Sent verbatim, may contain `{value}` = the state value.
    pub send_on: String,
    pub send_off: String,
    /// Button: send `on_payload` when pressed and `off_payload` when released.
    pub momentary: bool,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub vertical: bool,
    /// Slider: send while dragging, not just on release.
    pub continuous: bool,
    /// Digits after the decimal point; -1 = as received.
    pub decimals: i32,
    /// Display template, `{value}` is replaced.
    pub format: String,
    /// Lines `received=shown`.
    pub mapping: String,
    pub font_size: f32,
    /// Payload template for sent values, `{value}` is replaced.
    pub pub_template: String,
    /// Combo / multi-choice entries, lines `label=payload`.
    pub options: String,
    pub color_format: ColorFormat,
    /// Points (chart) or lines (log) kept.
    pub history: u32,
    /// Gauge / thermometer: numbered scale divisions (0 = no tick marks).
    pub ticks: u32,
    /// Small tick marks between two numbered ones.
    pub minor_ticks: u32,
    /// Analog meter: number the scale in whole numbers (ticks at round values).
    pub int_scale: bool,
    /// Thermometer: lying down, bulb on the left.
    pub horizontal: bool,
    /// Video: stream URL, RTSP over UDP instead of TCP, frames per second,
    /// fill (crop) instead of fit, try the hardware H.264 decoder.
    pub video_url: String,
    pub video_udp: bool,
    pub video_fps: u32,
    /// Old "Fill" switch: same as video_crop = 1.
    pub video_fill: bool,
    /// 0 = whole picture with bars, 1 = fill the card, cropping the edges.
    pub video_crop: f32,
    /// Fill the card by distorting the picture.
    pub video_stretch: bool,
    pub video_hw: bool,
    /// Always decode with ffmpeg, not the built-in decoder.
    pub video_ffmpeg: bool,
    /// Color the value from blue (low) to red (high) instead of one color.
    pub gradient: bool,
    /// Measuring widgets: unit shown after the value (V, A, W ...).
    pub unit: String,
    /// Scale to mV / kW etc. so the number stays readable.
    pub si_prefix: bool,
    /// Colored ranges, lines `from..to=color` (either end may be empty).
    pub zones: String,
    /// LED bar meter: number of segments.
    pub segments: u32,
    /// LED bar meter: keep the highest recent value marked for 3 s.
    pub peak_hold: bool,
    /// Digital readout: show min / max since the program started.
    pub show_minmax: bool,
    /// Gauge: marker and wedge pointing at the value.
    pub pointer: bool,
    /// Push button: a symbol shown instead of (or above) the caption.
    pub icon: String,
    /// Circular slider: where the arc starts (degrees, 0 = right, clockwise) and how far it runs.
    pub arc_start: f64,
    pub arc_sweep: f64,
    /// Joystick: "xy", "x" or "y"; send interval while held.
    pub axes: String,
    pub interval_ms: u32,
    /// Date picker: earliest / latest year offered (0 = no limit).
    pub year_min: i32,
    pub year_max: i32,
    /// Time picker: minute step.
    pub minute_step: u32,
    /// Text input: hide what is typed, a clear button, and a length limit (0 = none).
    pub password: bool,
    pub clear_button: bool,
    pub max_len: u32,
    /// Multi-choice: a list of radio buttons instead of segmented buttons.
    pub radio_list: bool,
    /// Markdown, panel body, QR content without a topic, code editor start text.
    pub text: String,
    /// Clock.
    pub analog: bool,
    pub hour12: bool,
    pub show_seconds: bool,
    pub show_date: bool,
    /// Empty = local time, else e.g. "+05:30" or "UTC-3".
    pub tz_offset: String,
    /// Alarm / spinner: when it is active, e.g. "> 30" or "pf < 0.9"; empty = truthy.
    pub rule: String,
    pub blink: bool,
    /// Shown when the alarm is off / the spinner is idle.
    pub ok_text: String,
    /// Status dot: seconds without a message before it counts as silent (0 = never).
    pub timeout_s: u32,
    /// Icon / shape.
    pub shape: String,
    pub show_value: bool,
    /// Table: `path=Header` lines; timeline: `title=path` lines.
    pub columns: String,
    pub header: bool,
    pub striped: bool,
    pub max_rows: u32,
    /// Chart: line, area, bars, latest, pie.
    pub chart_type: String,
    /// Chart: `Label=path[=color]` lines.
    pub series: String,
    pub legend: bool,
    pub x_title: String,
    pub y_title: String,
    /// Chart: keep the points on disk; show only the last minutes (0 = all).
    pub persist: bool,
    pub span_min: u32,
    /// Chart: start with the values recorded in the history database.
    pub from_db: bool,
    /// Energy meter: "", "days" or "months" bars below the counter.
    pub energy_bars: String,
    /// Thermometer (and future widgets): vintage look instead of the flat one.
    pub classic: bool,
    /// Classic thermometer: °F scale on the right (values are in °C).
    pub fahrenheit_scale: bool,
    /// Bar meter: logarithmic scale (min must be above 0).
    pub log_scale: bool,
    /// Light meter: named levels, `lux=description` per line.
    pub levels: String,
    /// Energy meter: whole-number drums (decimals are the red drums).
    pub digits: u32,
    /// Energy meter: spinning disc showing the current power.
    pub show_disc: bool,
    /// Energy meter: field with the measured power in the same message
    /// (empty = estimate it from the total).
    pub power_json_path: String,
    pub power_unit: String,
    /// Energy meter: more fields of the same message, one per line:
    /// `path=unit` or `path=text with {value}`.
    pub extra_fields: String,
    /// Energy meter: show this month's total too.
    pub show_month: bool,
    /// Energy meter: topic with the monthly total (empty = worked out from the total).
    pub month_topic: String,
    pub month_json_path: String,
    /// Older settings: where the month's count started. The month is now
    /// worked out from the day readings in the history database; read but
    /// no longer saved.
    #[serde(skip_serializing)]
    pub month_base: Option<MonthBase>,
    /// JavaScript run for every incoming message (see script.rs).
    pub on_receive: String,
    /// JavaScript run after a value arrived, to change how it is shown.
    pub on_display: String,
    /// JavaScript run before the widget publishes.
    pub on_tap: String,
    /// JavaScript run every `timer_secs` seconds.
    pub on_timer: String,
    /// Push button held down: payload and script, after `long_ms`.
    pub on_long: String,
    pub long_payload: String,
    pub long_ms: u32,
    /// Name for scripts: `widgets.<name>` (the title works too).
    pub name: String,
    /// Expressions that set the color, visibility, disabled state, title and text.
    pub bind_color: String,
    pub bind_visible: String,
    pub bind_disabled: String,
    pub bind_title: String,
    pub bind_text: String,
    /// Wait this long after the last change before sending (0 = at once).
    pub debounce_ms: u32,
    /// Group name: grouped widgets are selected and moved together.
    pub group: String,
    /// Free layout: position and size in cells (fractions allowed).
    pub fx: f32,
    pub fy: f32,
    pub fw: f32,
    pub fh: f32,
    /// 0..1
    pub opacity: f32,
    /// Image widgets: degrees clockwise.
    pub rotation: f32,
    /// Push button: open this dashboard as a pop-up (or a bottom panel) with these parameters.
    pub open_dashboard: String,
    pub open_params: String,
    pub open_panel: bool,
    pub timer_secs: f64,
    pub color: [u8; 3],
}

impl Default for WidgetCfg {
    fn default() -> Self {
        WidgetCfg {
            id: 0,
            kind: Kind::Button,
            title: String::new(),
            col: 0,
            row: 0,
            w: 1,
            h: 1,
            sub_topic: String::new(),
            pub_topic: String::new(),
            qos: 0,
            retain: false,
            json_path: String::new(),
            label: "Press".into(),
            on_payload: "ON".into(),
            off_payload: "OFF".into(),
            send_on: String::new(),
            send_off: String::new(),
            momentary: false,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            vertical: false,
            continuous: false,
            decimals: -1,
            format: "{value}".into(),
            mapping: String::new(),
            font_size: 26.0,
            pub_template: "{value}".into(),
            options: "Off=off\nOn=on".into(),
            color_format: ColorFormat::Hex,
            history: 100,
            ticks: 5,
            int_scale: true,
            horizontal: false,
            video_url: String::new(),
            video_udp: false,
            video_fps: 10,
            video_fill: false,
            video_crop: 0.0,
            video_stretch: false,
            video_hw: false,
            video_ffmpeg: false,
            minor_ticks: 4,
            gradient: false,
            unit: String::new(),
            si_prefix: false,
            zones: String::new(),
            segments: 20,
            peak_hold: true,
            show_minmax: false,
            pointer: true,
            icon: String::new(),
            arc_start: 135.0,
            arc_sweep: 270.0,
            axes: "xy".into(),
            interval_ms: 200,
            year_min: 0,
            year_max: 0,
            minute_step: 5,
            password: false,
            clear_button: false,
            max_len: 0,
            radio_list: false,
            text: String::new(),
            analog: false,
            hour12: false,
            show_seconds: true,
            show_date: true,
            tz_offset: String::new(),
            rule: String::new(),
            blink: false,
            ok_text: String::new(),
            timeout_s: 60,
            shape: "circle".into(),
            show_value: true,
            columns: String::new(),
            header: true,
            striped: true,
            max_rows: 0,
            chart_type: "line".into(),
            series: String::new(),
            legend: true,
            x_title: String::new(),
            y_title: String::new(),
            persist: true,
            from_db: false,
            span_min: 0,
            energy_bars: String::new(),
            classic: false,
            fahrenheit_scale: false,
            log_scale: false,
            levels: String::new(),
            digits: 6,
            show_disc: true,
            power_json_path: String::new(),
            power_unit: "W".into(),
            extra_fields: String::new(),
            show_month: false,
            month_topic: String::new(),
            month_json_path: String::new(),
            month_base: None,
            on_receive: String::new(),
            on_display: String::new(),
            on_tap: String::new(),
            on_long: String::new(),
            long_payload: String::new(),
            long_ms: 600,
            name: String::new(),
            bind_color: String::new(),
            bind_visible: String::new(),
            bind_disabled: String::new(),
            bind_title: String::new(),
            bind_text: String::new(),
            debounce_ms: 0,
            group: String::new(),
            fx: 0.0,
            fy: 0.0,
            fw: 0.0,
            fh: 0.0,
            opacity: 1.0,
            rotation: 0.0,
            open_dashboard: String::new(),
            open_params: String::new(),
            open_panel: false,
            on_timer: String::new(),
            timer_secs: 10.0,
            color: [0x25, 0x8c, 0xd9],
        }
    }
}

impl WidgetCfg {
    pub fn new(kind: Kind, id: u64) -> Self {
        let (w, h) = kind.default_size();
        let mut c = WidgetCfg { id, kind, w, h, title: kind.label().into(), ..Default::default() };
        match kind {
            Kind::Chart => {
                c.min = 0.0;
                c.max = 0.0; // auto scale
            }
            Kind::Log => c.history = 50,
            Kind::Led => c.color = [0x2e, 0xc2, 0x4a],
            Kind::Meter => {
                c.title = "Voltage".into();
                c.unit = "V".into();
                c.min = 0.0;
                c.max = 15.0;
                c.ticks = 3;
                c.minor_ticks = 4;
            }
            Kind::Digital => {
                c.title = "Voltage".into();
                c.unit = "V".into();
                c.decimals = 2;
                c.show_minmax = true;
                c.color = [0x4c, 0xff, 0x7a];
            }
            Kind::BarMeter => {
                c.title = "Current".into();
                c.unit = "A".into();
                c.min = 0.0;
                c.max = 10.0;
                c.decimals = 2;
            }
            Kind::Knob | Kind::ArcSlider => {
                c.title = if kind == Kind::Knob { "Volume".into() } else { "Brightness".into() };
                c.decimals = 0;
            }
            Kind::Stepper => {
                c.title = "Setpoint".into();
                c.min = 5.0;
                c.max = 30.0;
                c.step = 0.5;
                c.decimals = 1;
                c.unit = "\u{b0}C".into();
            }
            Kind::Range => {
                c.title = "Comfort band".into();
                c.min = 10.0;
                c.max = 30.0;
                c.step = 0.5;
                c.decimals = 1;
                c.pub_template = "{lo},{hi}".into();
            }
            Kind::Checkbox => {
                c.label = "Enabled".into();
            }
            Kind::Joystick => {
                c.title = "Pan / tilt".into();
                c.decimals = 2;
                c.pub_template = r#"{"x":{x},"y":{y}}"#.into();
            }
            Kind::Clock => c.title = String::new(),
            Kind::Alarm => {
                c.title = "Alarm".into();
                c.label = "Alarm: {value}".into();
                c.ok_text = "All clear".into();
                c.color = [0xd0, 0x32, 0x28];
                c.blink = true;
            }
            Kind::Status => c.title = "Sensor".into(),
            Kind::Badge => c.zones = "..0=blue\nok=green\nwarning=orange\nerror=red".into(),
            Kind::Shape => c.zones = String::new(),
            Kind::Spinner => {
                c.title = "Backup".into();
                c.label = "Working\u{2026}".into();
                c.ok_text = "Done".into();
            }
            Kind::Ring => {
                c.title = "Battery".into();
                c.unit = "%".into();
                c.decimals = 0;
            }
            Kind::Divider => {
                c.title = "Section".into();
                c.font_size = 16.0;
            }
            Kind::Panel => {
                c.title = "Living room".into();
                c.text = "Lights, heating and the TV".into();
                c.font_size = 22.0;
            }
            Kind::Markdown => {
                c.title = String::new();
                c.text = "## Notes\n\nLast reading: **{value}**\n\n- one\n- two".into();
            }
            Kind::Code => c.title = "Configuration".into(),
            Kind::Video => c.title = "Camera".into(),
            Kind::Date => c.title = "Date".into(),
            Kind::Time => c.title = "Alarm time".into(),
            Kind::Light => {
                c.title = "Light".into();
                c.unit = "lx".into();
                c.min = 0.1;
                c.max = 100_000.0;
                c.decimals = -1;
                c.levels = DEFAULT_LIGHT_LEVELS.into();
            }
            Kind::Energy => {
                c.title = "Electricity".into();
                c.unit = "kWh".into();
                c.decimals = 1;
                c.show_month = true;
            }
            Kind::Thermometer => {
                c.title = "Temperature".into();
                c.min = -10.0;
                c.max = 40.0;
                c.decimals = 1;
                c.format = "{value} \u{b0}C".into();
                c.gradient = true;
                c.color = [0xe0, 0x3b, 0x2f];
            }
            _ => {}
        }
        c
    }

    /// A second topic the widget listens to (the energy meter's monthly total).
    pub fn extra_topic(&self) -> Option<&str> {
        let t = self.month_topic.trim();
        (self.kind == Kind::Energy && self.show_month && !t.is_empty()).then_some(t)
    }

    pub fn has_scripts(&self) -> bool {
        [&self.on_receive, &self.on_display, &self.on_tap, &self.on_timer, &self.on_long]
            .iter()
            .any(|s| !s.trim().is_empty())
            || self.has_bindings()
    }

    pub fn has_bindings(&self) -> bool {
        [&self.bind_color, &self.bind_visible, &self.bind_disabled, &self.bind_title, &self.bind_text]
            .iter()
            .any(|s| !s.trim().is_empty())
    }

    /// Names scripts can use for this widget: its script name and its title.
    pub fn script_names(&self) -> impl Iterator<Item = &str> {
        [self.name.trim(), self.title.trim(), self.group.trim()].into_iter().filter(|n| !n.is_empty())
    }

    /// Does the long press do anything?
    pub fn has_long_press(&self) -> bool {
        self.kind == Kind::Button && !self.momentary && (!self.long_payload.is_empty() || !self.on_long.trim().is_empty())
    }

    pub fn publish_topic(&self) -> &str {
        if self.pub_topic.trim().is_empty() {
            self.sub_topic.trim()
        } else {
            self.pub_topic.trim()
        }
    }

    fn range(&self) -> (f64, f64) {
        if self.max > self.min {
            (self.min, self.max)
        } else if self.max < self.min {
            (self.max, self.min)
        } else {
            (self.min, self.min + 1.0)
        }
    }

    fn accent(&self) -> Color32 {
        Color32::from_rgb(self.color[0], self.color[1], self.color[2])
    }

    /// Received value -> text on screen (mapping, decimals, template).
    pub fn present(&self, val: &str) -> String {
        let v = val.trim();
        for (raw, shown) in parse_pairs(&self.mapping) {
            if raw == v {
                return shown;
            }
        }
        let shown = match parse_number(v) {
            Some(n) if self.decimals >= 0 => fmt_num(n, self.decimals),
            _ => v.to_string(),
        };
        if self.format.is_empty() {
            shown
        } else {
            self.format.replace("{value}", &shown)
        }
    }

    /// Switch: the payload to send for a new state.
    fn switch_payload(&self, on: bool) -> String {
        let (send, state) = if on { (&self.send_on, &self.on_payload) } else { (&self.send_off, &self.off_payload) };
        if send.is_empty() {
            state.clone()
        } else {
            send.replace("{value}", state.trim())
        }
    }

    /// Status dot: online / offline words as well as the on/off states.
    fn state_of_status(&self, val: &str) -> Option<bool> {
        match val.trim().to_ascii_lowercase().as_str() {
            "online" | "connected" | "up" | "alive" | "ready" => Some(true),
            "offline" | "disconnected" | "down" | "dead" | "lost" => Some(false),
            _ => self.state_of(val),
        }
    }

    /// Is a value the "on" or "off" state?
    fn state_of(&self, val: &str) -> Option<bool> {
        let v = val.trim();
        if v == self.on_payload.trim() {
            return Some(true);
        }
        if v == self.off_payload.trim() {
            return Some(false);
        }
        match v.to_ascii_lowercase().as_str() {
            "on" | "true" | "1" | "yes" | "open" => Some(true),
            "off" | "false" | "0" | "no" | "closed" => Some(false),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Dashboard {
    pub name: String,
    pub columns: u32,
    pub row_height: f32,
    pub widgets: Vec<WidgetCfg>,
    /// Topic this dashboard was shared to or loaded from.
    pub source_topic: String,
    /// Replace this dashboard whenever a new version arrives on `source_topic`.
    pub follow: bool,
    /// Color scheme key ("" = the theme's colors).
    pub scheme: String,
    /// Free layout (widgets placed anywhere, may overlap) and its snap step in cells (0 = off).
    pub free: bool,
    pub snap: f32,
}

impl Default for Dashboard {
    fn default() -> Self {
        Dashboard {
            name: "Dashboard".into(),
            columns: 4,
            row_height: 110.0,
            widgets: Vec::new(),
            source_topic: String::new(),
            follow: false,
            scheme: String::new(),
            free: false,
            snap: 0.25,
        }
    }
}

impl Dashboard {
    /// First place where a `w`×`h` widget fits.
    fn free_slot(&self, w: u32, h: u32, skip: u64) -> (u32, u32) {
        let cols = self.columns.max(1);
        let w = w.min(cols);
        for row in 0.. {
            for col in 0..=(cols - w) {
                if !self.collides(col, row, w, h, skip) {
                    return (col, row);
                }
            }
        }
        unreachable!()
    }

    fn collides(&self, col: u32, row: u32, w: u32, h: u32, skip: u64) -> bool {
        self.widgets.iter().any(|o| {
            o.id != skip && col < o.col + o.w && o.col < col + w && row < o.row + o.h && o.row < row + h
        })
    }
}

/// Example widgets on `demo/...` topics.
pub fn sample_widgets(next_id: &mut u64) -> Vec<WidgetCfg> {
    let mut out = Vec::new();
    let mut add = |kind: Kind, title: &str, topic: &str, pos: (u32, u32, u32, u32), f: &dyn Fn(&mut WidgetCfg)| {
        let mut c = WidgetCfg::new(kind, *next_id);
        *next_id += 1;
        c.title = title.into();
        c.sub_topic = topic.into();
        (c.col, c.row, c.w, c.h) = pos;
        f(&mut c);
        out.push(c);
    };
    add(Kind::Switch, "Light", "demo/light", (0, 0, 1, 1), &|c| c.retain = true);
    add(Kind::Led, "Light state", "demo/light", (1, 0, 1, 1), &|_| {});
    add(Kind::Button, "Doorbell", "demo/doorbell", (2, 0, 1, 1), &|c| c.label = "Ring".into());
    add(Kind::Text, "Temperature", "demo/temperature", (3, 0, 1, 1), &|c| {
        c.format = "{value} \u{b0}C".into();
        c.decimals = 1;
    });
    add(Kind::Gauge, "Temperature", "demo/temperature", (0, 1, 1, 2), &|c| {
        c.min = -10.0;
        c.max = 40.0;
        c.format = "{value} \u{b0}C".into();
        c.gradient = true;
    });
    add(Kind::Chart, "Temperature history", "demo/temperature", (1, 1, 2, 2), &|c| {
        c.color = [0xe6, 0x7e, 0x22];
    });
    add(Kind::Slider, "Dimmer", "demo/dimmer", (3, 1, 1, 1), &|c| {
        c.retain = true;
        c.format = "{value} %".into();
    });
    add(Kind::Progress, "Dimmer level", "demo/dimmer", (3, 2, 1, 1), &|c| c.format = "{value} %".into());
    add(Kind::Radio, "Mode", "demo/mode", (0, 3, 2, 1), &|c| {
        c.options = "Off=off\nHeat=heat\nCool=cool\nAuto=auto".into();
        c.retain = true;
    });
    add(Kind::Combo, "Fan speed", "demo/fan", (2, 3, 1, 1), &|c| {
        c.options = "Low=1\nMedium=2\nHigh=3".into();
        c.retain = true;
    });
    add(Kind::Color, "LED strip", "demo/rgb", (3, 3, 1, 1), &|c| c.retain = true);
    add(Kind::TextInput, "Send a message", "demo/message", (0, 4, 2, 1), &|c| c.pub_topic = "demo/message".into());
    add(Kind::Log, "All demo traffic", "demo/#", (2, 4, 2, 2), &|_| {});
    add(Kind::Text, "Last message", "demo/message", (0, 5, 2, 1), &|c| c.font_size = 18.0);
    out
}

// ---------------------------------------------------------------------------
// Runtime state (not saved)
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct WState {
    pub value: Option<String>,
    pub last_ts: f64,
    /// Range: the two values, initialised, and the handle being dragged.
    range: (f64, f64),
    range_init: bool,
    range_drag: Option<u8>,
    /// Joystick position (-1..1, y up) and what/when it last sent.
    joy: (f32, f32),
    joy_sent: Option<(f32, f32)>,
    joy_last: f64,
    /// Whole last message (alarm / spinner rules with a path, bindings).
    pub raw: Option<String>,
    /// Video: the running stream and its picture; a URL set by a script.
    pub video: Option<video::VideoState>,
    pub url_override: Option<String>,
    /// Set by bindings or by scripts (`widgets.x.visible = false`).
    pub b_visible: Option<bool>,
    pub b_disabled: Option<bool>,
    pub b_title: Option<String>,
    /// Bindings worked out at least once.
    pub bind_init: bool,
    /// Push button: when the press began; the long press already fired.
    press_t0: Option<f64>,
    long_fired: bool,
    /// Image: decoded, waiting to be uploaded; the texture; a decode error.
    image_new: Option<egui::ColorImage>,
    image_tex: Option<egui::TextureHandle>,
    image_err: Option<String>,
    /// QR code: (content, dark modules, width).
    qr: Option<(String, Vec<bool>, usize)>,
    /// Table: header and rows; sort column and direction.
    table: Option<(Vec<String>, Vec<Vec<String>>)>,
    sort: Option<(usize, bool)>,
    events: VecDeque<display::Event>,
    md_cache: egui_commonmark::CommonMarkCache,
    /// Code editor text, loaded, edited since.
    code: String,
    code_init: bool,
    code_dirty: bool,
    /// Date / time pickers.
    date: Option<chrono::NaiveDate>,
    time: Option<(u32, u32)>,
    slider: f64,
    slider_init: bool,
    slider_active: bool,
    switch_on: Option<bool>,
    input: String,
    chart: Vec<chart::SeriesData>,
    /// History file read; something new to write.
    hist_loaded: bool,
    hist_dirty: bool,
    /// The history database was asked for this chart's past values.
    db_asked: bool,
    /// Energy: first and last reading of each day; bars showing months.
    pub energy_days: std::collections::BTreeMap<String, (f64, f64)>,
    energy_months: Option<bool>,
    /// Energy: the use pop-up is open (showing months?).
    energy_popup: bool,
    energy_popup_months: bool,
    log: VecDeque<String>,
    color: [u8; 3],
    color_pending: bool,
    color_last: f64,
    pressed: bool,
    vmin: Option<f64>,
    vmax: Option<f64>,
    peak: f64,
    peak_ts: f64,
    /// Energy meter: rolling drums (from, to, start time).
    odo: Option<(f64, f64, f64)>,
    /// Energy meter: last reading and the last two increases, for the power estimate.
    energy_last: Option<(f64, f64)>,
    energy_inc: Option<(f64, f64)>,
    energy_inc_gap: f64,
    /// units per hour
    power: Option<f64>,
    /// Measured power from the message (value, time).
    power_measured: Option<(f64, f64)>,
    /// Extra readings, rendered, in the order of `extra_fields`.
    extras: Vec<Option<String>>,
    disc_angle: f32,
    disc_t: f64,
    /// Energy meter: day readings asked from the history database.
    pub energy_db_asked: bool,
    /// Analog meter: needle position (0..1 of the scale), speed, and when.
    needle: Option<(f32, f32, f64)>,
    month_value: Option<f64>,
    /// Set by an "on display" script.
    pub disp_text: Option<String>,
    pub disp_color: Option<Color32>,
    pub script_error: Option<String>,
    /// The last message had no value at the widget's JSON path.
    pub path_miss: Option<String>,
}

impl WState {
    #[cfg(test)]
    pub fn on_message(&mut self, cfg: &WidgetCfg, topic: &str, payload: &[u8], ts: f64) {
        self.on_message_path(cfg, &cfg.json_path, topic, payload, ts);
    }

    /// Take in a message, with the JSON path to use (empty when a script already picked the value).
    pub fn on_message_path(&mut self, cfg: &WidgetCfg, path: &str, topic: &str, payload: &[u8], ts: f64) {
        if cfg.kind == Kind::Image {
            let bytes = if path.trim().is_empty() {
                payload.to_vec()
            } else {
                match json_extract(&String::from_utf8_lossy(payload), &path) {
                    Some(v) => v.into_bytes(),
                    None => return,
                }
            };
            match display::decode_image(&bytes) {
                Ok(img) => {
                    self.image_new = Some(img);
                    self.image_err = None;
                }
                Err(e) => self.image_err = Some(e),
            }
            self.value = Some(format!("{} bytes", payload.len()));
            self.last_ts = ts;
            return;
        }
        let raw = String::from_utf8_lossy(payload);
        if matches!(cfg.kind, Kind::Alarm | Kind::Spinner) || cfg.has_bindings() {
            self.raw = Some(raw.to_string());
        }
        if cfg.kind == Kind::Energy && !cfg.power_json_path.trim().is_empty() {
            if let Some(p) = json_extract(&raw, &cfg.power_json_path).as_deref().and_then(parse_number) {
                self.power_measured = Some((p, ts));
            }
        }
        if cfg.kind == Kind::Energy {
            let fields = extra_fields(&cfg.extra_fields);
            self.extras.resize(fields.len(), None);
            for (slot, (path, text)) in self.extras.iter_mut().zip(fields) {
                if let Some(v) = json_extract(&raw, path) {
                    *slot = Some(extra_text(&v, text));
                }
            }
        }
        let val = if path.trim().is_empty() {
            raw.trim().to_string()
        } else {
            match json_extract(&raw, &path) {
                Some(v) => v,
                None if cfg.kind == Kind::Log => raw.trim().to_string(),
                None => {
                    // Not the value we are looking for; say so while nothing has been shown yet.
                    self.path_miss = Some(format!("JSON path \u{201c}{}\u{201d} not found in: {}", path.trim(), preview(payload, 120)));
                    return;
                }
            }
        };
        self.path_miss = None;
        let keep = cfg.history.clamp(2, 10_000) as usize;
        match cfg.kind {
            Kind::Log => {
                let wild = cfg.sub_topic.contains(['#', '+']);
                let shown = if path.trim().is_empty() { preview(payload, 300) } else { val.clone() };
                let line = if wild {
                    format!("{}  {}  {}", fmt_hms(ts), topic, shown)
                } else {
                    format!("{}  {}", fmt_hms(ts), shown)
                };
                self.log.push_back(line);
                while self.log.len() > keep {
                    self.log.pop_front();
                }
            }
            Kind::Chart => self.chart_message(cfg, topic, &raw, &val, ts),
            Kind::Switch | Kind::Checkbox => self.switch_on = cfg.state_of(&val).or(self.switch_on),
            Kind::Table => self.table = display::table_from_json(&val, &cfg.columns, cfg.decimals),
            Kind::Timeline => {
                self.events.push_back(display::event_from(&raw, &val, &cfg.columns, ts));
                while self.events.len() > keep {
                    self.events.pop_front();
                }
            }
            Kind::Code => {
                if !self.code_dirty {
                    // JSON is shown indented, ready to edit.
                    self.code = match serde_json::from_str::<serde_json::Value>(&val) {
                        Ok(v @ (serde_json::Value::Object(_) | serde_json::Value::Array(_))) => {
                            serde_json::to_string_pretty(&v).unwrap_or_else(|_| val.clone())
                        }
                        _ => val.clone(),
                    };
                    self.code_init = true;
                }
            }
            Kind::Range => {
                if self.range_drag.is_none() {
                    let nums = inputs::numbers_in(&val);
                    if nums.len() >= 2 {
                        self.range = (nums[0].min(nums[1]), nums[0].max(nums[1]));
                        self.range_init = true;
                    }
                }
            }
            Kind::Date => {
                if let Ok(d) = chrono::NaiveDate::parse_from_str(val.trim().get(..10).unwrap_or(""), "%Y-%m-%d") {
                    self.date = Some(d);
                }
            }
            Kind::Time => {
                if let Some(t) = inputs::parse_hm(&val) {
                    self.time = Some(t);
                }
            }
            Kind::Meter | Kind::Digital | Kind::BarMeter => {
                if let Some(v) = parse_number(&val) {
                    self.vmin = Some(self.vmin.map_or(v, |m| m.min(v)));
                    self.vmax = Some(self.vmax.map_or(v, |m| m.max(v)));
                    if v >= self.peak || ts - self.peak_ts > 3.0 {
                        self.peak = v;
                        self.peak_ts = ts;
                    }
                }
            }
            Kind::Energy => {
                if let Some(v) = parse_number(&val) {
                    self.energy_reading(cfg, v, ts);
                }
            }
            Kind::Slider | Kind::Knob | Kind::ArcSlider | Kind::Stepper => {
                if !self.slider_active {
                    if let Some(n) = parse_number(&val) {
                        self.slider = n;
                        self.slider_init = true;
                    }
                }
            }
            Kind::Color => {
                if let Some(c) = parse_color(&val) {
                    if !self.color_pending {
                        self.color = c;
                    }
                }
            }
            _ => {}
        }
        self.value = Some(val);
        self.last_ts = ts;
    }
}

impl WState {
    fn energy_reading(&mut self, cfg: &WidgetCfg, v: f64, ts: f64) {
        self.energy_day_reading(v, ts);
        // Rolling drums: start from what is shown now.
        let target = snap_down(v, cfg.decimals.clamp(0, 4) as u32);
        let shown = self.odo.map(|o| odo_value(o, ts)).unwrap_or(target);
        self.odo = Some((shown, target, ts));
        // Power from the rate of increase.
        match self.energy_last {
            Some((_, lv)) if v < lv => {
                // Meter reset or replaced.
                self.energy_inc = None;
                self.power = None;
            }
            _ => {}
        }
        if self.energy_last.is_none_or(|(_, lv)| v > lv) {
            if let Some((its, iv)) = self.energy_inc {
                let dt = ts - its;
                if dt >= 0.5 && v > iv {
                    self.power = Some((v - iv) / dt * 3600.0);
                    self.energy_inc_gap = dt;
                }
            }
            self.energy_inc = Some((ts, v));
        }
        self.energy_last = Some((ts, v));
    }

    /// A message on the energy meter's monthly-total topic.
    pub fn on_month_message(&mut self, cfg: &WidgetCfg, payload: &[u8]) {
        let raw = String::from_utf8_lossy(payload);
        let val = if cfg.month_json_path.trim().is_empty() {
            Some(raw.trim().to_string())
        } else {
            json_extract(&raw, &cfg.month_json_path)
        };
        if let Some(v) = val.as_deref().and_then(parse_number) {
            self.month_value = Some(v);
        }
    }

    /// This month's consumption, if known, and the day it is counted from
    /// when the readings don't reach back to the start of the month.
    fn month_total(&self, cfg: &WidgetCfg, now: f64) -> (Option<f64>, Option<String>) {
        if !cfg.month_topic.trim().is_empty() {
            return (self.month_value, None);
        }
        match chart::month_use(&self.energy_days, &month_key(now)) {
            Some((v, from)) => (Some(v), from),
            None => (None, None),
        }
    }

    /// Current power and its unit: measured if the widget has a power field,
    /// else estimated from the total.
    fn power_reading(&self, cfg: &WidgetCfg, now: f64) -> Option<(f64, String)> {
        if !cfg.power_json_path.trim().is_empty() {
            let unit = if cfg.power_unit.trim().is_empty() { "W".to_string() } else { cfg.power_unit.trim().to_string() };
            return self.power_measured.map(|(p, _)| (p, unit));
        }
        self.power_now(now).map(|p| (p, power_unit(&cfg.unit)))
    }

    /// Estimated power (units per hour), falling off when no increase comes.
    fn power_now(&self, now: f64) -> Option<f64> {
        let p = self.power?;
        let (its, _) = self.energy_inc?;
        let quiet = now - its;
        let gap = self.energy_inc_gap.max(1.0);
        if quiet > gap * 1.5 {
            // No increase for a while: the power is at most one step per quiet time.
            let step = p * gap / 3600.0;
            Some((step / quiet * 3600.0).min(p))
        } else {
            Some(p)
        }
    }
}

/// `path=text` lines of an energy meter's extra readings.
fn extra_fields(spec: &str) -> Vec<(&str, &str)> {
    spec.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') {
                return None;
            }
            let (path, text) = l.split_once('=').unwrap_or((l, ""));
            Some((path.trim(), text.trim()))
        })
        .filter(|(p, _)| !p.is_empty())
        .collect()
}

/// "230.4" + "V" -> "230.4 V"; "0.98" + "PF {value}" -> "PF 0.98".
fn extra_text(value: &str, text: &str) -> String {
    let v = value.trim();
    if text.contains("{value}") {
        text.replace("{value}", v)
    } else if text.is_empty() {
        v.to_string()
    } else {
        format!("{v} {text}")
    }
}

/// How much the widgets move: 0 = smooth, 1 = economy, 2 = off.
/// Every frame costs CPU twice: drawing it and, with a software
/// compositor (as on a Raspberry Pi 3), copying the whole window.
static ANIMATION: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

pub fn set_animation_level(level: u8) {
    ANIMATION.store(level.min(2), std::sync::atomic::Ordering::Relaxed);
}

pub fn animation_level() -> u8 {
    ANIMATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Ask for another frame for an animation in `r`, `smooth_ms` or
/// `economy_ms` from now, but only while it can be seen: not scrolled
/// away, window not minimized. With animations off, never.
fn animate_frame(ui: &egui::Ui, r: Rect, smooth_ms: u64, economy_ms: u64) {
    let ms = match animation_level() {
        0 => smooth_ms,
        1 => economy_ms,
        _ => return,
    };
    let minimized = ui.ctx().input(|i| i.viewport().minimized.unwrap_or(false));
    if !minimized && ui.is_rect_visible(r) {
        ui.ctx().request_repaint_after(Duration::from_millis(ms));
    }
}

/// Round a reading down to what the drums can show (meters never round up).
fn snap_down(v: f64, decimals: u32) -> f64 {
    let f = 10f64.powi(decimals as i32);
    ((v * f) + 1e-6).floor() / f
}

/// Value shown by rolling drums at time `t`.
fn odo_value((from, to, t0): (f64, f64, f64), t: f64) -> f64 {
    const DUR: f64 = 0.9;
    if animation_level() == 2 {
        return to;
    }
    let k = ((t - t0) / DUR).clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - k).powi(3);
    from + (to - from) * e
}

pub struct Publish {
    /// Widget that sends (its "on tap" script runs first).
    pub widget: u64,
    pub topic: String,
    pub payload: String,
    pub qos: u8,
    pub retain: bool,
    /// A long press: the "on long press" script runs instead of "on tap".
    pub long: bool,
    /// Already waited for the debounce time.
    pub due: bool,
}

pub enum DashAction {
    Publish(Publish),
    /// Widget topics changed: update the broker subscriptions.
    SubsChanged,
    /// Configuration changed: save it.
    Changed,
    /// Fill a new/edited widget from messages already received.
    Seed(u64),
    Info(String),
    /// Show a dashboard as a pop-up (or bottom panel), `{name}` replaced by the parameters.
    Open { name: String, params: Vec<(String, String)>, panel: bool },
}

fn send_raw(cfg: &WidgetCfg, payload: &str, out: &mut Vec<DashAction>) {
    send_publish(cfg, payload, false, out);
}

fn send_publish(cfg: &WidgetCfg, payload: &str, long: bool, out: &mut Vec<DashAction>) {
    let topic = cfg.publish_topic();
    let script = if long { &cfg.on_long } else { &cfg.on_tap };
    if !valid_topic(topic) && script.trim().is_empty() {
        out.push(DashAction::Info(format!("\u{201c}{}\u{201d} has no valid topic to send to", cfg.title)));
        return;
    }
    out.push(DashAction::Publish(Publish {
        widget: cfg.id,
        topic: topic.to_string(),
        payload: payload.to_string(),
        qos: cfg.qos,
        retain: cfg.retain,
        long,
        due: false,
    }));
}

fn send_value(cfg: &WidgetCfg, value: &str, out: &mut Vec<DashAction>) {
    let payload = if cfg.pub_template.trim().is_empty() {
        value.to_string()
    } else {
        cfg.pub_template.replace("{value}", value)
    };
    send_raw(cfg, &payload, out);
}

// ---------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct DashUi {
    pub edit_mode: bool,
    drag: Option<DragOp>,
    pub editor: Option<Editor>,
    import_open: bool,
    import_text: String,
    import_error: String,
    rename: Option<String>,
    confirm_delete: bool,
    /// Toolbar asked for the share / load windows (handled by the app).
    pub share_request: bool,
    pub load_request: bool,
    /// Edit mode: selected widgets, and widgets copied inside the program.
    selected: std::collections::HashSet<u64>,
    clip: Vec<WidgetCfg>,
    /// Snapshots window.
    snap_open: bool,
    snap_name: String,
    snap_list: Vec<manage::SnapEntry>,
    snap_confirm: Option<std::path::PathBuf>,
}

struct DragOp {
    id: u64,
    resize: bool,
    grab: egui::Vec2,
}

pub struct Editor {
    pub cfg: WidgetCfg,
    pub is_new: bool,
    pub dash: usize,
    script_tab: ScriptTab,
}

#[derive(PartialEq, Clone, Copy, Default)]
enum ScriptTab {
    #[default]
    Receive,
    Display,
    Tap,
    Timer,
    Long,
}

impl Editor {
    pub fn new_widget(kind: Kind, id: u64, dash: usize) -> Self {
        Editor { cfg: WidgetCfg::new(kind, id), is_new: true, dash, script_tab: ScriptTab::default() }
    }
}

pub struct DashCtx<'a> {
    pub dashboards: &'a mut Vec<Dashboard>,
    pub current: &'a mut usize,
    pub states: &'a mut HashMap<u64, WState>,
    pub next_id: &'a mut u64,
    pub out: &'a mut Vec<DashAction>,
}

pub fn show(ui: &mut egui::Ui, dui: &mut DashUi, cx: DashCtx<'_>) {
    let DashCtx { dashboards, current, states, next_id, out } = cx;
    if dashboards.is_empty() {
        dashboards.push(Dashboard::default());
    }
    *current = (*current).min(dashboards.len() - 1);

    toolbar(ui, dui, dashboards, current, next_id, out);
    ui.separator();
    manage::snapshots_window(ui.ctx(), dui, dashboards, current, states, next_id, out);
    if dui.edit_mode && dui.editor.is_none() && ui.ctx().memory(|m| m.focused().is_none()) {
        let (copy, paste) = ui.input(|i| {
            let copy = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
            let paste = i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None });
            (copy, paste)
        });
        if copy && !dui.selected.is_empty() {
            copy_selection(ui.ctx(), dui, &dashboards[*current], out);
        }
        if let Some(text) = paste {
            match manage::parse_widgets(&text) {
                Some(ws) => paste_widgets(dui, &mut dashboards[*current], &ws, next_id, out),
                None => out.push(DashAction::Info("The clipboard holds no widgets".into())),
            }
        }
    }

    let dash = &mut dashboards[*current];
    if dash.widgets.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.heading("This dashboard is empty");
            ui.add_space(8.0);
            ui.label("Switch on \u{201c}Edit layout\u{201d} and use \u{201c}Add widget\u{201d}, or start from a set of examples.");
            ui.label("Tip: in the Explorer tab, a selected topic can be sent to the dashboard with \u{201c}Add to dashboard\u{201d}.");
            ui.add_space(12.0);
            if ui.button("Add example widgets (demo/\u{2026} topics)").clicked() {
                dash.widgets = sample_widgets(next_id);
                out.push(DashAction::SubsChanged);
                out.push(DashAction::Changed);
                for w in &dash.widgets {
                    out.push(DashAction::Seed(w.id));
                }
            }
        });
        return;
    }
    grid(ui, dui, dash, *current, states, next_id, out);
}

fn toolbar(
    ui: &mut egui::Ui,
    dui: &mut DashUi,
    dashboards: &mut Vec<Dashboard>,
    current: &mut usize,
    next_id: &mut u64,
    out: &mut Vec<DashAction>,
) {
    ui.horizontal_wrapped(|ui| {
        if let Some(name) = &mut dui.rename {
            let r = ui.add(TextEdit::singleline(name).desired_width(160.0));
            r.request_focus();
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter || ui.button("OK").clicked() {
                if !name.trim().is_empty() {
                    dashboards[*current].name = name.trim().to_string();
                    out.push(DashAction::Changed);
                }
                dui.rename = None;
            } else if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                dui.rename = None;
            }
        } else {
            egui::ComboBox::from_id_salt("dash-select")
                .selected_text(RichText::new(&dashboards[*current].name).strong())
                .width(160.0)
                .show_ui(ui, |ui| {
                    for (i, d) in dashboards.iter().enumerate() {
                        if ui.selectable_label(i == *current, &d.name).clicked() && i != *current {
                            *current = i;
                            dui.drag = None;
                            out.push(DashAction::Changed);
                        }
                    }
                });
            if ui.button("New").on_hover_text("Add a dashboard").clicked() {
                dashboards.push(Dashboard { name: format!("Dashboard {}", dashboards.len() + 1), ..Default::default() });
                *current = dashboards.len() - 1;
                out.push(DashAction::Changed);
            }
            if ui.button("Rename").clicked() {
                dui.rename = Some(dashboards[*current].name.clone());
            }
            if ui.add_enabled(dashboards.len() > 1, egui::Button::new("Delete")).clicked() {
                dui.confirm_delete = true;
            }
        }
        ui.separator();
        let label = if dui.edit_mode { "\u{2714} Done editing" } else { "\u{270f} Edit layout" };
        if ui.selectable_label(dui.edit_mode, label).clicked() {
            dui.edit_mode = !dui.edit_mode;
            dui.drag = None;
        }
        if dui.edit_mode {
            ui.menu_button("\u{2795} Add widget", |ui| {
                for g in Kind::GROUPS {
                    ui.menu_button(g, |ui| {
                        for k in Kind::ALL.into_iter().filter(|k| k.group() == g) {
                            if ui.button(k.label()).clicked() {
                                dui.editor = Some(Editor::new_widget(k, *next_id, *current));
                                *next_id += 1;
                                ui.close();
                            }
                        }
                    });
                }
            });
            let d = &mut dashboards[*current];
            ui.label("Columns");
            if ui.add(egui::DragValue::new(&mut d.columns).range(1..=16)).changed() {
                out.push(DashAction::Changed);
            }
            ui.label("Row height");
            if ui.add(egui::DragValue::new(&mut d.row_height).range(50.0..=600.0).speed(2.0).suffix(" px")).changed() {
                out.push(DashAction::Changed);
            }
            let scheme_name = manage::SCHEMES.iter().find(|s| s.key == d.scheme).map_or("Theme default", |s| s.name);
            egui::ComboBox::from_id_salt("dash-scheme").selected_text(format!("Colors: {scheme_name}")).show_ui(ui, |ui| {
                for sc in &manage::SCHEMES {
                    let swatch = Color32::from_rgb(sc.accent[0], sc.accent[1], sc.accent[2]);
                    let r = ui.horizontal(|ui| {
                        let (rr, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(rr, CornerRadius::same(2), swatch);
                        ui.selectable_label(d.scheme == sc.key, sc.name)
                    });
                    if r.inner.clicked() {
                        d.scheme = sc.key.to_string();
                        out.push(DashAction::Changed);
                    }
                }
            })
            .response
            .on_hover_text("Widgets in the default blue take the scheme's color");
            let d = &mut dashboards[*current];
            if ui.checkbox(&mut d.free, "Free layout").on_hover_text("Place and size widgets anywhere (they may overlap); the grid layout is kept for when you switch back").changed() {
                out.push(DashAction::Changed);
            }
            if d.free {
                ui.label("Snap");
                if ui.add(egui::DragValue::new(&mut d.snap).range(0.0..=1.0).speed(0.05).suffix(" cell")).on_hover_text("0 = no snapping").changed() {
                    out.push(DashAction::Changed);
                }
            }
            ui.separator();
            selection_tools(ui, dui, dashboards, *current, next_id, out);
        }
        ui.separator();
        if ui.button("Export").on_hover_text("Copy this dashboard as JSON to the clipboard").clicked() {
            let mut d = dashboards[*current].clone();
            without_secrets(&mut d.widgets);
            if let Ok(json) = serde_json::to_string_pretty(&d) {
                ui.ctx().copy_text(json);
                out.push(DashAction::Info("Dashboard copied to the clipboard as JSON".into()));
            }
        }
        if ui.button("Import\u{2026}").on_hover_text("Paste a dashboard exported as JSON").clicked() {
            dui.import_open = true;
            dui.import_error.clear();
        }
        if ui.button("Snapshots\u{2026}").on_hover_text("Save or restore all dashboards").clicked() {
            dui.snap_open = true;
            dui.snap_list = manage::list_snapshots();
        }
        ui.separator();
        if ui.button("Share via MQTT\u{2026}").on_hover_text("Publish this dashboard to a topic so other terminals can load it").clicked() {
            dui.share_request = true;
        }
        if ui.button("Load from MQTT\u{2026}").on_hover_text("Load a dashboard another terminal published").clicked() {
            dui.load_request = true;
        }
        let d = &dashboards[*current];
        if d.follow && !d.source_topic.is_empty() {
            ui.label(RichText::new(format!("\u{21bb} follows {}", d.source_topic)).weak().size(11.0))
                .on_hover_text("Updated automatically when a new version is published on this topic");
        }
    });

    if dui.confirm_delete {
        let name = dashboards[*current].name.clone();
        let modal = egui::Modal::new(Id::new("confirm-delete-dash")).show(ui.ctx(), |ui| {
            ui.set_width(320.0);
            ui.heading("Delete dashboard?");
            ui.label(format!("\u{201c}{name}\u{201d} and all its widgets will be removed."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    if dashboards.len() > 1 {
                        let _ = manage::save_snapshot(dashboards, &format!("Before deleting \u{201c}{name}\u{201d}"), true);
                        dashboards.remove(*current);
                        *current = current.saturating_sub(1);
                        out.push(DashAction::SubsChanged);
                        out.push(DashAction::Changed);
                    }
                    dui.confirm_delete = false;
                }
                if ui.button("Cancel").clicked() {
                    dui.confirm_delete = false;
                }
            });
        });
        if modal.should_close() {
            dui.confirm_delete = false;
        }
    }

    if dui.import_open {
        let mut open = true;
        crate::popwin::Win::new("import-dashboard", "Import dashboard")
            .size(520.0, 440.0)
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.label("Paste the JSON of an exported dashboard:");
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut dui.import_text)
                            .code_editor()
                            .desired_rows(12)
                            .desired_width(f32::INFINITY),
                    );
                });
                if !dui.import_error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &dui.import_error);
                }
                if ui.button("Import as new dashboard").clicked() {
                    match serde_json::from_str::<Dashboard>(&dui.import_text) {
                        Ok(mut d) => {
                            for w in &mut d.widgets {
                                w.id = *next_id;
                                *next_id += 1;
                            }
                            dashboards.push(d);
                            *current = dashboards.len() - 1;
                            out.push(DashAction::SubsChanged);
                            out.push(DashAction::Changed);
                            for w in &dashboards[*current].widgets {
                                out.push(DashAction::Seed(w.id));
                            }
                            dui.import_open = false;
                            dui.import_text.clear();
                        }
                        Err(e) => dui.import_error = format!("Not a dashboard: {e}"),
                    }
                }
            });
        if !open {
            dui.import_open = false;
        }
    }
}

const GAP: f32 = 8.0;

/// Widgets of pop-up dashboards get ids from here on (never saved).
pub const POPUP_BASE: u64 = 1 << 40;

/// Row count and column count of a dashboard, for sizing a pop-up.
pub fn extent(d: &Dashboard) -> (f32, f32) {
    let rows = if d.free {
        d.widgets.iter().map(|w| w.fy + w.fh).fold(1.0, f32::max)
    } else {
        d.widgets.iter().map(|w| (w.row + w.h) as f32).fold(1.0, f32::max)
    };
    (d.columns.max(1) as f32, rows * (d.row_height.max(40.0) + GAP))
}

#[allow(clippy::too_many_arguments)]
/// A dashboard for a pop-up: `{name}` replaced by the parameters in every
/// text of every widget, and run-time ids from `base_id` on.
pub fn instantiate(template: &Dashboard, params: &[(String, String)], base_id: u64) -> Dashboard {
    let mut json = serde_json::to_string(template).unwrap_or_default();
    for (k, v) in params {
        // Inside JSON strings: escape the value the way JSON does.
        let esc = serde_json::to_string(v).unwrap_or_default();
        let esc = &esc[1..esc.len().saturating_sub(1).max(1)];
        json = json.replace(&format!("{{{}}}", k.trim()), esc);
    }
    let mut d: Dashboard = serde_json::from_str(&json).unwrap_or_else(|_| template.clone());
    for (i, w) in d.widgets.iter_mut().enumerate() {
        w.id = base_id + i as u64;
        w.persist = false;
        w.month_base = None;
    }
    d
}

/// A pop-up dashboard: the grid, not editable.
pub fn show_popup(ui: &mut egui::Ui, dash: &mut Dashboard, states: &mut HashMap<u64, WState>, out: &mut Vec<DashAction>) {
    let mut dui = DashUi::default();
    let mut next_id = 0;
    grid(ui, &mut dui, dash, usize::MAX, states, &mut next_id, out);
}

fn copy_selection(ctx: &egui::Context, dui: &mut DashUi, dash: &Dashboard, out: &mut Vec<DashAction>) {
    let ws: Vec<WidgetCfg> = dash.widgets.iter().filter(|w| dui.selected.contains(&w.id)).cloned().collect();
    if ws.is_empty() {
        return;
    }
    ctx.copy_text(manage::widgets_json(&ws));
    out.push(DashAction::Info(format!("{} widget(s) copied; paste them with Paste or Ctrl+V, here or in another dashboard", ws.len())));
    dui.clip = ws;
}

fn paste_widgets(dui: &mut DashUi, dash: &mut Dashboard, ws: &[WidgetCfg], next_id: &mut u64, out: &mut Vec<DashAction>) {
    let ids = manage::paste_into(dash, ws, next_id);
    dui.selected = ids.iter().copied().collect();
    for id in &ids {
        out.push(DashAction::Seed(*id));
    }
    out.push(DashAction::SubsChanged);
    out.push(DashAction::Changed);
    out.push(DashAction::Info(format!("{} widget(s) pasted", ids.len())));
}

/// Edit-mode toolbar part: paste, and what can be done with the selection.
fn selection_tools(ui: &mut egui::Ui, dui: &mut DashUi, dashboards: &mut [Dashboard], current: usize, next_id: &mut u64, out: &mut Vec<DashAction>) {
    if ui.add_enabled(!dui.clip.is_empty(), egui::Button::new("Paste")).on_hover_text("Paste copied widgets (Ctrl+V also takes widgets from the clipboard)").clicked() {
        let ws = dui.clip.clone();
        paste_widgets(dui, &mut dashboards[current], &ws, next_id, out);
    }
    dui.selected.retain(|id| dashboards[current].widgets.iter().any(|w| w.id == *id));
    let n = dui.selected.len();
    if n == 0 {
        ui.label(RichText::new("click widgets to select them").weak().size(11.0));
        return;
    }
    ui.label(RichText::new(format!("{n} selected")).strong());
    if ui.button("Copy").on_hover_text("Ctrl+C").clicked() {
        copy_selection(ui.ctx(), dui, &dashboards[current], out);
    }
    let remove = |dui: &mut DashUi, dash: &mut Dashboard, out: &mut Vec<DashAction>| {
        dash.widgets.retain(|w| !dui.selected.contains(&w.id));
        for id in dui.selected.drain() {
            chart::clear(id, None);
        }
        out.push(DashAction::SubsChanged);
        out.push(DashAction::Changed);
    };
    if ui.button("Cut").clicked() {
        copy_selection(ui.ctx(), dui, &dashboards[current], out);
        remove(dui, &mut dashboards[current], out);
        return;
    }
    if ui.button("Delete").clicked() {
        remove(dui, &mut dashboards[current], out);
        return;
    }
    let grouped = dashboards[current].widgets.iter().filter(|w| dui.selected.contains(&w.id)).any(|w| !w.group.is_empty());
    if n > 1 && ui.button("Group").on_hover_text("Grouped widgets are selected and moved together; scripts reach them as widgets.<group>").clicked() {
        let g = manage::group(&mut dashboards[current], &dui.selected);
        out.push(DashAction::Changed);
        out.push(DashAction::Info(format!("Grouped as \u{201c}{g}\u{201d}")));
    }
    if grouped && ui.button("Ungroup").clicked() {
        for w in dashboards[current].widgets.iter_mut().filter(|w| dui.selected.contains(&w.id)) {
            w.group.clear();
        }
        out.push(DashAction::Changed);
    }
    if dashboards.len() > 1 {
        ui.menu_button("Move to \u{23f5}", |ui| {
            for i in (0..dashboards.len()).filter(|i| *i != current) {
                if ui.button(&dashboards[i].name).clicked() {
                    let ws: Vec<WidgetCfg> = dashboards[current].widgets.iter().filter(|w| dui.selected.contains(&w.id)).cloned().collect();
                    let mut ids_next = *next_id;
                    let new_ids = manage::paste_into(&mut dashboards[i], &ws, &mut ids_next);
                    // A move keeps the widgets' ids (and with them their history).
                    let new: Vec<(u64, u64)> = new_ids.into_iter().zip(ws.iter().map(|w| w.id)).collect();
                    for w in dashboards[i].widgets.iter_mut() {
                        if let Some((_, old)) = new.iter().find(|(n, _)| *n == w.id) {
                            w.id = *old;
                        }
                    }
                    dashboards[current].widgets.retain(|w| !dui.selected.contains(&w.id));
                    dui.selected.clear();
                    out.push(DashAction::Changed);
                    out.push(DashAction::Info(format!("Moved to \u{201c}{}\u{201d}", dashboards[i].name)));
                    ui.close();
                }
            }
        });
    }
    if dashboards[current].free {
        if ui.button("To front").on_hover_text("Draw the selection above the others").clicked() {
            let ws = &mut dashboards[current].widgets;
            let (mut sel, rest): (Vec<WidgetCfg>, Vec<WidgetCfg>) = ws.drain(..).partition(|w| dui.selected.contains(&w.id));
            *ws = rest;
            ws.append(&mut sel);
            out.push(DashAction::Changed);
        }
        if ui.button("To back").clicked() {
            let ws = &mut dashboards[current].widgets;
            let (mut sel, rest): (Vec<WidgetCfg>, Vec<WidgetCfg>) = ws.drain(..).partition(|w| dui.selected.contains(&w.id));
            sel.extend(rest);
            *ws = sel;
            out.push(DashAction::Changed);
        }
    }
    if ui.button("Select none").clicked() {
        dui.selected.clear();
    }
}

fn grid(
    ui: &mut egui::Ui,
    dui: &mut DashUi,
    dash: &mut Dashboard,
    dash_index: usize,
    states: &mut HashMap<u64, WState>,
    next_id: &mut u64,
    out: &mut Vec<DashAction>,
) {
    let now = now();
    let cols = dash.columns.max(1);
    let rh = dash.row_height.max(40.0);
    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        let width = ui.available_width();
        let cell_w = ((width - GAP * (cols - 1) as f32) / cols as f32).max(40.0);
        if dash.free {
            // Widgets placed before the free layout start where the grid had them.
            for w in dash.widgets.iter_mut().filter(|w| w.fw <= 0.0 || w.fh <= 0.0) {
                (w.fx, w.fy, w.fw, w.fh) = (w.col as f32, w.row as f32, w.w as f32, w.h as f32);
            }
        }
        let mut rows = if dash.free {
            dash.widgets.iter().map(|w| (w.fy + w.fh).ceil() as u32).max().unwrap_or(1)
        } else {
            dash.widgets.iter().map(|w| w.row + w.h).max().unwrap_or(1)
        };
        if dui.edit_mode {
            rows += 2;
        }
        let total = vec2(width, (rows as f32 * (rh + GAP)).max(ui.available_height() - 4.0));
        let (area, bg_resp) = ui.allocate_exact_size(total, Sense::click());
        let origin = area.min;
        let dark = ui.visuals().dark_mode;
        let scheme = manage::scheme(&dash.scheme);
        let scheme_card = scheme.map(|s| manage::scheme_colors(s, dark).0);
        if let Some(sc) = scheme {
            let bg = manage::scheme_colors(sc, dark).1;
            ui.painter().rect_filled(area.expand(4.0), CornerRadius::same(6), bg);
        }
        let scheme_accent = scheme.map(|s| Color32::from_rgb(s.accent[0], s.accent[1], s.accent[2]));
        if dui.edit_mode && bg_resp.clicked() {
            dui.selected.clear();
        }
        let cell = move |col: u32, row: u32, w: u32, h: u32| {
            Rect::from_min_size(
                origin + vec2(col as f32 * (cell_w + GAP), row as f32 * (rh + GAP)),
                vec2(w as f32 * cell_w + (w - 1) as f32 * GAP, h as f32 * rh + (h - 1) as f32 * GAP),
            )
        };
        // Widgets that no longer fit after the column count was lowered.
        let fit = |w: &WidgetCfg| {
            let ww = w.w.clamp(1, cols);
            (w.col.min(cols - ww), w.row, ww, w.h.max(1))
        };
        let free = dash.free;
        // Free layout: cell units to screen.
        let free_rect = move |x: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_size(
                origin + vec2(x * (cell_w + GAP), y * (rh + GAP)),
                vec2((w * (cell_w + GAP) - GAP).max(20.0), (h * (rh + GAP) - GAP).max(20.0)),
            )
        };
        let place = move |w: &WidgetCfg| {
            if free {
                free_rect(w.fx, w.fy, w.fw, w.fh)
            } else {
                let (c, r, ww, hh) = fit(w);
                cell(c, r, ww, hh)
            }
        };

        if dui.edit_mode {
            let stroke = Stroke::new(1.0_f32, ui.visuals().weak_text_color().gamma_multiply(0.35));
            for r in 0..rows {
                for c in 0..cols {
                    ui.painter().rect_stroke(cell(c, r, 1, 1), CornerRadius::same(6), stroke, StrokeKind::Inside);
                }
            }
        }

        let mut edit_req = None;
        let mut dup_req = None;
        let mut del_req = None;
        let mut copy_req: Option<u64> = None;
        // Group outlines in edit mode.
        if dui.edit_mode {
            let mut groups: HashMap<&str, Rect> = HashMap::new();
            for w in dash.widgets.iter().filter(|w| !w.group.is_empty()) {
                let rect = place(w);
                groups.entry(w.group.as_str()).and_modify(|u| *u = u.union(rect)).or_insert(rect);
            }
            let col = ui.visuals().selection.stroke.color.gamma_multiply(0.7);
            for (name, r) in groups {
                let r = r.expand(GAP / 2.0 - 0.5);
                ui.painter().rect_stroke(r, CornerRadius::same(10), Stroke::new(1.5_f32, col), StrokeKind::Inside);
                ui.painter().text(r.left_bottom() + vec2(8.0, -1.0), Align2::LEFT_BOTTOM, format!("\u{25a3} {name}"), FontId::proportional(10.0), col);
            }
        }
        for w in &dash.widgets {
            let rect = place(w);
            let opacity = w.opacity.clamp(0.05, 1.0);
            let dragging_this = dui.drag.as_ref().is_some_and(|d| d.id == w.id);
            let st = states.entry(w.id).or_default();
            let hidden = st.b_visible == Some(false);
            if hidden && !dui.edit_mode {
                continue;
            }
            if !w.kind.frameless() || dui.edit_mode {
                let fill = scheme_card.map(|c| c.gamma_multiply(opacity)).or_else(|| {
                    (opacity < 1.0).then(|| {
                        crate::theme::card_fill(ui.visuals()).gamma_multiply(opacity)
                    })
                });
                card(ui, rect, dragging_this, fill);
            }
            let mut child = ui.new_child(
                UiBuilder::new()
                    .id_salt(("widget", w.id))
                    .max_rect(rect.shrink(8.0))
                    .layout(Layout::top_down(Align::Center)),
            );
            child.set_clip_rect(rect.shrink(2.0).intersect(ui.clip_rect()));
            if dui.edit_mode || st.b_disabled == Some(true) {
                child.disable();
            }
            if hidden {
                // Edit mode shows hidden widgets faintly.
                child.multiply_opacity(0.35);
            }
            if opacity < 1.0 {
                child.multiply_opacity(opacity.max(0.2));
            }
            let accent = if w.color == manage::DEFAULT_COLOR { scheme_accent } else { None };
            // Hovering a widget tells how fresh its data is. (Registered
            // before the body, so the widget's own controls stay on top.)
            if !dui.edit_mode && w.kind.subscribes() && !w.sub_topic.trim().is_empty() {
                let last = st.last_ts;
                let topic = w.sub_topic.trim().to_string();
                ui.interact(rect, Id::new(("wage", w.id)), Sense::hover()).on_hover_ui(|ui| {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                    ui.label(RichText::new(&topic).monospace().small());
                    ui.label(freshness(now, last));
                });
            }
            body(&mut child, w, st, out, now, accent);

            if dui.edit_mode {
                let resp = ui.interact(rect, Id::new(("wmove", w.id)), Sense::click_and_drag());
                if resp.hovered() {
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(crate::theme::CARD_RADIUS),
                        Stroke::new(2.0_f32, ui.visuals().selection.stroke.color),
                        StrokeKind::Inside,
                    );
                }
                let resp = resp.on_hover_cursor(egui::CursorIcon::Grab);
                if resp.drag_started() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        dui.drag = Some(DragOp { id: w.id, resize: false, grab: p - rect.min });
                    }
                }
                if resp.double_clicked() {
                    edit_req = Some(w.id);
                } else if resp.clicked() {
                    let add = ui.input(|i| i.modifiers.ctrl || i.modifiers.shift || i.modifiers.command);
                    let members = manage::group_of(dash, w.id);
                    if add {
                        if dui.selected.contains(&w.id) {
                            for m in &members {
                                dui.selected.remove(m);
                            }
                        } else {
                            dui.selected.extend(members);
                        }
                    } else {
                        dui.selected = members.into_iter().collect();
                    }
                }
                if dui.selected.contains(&w.id) {
                    let sel = ui.visuals().selection.stroke.color;
                    ui.painter().rect_stroke(rect.expand(1.0), CornerRadius::same(9), Stroke::new(3.0_f32, sel), StrokeKind::Outside);
                }
                // Small tool buttons in the top-right corner.
                let bs = 22.0;
                let mut x = rect.right() - 4.0 - bs;
                for (txt, tip, kind) in [("\u{1f5d1}", "Delete", 2), ("\u{1f5d0}", "Duplicate", 1), ("\u{1f4cb}", "Copy (to paste here, in another dashboard or another program)", 3), ("\u{270f}", "Edit", 0)] {
                    let r = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(bs, bs));
                    if ui.put(r, egui::Button::new(txt).small()).on_hover_text(tip).clicked() {
                        match kind {
                            0 => edit_req = Some(w.id),
                            1 => dup_req = Some(w.id),
                            3 => copy_req = Some(w.id),
                            _ => del_req = Some(w.id),
                        }
                    }
                    x -= bs + 3.0;
                }
                // Resize handle.
                let hr = Rect::from_min_size(rect.max - vec2(18.0, 18.0), vec2(18.0, 18.0));
                let h = ui
                    .interact(hr, Id::new(("wsize", w.id)), Sense::drag())
                    .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
                let col = if h.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
                for k in 0..3 {
                    let o = 4.0 + 4.0 * k as f32;
                    ui.painter().line_segment(
                        [pos2(hr.right() - 3.0, hr.bottom() - o), pos2(hr.right() - o, hr.bottom() - 3.0)],
                        Stroke::new(1.5_f32, col),
                    );
                }
                if h.drag_started() {
                    dui.drag = Some(DragOp { id: w.id, resize: true, grab: egui::Vec2::ZERO });
                }
            }
        }

        // Moving / resizing in progress (free layout).
        if let (true, Some(op)) = (free, &dui.drag) {
            let released = !ui.input(|i| i.pointer.primary_down());
            let pointer = ui.ctx().pointer_interact_pos();
            let snap = |v: f32| if dash.snap > 0.0 { (v / dash.snap).round() * dash.snap } else { v };
            if let (Some(p), Some(w)) = (pointer, dash.widgets.iter().find(|w| w.id == op.id)) {
                let cw = cell_w + GAP;
                let ch = rh + GAP;
                let id = w.id;
                let mut moves: Vec<(u64, (f32, f32, f32, f32))> = Vec::new();
                if op.resize {
                    let nw = snap((p.x - (origin.x + w.fx * cw) + GAP) / cw).clamp(0.5, (cols as f32 - w.fx).max(0.5));
                    let nh = snap((p.y - (origin.y + w.fy * ch) + GAP) / ch).clamp(0.3, 40.0);
                    moves.push((id, (w.fx, w.fy, nw, nh)));
                } else {
                    let tl = p - op.grab - origin;
                    let nx = snap(tl.x / cw).clamp(0.0, (cols as f32 - w.fw).max(0.0));
                    let ny = snap(tl.y / ch).max(0.0);
                    let (dx, dy) = (nx - w.fx, ny - w.fy);
                    for m in manage::group_of(dash, id) {
                        if let Some(o) = dash.widgets.iter().find(|o| o.id == m) {
                            moves.push((m, ((o.fx + dx).clamp(0.0, (cols as f32 - o.fw).max(0.0)), (o.fy + dy).max(0.0), o.fw, o.fh)));
                        }
                    }
                }
                let color = ui.visuals().selection.stroke.color;
                for (_, t) in &moves {
                    let ghost = free_rect(t.0, t.1, t.2, t.3);
                    ui.painter().rect_filled(ghost, CornerRadius::same(crate::theme::CARD_RADIUS), color.gamma_multiply(0.15));
                    ui.painter().rect_stroke(ghost, CornerRadius::same(crate::theme::CARD_RADIUS), Stroke::new(2.0_f32, color), StrokeKind::Inside);
                }
                if released {
                    for (m, t) in moves {
                        if let Some(o) = dash.widgets.iter_mut().find(|o| o.id == m) {
                            (o.fx, o.fy, o.fw, o.fh) = t;
                        }
                    }
                    out.push(DashAction::Changed);
                    dui.drag = None;
                }
            } else {
                dui.drag = None;
            }
        }
        // Moving / resizing in progress (grid).
        if let (false, Some(op)) = (free, &dui.drag) {
            let released = !ui.input(|i| i.pointer.primary_down());
            let pointer = ui.ctx().pointer_interact_pos();
            if let (Some(p), Some(w)) = (pointer, dash.widgets.iter().find(|w| w.id == op.id)) {
                let (c, r, ww, hh) = fit(w);
                let target = if op.resize {
                    let start = cell(c, r, 1, 1).min;
                    let nw = (((p.x - start.x + GAP) / (cell_w + GAP)).ceil() as i64).clamp(1, (cols - c) as i64) as u32;
                    let nh = (((p.y - start.y + GAP) / (rh + GAP)).ceil() as i64).clamp(1, 24) as u32;
                    (c, r, nw, nh)
                } else {
                    let tl = p - op.grab - origin;
                    let nc = ((tl.x / (cell_w + GAP)).round() as i64).clamp(0, (cols - ww) as i64) as u32;
                    let nr = ((tl.y / (rh + GAP)).round() as i64).max(0) as u32;
                    (nc, nr, ww, hh)
                };
                // A grouped widget moves its whole group by the same offset.
                let members: Vec<u64> = if op.resize { vec![w.id] } else { manage::group_of(dash, w.id) };
                let (dc, dr) = (target.0 as i64 - c as i64, target.1 as i64 - r as i64);
                let moved: Vec<(u64, (u32, u32, u32, u32))> = dash
                    .widgets
                    .iter()
                    .filter(|o| members.contains(&o.id))
                    .map(|o| {
                        if o.id == w.id {
                            (o.id, target)
                        } else {
                            let (oc, or, ow, oh) = fit(o);
                            (o.id, ((oc as i64 + dc).max(-1000) as u32, (or as i64 + dr).max(-1000) as u32, ow, oh))
                        }
                    })
                    .collect();
                let ok = moved.iter().all(|(id, t)| {
                    let inside = if *id == w.id {
                        true
                    } else {
                        let (oc, or, _, _) = fit(dash.widgets.iter().find(|o| o.id == *id).unwrap());
                        oc as i64 + dc >= 0 && or as i64 + dr >= 0 && (oc as i64 + dc) as u32 + t.2 <= cols
                    };
                    inside
                        && !dash.widgets.iter().any(|o| {
                            !members.contains(&o.id) && t.0 < o.col + o.w && o.col < t.0 + t.2 && t.1 < o.row + o.h && o.row < t.1 + t.3
                        })
                });
                let color = if ok { ui.visuals().selection.stroke.color } else { ui.visuals().error_fg_color };
                for (_, t) in &moved {
                    let ghost = cell(t.0, t.1, t.2, t.3);
                    ui.painter().rect_filled(ghost, CornerRadius::same(crate::theme::CARD_RADIUS), color.gamma_multiply(0.15));
                    ui.painter().rect_stroke(ghost, CornerRadius::same(crate::theme::CARD_RADIUS), Stroke::new(2.0_f32, color), StrokeKind::Inside);
                }
                if released {
                    if ok && target != (w.col, w.row, w.w, w.h) {
                        for (id, t) in moved {
                            if let Some(o) = dash.widgets.iter_mut().find(|o| o.id == id) {
                                (o.col, o.row, o.w, o.h) = t;
                            }
                        }
                        out.push(DashAction::Changed);
                    }
                    dui.drag = None;
                }
            } else {
                dui.drag = None;
            }
        }

        if let Some(id) = edit_req {
            if let Some(w) = dash.widgets.iter().find(|w| w.id == id) {
                dui.editor = Some(Editor { cfg: w.clone(), is_new: false, dash: dash_index, script_tab: ScriptTab::default() });
            }
        }
        if let Some(id) = dup_req {
            if let Some(w) = dash.widgets.iter().find(|w| w.id == id) {
                let mut copy = w.clone();
                copy.id = *next_id;
                *next_id += 1;
                (copy.col, copy.row) = dash.free_slot(copy.w, copy.h, copy.id);
                copy.fx = (copy.fx + 0.25).min((cols as f32 - copy.fw).max(0.0));
                copy.fy += 0.25;
                copy.group.clear();
                let new_id = copy.id;
                dash.widgets.push(copy);
                out.push(DashAction::Seed(new_id));
                out.push(DashAction::Changed);
            }
        }
        if let Some(id) = copy_req {
            dui.selected = [id].into_iter().collect();
            copy_selection(ui.ctx(), dui, dash, out);
        }
        if let Some(id) = del_req {
            dash.widgets.retain(|w| w.id != id);
            states.remove(&id);
            chart::clear(id, None);
            out.push(DashAction::SubsChanged);
            out.push(DashAction::Changed);
        }
    });
}

fn card(ui: &egui::Ui, rect: Rect, highlight: bool, scheme_fill: Option<Color32>) {
    let v = ui.visuals();
    let fill = scheme_fill.unwrap_or_else(|| crate::theme::card_fill(v));
    let radius = CornerRadius::same(crate::theme::CARD_RADIUS);
    if let Some(sh) = crate::theme::card_shadow(v).filter(|_| fill.a() == 255) {
        ui.painter().add(sh.as_shape(rect, radius));
    }
    ui.painter().rect_filled(rect, radius, fill);
    if highlight {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.5_f32, v.selection.stroke.color), StrokeKind::Inside);
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// "Last message 12 s ago (14:03:07)".
pub fn freshness(now: f64, last: f64) -> String {
    if last <= 0.0 {
        return "No message since the program started".to_string();
    }
    let ago = crate::util::ago(now - last);
    let when = if now - last < 86400.0 { fmt_hms(last) } else { crate::util::fmt_datetime(last) };
    format!("Last message {ago} ({when})")
}

/// Add space so content of height `h` ends up vertically centered.
fn center_v(ui: &mut egui::Ui, h: f32) {
    let space = (ui.available_height() - h) / 2.0;
    if space > 0.0 {
        ui.add_space(space);
    }
}

/// The inside of a widget card.
fn body(ui: &mut egui::Ui, cfg: &WidgetCfg, st: &mut WState, out: &mut Vec<DashAction>, now: f64, scheme_accent: Option<Color32>) {
    let accent = st.disp_color.or(scheme_accent).unwrap_or_else(|| cfg.accent());
    chart::ensure_loaded(cfg, st);
    if cfg.kind == Kind::Divider {
        display::divider(ui, cfg, accent);
        return;
    }
    if cfg.kind == Kind::Panel {
        let outer = ui.max_rect().expand(8.0);
        display::panel(ui, cfg, st, accent, outer);
        return;
    }
    let title = st.b_title.as_deref().unwrap_or(&cfg.title);
    if !title.is_empty() {
        ui.add(Label::new(RichText::new(title).font(crate::theme::semibold(12.5)).color(ui.visuals().weak_text_color())).truncate());
    }
    if let Some(err) = &st.script_error {
        ui.add(Label::new(RichText::new("\u{26a0} script error").size(11.0).color(ui.visuals().error_fg_color)))
            .on_hover_text(err);
    }
    // A fixed topic misses only by mistake; with wildcards, other messages may lack the field.
    if let Some(miss) = st.path_miss.as_ref().filter(|_| st.value.is_none() || !cfg.sub_topic.contains(['#', '+'])) {
        ui.add(Label::new(RichText::new("\u{26a0} JSON path not found").size(11.0).color(ui.visuals().warn_fg_color)))
            .on_hover_text(miss);
    }
    ui.visuals_mut().selection.bg_fill = accent;

    match cfg.kind {
        Kind::Clock => display::clock(ui, cfg, accent),
        Kind::Alarm => display::alarm(ui, cfg, st, accent),
        Kind::Status => display::status(ui, cfg, st, now),
        Kind::Badge => display::badge(ui, cfg, st, accent),
        Kind::Shape => display::shape(ui, cfg, st, accent),
        Kind::Image => display::image_view(ui, cfg, st),
        Kind::Video => video::show(ui, cfg, st, now),
        Kind::Qr => display::qr(ui, cfg, st),
        Kind::Table => display::table(ui, cfg, st),
        Kind::Timeline => display::timeline(ui, cfg, st, accent),
        Kind::Spinner => display::spinner(ui, cfg, st, accent),
        Kind::Ring => display::ring(ui, cfg, st, accent),
        Kind::Markdown => display::markdown(ui, cfg, st),
        Kind::Code => display::code(ui, cfg, st, out),
        Kind::Divider | Kind::Panel => {}
        Kind::Knob => inputs::knob(ui, cfg, st, out, accent),
        Kind::ArcSlider => inputs::arc_slider(ui, cfg, st, out, accent),
        Kind::Range => inputs::range(ui, cfg, st, out, accent),
        Kind::Stepper => inputs::stepper(ui, cfg, st, out, accent),
        Kind::Checkbox => inputs::checkbox(ui, cfg, st, out, accent),
        Kind::Joystick => inputs::joystick(ui, cfg, st, out, accent, now),
        Kind::Date => inputs::date(ui, cfg, st, out),
        Kind::Time => inputs::time(ui, cfg, st, out),

        Kind::Button if !cfg.icon.trim().is_empty() => inputs::icon_button(ui, cfg, st, out, accent),

        Kind::Button => {
            let caption = if cfg.label.is_empty() { "Press" } else { cfg.label.as_str() };
            let fill = if st.pressed { accent.gamma_multiply(0.6) } else { accent };
            let size = ui.available_size().max(vec2(40.0, 24.0));
            let btn = egui::Button::new(RichText::new(caption).size(18.0).color(Color32::WHITE))
                .fill(fill)
                .corner_radius(CornerRadius::same(8));
            let resp = ui.add_sized(size, btn);
            inputs::button_press(ui, &resp, cfg, st, out, now);
        }

        Kind::Switch => {
            let on = st.switch_on.unwrap_or(false);
            let text = match st.switch_on {
                Some(true) => cfg.present(&cfg.on_payload),
                Some(false) => cfg.present(&cfg.off_payload),
                None => "unknown".into(),
            };
            // Track over its label when the card is tall enough; in short cards
            // the label goes beside it, and the track shrinks if it must.
            let area_size = ui.available_size().max(vec2(40.0, 16.0));
            let (area, _) = ui.allocate_exact_size(area_size, Sense::hover());
            let font = FontId::proportional(15.0);
            let mut galley = ui.painter().layout_no_wrap(text, font.clone(), ui.visuals().text_color());
            let gap = 6.0;
            let stacked = area.height() >= 32.0 + gap + galley.size().y;
            let mut th = if stacked { 32.0 } else { area.height().clamp(16.0, 32.0) };
            if !stacked {
                // Beside the track: make room for the label, down to a small track.
                th = th.min(((area.width() - 8.0 - galley.size().x) / 2.0).max(18.0));
                if 2.0 * th + 8.0 + galley.size().x > area.width() && st.switch_on.is_none() {
                    galley = ui.painter().layout_no_wrap("?".into(), font, ui.visuals().text_color());
                }
            }
            let gs = galley.size();
            let size = vec2(th * 2.0, th);
            let (r, label_at) = if stacked {
                let top = area.center().y - (size.y + gap + gs.y) / 2.0;
                let r = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, top), size);
                (r, pos2(area.center().x - gs.x / 2.0, r.bottom() + gap))
            } else {
                let left = (area.center().x - (size.x + 8.0 + gs.x) / 2.0).max(area.left());
                let r = Rect::from_min_size(pos2(left, area.center().y - th / 2.0), size);
                (r, pos2(r.right() + 8.0, area.center().y - gs.y / 2.0))
            };
            let resp = ui
                .interact(r.expand(4.0), ui.id().with(("switch", cfg.id)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let t = ui.ctx().animate_bool(resp.id, on);
            let off_col = ui.visuals().widgets.inactive.bg_fill;
            let track = if st.switch_on.is_some() { lerp_color(off_col, accent, t) } else { off_col };
            let p = ui.painter_at(area);
            let round = CornerRadius::same((th / 2.0).round() as u8);
            p.rect_filled(r, round, track);
            if !ui.is_enabled() || st.switch_on.is_none() {
                p.rect_stroke(r, round, ui.visuals().widgets.inactive.fg_stroke, StrokeKind::Inside);
            }
            let cx = egui::lerp((r.left() + th / 2.0)..=(r.right() - th / 2.0), t);
            p.circle_filled(pos2(cx, r.center().y), th / 2.0 - 4.0, Color32::WHITE);
            p.galley(label_at, galley, ui.visuals().text_color());
            if resp.clicked() && ui.is_enabled() {
                let new = !on;
                st.switch_on = Some(new);
                send_raw(cfg, &cfg.switch_payload(new), out);
            }
        }

        Kind::Slider => {
            let (lo, hi) = cfg.range();
            if !st.slider_init {
                st.slider = lo;
                st.slider_init = true;
            }
            let text = cfg.present(&fmt_num(st.slider, cfg.decimals));
            ui.label(RichText::new(text).size(20.0).strong());
            let mut v = st.slider;
            ui.spacing_mut().slider_rail_height = 8.0;
            let resp = if cfg.vertical {
                ui.spacing_mut().slider_width = (ui.available_height() - 6.0).max(30.0);
                ui.add(make_slider(&mut v, lo, hi, cfg.step).vertical())
            } else {
                ui.spacing_mut().slider_width = (ui.available_width() - 12.0).max(30.0);
                center_v(ui, 24.0);
                ui.add(make_slider(&mut v, lo, hi, cfg.step))
            };
            st.slider = v;
            st.slider_active = resp.dragged();
            let send = if cfg.continuous {
                resp.changed()
            } else {
                resp.drag_stopped() || (resp.changed() && !resp.dragged())
            };
            if send {
                send_value(cfg, &fmt_num(v, cfg.decimals), out);
            }
        }

        Kind::Text => {
            let text = st
                .disp_text
                .clone()
                .or_else(|| st.value.as_deref().map(|v| cfg.present(v)))
                .unwrap_or_else(|| "\u{2014}".into());
            center_v(ui, cfg.font_size * 1.3 + 14.0);
            ui.add(Label::new(RichText::new(text).size(cfg.font_size.clamp(8.0, 200.0)).color(accent).strong()).wrap());
            if st.last_ts > 0.0 {
                ui.label(RichText::new(fmt_hms(st.last_ts)).size(11.0).weak());
            }
        }

        Kind::Gauge => {
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let val = st.value.as_deref().and_then(parse_number);
            draw_gauge(ui.painter(), ui.visuals(), r, cfg, val, accent);
        }

        Kind::Meter => {
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let val = st.value.as_deref().and_then(parse_number);
            let (lo, hi) = cfg.range();
            // Slightly past the ends = pegged needle, like a real meter.
            // No reading yet: rest at zero (the middle of a centre-zero scale).
            let rest = if lo < 0.0 && hi > 0.0 { (-lo / (hi - lo)) as f32 } else { 0.0 };
            let target = val.map(|v| ((v - lo) / (hi - lo)).clamp(-0.06, 1.06) as f32).unwrap_or(rest);
            let (needle, moving) = needle_step(&mut st.needle, target, now, animation_level());
            if moving {
                animate_frame(ui, r, 16, 50);
            }
            draw_meter(&ui.painter_at(r), ui.visuals(), r, cfg, val, needle);
        }

        Kind::Digital => {
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let val = st.value.as_deref().and_then(parse_number);
            draw_digital(&ui.painter_at(r), r, cfg, st, val, accent);
        }

        Kind::Energy => {
            let (mut r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            // A small bar-chart button, top right: use per day / month in a pop-up.
            let icon = Rect::from_min_size(pos2(r.right() - 22.0, r.top()), vec2(22.0, 18.0));
            let icon_resp = ui.interact(icon, Id::new(("energy-use", cfg.id)), Sense::click()).on_hover_text("Use per day and per month");
            if icon_resp.clicked() {
                st.energy_popup = !st.energy_popup;
            }
            if !cfg.energy_bars.is_empty() && r.height() > 140.0 {
                let bars_h = (r.height() * 0.36).clamp(56.0, 130.0);
                let bars = Rect::from_min_max(pos2(r.left(), r.bottom() - bars_h), r.max);
                r.max.y -= bars_h + 4.0;
                chart::energy_bars(ui, cfg, st, bars, accent);
            }
            let shown = st.odo.map(|o| odo_value(o, now));
            if st.odo.is_some_and(|(_, _, t0)| now - t0 < 1.0) {
                animate_frame(ui, r, 33, 100); // drums rolling: 30 (economy 10) frames a second
            }
            let power = st.power_reading(cfg, now);
            let rev_s = if cfg.show_disc && animation_level() < 2 {
                power.as_ref().map(|(p, u)| disc_speed(u, *p)).unwrap_or(0.0)
            } else {
                0.0
            };
            let dt = (now - st.disc_t).clamp(0.0, 0.25);
            st.disc_t = now;
            if rev_s > 0.0 {
                st.disc_angle = (st.disc_angle + (rev_s * dt * std::f64::consts::TAU) as f32) % std::f32::consts::TAU;
                animate_frame(ui, r, 50, 250); // disc: 20 (economy 4) frames a second
            }
            let (total, partial) = st.month_total(cfg, now);
            let month = cfg.show_month.then_some(total);
            let extras: Vec<String> = st.extras.iter().flatten().cloned().collect();
            let has_extras = !extra_fields(&cfg.extra_fields).is_empty();
            draw_energy(
                &ui.painter_at(r),
                r,
                cfg,
                EnergyView { value: shown, power, disc_angle: st.disc_angle, month, partial_since: partial, extras, has_extras },
            );
            chart::use_icon(ui, icon, icon_resp.hovered() || st.energy_popup);
            if st.energy_popup {
                chart::energy_popup(ui.ctx(), cfg, st, now);
            }
        }

        Kind::BarMeter => {
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let val = st.value.as_deref().and_then(parse_number);
            draw_bar_meter(&ui.painter_at(r), ui.visuals(), r, cfg, st, val, now);
            if cfg.peak_hold && now - st.peak_ts < 3.5 {
                animate_frame(ui, r, 500, 500);
            }
        }

        Kind::Light => {
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let val = st.value.as_deref().and_then(parse_number);
            draw_light(&ui.painter_at(r), ui.visuals(), r, cfg, val);
        }

        Kind::Thermometer => {
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let val = st.value.as_deref().and_then(parse_number);
            match (cfg.classic, cfg.horizontal) {
                (true, false) => draw_thermometer_classic(&ui.painter_at(r), r, cfg, val),
                (true, true) => draw_thermometer_classic_h(&ui.painter_at(r), r, cfg, val),
                (false, false) => draw_thermometer(&ui.painter_at(r), ui.visuals(), r, cfg, val, accent),
                (false, true) => draw_thermometer_h(&ui.painter_at(r), ui.visuals(), r, cfg, val, accent),
            }
        }

        Kind::Progress => {
            let (lo, hi) = cfg.range();
            let val = st.value.as_deref().and_then(parse_number);
            let frac = val.map(|v| ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32).unwrap_or(0.0);
            let text = val.map(|v| cfg.present(&fmt_num(v, cfg.decimals))).unwrap_or_else(|| "\u{2014}".into());
            center_v(ui, 26.0);
            ui.add(egui::ProgressBar::new(frac).text(RichText::new(text).color(Color32::WHITE)).fill(accent).desired_height(26.0));
        }

        Kind::Led => {
            let state = st.value.as_deref().and_then(|v| cfg.state_of(v));
            let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let radius = ((r.width().min(r.height() - 22.0)) / 2.0 * 0.7).max(6.0);
            let c = pos2(r.center().x, r.center().y - 10.0);
            let p = ui.painter();
            match state {
                Some(true) => {
                    p.circle_filled(c, radius * 1.45, accent.gamma_multiply(0.18));
                    p.circle_filled(c, radius * 1.2, accent.gamma_multiply(0.3));
                    p.circle_filled(c, radius, accent);
                    p.circle_filled(c - vec2(radius * 0.3, radius * 0.3), radius * 0.25, Color32::from_white_alpha(120));
                }
                Some(false) => {
                    p.circle_filled(c, radius, lerp_color(accent, Color32::from_gray(40), 0.8));
                }
                None => {
                    p.circle_stroke(c, radius, Stroke::new(2.0_f32, ui.visuals().weak_text_color()));
                }
            }
            let text = st
                .disp_text
                .clone()
                .or_else(|| st.value.as_deref().map(|v| cfg.present(v)))
                .unwrap_or_else(|| "\u{2014}".into());
            p.text(
                pos2(r.center().x, r.bottom() - 2.0),
                Align2::CENTER_BOTTOM,
                text,
                FontId::proportional(14.0),
                ui.visuals().text_color(),
            );
        }

        Kind::TextInput => {
            center_v(ui, 30.0);
            ui.horizontal(|ui| {
                let extra = if cfg.clear_button { 28.0 } else { 0.0 };
                let w = (ui.available_width() - 64.0 - extra).max(40.0);
                let mut te = TextEdit::singleline(&mut st.input).desired_width(w).hint_text("text to send").password(cfg.password);
                if cfg.max_len > 0 {
                    te = te.char_limit(cfg.max_len as usize);
                }
                let te = ui.add(te);
                if cfg.clear_button && ui.small_button("\u{d7}").on_hover_text("Clear").clicked() {
                    st.input.clear();
                }
                let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.button("Send").clicked() || enter {
                    send_value(cfg, &st.input, out);
                    if enter {
                        te.request_focus();
                    }
                }
            });
        }

        Kind::Combo => {
            let opts = parse_pairs(&cfg.options);
            let cur = st.value.as_deref().map(str::trim);
            let sel = opts.iter().position(|(_, p)| Some(p.as_str()) == cur);
            let text = match (sel, cur) {
                (Some(i), _) => opts[i].0.clone(),
                (None, Some(c)) => c.to_string(),
                _ => "\u{2014}".into(),
            };
            center_v(ui, 28.0);
            let mut picked = None;
            egui::ComboBox::from_id_salt(("combo", cfg.id))
                .width((ui.available_width() - 8.0).max(60.0))
                .selected_text(RichText::new(text).size(16.0))
                .show_ui(ui, |ui| {
                    for (i, (label, payload)) in opts.iter().enumerate() {
                        if ui.selectable_label(sel == Some(i), label).clicked() {
                            picked = Some(payload.clone());
                        }
                    }
                });
            if let Some(p) = picked {
                send_raw(cfg, &p, out);
                st.value = Some(p);
            }
        }

        Kind::Radio if cfg.radio_list => inputs::radio_list(ui, cfg, st, out),

        Kind::Radio => {
            let opts = parse_pairs(&cfg.options);
            let cur = st.value.as_deref().map(str::trim);
            let n = opts.len().max(1) as f32;
            let gap = 6.0;
            let bw = ((ui.available_width() - gap * (n - 1.0)) / n).max(48.0);
            let bh = ui.available_height().clamp(24.0, 44.0);
            center_v(ui, bh);
            let mut picked = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                for (label, payload) in &opts {
                    let selected = Some(payload.as_str()) == cur;
                    let mut text = RichText::new(label).size(15.0);
                    if selected {
                        text = text.color(Color32::WHITE);
                    }
                    let mut b = egui::Button::new(text).min_size(vec2(bw, bh)).corner_radius(CornerRadius::same(6));
                    if selected {
                        b = b.fill(accent);
                    }
                    if ui.add(b).clicked() {
                        picked = Some(payload.clone());
                    }
                }
            });
            if let Some(p) = picked {
                send_raw(cfg, &p, out);
                st.value = Some(p);
            }
        }

        Kind::Color => {
            let h = (ui.available_height() - 24.0).clamp(20.0, 64.0);
            let w = ui.available_width().clamp(40.0, 180.0);
            center_v(ui, h + 22.0);
            ui.spacing_mut().interact_size = vec2(w, h);
            let resp = egui::color_picker::color_edit_button_srgb(ui, &mut st.color);
            if resp.changed() {
                st.color_pending = true;
            }
            if st.color_pending {
                if now - st.color_last >= 0.25 {
                    send_value(cfg, &cfg.color_format.format(st.color), out);
                    st.color_last = now;
                    st.color_pending = false;
                } else {
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
            }
            ui.label(RichText::new(ColorFormat::Hex.format(st.color)).monospace().size(12.0));
        }

        Kind::Chart => chart::draw(ui, cfg, st, accent),

        Kind::Log => {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("log", cfg.id))
                    .auto_shrink([false; 2])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if st.log.is_empty() {
                            ui.label(RichText::new("no messages yet").weak());
                        }
                        for line in &st.log {
                            ui.add(Label::new(RichText::new(line).monospace().size(11.0)).truncate());
                        }
                    });
            });
        }
    }
}

fn make_slider(v: &mut f64, lo: f64, hi: f64, step: f64) -> egui::Slider<'_> {
    let s = egui::Slider::new(v, lo..=hi).show_value(false).trailing_fill(true);
    if step > 0.0 {
        s.step_by(step)
    } else {
        s
    }
}

/// Blue (cold) -> cyan -> green -> yellow -> red (hot), `t` in 0..=1.
fn heat_color(t: f32) -> Color32 {
    const STOPS: [(f32, [u8; 3]); 5] = [
        (0.0, [0x2f, 0x6f, 0xe0]),
        (0.3, [0x1f, 0xb5, 0xc9]),
        (0.5, [0x3c, 0xc0, 0x5a]),
        (0.75, [0xf2, 0xc0, 0x1e]),
        (1.0, [0xe0, 0x3b, 0x2f]),
    ];
    let t = t.clamp(0.0, 1.0);
    for w in STOPS.windows(2) {
        let ((t0, c0), (t1, c1)) = (w[0], w[1]);
        if t <= t1 {
            let f = (t - t0) / (t1 - t0);
            let c = |a: [u8; 3]| Color32::from_rgb(a[0], a[1], a[2]);
            return lerp_color(c(c0), c(c1), f);
        }
    }
    Color32::from_rgb(0xe0, 0x3b, 0x2f)
}

/// Value color: one fixed color, or cold-to-hot along the range.
fn value_color(cfg: &WidgetCfg, frac: f32, accent: Color32) -> Color32 {
    if cfg.gradient {
        heat_color(frac)
    } else {
        accent
    }
}

/// Text for a scale value, with as many decimals as the step needs.
fn tick_label(v: f64, step: f64) -> String {
    // Fewest decimals that show every step exactly: 2.5 -> 1, 0.25 -> 2.
    let decimals = (0..4)
        .find(|&d| {
            let x = step.abs() * 10f64.powi(d);
            (x - x.round()).abs() < 1e-6 * x.max(1.0)
        })
        .unwrap_or(3);
    let v = if v.abs() < step * 1e-6 { 0.0 } else { v }; // no "-0"
    let s = fmt_num(v, decimals);
    // 2.5 steps: "-5", "-2.5", "0" rather than "-5.0", "0.0".
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

fn draw_gauge(p: &Painter, vis: &egui::Visuals, rect: Rect, cfg: &WidgetCfg, val: Option<f64>, accent: Color32) {
    let (lo, hi) = cfg.range();
    let ticks = cfg.ticks.min(50);
    // Bounding box of a 240° arc of radius r with stroke t: width 2r + t,
    // height r + t/2 (above center) + r·sin(30°) + t/2 (below). With
    // t = 0.16r that is 2.16r × 1.66r, plus a line for the min/max labels
    // under the arc ends when there are no numbered ticks.
    let label_size = (rect.height() * 0.07).clamp(10.0, 13.0);
    let label_h = if ticks == 0 { label_size + 3.0 } else { 2.0 };
    let radius = ((rect.width() / 2.16).min((rect.height() - label_h) / 1.66) * 0.96).max(10.0);
    let thick = radius * 0.16;
    let total_h = 1.66 * radius + label_h;
    let top = rect.top() + ((rect.height() - total_h) / 2.0).max(0.0);
    let center = pos2(rect.center().x, top + thick / 2.0 + radius);
    let a0 = 150f32.to_radians();
    let sweep = 240f32.to_radians();
    let at = |a: f32, r: f32| center + vec2(a.cos(), a.sin()) * r;
    let frac = val.map(|v| ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32);

    if cfg.gradient {
        // Faint full color scale as the background, then the value part.
        let n = 60;
        let seg = sweep / n as f32;
        for i in 0..n {
            let t = (i as f32 + 0.5) / n as f32;
            let lit = frac.is_some_and(|f| t <= f);
            let c = heat_color(t);
            let c = if lit { c } else { c.gamma_multiply(0.22) };
            let a = a0 + seg * i as f32;
            // Overlap segments slightly so no seams show.
            let pts: Vec<Pos2> = (0..=4).map(|k| at(a + (seg * 1.08) * k as f32 / 4.0, radius)).collect();
            p.add(Shape::line(pts, Stroke::new(thick, c)));
        }
    } else {
        let arc = |from: f32, to: f32| -> Vec<Pos2> {
            let n = 64;
            (0..=n).map(|i| at(from + (to - from) * i as f32 / n as f32, radius)).collect()
        };
        p.add(Shape::line(arc(a0, a0 + sweep), Stroke::new(thick, vis.widgets.inactive.bg_fill)));
        if let Some(f) = frac.filter(|f| *f > 0.0) {
            p.add(Shape::line(arc(a0, a0 + sweep * f), Stroke::new(thick, accent)));
        }
    }

    let weak = vis.weak_text_color();
    let pointer_color = frac.map(|f| if cfg.gradient { heat_color(f) } else { accent });
    if ticks > 0 {
        // Marks just inside the arc, numbers inside the marks.
        let r_out = radius - thick / 2.0 - 1.0;
        let major_len = (thick * 0.7).max(4.0);
        let minor_len = major_len * 0.5;
        let minor = cfg.minor_ticks.min(10);
        let total = ticks * (minor + 1);
        for i in 0..=total {
            let a = a0 + sweep * i as f32 / total as f32;
            let major = i % (minor + 1) == 0;
            let (len, w) = if major { (major_len, 1.6_f32) } else { (minor_len, 1.0_f32) };
            p.line_segment([at(a, r_out), at(a, r_out - len)], Stroke::new(w, weak));
        }
        let font = (radius * 0.13).clamp(8.0, 13.0);
        if radius >= 40.0 {
            let step = (hi - lo) / ticks as f64;
            let r_lab = r_out - major_len - font * 0.9;
            for i in 0..=ticks {
                let a = a0 + sweep * i as f32 / ticks as f32;
                let v = lo + step * i as f64;
                p.text(at(a, r_lab), Align2::CENTER_CENTER, tick_label(v, step), FontId::proportional(font), weak);
            }
        }
    } else {
        let small = FontId::proportional(label_size);
        let end = |a: f32| at(a, radius) + vec2(0.0, thick / 2.0 + 2.0);
        p.text(end(a0), Align2::CENTER_TOP, fmt_num(lo, -1), small.clone(), weak);
        p.text(end(a0 + sweep), Align2::CENTER_TOP, fmt_num(hi, -1), small, weak);
    }

    // Pointer: a wedge from inside the scale to the arc, and a marker on it.
    if let (true, Some(f), Some(col)) = (cfg.pointer, frac, pointer_color) {
        let a = a0 + sweep * f;
        let dir = vec2(a.cos(), a.sin());
        let side = vec2(-dir.y, dir.x);
        let tip = center + dir * (radius - thick / 2.0 - 1.0);
        let base = center + dir * (radius * 0.6);
        let half_w = (radius * 0.055).max(2.5);
        p.add(Shape::convex_polygon(
            vec![tip, base + side * half_w, base - side * half_w],
            col,
            Stroke::new(1.0_f32, vis.extreme_bg_color),
        ));
        let m = at(a, radius);
        p.circle_filled(m, thick * 0.62, vis.extreme_bg_color);
        p.circle_filled(m, thick * 0.44, col);
        p.circle_stroke(m, thick * 0.62, Stroke::new(1.5_f32, Color32::WHITE.gamma_multiply(0.85)));
    }

    let text = val.map(|v| cfg.present(&fmt_num(v, cfg.decimals))).unwrap_or_else(|| "\u{2014}".into());
    let size = if ticks > 0 { radius * 0.24 } else { radius * 0.3 };
    let color = match frac {
        Some(f) if cfg.gradient => value_color(cfg, f, accent),
        _ => vis.strong_text_color(),
    };
    p.text(center + vec2(0.0, radius * 0.12), Align2::CENTER_CENTER, text, FontId::proportional(size.max(10.0)), color);
}

// ---- electrical measuring widgets --------------------------------------

pub fn named_color(name: &str) -> Option<Color32> {
    let c = |r, g, b| Some(Color32::from_rgb(r, g, b));
    match name.trim().to_ascii_lowercase().as_str() {
        "red" => c(0xe0, 0x3b, 0x2f),
        "orange" => c(0xf0, 0x8a, 0x24),
        "yellow" => c(0xf2, 0xc0, 0x1e),
        "green" => c(0x3c, 0xc0, 0x5a),
        "blue" => c(0x2f, 0x6f, 0xe0),
        "cyan" => c(0x1f, 0xb5, 0xc9),
        "gray" | "grey" => c(0x88, 0x88, 0x88),
        other => parse_color(other).map(|[r, g, b]| Color32::from_rgb(r, g, b)),
    }
}

/// Zones written as lines `from..to=color`; `..x` and `x..` are open-ended.
fn parse_zones(text: &str) -> Vec<(f64, f64, Color32)> {
    text.lines()
        .filter_map(|line| {
            let (range, color) = line.split_once('=')?;
            let (a, b) = range.split_once("..")?;
            let a = if a.trim().is_empty() { f64::NEG_INFINITY } else { a.trim().parse().ok()? };
            let b = if b.trim().is_empty() { f64::INFINITY } else { b.trim().parse().ok()? };
            Some((a.min(b), a.max(b), named_color(color)?))
        })
        .collect()
}

fn zone_at(zones: &[(f64, f64, Color32)], v: f64) -> Option<Color32> {
    zones.iter().find(|(a, b, _)| v >= *a && v <= *b).map(|z| z.2)
}

/// Value and unit text, e.g. ("12.3", "mA").
fn measure_text(cfg: &WidgetCfg, v: f64) -> (String, String) {
    let (x, prefix) = if cfg.si_prefix && v != 0.0 {
        const PREFIXES: [(f64, &str); 7] =
            [(1e9, "G"), (1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "\u{b5}"), (1e-9, "n")];
        let a = v.abs();
        let (f, p) = PREFIXES.iter().copied().find(|(f, _)| a >= *f).unwrap_or((1e-9, "n"));
        (v / f, p)
    } else {
        (v, "")
    };
    let num = if cfg.decimals >= 0 {
        fmt_num(x, cfg.decimals)
    } else {
        // About 4 significant digits.
        let a = x.abs();
        fmt_num(x, if a >= 1000.0 { 0 } else if a >= 100.0 { 1 } else if a >= 10.0 { 2 } else { 3 })
    };
    (num, format!("{prefix}{}", cfg.unit.trim()))
}

fn measure_string(cfg: &WidgetCfg, v: f64) -> String {
    let (n, u) = measure_text(cfg, v);
    if u.is_empty() {
        n
    } else {
        format!("{n} {u}")
    }
}

/// Meter scale marks (value, numbered?) and the numbered step.
/// Whole-number scales put numbered ticks on round integers (1, 2, 5, 10, …
/// apart, about `ticks` of them); otherwise the range is split evenly.
fn meter_marks(int_scale: bool, lo: f64, hi: f64, ticks: u32, minor: u32) -> (Vec<(f64, bool)>, f64) {
    let span = hi - lo;
    if int_scale && span >= 2.0 {
        let mut step = chart::nice_step(span, ticks as f64).max(1.0);
        if step.fract() != 0.0 {
            step = step.floor(); // 2.5 -> 2
        }
        let ms = step / (minor + 1) as f64;
        let first = (lo / ms - 1e-9).ceil() as i64;
        let last = (hi / ms + 1e-9).floor() as i64;
        let marks = (first..=last).map(|k| (k as f64 * ms, k.rem_euclid((minor + 1) as i64) == 0)).collect();
        return (marks, step);
    }
    let step = span / ticks as f64;
    let total = ticks * (minor + 1);
    let marks = (0..=total).map(|i| (lo + span * i as f64 / total as f64, i % (minor + 1) == 0)).collect();
    (marks, step)
}

/// The stops a needle can't swing past (fractions of the scale).
const NEEDLE_STOPS: (f32, f32) = (-0.035, 1.035);

/// Move a meter's needle towards `target` like a real moving-coil movement:
/// a damped spring, which overshoots a little and settles (economy: no
/// overshoot; animations off: straight there). It bounces off the stops.
/// Returns the position and whether it is still moving.
fn needle_step(state: &mut Option<(f32, f32, f64)>, target: f32, now: f64, level: u8) -> (f32, bool) {
    let target = target.clamp(NEEDLE_STOPS.0, NEEDLE_STOPS.1);
    let (mut pos, mut vel, t0) = state.unwrap_or((target, 0.0, now));
    if level >= 2 {
        *state = Some((target, 0.0, now));
        return (target, false);
    }
    // Natural frequency about 1.3 Hz; damping a bit under critical.
    let (omega, zeta) = if level == 1 { (9.0_f32, 1.0_f32) } else { (8.0, 0.55) };
    let mut left = (now - t0).clamp(0.0, 0.5) as f32;
    while left > 0.0 {
        let dt = left.min(0.004);
        left -= dt;
        let acc = omega * omega * (target - pos) - 2.0 * zeta * omega * vel;
        vel += acc * dt;
        pos += vel * dt;
        if pos < NEEDLE_STOPS.0 || pos > NEEDLE_STOPS.1 {
            pos = pos.clamp(NEEDLE_STOPS.0, NEEDLE_STOPS.1);
            vel = -vel * 0.25;
        }
    }
    let moving = (target - pos).abs() > 0.0005 || vel.abs() > 0.002;
    if !moving {
        pos = target;
        vel = 0.0;
    }
    *state = Some((pos, vel, now));
    (pos, moving)
}

/// A slotted screw head.
fn screw(p: &Painter, c: Pos2, r: f32, angle: f32) {
    p.circle_filled(c + vec2(0.4, 0.6), r, Color32::from_black_alpha(60));
    p.circle_filled(c, r, Color32::from_rgb(0x9a, 0x96, 0x8c));
    p.circle_filled(c - vec2(r * 0.25, r * 0.25), r * 0.55, Color32::from_rgb(0xc4, 0xc0, 0xb6));
    p.circle_stroke(c, r, Stroke::new(0.8_f32, Color32::from_rgb(0x5c, 0x58, 0x50)));
    let d = vec2(angle.cos(), angle.sin()) * r * 0.85;
    p.line_segment([c - d, c + d], Stroke::new((r * 0.3).max(1.0), Color32::from_rgb(0x3a, 0x38, 0x34)));
}

/// Where the dial of a panel meter goes inside its face.
struct Dial {
    pivot: Pos2,
    radius: f32,
    font: f32,
    major_len: f32,
    /// The pivot is below the face (wide or short faces): only the top of the
    /// swing shows, as on edgewise panel meters.
    hidden: bool,
}

const METER_HALF: f32 = 50.0 * std::f32::consts::PI / 180.0; // the scale spans 100°

impl Dial {
    fn font(h: f32) -> f32 {
        (h * 0.08).clamp(8.0, 13.0)
    }
    /// Low faces leave the numbers out: ticks only.
    fn labels(h: f32) -> bool {
        h >= 40.0
    }
    /// Room above the scale line for the ticks and their numbers.
    fn top_pad(h: f32, font: f32, major_len: f32) -> f32 {
        if Self::labels(h) { major_len + font * 1.7 } else { major_len + 3.0 }
    }
    /// Radius with the pivot inside the face, and with it hidden below.
    fn radii(h: f32, font: f32, major_len: f32) -> (f32, f32) {
        let top = Self::top_pad(h, font, major_len);
        let below = if Self::labels(h) { font * 1.6 } else { h * 0.3 };
        (h * 0.93 - top, (h - top - below) / (1.0 - METER_HALF.cos()))
    }
    fn major_len(h: f32) -> f32 {
        (h * 0.07).max(if Self::labels(h) { 4.0 } else { 3.0 })
    }
    /// Face width a dial as large as this height allows needs.
    fn width_for(h: f32, label_w: f32) -> f32 {
        let (font, major_len) = (Self::font(h), Self::major_len(h));
        let (vis, hid) = Self::radii(h, font, major_len);
        let (font, label_w) = if Self::labels(h) { (font, label_w) } else { (0.0, 0.0) };
        2.0 * ((vis.max(hid) + major_len + font * 0.75) * METER_HALF.sin() + label_w / 2.0 + 4.0)
    }
    fn new(face: Rect, label_w: f32) -> Self {
        let h = face.height();
        let (font, major_len) = (Self::font(h), Self::major_len(h));
        let (r_vis, r_hid) = Self::radii(h, font, major_len);
        let (lf, label_w) = if Self::labels(h) { (font, label_w) } else { (0.0, 0.0) };
        let r_w = (face.width() / 2.0 - label_w / 2.0 - 4.0) / METER_HALF.sin() - major_len - lf * 0.75;
        // Room for a clearly larger dial than the pivot-inside one: hide the pivot.
        let hidden = r_w.min(r_hid) > r_vis * 1.15;
        let (radius, pivot_y) = if hidden {
            let r = r_w.min(r_hid);
            (r, face.top() + Self::top_pad(h, font, major_len) + r)
        } else {
            (r_vis.min(r_w).max(8.0), face.bottom() - h * 0.07)
        };
        Dial { pivot: pos2(face.center().x, pivot_y), radius, font, major_len, hidden }
    }
}

/// Classic moving-coil panel meter. `needle` is 0..1 along the scale.
fn draw_meter(p: &Painter, vis: &egui::Visuals, rect: Rect, cfg: &WidgetCfg, val: Option<f64>, needle: f32) {
    let (lo, hi) = cfg.range();
    let zones = parse_zones(&cfg.zones);
    let paper = Color32::from_rgb(0xf3, 0xee, 0xdf);
    let ink = Color32::from_rgb(0x26, 0x26, 0x26);
    let ticks = cfg.ticks.clamp(1, 20);
    let minor = cfg.minor_ticks.min(10);
    let (marks, step) = meter_marks(cfg.int_scale, lo, hi, ticks, minor);
    let label_w_at = |font: f32| {
        [lo, hi]
            .iter()
            .map(|&v| p.layout_no_wrap(tick_label(v, step), FontId::proportional(font), ink).size().x)
            .fold(0.0f32, f32::max)
    };
    let (text, color) = match val {
        Some(v) => (measure_string(cfg, v), zone_at(&zones, v).unwrap_or(vis.strong_text_color())),
        None => ("\u{2014}".into(), vis.weak_text_color()),
    };

    // Layouts: value under the dial (roomy cards), beside it (wide, low
    // cards) or in the face's corner (small cards).
    enum Value {
        Under,
        Beside(Rect),
        Corner,
    }
    let full = rect.shrink(3.0);
    let (face, value) = if rect.width() > rect.height() * 2.4 && full.height() >= 20.0 {
        let need = Dial::width_for(full.height(), label_w_at(Dial::font(full.height())));
        let face_w = need.min(full.width() * 0.62).max(full.height() * 1.6);
        let face = Rect::from_min_size(full.min, vec2(face_w, full.height()));
        (face, Value::Beside(Rect::from_min_max(pos2(face.right() + 6.0, rect.top()), rect.max)))
    } else if rect.height() >= 96.0 {
        (Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 22.0)).shrink(3.0), Value::Under)
    } else {
        (full, Value::Corner)
    };
    if face.height() < 20.0 || face.width() < 40.0 {
        p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional((rect.height() * 0.5).clamp(10.0, 16.0)), color);
        return;
    }
    // The case: a dark moulded bezel round a window onto the scale plate.
    let bezel_w = (face.height().min(face.width()) * 0.05).clamp(2.0, 7.0);
    let case = face;
    let face = case.shrink(bezel_w);
    p.rect_filled(case, CornerRadius::same(7), Color32::from_rgb(0x1c, 0x1d, 0x20));
    vgrad(&p.with_clip_rect(case.shrink(1.0)), Rect::from_min_max(case.min, pos2(case.right(), case.top() + bezel_w)), Color32::from_rgb(0x3a, 0x3c, 0x41), Color32::from_rgb(0x1c, 0x1d, 0x20));
    p.rect_stroke(case, CornerRadius::same(7), Stroke::new(1.0_f32, Color32::from_rgb(0x55, 0x57, 0x5c)), StrokeKind::Inside);
    p.rect_filled(face, CornerRadius::same(3), paper);
    // The bezel's shadow on the plate, deepest at the top.
    {
        let sp = p.with_clip_rect(face.intersect(p.clip_rect()));
        let sh = (face.height() * 0.09).clamp(3.0, 12.0);
        vgrad(&sp, Rect::from_min_max(face.min, pos2(face.right(), face.top() + sh)), Color32::from_black_alpha(70), Color32::TRANSPARENT);
        let sw = sh * 0.5;
        let mut m = egui::Mesh::default();
        for (x0, x1) in [(face.left(), face.left() + sw), (face.right(), face.right() - sw)] {
            let i = m.vertices.len() as u32;
            m.colored_vertex(pos2(x0, face.top()), Color32::from_black_alpha(45));
            m.colored_vertex(pos2(x1, face.top()), Color32::TRANSPARENT);
            m.colored_vertex(pos2(x1, face.bottom()), Color32::TRANSPARENT);
            m.colored_vertex(pos2(x0, face.bottom()), Color32::from_black_alpha(45));
            m.add_triangle(i, i + 1, i + 2);
            m.add_triangle(i, i + 2, i + 3);
        }
        sp.add(Shape::mesh(m));
    }

    let d = Dial::new(face, label_w_at(Dial::font(face.height())));
    let (pivot, radius, font, major_len) = (d.pivot, d.radius, d.font, d.major_len);
    // A hidden pivot must not draw outside the face.
    let card = p;
    let p = &p.with_clip_rect(face.intersect(p.clip_rect()));
    let labels = Dial::labels(face.height());
    let ang = |f: f32| -std::f32::consts::FRAC_PI_2 - METER_HALF + 2.0 * METER_HALF * f;
    let at = |f: f32, r: f32| pivot + vec2(ang(f).cos(), ang(f).sin()) * r;
    let arc = |f0: f32, f1: f32, r: f32| -> Vec<Pos2> {
        (0..=40).map(|i| at(f0 + (f1 - f0) * i as f32 / 40.0, r)).collect()
    };

    // Mirror strip under the scale (it stops parallax errors on real
    // meters): silver, with a lighter streak.
    let band_w = (radius * 0.07).clamp(3.0, 9.0);
    if radius > 45.0 && !d.hidden || radius > 70.0 {
        let mw = (radius * 0.045).clamp(2.5, 6.0);
        let mr = radius - band_w - 2.0 - mw / 2.0;
        p.add(Shape::line(arc(0.0, 1.0, mr), Stroke::new(mw, Color32::from_rgb(0xb4, 0xb8, 0xbc))));
        p.add(Shape::line(arc(0.0, 1.0, mr + mw * 0.2), Stroke::new(mw * 0.3, Color32::from_rgb(0xe6, 0xe9, 0xec))));
        p.add(Shape::line(arc(0.0, 1.0, mr - mw / 2.0), Stroke::new(0.6_f32, ink.gamma_multiply(0.5))));
    }
    // Colored zone bands just inside the scale line.
    for (a, b, c) in &zones {
        let fa = ((a.max(lo) - lo) / (hi - lo)) as f32;
        let fb = ((b.min(hi) - lo) / (hi - lo)) as f32;
        if fb > fa {
            p.add(Shape::line(arc(fa, fb, radius - band_w / 2.0 - 1.0), Stroke::new(band_w, c.gamma_multiply(0.85))));
        }
    }
    p.add(Shape::line(arc(0.0, 1.0, radius), Stroke::new(1.5_f32, ink)));

    // Ticks outside the scale line (longer at the halfway minor mark),
    // numbers above them.
    let per = minor as usize + 1;
    for (i, &(v, major)) in marks.iter().enumerate() {
        let f = ((v - lo) / (hi - lo)) as f32;
        let half = per % 2 == 0 && i % per == per / 2;
        let (len, w) = if major { (major_len, 1.6_f32) } else if half { (major_len * 0.72, 1.2_f32) } else { (major_len * 0.45, 0.9_f32) };
        p.line_segment([at(f, radius), at(f, radius + len)], Stroke::new(w, ink));
        if major && labels {
            p.text(at(f, radius + major_len + font * 0.75), Align2::CENTER_CENTER, tick_label(v, step), FontId::proportional(font), ink);
        }
    }
    // Centre-zero scales: a bold zero mark through the scale line, always labelled.
    if lo < 0.0 && hi > 0.0 {
        let f0 = (-lo / (hi - lo)) as f32;
        p.line_segment([at(f0, radius - band_w - 2.0), at(f0, radius + major_len * 1.25)], Stroke::new(2.6_f32, ink));
        let on_major = marks.iter().any(|&(v, major)| major && v.abs() < step * 1e-6);
        if !on_major && labels {
            p.text(at(f0, radius + major_len * 1.25 + font * 0.75), Align2::CENTER_CENTER, "0", FontId::proportional(font), ink);
        }
    }

    // Big unit letter on the dial.
    if !cfg.unit.trim().is_empty() {
        let size = (radius * 0.26).clamp(10.0, 48.0).min(face.height() * 0.3);
        let y = (pivot.y - radius * 0.42).min(face.bottom() - size * 0.6 - 3.0);
        p.text(pos2(pivot.x, y), Align2::CENTER_CENTER, cfg.unit.trim(), FontId::proportional(size), ink.gamma_multiply(0.7));
    }

    // Stop pins just past the ends of the scale.
    if radius > 30.0 {
        for f in [NEEDLE_STOPS.0 - 0.012, NEEDLE_STOPS.1 + 0.012] {
            let c = at(f, radius * 0.93);
            p.circle_filled(c + vec2(0.5, 0.8), (radius * 0.014).max(1.4), Color32::from_black_alpha(50));
            p.circle_filled(c, (radius * 0.014).max(1.4), Color32::from_rgb(0x50, 0x50, 0x50));
        }
    }
    // Two screws hold the scale plate.
    let sr = (face.height() * 0.028).clamp(2.0, 4.5);
    if face.height() > 70.0 && face.width() > 120.0 {
        screw(p, pos2(face.left() + sr * 2.6, face.bottom() - sr * 2.6), sr, 0.6);
        screw(p, pos2(face.right() - sr * 2.6, face.bottom() - sr * 2.6), sr, 2.2);
    }
    // Accuracy class, as printed on real dials.
    if labels && face.height() > 110.0 && !d.hidden {
        let f = (font * 0.75).max(7.0);
        p.text(pos2(face.left() + sr * 5.5, face.bottom() - sr * 2.6), Align2::LEFT_CENTER, "1.5", FontId::proportional(f), ink.gamma_multiply(0.6));
    }

    // Needle: a tapered black blade with its shadow on the plate, under a
    // cover over the movement (when the pivot shows) with the zero screw.
    let dir = vec2(ang(needle).cos(), ang(needle).sin());
    let side = vec2(-dir.y, dir.x);
    let tip = pivot + dir * radius * 1.02;
    let base_w = (radius * 0.022).clamp(1.2, 3.2);
    let root = pivot - dir * radius * 0.12;
    let blade = |off: Vec2| -> Vec<Pos2> {
        vec![root + side * base_w + off, tip + side * 0.35 + off, tip - side * 0.35 + off, root - side * base_w + off]
    };
    let lift = vec2(1.2, 2.2) * (radius / 80.0).clamp(0.6, 1.6);
    p.add(Shape::convex_polygon(blade(lift), Color32::from_black_alpha(45), Stroke::NONE));
    p.add(Shape::convex_polygon(blade(Vec2::ZERO), Color32::from_rgb(0x14, 0x14, 0x14), Stroke::NONE));
    if !d.hidden {
        let cr = (radius * 0.15).clamp(5.0, 26.0);
        // Dome: dark, lit from the top.
        p.circle_filled(pivot + vec2(0.0, cr * 0.08), cr, Color32::from_black_alpha(60));
        p.circle_filled(pivot, cr, Color32::from_rgb(0x22, 0x23, 0x26));
        p.circle_filled(pivot - vec2(0.0, cr * 0.25), cr * 0.72, Color32::from_rgb(0x2e, 0x30, 0x34));
        p.circle_stroke(pivot, cr, Stroke::new(1.0_f32, Color32::from_rgb(0x48, 0x4a, 0x50)));
        if cr > 9.0 {
            screw(p, pivot + vec2(0.0, cr * 0.35), cr * 0.28, 0.25);
        }
    }

    // Glass: a soft diagonal glare across the upper left.
    {
        let gp = p.with_clip_rect(face.intersect(p.clip_rect()));
        let (w, h) = (face.width(), face.height());
        let a = face.left_top() + vec2(w * 0.08, 0.0);
        let glare = vec![a, a + vec2(w * 0.32, 0.0), face.left_top() + vec2(w * 0.16, h), face.left_top() + vec2(-w * 0.08, h)];
        gp.add(Shape::convex_polygon(glare, Color32::from_white_alpha(14), Stroke::NONE));
        gp.line_segment([face.left_top() + vec2(4.0, 1.5), face.right_top() + vec2(-4.0, 1.5)], Stroke::new(1.0_f32, Color32::from_white_alpha(30)));
    }

    // Exact value.
    match value {
        Value::Under => {
            card.text(pos2(rect.center().x, rect.bottom() - 1.0), Align2::CENTER_BOTTOM, text, FontId::proportional(16.0), color);
        }
        Value::Beside(r) => {
            let p = card.with_clip_rect(r.intersect(card.clip_rect()));
            let size = (r.height() * 0.4).clamp(12.0, 28.0);
            let g = p.layout_no_wrap(text.clone(), FontId::proportional(size), color);
            let size = if g.size().x > r.width() - 4.0 { (size * (r.width() - 4.0) / g.size().x).max(9.0) } else { size };
            p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(size), color);
        }
        Value::Corner => {
            // On the paper: dark ink unless a zone colours it.
            let c = val.and_then(|v| zone_at(&zones, v)).unwrap_or(ink);
            let size = (face.height() * 0.2).clamp(9.0, 14.0);
            p.text(face.right_bottom() - vec2(5.0, 3.0), Align2::RIGHT_BOTTOM, text, FontId::proportional(size), c);
        }
    }
}

/// Bits a..g of a 7-segment digit (a = top, then clockwise, g = middle).
fn seven_seg_mask(c: char) -> u8 {
    match c {
        '0' => 0b011_1111,
        '1' => 0b000_0110,
        '2' => 0b101_1011,
        '3' => 0b100_1111,
        '4' => 0b110_0110,
        '5' => 0b110_1101,
        '6' => 0b111_1101,
        '7' => 0b000_0111,
        '8' => 0b111_1111,
        '9' => 0b110_1111,
        '-' => 0b100_0000,
        'E' => 0b111_1001,
        'r' => 0b101_0000,
        _ => 0,
    }
}

/// One slanted 7-segment digit of height `h` at `origin` (top-left).
fn draw_seven_seg(p: &Painter, origin: Pos2, h: f32, mask: u8, lit: Color32, ghost: Color32) {
    let w = h * 0.5;
    let t = h * 0.13;
    let ht = t / 2.0;
    let gap = t * 0.18;
    let bottom = origin.y + h;
    let skew = |q: (f32, f32)| pos2(q.0 + 0.08 * (bottom - q.1), q.1);
    let (l, r) = (origin.x + ht, origin.x + w - ht);
    let (top, mid, bot) = (origin.y + ht, origin.y + h / 2.0, bottom - ht);
    // Points go clockwise on screen, as egui expects for convex shapes.
    let hseg = |x0: f32, x1: f32, y: f32| -> Vec<Pos2> {
        let (x0, x1) = (x0 + gap, x1 - gap);
        [(x0, y), (x0 + ht, y - ht), (x1 - ht, y - ht), (x1, y), (x1 - ht, y + ht), (x0 + ht, y + ht)]
            .into_iter()
            .map(skew)
            .collect()
    };
    let vseg = |x: f32, y0: f32, y1: f32| -> Vec<Pos2> {
        let (y0, y1) = (y0 + gap, y1 - gap);
        [(x, y0), (x + ht, y0 + ht), (x + ht, y1 - ht), (x, y1), (x - ht, y1 - ht), (x - ht, y0 + ht)]
            .into_iter()
            .map(skew)
            .collect()
    };
    let segs = [
        hseg(l, r, top),
        vseg(r, top, mid),
        vseg(r, mid, bot),
        hseg(l, r, bot),
        vseg(l, mid, bot),
        vseg(l, top, mid),
        hseg(l, r, mid),
    ];
    for (i, pts) in segs.into_iter().enumerate() {
        let color = if mask >> i & 1 == 1 { lit } else { ghost };
        p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// Multimeter-style LCD readout.
/// Disc revolutions per second for a power in `unit` (W, kW, MW; others as kW).
fn disc_speed(unit: &str, per_hour: f64) -> f64 {
    let u = unit.trim();
    let kw = if u.starts_with("MW") {
        per_hour * 1000.0
    } else if u.starts_with("kW") {
        per_hour
    } else if u.starts_with('W') {
        per_hour / 1000.0
    } else {
        per_hour
    };
    if kw <= 0.0 {
        0.0
    } else {
        (kw * 0.6).clamp(0.05, 4.0)
    }
}

/// "kWh" -> "kW", "Wh" -> "W", anything else -> "<unit>/h".
fn power_unit(unit: &str) -> String {
    let u = unit.trim();
    match u.strip_suffix('h') {
        Some(w) if w.ends_with('W') => w.to_string(),
        _ if u.is_empty() => "/h".into(),
        _ => format!("{u}/h"),
    }
}

/// Vertical gradient over a rectangle.
fn vgrad(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.left_bottom(), bottom);
    m.colored_vertex(r.right_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    p.add(Shape::mesh(m));
}

/// Vertical gradient clipped to a rounded rectangle (a fan of triangles
/// around the centre, so nothing shows outside the corners).
fn rounded_vgrad(p: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0).max(0.0);
    // Blend in premultiplied space, keeping alpha (these are translucent tints).
    let color_at = |y: f32| {
        let t = ((y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0);
        let (a, b) = (top.to_array(), bottom.to_array());
        let mix = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
        Color32::from_rgba_premultiplied(mix(0), mix(1), mix(2), mix(3))
    };
    let mut pts = Vec::with_capacity(40);
    let corners = [
        (pos2(r.right() - radius, r.top() + radius), -90.0f32),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
        (pos2(r.left() + radius, r.top() + radius), 180.0),
    ];
    for (c, start) in corners {
        for k in 0..=8 {
            let a = (start + 90.0 * k as f32 / 8.0).to_radians();
            pts.push(c + vec2(a.cos(), a.sin()) * radius);
        }
    }
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.center(), color_at(r.center().y));
    for q in &pts {
        m.colored_vertex(*q, color_at(q.y));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(m));
}

/// Horizontal gradient: left -> middle -> right.
fn hgrad3(p: &Painter, r: Rect, edge: Color32, mid: Color32) {
    let mut m = egui::Mesh::default();
    let c = r.center().x;
    for (x, col) in [(r.left(), edge), (c, mid), (r.right(), edge)] {
        m.colored_vertex(pos2(x, r.top()), col);
        m.colored_vertex(pos2(x, r.bottom()), col);
    }
    for i in 0..2u32 {
        let b = i * 2;
        m.add_triangle(b, b + 1, b + 2);
        m.add_triangle(b + 1, b + 2, b + 3);
    }
    p.add(Shape::mesh(m));
}

/// Drum positions (0..10, fractional while rolling), lowest drum last.
fn odo_positions(value: f64, digits: u32, decimals: u32) -> Vec<f64> {
    let n = (digits + decimals) as i32;
    let modulus = 10f64.powi(n);
    let u = (value.max(0.0) * 10f64.powi(decimals as i32)).rem_euclid(modulus);
    let mut out = Vec::with_capacity(n as usize);
    for i in (0..n).rev() {
        let place = 10f64.powi(i);
        let digit = ((u / place).floor() % 10.0).floor();
        let pos = if i == 0 {
            u % 10.0
        } else {
            // Turns only while everything below shows 9 and the lowest drum rolls over.
            let below = u % place;
            let threshold = place - 1.0;
            if below > threshold { digit + (below - threshold) } else { digit }
        };
        out.push(pos % 10.0);
    }
    out
}

/// A row of number drums in a black window. Returns the window rectangle.
fn draw_drums(p: &Painter, origin: Pos2, h: f32, positions: &[f64], decimals: usize, dim: bool) -> Rect {
    let dw = h * 0.66;
    let gap = h * 0.08;
    let n = positions.len();
    let frame = h * 0.1;
    let w = n as f32 * dw + (n.saturating_sub(1)) as f32 * gap;
    let win = Rect::from_min_size(origin, vec2(w + 2.0 * frame, h + 2.0 * frame));
    p.rect_filled(win, CornerRadius::same(3), Color32::from_rgb(0x14, 0x12, 0x10));
    p.rect_stroke(win, CornerRadius::same(3), Stroke::new(1.0_f32, Color32::from_rgb(0x6a, 0x62, 0x55)), StrokeKind::Outside);
    let font = FontId::monospace(h * 0.68);
    for (i, &pos) in positions.iter().enumerate() {
        let red = i >= n - decimals;
        let x = win.left() + frame + i as f32 * (dw + gap);
        let drum = Rect::from_min_size(pos2(x, win.top() + frame), vec2(dw, h));
        let face = if red { Color32::from_rgb(0xb0, 0x16, 0x1c) } else { Color32::from_rgb(0x22, 0x22, 0x24) };
        let ink = if dim { Color32::from_gray(120) } else { Color32::from_rgb(0xf4, 0xf1, 0xe8) };
        let dp = p.with_clip_rect(drum);
        dp.rect_filled(drum, CornerRadius::same(1), face);
        let pitch = h * 0.92;
        let base = pos.floor();
        let frac = (pos - base) as f32;
        for k in -1..=2i32 {
            let d = (base as i32 + k).rem_euclid(10);
            let y = drum.center().y + (k as f32 - frac) * pitch;
            dp.text(pos2(drum.center().x, y), Align2::CENTER_CENTER, d.to_string(), font.clone(), ink);
        }
        // Cylinder shading.
        let band = h * 0.38;
        vgrad(&dp, Rect::from_min_size(drum.left_top(), vec2(dw, band)), Color32::from_black_alpha(235), Color32::TRANSPARENT);
        vgrad(&dp, Rect::from_min_max(pos2(drum.left(), drum.bottom() - band), drum.right_bottom()), Color32::TRANSPARENT, Color32::from_black_alpha(235));
        vgrad(&dp, Rect::from_min_size(drum.left_top() + vec2(0.0, h * 0.30), vec2(dw, h * 0.12)), Color32::TRANSPARENT, Color32::from_white_alpha(14));
    }
    // Glass.
    let glass = win.shrink(1.0);
    vgrad(p, Rect::from_min_size(glass.left_top(), vec2(glass.width(), glass.height() * 0.45)), Color32::from_white_alpha(38), Color32::from_white_alpha(4));
    win
}

/// What an energy meter shows.
struct EnergyView {
    value: Option<f64>,
    power: Option<(f64, String)>,
    disc_angle: f32,
    /// None = no month counter; Some(None) = counter without a value yet.
    month: Option<Option<f64>>,
    /// The month's count starts on this day ("2026-12-14"), not the 1st.
    partial_since: Option<String>,
    extras: Vec<String>,
    has_extras: bool,
}

fn draw_energy(p: &Painter, rect: Rect, cfg: &WidgetCfg, view: EnergyView) {
    let EnergyView { value, power, disc_angle, month, partial_since, extras, has_extras } = view;
    let digits = cfg.digits.clamp(1, 12);
    let decimals = cfg.decimals.clamp(0, 4) as u32;
    let n = (digits + decimals) as f32;
    let unit = cfg.unit.trim();
    let ink = Color32::from_rgb(0x2b, 0x27, 0x22);
    let soft = Color32::from_rgb(0x7a, 0x70, 0x60);

    // Housing and faceplate.
    let body = rect.shrink(1.0);
    p.rect_filled(body, CornerRadius::same(10), Color32::from_rgb(0x1d, 0x1c, 0x1b));
    rounded_vgrad(p, body.shrink(2.0), 8.0, Color32::from_white_alpha(18), Color32::TRANSPARENT);
    let plate = body.shrink(6.0);
    let pr = CornerRadius::same(6);
    p.rect_filled(plate, pr, Color32::from_rgb(0xec, 0xe5, 0xd3));
    rounded_vgrad(p, plate, 6.0, Color32::from_white_alpha(40), Color32::from_black_alpha(22));
    p.rect_stroke(plate, pr, Stroke::new(1.0_f32, Color32::from_rgb(0x9b, 0x91, 0x7f)), StrokeKind::Inside);
    for c in [plate.left_top() + vec2(6.0, 6.0), plate.right_top() + vec2(-6.0, 6.0), plate.left_bottom() + vec2(6.0, -6.0), plate.right_bottom() + vec2(-6.0, -6.0)] {
        if plate.width() > 120.0 && plate.height() > 70.0 {
            p.circle_filled(c, 2.6, Color32::from_rgb(0xa8, 0x9f, 0x8c));
            p.line_segment([c - vec2(1.8, 1.8), c + vec2(1.8, 1.8)], Stroke::new(0.8_f32, Color32::from_rgb(0x6d, 0x65, 0x57)));
        }
    }

    let inner = plate.shrink(10.0);
    let has_month = month.is_some();
    let disc = cfg.show_disc;
    // Heights in units of the drum height: a drum window is 1.2 (frame
    // included), the disc slot 0.42, the month label 0.4 and its drums 0.62.
    let units_h = 1.2
        + if disc { 0.2 + 0.42 } else { 0.0 }
        + if has_extras { 0.2 + 0.36 } else { 0.0 }
        + if has_month { 0.2 + 0.4 + 0.62 * 1.2 } else { 0.0 };
    let unit_w = |h: f32| if unit.is_empty() { 0.0 } else { h * (0.25 + 0.36 * unit.chars().count() as f32) };
    let row_w = |h: f32| n * h * 0.66 + (n - 1.0) * h * 0.08 + h * 0.2 + unit_w(h);
    let mut h = (inner.height() / units_h).min(inner.width() / row_w(1.0)).max(6.0);
    h = h.min(90.0);
    let total_h = h * units_h;
    let mut y = inner.top() + (inner.height() - total_h).max(0.0) / 2.0;

    // Main counter.
    let positions = odo_positions(value.unwrap_or(0.0), digits, decimals);
    let x0 = inner.center().x - row_w(h) / 2.0;
    let win = draw_drums(p, pos2(x0, y), h, &positions, decimals as usize, value.is_none());
    if !unit.is_empty() {
        p.text(pos2(win.right() + h * 0.18, win.center().y), Align2::LEFT_CENTER, unit, FontId::proportional(h * 0.5), ink);
    }
    y = win.bottom() + h * 0.2;

    // Rotating disc seen through a slot, with the power next to it.
    if disc {
        let sh = h * 0.42;
        let sw = (win.width() * 0.55).max(sh * 3.0);
        let slot = Rect::from_min_size(pos2(win.left(), y), vec2(sw, sh));
        p.rect_filled(slot, CornerRadius::same(3), Color32::from_rgb(0x12, 0x11, 0x10));
        let edge = slot.shrink2(vec2(3.0, sh * 0.28));
        hgrad3(p, edge, Color32::from_rgb(0x55, 0x57, 0x5a), Color32::from_rgb(0xd6, 0xd8, 0xdb));
        let half = edge.width() / 2.0;
        let dp = p.with_clip_rect(edge);
        for i in 0..36 {
            let a = disc_angle + i as f32 * std::f32::consts::TAU / 36.0;
            let depth = a.cos();
            if depth <= 0.0 {
                continue;
            }
            let x = edge.center().x + a.sin() * half;
            if i == 0 {
                let w = (sh * 0.5 * depth).max(1.5);
                dp.rect_filled(Rect::from_center_size(pos2(x, edge.center().y), vec2(w, edge.height())), 0.0, Color32::from_rgb(0xc8, 0x14, 0x1e));
            } else if i % 3 == 0 {
                dp.line_segment(
                    [pos2(x, edge.top()), pos2(x, edge.top() + edge.height() * 0.35)],
                    Stroke::new(1.0_f32, Color32::from_black_alpha((90.0 * depth) as u8)),
                );
            }
        }
        vgrad(p, edge, Color32::from_black_alpha(60), Color32::from_black_alpha(10));
        p.rect_stroke(slot, CornerRadius::same(3), Stroke::new(1.0_f32, Color32::from_rgb(0x6a, 0x62, 0x55)), StrokeKind::Outside);
        let ptxt = match &power {
            Some((pw, pu)) => {
                // Measured readings are shown as they are, estimates with "≈".
                let approx = if cfg.power_json_path.trim().is_empty() { "\u{2248} " } else { "" };
                let pw = *pw;
                format!("{approx}{} {pu}", fmt_num(pw, if pw.abs() >= 100.0 { 0 } else if pw.abs() >= 10.0 { 1 } else { 2 }))
            }
            None => "\u{2013}".into(),
        };
        p.text(pos2(slot.right() + h * 0.25, slot.center().y), Align2::LEFT_CENTER, ptxt, FontId::proportional((h * 0.32).max(9.0)), ink);
        y = slot.bottom() + h * 0.2;
    }

    // Extra readings (V, A, Hz, PF ...) on an inset strip.
    if has_extras {
        let sh = h * 0.36;
        let strip = Rect::from_min_max(pos2(inner.left(), y), pos2(inner.right(), y + sh));
        p.rect_filled(strip, CornerRadius::same(3), Color32::from_rgb(0xdd, 0xd4, 0xbe));
        p.rect_stroke(strip, CornerRadius::same(3), Stroke::new(1.0_f32, Color32::from_rgb(0xb5, 0xab, 0x96)), StrokeKind::Inside);
        let text = if extras.is_empty() { "\u{2013}".to_string() } else { extras.join("  \u{b7}  ") };
        let mut size = (sh * 0.62).max(8.0);
        let fits = |size: f32| p.layout_no_wrap(text.clone(), FontId::proportional(size), ink).size().x;
        while size > 8.0 && fits(size) > strip.width() - 10.0 {
            size -= 0.5;
        }
        p.with_clip_rect(strip).text(strip.center(), Align2::CENTER_CENTER, text, FontId::proportional(size), ink);
        y = strip.bottom() + h * 0.2;
    }

    // This month.
    if let Some(m) = month {
        let mh = h * 0.62;
        let label_font = FontId::proportional((h * 0.26).max(9.0));
        let name = chrono::Local::now().format("%B").to_string();
        let label = match partial_since {
            Some(day) => format!("{name} (since the {})", day_ordinal(&day)),
            None => name,
        };
        p.text(pos2(win.left(), y), Align2::LEFT_TOP, label, label_font, soft);
        y += h * 0.4;
        let positions = odo_positions(snap_down(m.unwrap_or(0.0), decimals), digits.saturating_sub(1).max(2), decimals);
        let mwin = draw_drums(p, pos2(win.left(), y), mh, &positions, decimals as usize, m.is_none());
        if !unit.is_empty() {
            p.text(pos2(mwin.right() + mh * 0.18, mwin.center().y), Align2::LEFT_CENTER, unit, FontId::proportional(mh * 0.5), ink);
        }
    }
}

/// "2026-12-14" -> "14th".
fn day_ordinal(day: &str) -> String {
    let n: u32 = day.rsplit('-').next().and_then(|d| d.parse().ok()).unwrap_or(0);
    let suffix = match (n % 10, n % 100) {
        (1, x) if x != 11 => "st",
        (2, x) if x != 12 => "nd",
        (3, x) if x != 13 => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

fn draw_digital(p: &Painter, rect: Rect, cfg: &WidgetCfg, st: &WState, val: Option<f64>, accent: Color32) {
    let zones = parse_zones(&cfg.zones);
    let panel = rect.shrink(1.0);
    p.rect_filled(panel, CornerRadius::same(6), Color32::from_rgb(0x0b, 0x10, 0x0d));
    p.rect_stroke(panel, CornerRadius::same(6), Stroke::new(1.0_f32, Color32::from_gray(70)), StrokeKind::Inside);
    let lit = val.and_then(|v| zone_at(&zones, v)).unwrap_or(accent);
    let ghost = lit.gamma_multiply(0.07);
    let (num, unit) = match val {
        Some(v) => measure_text(cfg, v),
        None => ("----".to_string(), cfg.unit.trim().to_string()),
    };

    let pad = (panel.height() * 0.12).clamp(4.0, 8.0);
    let inner = panel.shrink(pad);
    let cells = num.chars().filter(|c| *c != '.').count() as f32;
    let dots = num.chars().filter(|c| *c == '.').count() as f32;
    let unit_chars = unit.chars().count() as f32;
    // Width per unit of digit height: digit cell, decimal point, unit text.
    let per_h = cells * 0.62 + dots * 0.22 + if unit_chars > 0.0 { 0.15 + unit_chars * 0.33 } else { 0.0 };
    let digit_h = |w: f32, h: f32| (h * 0.92).min(w / per_h.max(0.5)).max(6.0);

    // Min and max go under the digits, or beside them when that leaves the
    // digits larger (low cards), or nowhere when there is no room at all.
    let mm_font = FontId::monospace(10.5);
    let minmax = match (cfg.show_minmax, st.vmin, st.vmax) {
        (true, Some(a), Some(b)) => Some((measure_string(cfg, a), measure_string(cfg, b))),
        _ => None,
    };
    let mm_w = minmax.as_ref().map_or(0.0, |(a, b)| {
        let w = |t: &str| p.layout_no_wrap(format!("max {t}"), mm_font.clone(), Color32::WHITE).size().x;
        w(a).max(w(b))
    });
    let reserve_under = cfg.show_minmax as u8 as f32 * 15.0;
    let under_h = digit_h(inner.width(), inner.height() - reserve_under);
    let beside_h = digit_h(inner.width() - mm_w - 10.0, inner.height());
    #[derive(PartialEq)]
    enum Mm {
        Under,
        Beside,
        Hidden,
    }
    let mm = if !cfg.show_minmax {
        Mm::Hidden
    } else if inner.height() - reserve_under >= 16.0 && under_h >= beside_h * 0.8 {
        Mm::Under
    } else if inner.height() >= 26.0 && inner.width() - mm_w - 10.0 > per_h * 10.0 {
        Mm::Beside
    } else {
        Mm::Hidden
    };
    let (digits, h) = match mm {
        Mm::Under => (Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - reserve_under)), under_h),
        Mm::Beside => (Rect::from_min_max(inner.min, pos2(inner.right() - mm_w - 10.0, inner.bottom())), beside_h),
        Mm::Hidden => (inner, digit_h(inner.width(), inner.height())),
    };
    let mut x = digits.center().x - per_h * h / 2.0;
    let top = digits.center().y - h / 2.0;
    for c in num.chars() {
        if c == '.' {
            let d = h * 0.12;
            p.rect_filled(Rect::from_min_size(pos2(x + 0.02 * h, top + h - d), vec2(d, d)), 1.0, lit);
            x += 0.22 * h;
        } else {
            draw_seven_seg(p, pos2(x, top), h, seven_seg_mask(c), lit, ghost);
            x += 0.62 * h;
        }
    }
    if unit_chars > 0.0 {
        p.text(pos2(x + 0.15 * h, top + h), Align2::LEFT_BOTTOM, unit, FontId::proportional(h * 0.5), lit);
    }
    if let Some((a, b)) = minmax {
        let grey = Color32::from_gray(150);
        match mm {
            Mm::Under => {
                p.text(pos2(panel.center().x, panel.bottom() - 4.0), Align2::CENTER_BOTTOM, format!("min {a}   max {b}"), mm_font, grey);
            }
            Mm::Beside => {
                let x = inner.right();
                p.text(pos2(x, inner.center().y - 1.0), Align2::RIGHT_BOTTOM, format!("min {a}"), mm_font.clone(), grey);
                p.text(pos2(x, inner.center().y + 1.0), Align2::RIGHT_TOP, format!("max {b}"), mm_font, grey);
            }
            Mm::Hidden => {}
        }
    }
}

/// Segmented LED bar, green -> yellow -> red (or the configured zones).
fn draw_bar_meter(p: &Painter, vis: &egui::Visuals, rect: Rect, cfg: &WidgetCfg, st: &WState, val: Option<f64>, now: f64) {
    let (lo, hi) = cfg.range();
    let zones = parse_zones(&cfg.zones);
    let n = cfg.segments.clamp(4, 60) as usize;
    let log = cfg.log_scale && lo > 0.0;
    let to_frac = |v: f64| -> f32 {
        if log {
            ((v.max(lo * 1e-3).ln() - lo.ln()) / (hi.ln() - lo.ln())) as f32
        } else {
            ((v - lo) / (hi - lo)) as f32
        }
    };
    let from_frac = |t: f64| if log { (lo.ln() + (hi.ln() - lo.ln()) * t).exp() } else { lo + (hi - lo) * t };
    let frac = val.map(|v| to_frac(v).clamp(0.0, 1.0));
    let seg_color = |i: usize| {
        let t = (i as f32 + 0.5) / n as f32;
        zone_at(&zones, from_frac(t as f64)).unwrap_or(if t < 0.7 {
            Color32::from_rgb(0x3c, 0xc0, 0x5a)
        } else if t < 0.9 {
            Color32::from_rgb(0xf2, 0xc0, 0x1e)
        } else {
            Color32::from_rgb(0xe0, 0x3b, 0x2f)
        })
    };
    let lit_count = frac.map(|f| (f * n as f32).round() as usize).unwrap_or(0);
    let peak_seg = (cfg.peak_hold && now - st.peak_ts < 3.0 && st.peak_ts > 0.0)
        .then(|| ((to_frac(st.peak).clamp(0.0, 1.0) * n as f32).round() as usize).clamp(1, n) - 1);

    let (text, color) = match val {
        Some(v) => (
            measure_string(cfg, v),
            if lit_count > 0 { seg_color(lit_count - 1) } else { vis.strong_text_color() },
        ),
        None => ("\u{2014}".into(), vis.weak_text_color()),
    };
    let text_size = (rect.height() * 0.18).clamp(14.0, 26.0);
    // Horizontal bars: readout, bar and scale as one block, centred.
    let bar_h_for = |area_h: f32| (area_h - 14.0).clamp(8.0, 48.0);
    let top = if cfg.vertical {
        rect.top()
    } else {
        let block = text_size + 6.0 + bar_h_for(rect.height() - text_size - 6.0) + 14.0;
        rect.top() + ((rect.height() - block) / 2.0).max(0.0)
    };
    p.text(pos2(rect.center().x, top), Align2::CENTER_TOP, text, FontId::proportional(text_size), color);

    let small = FontId::proportional(10.0);
    let weak = vis.weak_text_color();
    let area = Rect::from_min_max(pos2(rect.left(), top + text_size + 6.0), rect.max);
    if area.height() < 12.0 {
        return;
    }
    let gap = 2.0;
    let draw = |i: usize, seg: Rect| {
        let on = i < lit_count || peak_seg == Some(i);
        let c = seg_color(i);
        p.rect_filled(seg, CornerRadius::same(2), if on { c } else { c.gamma_multiply(0.14) });
    };
    if cfg.vertical {
        let bar_w = (area.width() * 0.35).clamp(12.0, 44.0);
        let bar = Rect::from_min_max(pos2(area.center().x - bar_w / 2.0, area.top()), pos2(area.center().x + bar_w / 2.0, area.bottom()));
        let sh = (bar.height() - gap * (n - 1) as f32) / n as f32;
        for i in 0..n {
            let y1 = bar.bottom() - i as f32 * (sh + gap);
            draw(i, Rect::from_min_max(pos2(bar.left(), y1 - sh), pos2(bar.right(), y1)));
        }
        p.text(pos2(bar.right() + 4.0, bar.top()), Align2::LEFT_TOP, fmt_num(hi, -1), small.clone(), weak);
        p.text(pos2(bar.right() + 4.0, bar.bottom()), Align2::LEFT_BOTTOM, fmt_num(lo, -1), small, weak);
    } else {
        let bar_h = bar_h_for(area.height());
        let bar = Rect::from_min_size(pos2(area.left() + 2.0, area.top()), vec2(area.width() - 4.0, bar_h));
        let sw = (bar.width() - gap * (n - 1) as f32) / n as f32;
        for i in 0..n {
            let x0 = bar.left() + i as f32 * (sw + gap);
            draw(i, Rect::from_min_size(pos2(x0, bar.top()), vec2(sw, bar_h)));
        }
        p.text(pos2(bar.left(), bar.bottom() + 2.0), Align2::LEFT_TOP, fmt_num(lo, -1), small.clone(), weak);
        p.text(pos2(bar.right(), bar.bottom() + 2.0), Align2::RIGHT_TOP, fmt_num(hi, -1), small, weak);
    }
}

/// Typical illuminance, used when a light meter has no levels of its own.
pub const DEFAULT_LIGHT_LEVELS: &str = "0=Dark\n0.3=Moonlight\n3=Twilight\n15=Street lighting\n50=Dim room\n150=Living room\n400=Office lighting\n1000=Bright, overcast day\n10000=Daylight, shade\n30000=Daylight\n80000=Direct sunlight";

/// `lux=description` lines, sorted.
fn light_levels(text: &str) -> Vec<(f64, String)> {
    let mut v: Vec<(f64, String)> = text
        .lines()
        .filter_map(|l| {
            let (a, b) = l.split_once('=')?;
            Some((a.trim().parse().ok()?, b.trim().to_string()))
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

/// Night blue -> dusk violet -> lamp amber -> daylight white along 0..1.
fn light_color(t: f32) -> Color32 {
    const STOPS: [(f32, [u8; 3]); 5] = [
        (0.0, [0x14, 0x1c, 0x4a]),
        (0.3, [0x5b, 0x3a, 0x8c]),
        (0.55, [0xf0, 0x9a, 0x2a]),
        (0.8, [0xff, 0xd8, 0x4a]),
        (1.0, [0xff, 0xfb, 0xe8]),
    ];
    let t = t.clamp(0.0, 1.0);
    for w in STOPS.windows(2) {
        let ((t0, c0), (t1, c1)) = (w[0], w[1]);
        if t <= t1 {
            let c = |a: [u8; 3]| Color32::from_rgb(a[0], a[1], a[2]);
            return lerp_color(c(c0), c(c1), (t - t0) / (t1 - t0));
        }
    }
    Color32::WHITE
}

/// Light meter: reading, its description, and a logarithmic scale from
/// night to sunlight with a pointer.
fn draw_light(p: &Painter, vis: &egui::Visuals, rect: Rect, cfg: &WidgetCfg, val: Option<f64>) {
    let (mut lo, hi) = cfg.range();
    if lo <= 0.0 {
        lo = (hi / 1e6).max(1e-3);
    }
    let (llo, lhi) = (lo.log10(), hi.log10());
    let frac = |v: f64| ((v.max(lo * 1e-3).log10() - llo) / (lhi - llo)).clamp(0.0, 1.0) as f32;
    let f = val.map(frac);
    let levels = light_levels(if cfg.levels.trim().is_empty() { DEFAULT_LIGHT_LEVELS } else { &cfg.levels });
    let strong = vis.strong_text_color();
    let weak = vis.weak_text_color();

    // Readout: a sun that brightens with the level, the value and its description.
    let text_size = (rect.height() * 0.22).clamp(14.0, 30.0);
    let icon_r = text_size * 0.42;
    let (num, desc) = match val {
        Some(v) => (
            if cfg.decimals < 0 && !cfg.si_prefix {
                // About three significant digits: 0.35, 4.2, 640, 12300.
                let a = v.abs();
                let n = fmt_num(v, if a >= 100.0 { 0 } else if a >= 10.0 { 1 } else { 2 });
                if cfg.unit.trim().is_empty() { n } else { format!("{n} {}", cfg.unit.trim()) }
            } else {
                measure_string(cfg, v)
            },
            levels.iter().rev().find(|(l, _)| v >= *l).map(|(_, d)| d.clone()).unwrap_or_default(),
        ),
        None => ("\u{2014}".into(), String::new()),
    };
    let galley = p.layout_no_wrap(num, FontId::proportional(text_size), strong);
    let line_w = icon_r * 2.0 + 8.0 + galley.size().x;
    let x0 = rect.center().x - line_w / 2.0;
    let cy = rect.top() + text_size * 0.6;
    let sun = pos2(x0 + icon_r, cy);
    let t = f.unwrap_or(0.0);
    let col = light_color(t);
    let rays = 8;
    for i in 0..rays {
        let a = i as f32 * std::f32::consts::TAU / rays as f32;
        let d = vec2(a.cos(), a.sin());
        let len = icon_r * (0.25 + 0.55 * t);
        p.line_segment([sun + d * icon_r * 0.75, sun + d * (icon_r * 0.75 + len)], Stroke::new(1.6_f32, col.gamma_multiply(0.4 + 0.6 * t)));
    }
    p.circle_filled(sun, icon_r * 0.6, col);
    p.circle_stroke(sun, icon_r * 0.6, Stroke::new(1.0_f32, weak));
    p.galley(pos2(x0 + icon_r * 2.0 + 8.0, cy - galley.size().y / 2.0), galley, strong);
    let mut y = rect.top() + text_size * 1.25;
    if !desc.is_empty() {
        let ds = (text_size * 0.5).max(10.0);
        p.text(pos2(rect.center().x, y), Align2::CENTER_TOP, desc, FontId::proportional(ds), weak);
        y += ds + 4.0;
    }

    // Logarithmic scale.
    let label_font = FontId::proportional(10.0);
    let bar_h = ((rect.bottom() - y) - 26.0).clamp(6.0, 18.0);
    if rect.bottom() - y < bar_h + 14.0 {
        return;
    }
    let bar = Rect::from_min_size(pos2(rect.left() + 8.0, y + 8.0), vec2(rect.width() - 16.0, bar_h));
    let n = 48;
    let w = bar.width() / n as f32;
    for i in 0..n {
        let tt = (i as f32 + 0.5) / n as f32;
        let c = light_color(tt);
        let lit = f.is_some_and(|fv| tt <= fv);
        let seg = Rect::from_min_size(pos2(bar.left() + i as f32 * w, bar.top()), vec2(w + 0.6, bar_h));
        p.rect_filled(seg, 0.0, if lit { c } else { c.gamma_multiply(0.18) });
    }
    p.rect_stroke(bar, CornerRadius::same(3), Stroke::new(1.0_f32, weak.gamma_multiply(0.6)), StrokeKind::Outside);
    // Decades: 0.1, 1, 10 ... with labels where they fit.
    let first = llo.ceil() as i32;
    let last = lhi.floor() as i32;
    let decades = (last - first + 1).max(1) as f32;
    let every = if bar.width() / decades < 34.0 { 2 } else { 1 };
    for d in first..=last {
        let v = 10f64.powi(d);
        let x = bar.left() + bar.width() * frac(v);
        p.line_segment([pos2(x, bar.bottom()), pos2(x, bar.bottom() + 4.0)], Stroke::new(1.0_f32, weak));
        if (d - first) % every == 0 {
            let label = if v >= 1000.0 { format!("{}k", fmt_num(v / 1000.0, -1)) } else { fmt_num(v, -1) };
            // Keep the end labels inside the widget.
            let align = if x - bar.left() < 10.0 {
                Align2::LEFT_TOP
            } else if bar.right() - x < 10.0 {
                Align2::RIGHT_TOP
            } else {
                Align2::CENTER_TOP
            };
            let lx = x.clamp(rect.left() + 1.0, rect.right() - 1.0);
            p.text(pos2(lx, bar.bottom() + 4.0), align, label, label_font.clone(), weak);
        }
    }
    // Pointer above the bar.
    if let Some(fv) = f {
        let x = bar.left() + bar.width() * fv;
        let tip = pos2(x, bar.top() - 1.0);
        p.add(Shape::convex_polygon(
            vec![tip, tip + vec2(-5.0, -7.0), tip + vec2(5.0, -7.0)],
            strong,
            Stroke::NONE,
        ));
    }
}

/// A vintage wall thermometer: ivory plate in a brass rim, glass tube with
/// red spirit, printed scale (°C, optionally °F on the right).
fn draw_thermometer_classic(p: &Painter, rect: Rect, cfg: &WidgetCfg, val: Option<f64>) {
    let (lo, hi) = cfg.range();
    let frac = val.map(|v| ((v - lo) / (hi - lo)).clamp(-0.02, 1.02) as f32);
    let ink = Color32::from_rgb(0x2a, 0x24, 0x1c);
    let red = Color32::from_rgb(0xc4, 0x1e, 0x24);
    let brass = Color32::from_rgb(0xb8, 0x93, 0x4e);
    let dual = cfg.fahrenheit_scale;

    // Plate: tall, with arched ends; centered.
    let ph = rect.height() - 4.0;
    let pw = (ph * if dual { 0.56 } else { 0.42 }).min(rect.width() - 4.0).max(30.0);
    let plate = Rect::from_center_size(rect.center(), vec2(pw, ph));
    let cr = (pw * 0.5).min(ph * 0.11);
    let round = CornerRadius::same(cr.min(120.0) as u8);
    p.rect_filled(plate.expand(1.0), round, Color32::from_rgb(0x5a, 0x45, 0x22));
    p.rect_filled(plate, round, brass);
    rounded_vgrad(p, plate, cr, Color32::from_white_alpha(60), Color32::from_black_alpha(50));
    let rim = (pw * 0.06).clamp(3.0, 6.0);
    let face = plate.shrink(rim);
    let fround = CornerRadius::same((cr - rim).max(2.0).min(120.0) as u8);
    p.rect_filled(face, fround, Color32::from_rgb(0xf1, 0xe9, 0xd2));
    rounded_vgrad(p, face, (cr - rim).max(2.0), Color32::from_white_alpha(50), Color32::from_black_alpha(18));
    p.rect_stroke(face, fround, Stroke::new(1.0_f32, Color32::from_rgb(0x8a, 0x6c, 0x38)), StrokeKind::Inside);
    let screw_r = (face.width() * 0.06).clamp(2.0, 4.0);
    let screw_off = (cr * 0.5).max(screw_r + 4.0);
    for y in [face.top() + screw_off, face.bottom() - screw_off] {
        let c = pos2(face.center().x, y);
        p.circle_filled(c, screw_r, brass);
        p.circle_stroke(c, screw_r, Stroke::new(0.8_f32, Color32::from_rgb(0x6d, 0x55, 0x2c)));
        p.line_segment([c - vec2(screw_r * 0.7, 0.0), c + vec2(screw_r * 0.7, 0.0)], Stroke::new(0.8_f32, Color32::from_rgb(0x6d, 0x55, 0x2c)));
    }

    // Reading under the upper screw, unit names under it, then the tube.
    let font = (face.height() * 0.05).clamp(8.0, 12.0);
    let top_y = face.top() + screw_off + screw_r + 3.0;
    let text = val.map(|v| cfg.present(&fmt_num(v, cfg.decimals))).unwrap_or_else(|| "\u{2014}".into());
    let vsize = (face.width() * 0.17).clamp(10.0, 17.0);
    p.text(pos2(face.center().x, top_y), Align2::CENTER_TOP, text, FontId::proportional(vsize), ink);
    let unit_y = top_y + vsize + font * 0.8;
    let tube_top = unit_y + font * 0.8;

    // Tube and bulb.
    let tube_w = (face.height() * 0.035).clamp(4.0, 9.0);
    let bulb_r = tube_w * 1.35;
    let cx = face.center().x;
    let bulb_c = pos2(cx, face.bottom() - screw_off - screw_r - 4.0 - bulb_r);
    if bulb_c.y - tube_top < 30.0 {
        return;
    }
    let y_lo = bulb_c.y - bulb_r - tube_w * 0.8;
    let y_hi = tube_top + tube_w;
    let y_of = |f: f32| y_lo + (y_hi - y_lo) * f;
    let glass = Color32::from_rgb(0xe4, 0xe8, 0xea);
    let tube = Rect::from_min_max(pos2(cx - tube_w / 2.0, tube_top), pos2(cx + tube_w / 2.0, bulb_c.y));
    let tr = CornerRadius::same((tube_w / 2.0) as u8);
    p.rect_filled(tube, tr, glass);
    p.rect_stroke(tube, tr, Stroke::new(0.8_f32, Color32::from_rgb(0x9a, 0x9a, 0x92)), StrokeKind::Outside);
    p.circle_filled(bulb_c, bulb_r + 1.0, Color32::from_rgb(0x9a, 0x9a, 0x92));
    p.circle_filled(bulb_c, bulb_r, red);
    let col_w = tube_w * 0.42;
    if let Some(f) = frac {
        let col = Rect::from_min_max(pos2(cx - col_w / 2.0, y_of(f)), pos2(cx + col_w / 2.0, bulb_c.y));
        p.rect_filled(col, 0.0, red);
    }
    // Glass highlights.
    p.line_segment(
        [pos2(tube.left() + tube_w * 0.22, tube.top() + tube_w), pos2(tube.left() + tube_w * 0.22, bulb_c.y - bulb_r)],
        Stroke::new((tube_w * 0.14).max(1.0), Color32::from_white_alpha(150)),
    );
    p.circle_filled(bulb_c + vec2(-bulb_r * 0.35, -bulb_r * 0.35), bulb_r * 0.28, Color32::from_white_alpha(120));

    // Scale(s): °C, and °F on the other side.
    let ticks = cfg.ticks.clamp(1, 20);
    let minor = cfg.minor_ticks.min(9);
    let total = ticks * (minor + 1);
    let major_len = tube_w * 1.4;
    let step = (hi - lo) / ticks as f64;
    let side = if dual { -1.0 } else { 1.0 }; // °C goes left when °F takes the right
    let x0 = cx + side * (tube_w / 2.0 + 2.0);
    let sfont = FontId::proportional(font);
    for i in 0..=total {
        let y = y_of(i as f32 / total as f32);
        let major = i % (minor + 1) == 0;
        let len = if major { major_len } else { major_len * 0.55 };
        p.line_segment([pos2(x0, y), pos2(x0 + side * len, y)], Stroke::new(if major { 1.2_f32 } else { 0.8_f32 }, ink));
    }
    if (y_lo - y_hi) / ticks as f32 >= font * 1.05 {
        for i in 0..=ticks {
            let v = lo + step * i as f64;
            let y = y_of(i as f32 / ticks as f32);
            let align = if dual { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            p.text(pos2(x0 + side * (major_len + 2.0), y), align, tick_label(v, step), sfont.clone(), ink);
        }
    }
    let unit_c = if dual { "\u{b0}C" } else { cfg.unit.trim() };
    let unit_c = if unit_c.is_empty() { "\u{b0}C" } else { unit_c };
    p.text(pos2(x0 + side * (major_len * 0.5), unit_y), Align2::CENTER_CENTER, unit_c, sfont.clone(), ink);
    if dual {
        // °F ticks at round Fahrenheit values over the same height.
        let to_f = |c: f64| c * 9.0 / 5.0 + 32.0;
        let (flo, fhi) = (to_f(lo), to_f(hi));
        // Label every `fstep` degrees, as close as the height allows.
        let px_per_f = (y_lo - y_hi) / (fhi - flo) as f32;
        let fstep = [1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0]
            .into_iter()
            .find(|s| *s as f32 * px_per_f >= font * 1.25)
            .unwrap_or(200.0);
        let xr = cx + tube_w / 2.0 + 2.0;
        let fy = |fv: f64| y_lo + (y_hi - y_lo) * ((fv - flo) / (fhi - flo)) as f32;
        let mut v = (flo / fstep).ceil() * fstep;
        while v <= fhi + 1e-9 {
            let y = fy(v);
            p.line_segment([pos2(xr, y), pos2(xr + major_len, y)], Stroke::new(1.2_f32, ink));
            p.text(pos2(xr + major_len + 2.0, y), Align2::LEFT_CENTER, tick_label(v, fstep), sfont.clone(), ink);
            let half = v + fstep / 2.0;
            if half <= fhi {
                let yh = fy(half);
                p.line_segment([pos2(xr, yh), pos2(xr + major_len * 0.55, yh)], Stroke::new(0.8_f32, ink));
            }
            v += fstep;
        }
        p.text(pos2(xr + major_len * 0.5, unit_y), Align2::CENTER_CENTER, "\u{b0}F", sfont, ink);
    }
}

/// Label every n-th numbered tick so the labels don't overlap (0 = none fit).
fn label_stride(spacing: f32, label_w: f32, ticks: u32) -> u32 {
    [1, 2, 5, 10].into_iter().find(|k| spacing * *k as f32 >= label_w + 4.0 && ticks % k == 0).unwrap_or(0)
}

/// Widest scale label, for spacing labels along a horizontal scale.
fn widest_label(p: &Painter, lo: f64, hi: f64, step: f64, font: &FontId) -> f32 {
    [lo, hi, (lo + hi) / 2.0]
        .iter()
        .map(|&v| p.layout_no_wrap(tick_label(v, step), font.clone(), Color32::WHITE).size().x)
        .fold(0.0, f32::max)
}

/// A horizontal thermometer: bulb on the left, scale under the tube, value above.
fn draw_thermometer_h(p: &Painter, vis: &egui::Visuals, rect: Rect, cfg: &WidgetCfg, val: Option<f64>, accent: Color32) {
    let (lo, hi) = cfg.range();
    let frac = val.map(|v| ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32);
    let fill = frac.map(|f| value_color(cfg, f, accent)).unwrap_or(vis.weak_text_color());

    let text = val.map(|v| cfg.present(&fmt_num(v, cfg.decimals))).unwrap_or_else(|| "\u{2014}".into());
    let text_color = if frac.is_some() && cfg.gradient { fill } else { vis.strong_text_color() };
    // Value on top, the drawing right under it.
    let size = (rect.height() * 0.22).clamp(12.0, 26.0);
    let g = p.layout_no_wrap(text, FontId::proportional(size), text_color);
    let text_h = g.size().y;
    p.galley(pos2(rect.center().x - g.size().x / 2.0, rect.top()), g, text_color);
    let area = Rect::from_min_max(pos2(rect.left(), rect.top() + text_h + 1.0), rect.max);
    let tube_end = rect.right() - 2.0;
    if area.height() < 12.0 || tube_end - area.left() < 50.0 {
        return;
    }
    // Biggest tube that fits the height together with the scale under it;
    // with too little height, the numbers go, then the ticks.
    let mut ticks = cfg.ticks.min(50);
    let mut labels = ticks > 0;
    let need = |tw: f32, ticks: bool, labels: bool| {
        let font = (tw * 0.75).clamp(8.0, 12.0);
        // Above the centre: the bulb. Below: the bulb, or the tube with the
        // scale under it (the scale starts right of the bulb).
        let bulb = tw * 0.95 + 2.5;
        let scale = tw / 2.0 + if ticks { tw * 0.6 + 3.0 } else { 0.0 } + if labels { font * 1.25 + 2.0 } else { 0.0 };
        bulb + bulb.max(scale)
    };
    let max_w = (area.width() * 0.05).clamp(8.0, 18.0);
    let fits = |ticks: bool, labels: bool| {
        let mut tw = max_w;
        while tw > 4.5 && need(tw, ticks, labels) > area.height() {
            tw -= 0.5;
        }
        (need(tw, ticks, labels) <= area.height() && tw >= 4.5).then_some(tw)
    };
    let tube_w = match (fits(ticks > 0, labels), fits(ticks > 0, false), fits(false, false)) {
        (Some(tw), _, _) => tw,
        (None, Some(tw), _) => {
            labels = false;
            tw
        }
        (None, None, tw) => {
            labels = false;
            ticks = 0;
            tw.unwrap_or(5.0)
        }
    };
    let bulb_r = tube_w * 0.95;
    let font = (tube_w * 0.75).clamp(8.0, 12.0);
    let used = need(tube_w, ticks > 0, labels);
    let cy = area.top() + (area.height() - used) / 2.0 + bulb_r + 2.5;
    let bulb_c = pos2(area.left() + bulb_r + 4.5, cy);
    let x_lo = bulb_c.x + bulb_r + tube_w * 0.3;
    let x_hi = tube_end - tube_w;
    let x_of = |f: f32| x_lo + (x_hi - x_lo) * f;

    let glass = vis.widgets.inactive.bg_fill;
    let outline = Stroke::new(1.0_f32, vis.widgets.inactive.fg_stroke.color.gamma_multiply(0.6));
    let tube = Rect::from_min_max(pos2(bulb_c.x, cy - tube_w / 2.0), pos2(tube_end, cy + tube_w / 2.0));
    let round = CornerRadius::same((tube_w / 2.0).min(127.0) as u8);
    p.rect_filled(tube, round, glass);
    p.circle_filled(bulb_c, bulb_r + 2.0, glass);
    p.rect_stroke(tube, round, outline, StrokeKind::Outside);
    p.circle_stroke(bulb_c, bulb_r + 2.0, outline);
    p.rect_filled(Rect::from_center_size(pos2(bulb_c.x + bulb_r * 0.6, cy), vec2(bulb_r, tube_w - 0.5)), 0.0, glass);

    let inner_w = tube_w * 0.5;
    p.circle_filled(bulb_c, bulb_r - 1.5, fill);
    if let Some(f) = frac {
        let col = Rect::from_min_max(pos2(bulb_c.x, cy - inner_w / 2.0), pos2(x_of(f), cy + inner_w / 2.0));
        p.rect_filled(col, CornerRadius::same((inner_w / 2.0).min(127.0) as u8), fill);
    }

    if ticks > 0 {
        let y0 = cy + tube_w / 2.0 + 3.0;
        let minor = cfg.minor_ticks.min(10);
        let total = ticks * (minor + 1);
        let weak = vis.weak_text_color();
        for i in 0..=total {
            let x = x_of(i as f32 / total as f32);
            let major = i % (minor + 1) == 0;
            let (len, w) = if major { (tube_w * 0.6, 1.4_f32) } else { (tube_w * 0.3, 1.0_f32) };
            p.line_segment([pos2(x, y0), pos2(x, y0 + len)], Stroke::new(w, weak));
        }
        let step = (hi - lo) / ticks as f64;
        let fid = FontId::proportional(font);
        let spacing = (x_hi - x_lo) / ticks as f32;
        let k = label_stride(spacing, widest_label(p, lo, hi, step, &fid), ticks);
        if labels && k > 0 {
            for i in (0..=ticks).step_by(k as usize) {
                let v = lo + step * i as f64;
                p.text(pos2(x_of(i as f32 / ticks as f32), y0 + tube_w * 0.6 + 2.0), Align2::CENTER_TOP, tick_label(v, step), fid.clone(), weak);
            }
        }
    }
}

/// The classic thermometer lying down: bulb on the left, °C scale above the
/// tube, °F (optional) below it, the reading at the right end.
fn draw_thermometer_classic_h(p: &Painter, rect: Rect, cfg: &WidgetCfg, val: Option<f64>) {
    let (lo, hi) = cfg.range();
    let frac = val.map(|v| ((v - lo) / (hi - lo)).clamp(-0.02, 1.02) as f32);
    let ink = Color32::from_rgb(0x2a, 0x24, 0x1c);
    let red = Color32::from_rgb(0xc4, 0x1e, 0x24);
    let brass = Color32::from_rgb(0xb8, 0x93, 0x4e);
    let dark_brass = Color32::from_rgb(0x6d, 0x55, 0x2c);
    let dual = cfg.fahrenheit_scale;

    let pw = rect.width() - 4.0;
    let ph = (rect.height() - 4.0).min(pw * if dual { 0.5 } else { 0.38 }).max(30.0);
    let plate = Rect::from_center_size(rect.center(), vec2(pw, ph));
    let cr = (ph * 0.5).min(pw * 0.11);
    let round = CornerRadius::same(cr.min(120.0) as u8);
    p.rect_filled(plate.expand(1.0), round, Color32::from_rgb(0x5a, 0x45, 0x22));
    p.rect_filled(plate, round, brass);
    rounded_vgrad(p, plate, cr, Color32::from_white_alpha(60), Color32::from_black_alpha(50));
    let rim = (ph * 0.06).clamp(3.0, 6.0);
    let face = plate.shrink(rim);
    let fround = CornerRadius::same((cr - rim).max(2.0).min(120.0) as u8);
    p.rect_filled(face, fround, Color32::from_rgb(0xf1, 0xe9, 0xd2));
    rounded_vgrad(p, face, (cr - rim).max(2.0), Color32::from_white_alpha(50), Color32::from_black_alpha(18));
    p.rect_stroke(face, fround, Stroke::new(1.0_f32, Color32::from_rgb(0x8a, 0x6c, 0x38)), StrokeKind::Inside);
    let screw_r = (face.height() * 0.06).clamp(2.0, 4.0);
    let screw_off = (cr * 0.5).max(screw_r + 4.0);
    for x in [face.left() + screw_off, face.right() - screw_off] {
        let c = pos2(x, face.center().y);
        p.circle_filled(c, screw_r, brass);
        p.circle_stroke(c, screw_r, Stroke::new(0.8_f32, dark_brass));
        p.line_segment([c - vec2(0.0, screw_r * 0.7), c + vec2(0.0, screw_r * 0.7)], Stroke::new(0.8_f32, dark_brass));
    }

    let font = (face.height() * 0.11).clamp(8.0, 12.0);
    let sfont = FontId::proportional(font);
    let tube_w = (face.height() * 0.08).clamp(4.0, 9.0);
    let bulb_r = tube_w * 1.35;
    let major_len = tube_w * 1.4;
    // Reading at the right, before the right screw.
    let text = val.map(|v| cfg.present(&fmt_num(v, cfg.decimals))).unwrap_or_else(|| "\u{2014}".into());
    let vsize = (face.height() * 0.2).clamp(10.0, 17.0);
    let reading = p.layout_no_wrap(text, FontId::proportional(vsize), ink);
    let right = face.right() - screw_off - screw_r - 5.0;
    let reading_x = right - reading.size().x;
    // Tube centre: the °C labels take room above, the °F ones below.
    let cy = face.center().y + if dual { 0.0 } else { (major_len + font) * 0.35 };
    let bulb_c = pos2(face.left() + screw_off + screw_r + 4.0 + bulb_r, cy);
    let unit_c = if dual { "\u{b0}C" } else { cfg.unit.trim() };
    let unit_c = if unit_c.is_empty() { "\u{b0}C" } else { unit_c };
    let unit_w = p.layout_no_wrap(unit_c.to_string(), sfont.clone(), ink).size().x.max(14.0);
    // Narrow plates leave out the unit names.
    let show_units = reading_x - unit_w - 10.0 - bulb_c.x >= 60.0;
    let tube_end = if show_units { reading_x - unit_w - 10.0 } else { reading_x - 6.0 };
    if tube_end - bulb_c.x < 20.0 {
        return;
    }
    p.galley(pos2(reading_x, face.center().y - reading.size().y / 2.0), reading, ink);

    let x_lo = bulb_c.x + bulb_r + tube_w * 0.8;
    let x_hi = tube_end - tube_w;
    let x_of = |f: f32| x_lo + (x_hi - x_lo) * f;
    let glass = Color32::from_rgb(0xe4, 0xe8, 0xea);
    let grey = Color32::from_rgb(0x9a, 0x9a, 0x92);
    let tube = Rect::from_min_max(pos2(bulb_c.x, cy - tube_w / 2.0), pos2(tube_end, cy + tube_w / 2.0));
    let tr = CornerRadius::same((tube_w / 2.0) as u8);
    p.rect_filled(tube, tr, glass);
    p.rect_stroke(tube, tr, Stroke::new(0.8_f32, grey), StrokeKind::Outside);
    p.circle_filled(bulb_c, bulb_r + 1.0, grey);
    p.circle_filled(bulb_c, bulb_r, red);
    let col_w = tube_w * 0.42;
    if let Some(f) = frac {
        p.rect_filled(Rect::from_min_max(pos2(bulb_c.x, cy - col_w / 2.0), pos2(x_of(f), cy + col_w / 2.0)), 0.0, red);
    }
    p.line_segment(
        [pos2(bulb_c.x + bulb_r, tube.top() + tube_w * 0.22), pos2(tube.right() - tube_w, tube.top() + tube_w * 0.22)],
        Stroke::new((tube_w * 0.14).max(1.0), Color32::from_white_alpha(150)),
    );
    p.circle_filled(bulb_c + vec2(-bulb_r * 0.35, -bulb_r * 0.35), bulb_r * 0.28, Color32::from_white_alpha(120));

    // °C above the tube.
    let ticks = cfg.ticks.clamp(1, 20);
    let minor = cfg.minor_ticks.min(9);
    let total = ticks * (minor + 1);
    let step = (hi - lo) / ticks as f64;
    let y0 = cy - tube_w / 2.0 - 2.0;
    for i in 0..=total {
        let x = x_of(i as f32 / total as f32);
        let major = i % (minor + 1) == 0;
        let len = if major { major_len } else { major_len * 0.55 };
        p.line_segment([pos2(x, y0), pos2(x, y0 - len)], Stroke::new(if major { 1.2_f32 } else { 0.8_f32 }, ink));
    }
    let k = label_stride((x_hi - x_lo) / ticks as f32, widest_label(p, lo, hi, step, &sfont), ticks);
    if k > 0 && y0 - major_len - 1.0 - font >= face.top() + 1.0 {
        for i in (0..=ticks).step_by(k as usize) {
            let v = lo + step * i as f64;
            p.text(pos2(x_of(i as f32 / ticks as f32), y0 - major_len - 1.0), Align2::CENTER_BOTTOM, tick_label(v, step), sfont.clone(), ink);
        }
    }
    if show_units {
        p.text(pos2(tube_end + 5.0, y0 - major_len * 0.5), Align2::LEFT_CENTER, unit_c, sfont.clone(), ink);
    }

    if dual {
        // °F below, at round Fahrenheit values.
        let to_f = |c: f64| c * 9.0 / 5.0 + 32.0;
        let (flo, fhi) = (to_f(lo), to_f(hi));
        let lw = widest_label(p, flo, fhi, 1.0, &sfont) + 6.0;
        let px_per_f = (x_hi - x_lo) / (fhi - flo) as f32;
        let fstep = [1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0]
            .into_iter()
            .find(|s| *s as f32 * px_per_f >= lw)
            .unwrap_or(200.0);
        let yb = cy + tube_w / 2.0 + 2.0;
        let room = yb + major_len + 1.0 + font <= face.bottom() - 1.0;
        let fx = |fv: f64| x_lo + (x_hi - x_lo) * ((fv - flo) / (fhi - flo)) as f32;
        let mut v = (flo / fstep).ceil() * fstep;
        while v <= fhi + 1e-9 {
            let x = fx(v);
            p.line_segment([pos2(x, yb), pos2(x, yb + major_len)], Stroke::new(1.2_f32, ink));
            if room {
                p.text(pos2(x, yb + major_len + 1.0), Align2::CENTER_TOP, tick_label(v, fstep), sfont.clone(), ink);
            }
            let half = v + fstep / 2.0;
            if half <= fhi {
                let xh = fx(half);
                p.line_segment([pos2(xh, yb), pos2(xh, yb + major_len * 0.55)], Stroke::new(0.8_f32, ink));
            }
            v += fstep;
        }
        if show_units {
            p.text(pos2(tube_end + 5.0, yb + major_len * 0.5), Align2::LEFT_CENTER, "\u{b0}F", sfont, ink);
        }
    }
}

/// A vertical thermometer: bulb, tube, colored "mercury" and a scale.
fn draw_thermometer(p: &Painter, vis: &egui::Visuals, rect: Rect, cfg: &WidgetCfg, val: Option<f64>, accent: Color32) {
    let (lo, hi) = cfg.range();
    let frac = val.map(|v| ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32);
    let fill = frac.map(|f| value_color(cfg, f, accent)).unwrap_or(vis.weak_text_color());

    // Value on top.
    let text = val.map(|v| cfg.present(&fmt_num(v, cfg.decimals))).unwrap_or_else(|| "\u{2014}".into());
    let text_size = (rect.height() * 0.11).clamp(12.0, 26.0);
    let text_color = if frac.is_some() && cfg.gradient { fill } else { vis.strong_text_color() };
    p.text(pos2(rect.center().x, rect.top()), Align2::CENTER_TOP, text, FontId::proportional(text_size), text_color);

    let area = Rect::from_min_max(pos2(rect.left(), rect.top() + text_size + 8.0), rect.max);
    if area.height() < 40.0 {
        return;
    }
    let tube_w = (area.height() * 0.09).clamp(8.0, 18.0);
    let bulb_r = tube_w * 0.95;
    let ticks = cfg.ticks.min(50);
    let font = (tube_w * 0.75).clamp(8.0, 12.0);
    // Shift left a little so tube + labels are centered together.
    let label_room = if ticks > 0 { tube_w * 0.6 + font * 2.2 } else { 0.0 };
    let cx = area.center().x - label_room / 2.0;
    // Room below the bulb for its glass rim (+2) and outline.
    let bulb_c = pos2(cx, area.bottom() - bulb_r - 4.5);
    let tube_top = area.top() + tube_w / 2.0;
    // Scale runs from just above the bulb to just below the tube's end.
    let y_lo = bulb_c.y - bulb_r - tube_w * 0.3;
    let y_hi = tube_top + tube_w * 0.5;
    let y_of = |f: f32| y_lo + (y_hi - y_lo) * f;

    let glass = vis.widgets.inactive.bg_fill;
    let outline = Stroke::new(1.0_f32, vis.widgets.inactive.fg_stroke.color.gamma_multiply(0.6));
    let tube = Rect::from_min_max(pos2(cx - tube_w / 2.0, tube_top - tube_w / 2.0), pos2(cx + tube_w / 2.0, bulb_c.y));
    let round = CornerRadius::same((tube_w / 2.0).min(127.0) as u8);
    p.rect_filled(tube, round, glass);
    p.circle_filled(bulb_c, bulb_r + 2.0, glass);
    p.rect_stroke(tube, round, outline, StrokeKind::Outside);
    p.circle_stroke(bulb_c, bulb_r + 2.0, outline);
    // Cover the outline where tube and bulb meet.
    p.rect_filled(
        Rect::from_center_size(pos2(cx, bulb_c.y - bulb_r * 0.6), vec2(tube_w - 0.5, bulb_r)),
        0.0,
        glass,
    );

    // Mercury.
    let inner_w = tube_w * 0.5;
    p.circle_filled(bulb_c, bulb_r - 1.5, fill);
    if let Some(f) = frac {
        let top_y = y_of(f);
        let col = Rect::from_min_max(pos2(cx - inner_w / 2.0, top_y), pos2(cx + inner_w / 2.0, bulb_c.y));
        p.rect_filled(col, CornerRadius::same((inner_w / 2.0).min(127.0) as u8), fill);
    }

    // Scale on the right of the tube.
    if ticks > 0 {
        let x0 = cx + tube_w / 2.0 + 3.0;
        let minor = cfg.minor_ticks.min(10);
        let total = ticks * (minor + 1);
        let weak = vis.weak_text_color();
        for i in 0..=total {
            let y = y_of(i as f32 / total as f32);
            let major = i % (minor + 1) == 0;
            let (len, w) = if major { (tube_w * 0.6, 1.4_f32) } else { (tube_w * 0.3, 1.0_f32) };
            p.line_segment([pos2(x0, y), pos2(x0 + len, y)], Stroke::new(w, weak));
        }
        let step = (hi - lo) / ticks as f64;
        let spacing = (y_lo - y_hi) / ticks as f32;
        if spacing >= font * 1.1 {
            for i in 0..=ticks {
                let y = y_of(i as f32 / ticks as f32);
                let v = lo + step * i as f64;
                p.text(pos2(x0 + tube_w * 0.6 + 3.0, y), Align2::LEFT_CENTER, tick_label(v, step), FontId::proportional(font), weak);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Widget editor window
// ---------------------------------------------------------------------------

pub fn editor_window(ctx: &egui::Context, dui: &mut DashUi, dashboards: &mut [Dashboard], states: &mut HashMap<u64, WState>, out: &mut Vec<DashAction>) {
    let Some(ed) = dui.editor.as_mut() else { return };
    let mut open = true;
    let mut save = false;
    let mut close = false;
    let mut delete = false;
    let title = if ed.is_new { "Add widget" } else { "Edit widget" };
    crate::popwin::Win::new("widget-editor", title)
        .size(560.0, 640.0)
        .open(&mut open)
        .show(ctx, |ui| {
            let c = &mut ed.cfg;
            // In a window of its own the fields scroll and the buttons stay
            // at the bottom.
            let max_h = if crate::popwin::in_own_window(ui) { (ui.available_height() - 72.0).max(120.0) } else { ui.ctx().screen_rect().height() * 0.7 };
            egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                egui::Grid::new("widget-editor-grid").num_columns(2).spacing([12.0, 6.0]).striped(false).show(ui, |ui| {
                    editor_fields(ui, c);
                });
                ui.add_space(6.0);
                script_section(ui, c, &mut ed.script_tab);
            });

            // Validation
            let mut problems = Vec::new();
            if !c.sub_topic.trim().is_empty() && !valid_filter(c.sub_topic.trim()) {
                problems.push("The state topic is not a valid topic filter.");
            }
            if c.kind.publishes() {
                if !c.pub_topic.trim().is_empty() && !valid_topic(c.pub_topic.trim()) {
                    problems.push("The command topic must not contain # or + wildcards.");
                } else if !valid_topic(c.publish_topic()) && c.on_tap.trim().is_empty() {
                    problems.push("Set a command topic (or a state topic without wildcards), or an \u{201c}on tap\u{201d} script.");
                }
            } else if c.kind.subscribes() && c.sub_topic.trim().is_empty() && c.on_timer.trim().is_empty() {
                problems.push("Set the state topic this widget shows (or give it an \u{201c}on timer\u{201d} script).");
            }
            if !c.on_timer.trim().is_empty() && c.timer_secs < 0.2 {
                problems.push("The timer interval must be at least 0.2 s.");
            }
            for p in &problems {
                ui.colored_label(ui.visuals().error_fg_color, *p);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add_enabled(problems.is_empty(), egui::Button::new("Save")).clicked() {
                    save = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                if !ed.is_new {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Delete widget").clicked() {
                            delete = true;
                        }
                        if chart::persists(&ed.cfg)
                            && ui.button("Clear history").on_hover_text("Forget the points / daily readings kept on disk").clicked()
                        {
                            chart::clear(ed.cfg.id, states.get_mut(&ed.cfg.id));
                        }
                    });
                }
            });
        });
    // The video widget's stream finder: a window of its own, not inside the editor.
    if ed.cfg.kind == Kind::Video {
        browse::window(ctx, &mut ed.cfg.video_url);
    }

    if save {
        let Some(ed) = dui.editor.take() else { return };
        let Some(dash) = dashboards.get_mut(ed.dash) else { return };
        let mut cfg = ed.cfg;
        cfg.sub_topic = cfg.sub_topic.trim().to_string();
        cfg.pub_topic = cfg.pub_topic.trim().to_string();
        cfg.w = cfg.w.clamp(1, dash.columns.max(1));
        cfg.h = cfg.h.max(1);
        let id = cfg.id;
        if let Some(pos) = dash.widgets.iter().position(|w| w.id == id) {
            // Keep the place it has now (it may have been moved meanwhile),
            // unless the new size no longer fits there.
            let (col, row, w, h) = (dash.widgets[pos].col, dash.widgets[pos].row, cfg.w, cfg.h);
            (cfg.col, cfg.row) = (col, row);
            dash.widgets[pos] = cfg;
            if col + w > dash.columns.max(1) || dash.collides(col, row, w, h, id) {
                let slot = dash.free_slot(w, h, id);
                (dash.widgets[pos].col, dash.widgets[pos].row) = slot;
            }
        } else {
            (cfg.col, cfg.row) = dash.free_slot(cfg.w, cfg.h, id);
            dash.widgets.push(cfg);
        }
        states.remove(&id);
        out.push(DashAction::SubsChanged);
        out.push(DashAction::Changed);
        out.push(DashAction::Seed(id));
    } else if delete {
        if let Some(ed) = dui.editor.take() {
            if let Some(dash) = dashboards.get_mut(ed.dash) {
                dash.widgets.retain(|w| w.id != ed.cfg.id);
            }
            states.remove(&ed.cfg.id);
            chart::clear(ed.cfg.id, None);
            out.push(DashAction::SubsChanged);
            out.push(DashAction::Changed);
        }
    } else if close || !open {
        dui.editor = None;
    }
}

fn script_section(ui: &mut egui::Ui, c: &mut WidgetCfg, tab: &mut ScriptTab) {
    bindings_section(ui, c);
    let count = [&c.on_receive, &c.on_display, &c.on_tap, &c.on_timer, &c.on_long].iter().filter(|s| !s.trim().is_empty()).count();
    let title = if count > 0 { format!("Scripts (JavaScript) \u{2013} {count} set") } else { "Scripts (JavaScript)".to_string() };
    egui::CollapsingHeader::new(title).id_salt("scripts").default_open(count > 0).show(ui, |ui| {
        if ui.link("Guide to scripts (Help tab)").clicked() {
            crate::help::request(ui.ctx(), "scripting.md");
        }
        ui.horizontal(|ui| {
            for (t, name, code) in [
                (ScriptTab::Receive, "On receive", &c.on_receive),
                (ScriptTab::Display, "On display", &c.on_display),
                (ScriptTab::Tap, "On tap / send", &c.on_tap),
                (ScriptTab::Timer, "On timer", &c.on_timer),
                (ScriptTab::Long, "On long press", &c.on_long),
            ] {
                if t == ScriptTab::Long && c.kind != Kind::Button {
                    continue;
                }
                let label = if code.trim().is_empty() { name.to_string() } else { format!("{name} \u{25cf}") };
                ui.selectable_value(tab, t, label);
            }
        });
        let (code, help, example) = match tab {
            ScriptTab::Receive => (
                &mut c.on_receive,
                "Runs for every incoming message, before the JSON path. event.payload (text) and event.topic hold it.\n\
                 Change event.payload to transform the value; set event.preventDefault = true to ignore the message.\n\
                 If the new payload has no field at the JSON path (say, a plain number), it is used as it is.",
                "// Celsius in a JSON payload -> Fahrenheit\nvar j = JSON.parse(event.payload);\nevent.payload = (j.temp * 9 / 5 + 32).toFixed(1);",
            ),
            ScriptTab::Display => (
                &mut c.on_display,
                "Runs after a value arrived; event.payload is the value.\n\
                 Set event.text to show something else (text and LED widgets) and event.color\n\
                 (\"#rrggbb\" or red, orange, yellow, green, blue, cyan, gray) to recolor the widget.",
                "var v = Number(event.payload);\nevent.text = v.toFixed(1) + ' \u{b0}C';\nevent.color = v > 30 ? 'red' : (v < 5 ? 'blue' : 'green');",
            ),
            ScriptTab::Tap => (
                &mut c.on_tap,
                "Runs before the widget sends event.payload to event.topic (click, toggle, slider, \u{2026}).\n\
                 Change them, or set event.preventDefault = true to send nothing.",
                "// Send JSON instead of the bare value\nevent.payload = JSON.stringify({ state: event.payload, at: Date.now() });",
            ),
            ScriptTab::Long => (
                &mut c.on_long,
                "Runs when the push button is held down (see \u{201c}Long press\u{201d} above). event.payload is the long-press payload;\n\
                 the result is sent to event.topic unless event.preventDefault is set.",
                "// Toggle a variable and show it on another widget\napp.vars.away = !app.vars.away;\nwidgets.status.text = app.vars.away ? 'Away' : 'Home';\nevent.preventDefault = true;",
            ),
            ScriptTab::Timer => (
                &mut c.on_timer,
                "Runs every few seconds while the program is open; event.payload is the current value.\n\
                 Use app.publish() to send, event.text / event.color to change the display.",
                "// Heartbeat\napp.publish('explorer/heartbeat', new Date().toISOString(), false, 0);",
            ),
        };
        ui.label(RichText::new(help).size(11.5).weak());
        if *tab == ScriptTab::Timer {
            ui.horizontal(|ui| {
                ui.label("Every");
                ui.add(egui::DragValue::new(&mut c.timer_secs).range(0.2..=86_400.0).speed(0.5).suffix(" s"));
            });
        }
        let r = ui.add(
            TextEdit::multiline(code)
                .code_editor()
                .desired_rows(7)
                .desired_width(f32::INFINITY)
                .hint_text(example),
        );
        crate::util::fill_menu(&r, code, &[example.to_string()]);
        ui.horizontal(|ui| {
            if ui.small_button("Insert example").clicked() {
                if !code.trim().is_empty() {
                    code.push('\n');
                }
                code.push_str(example);
            }
            ui.label(
                RichText::new("event.data keeps values between calls \u{b7} app.publish(topic, payload, retain, qos) \u{b7} app.log(\u{2026}) \u{b7} app.lastPayload(topic) \u{b7} app.vars \u{b7} widgets.<name>.visible / .disabled / .title / .text / .color / .value")
                    .size(11.0)
                    .weak(),
            );
        });
    });
}

/// Expressions that drive how the widget looks.
fn bindings_section(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    let count = [&c.bind_color, &c.bind_visible, &c.bind_disabled, &c.bind_title, &c.bind_text].iter().filter(|s| !s.trim().is_empty()).count();
    let title = if count > 0 { format!("Bindings (expressions) \u{2013} {count} set") } else { "Bindings (expressions)".to_string() };
    egui::CollapsingHeader::new(title).id_salt("bindings").default_open(count > 0).show(ui, |ui| {
        ui.label(
            RichText::new(
                "One JavaScript expression each, worked out again for every message and whenever app.vars changes.\n\
                 value = the widget's value (JSON is parsed: value.temp), msg = the whole message, vars = app.vars, widgets.<name>.value.",
            )
            .size(11.5)
            .weak(),
        );
        egui::Grid::new("bindings-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            let row = |ui: &mut egui::Ui, label: &str, v: &mut String, hint: &str| {
                ui.label(label);
                let r = ui.add(TextEdit::singleline(v).code_editor().hint_text(hint).desired_width(320.0));
                let code = hint.split("  (").next().unwrap_or(hint).to_string();
                crate::util::fill_menu(&r, v, &[code]);
                ui.end_row();
            };
            row(ui, "Color", &mut c.bind_color, "value > 30 ? 'red' : 'green'");
            row(ui, "Visible", &mut c.bind_visible, "vars.mode == 'expert'");
            row(ui, "Disabled", &mut c.bind_disabled, "widgets.power.value == 'OFF'");
            row(ui, "Title", &mut c.bind_title, "'Pump ' + (value == 'ON' ? 'running' : 'stopped')");
            row(ui, "Text", &mut c.bind_text, "(value * 1.8 + 32).toFixed(1) + ' \u{b0}F'  (text and LED widgets)");
        });
    });
}

fn text_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(label);
    let r = ui.add(TextEdit::singleline(value).hint_text(hint).desired_width(280.0));
    crate::util::hint_menu(&r, value, hint);
    ui.end_row();
}

fn multi_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(label);
    let r = ui.add(TextEdit::multiline(value).hint_text(hint).desired_width(280.0).desired_rows(4).code_editor());
    crate::util::hint_menu(&r, value, hint);
    ui.end_row();
}

/// The section of the manual's widgets.md about a widget type.
pub fn help_anchor(k: Kind) -> &'static str {
    match k {
        Kind::Button => "push-button",
        Kind::Switch => "switch",
        Kind::Checkbox => "checkbox",
        Kind::Slider => "slider",
        Kind::Knob => "knob",
        Kind::ArcSlider => "circular-slider",
        Kind::Range => "range",
        Kind::Stepper => "number-stepper",
        Kind::Joystick => "joystick",
        Kind::Date => "date-picker",
        Kind::Time => "time-picker",
        Kind::TextInput => "text-input",
        Kind::Combo => "combo-box",
        Kind::Radio => "multi-choice-buttons",
        Kind::Color => "color-picker",
        Kind::Gauge => "gauge",
        Kind::Thermometer => "thermometer",
        Kind::Meter => "analog-meter",
        Kind::Digital => "digital-readout",
        Kind::BarMeter => "led-bar-meter",
        Kind::Energy => "energy-meter",
        Kind::Light => "light-meter",
        Kind::Progress => "progress-bar",
        Kind::Ring => "circular-progress",
        Kind::Text => "text-and-value",
        Kind::Led => "led-indicator",
        Kind::Alarm => "alarm-banner",
        Kind::Status => "status-dot",
        Kind::Badge => "badge",
        Kind::Shape => "icon-and-shape",
        Kind::Spinner => "busy-spinner",
        Kind::Clock => "clock",
        Kind::Chart => "chart",
        Kind::Log => "message-log",
        Kind::Table => "data-table",
        Kind::Timeline => "timeline",
        Kind::Image => "image",
        Kind::Qr => "qr-code",
        Kind::Video => "video-stream",
        Kind::Code => "code-editor",
        Kind::Markdown => "markdown-text",
        Kind::Panel => "panel-and-heading",
        Kind::Divider => "divider",
    }
}

fn editor_fields(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    ui.label("Type");
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("ed-kind").selected_text(c.kind.label()).height(500.0).show_ui(ui, |ui| {
            for g in Kind::GROUPS {
                ui.label(RichText::new(g).small().weak());
                for k in Kind::ALL.into_iter().filter(|k| k.group() == g) {
                    ui.selectable_value(&mut c.kind, k, k.label());
                }
            }
        });
        if ui.button(" ? ").on_hover_text(format!("How to set up and use the {} (opens the Help tab)", c.kind.label())).clicked() {
            crate::help::request(ui.ctx(), &format!("widgets.md#{}", help_anchor(c.kind)));
        }
    });
    ui.end_row();
    text_row(ui, "Title", &mut c.title, "shown at the top of the widget");

    if c.kind.subscribes() {
        let hint = if c.kind == Kind::Log { "e.g. home/#  (wildcards allowed)" } else { "e.g. home/light/state" };
        text_row(ui, "State topic", &mut c.sub_topic, hint);
        text_row(ui, "JSON path", &mut c.json_path, "optional, e.g. sensor.temp or values[0]");
    }
    if c.kind.publishes() {
        let hint = if c.kind.subscribes() { "empty = same as state topic" } else { "e.g. home/doorbell" };
        text_row(ui, "Command topic", &mut c.pub_topic, hint);
    }
    ui.label("QoS");
    ui.horizontal(|ui| {
        for q in 0..=2u8 {
            ui.selectable_value(&mut c.qos, q, q.to_string());
        }
        if c.kind.publishes() {
            ui.checkbox(&mut c.retain, "Retain sent messages");
        }
    });
    ui.end_row();
    if c.kind.publishes() {
        ui.label("Debounce");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut c.debounce_ms).range(0..=60_000).suffix(" ms"));
            ui.label(RichText::new("send only the last value after it settles; 0 = at once").weak());
        });
        ui.end_row();
    }
    text_row(ui, "Script name", &mut c.name, "optional: widgets.<name> in scripts, e.g. pump");
    text_row(ui, "Group", &mut c.group, "optional: widgets with the same group move together");
    ui.label("Opacity");
    ui.horizontal(|ui| {
        ui.add(egui::Slider::new(&mut c.opacity, 0.2..=1.0).fixed_decimals(2));
        if c.kind == Kind::Image {
            ui.add(egui::DragValue::new(&mut c.rotation).range(-360.0..=360.0).suffix("\u{b0}").prefix("rotate "));
        }
    });
    ui.end_row();

    match c.kind {
        Kind::Knob | Kind::ArcSlider | Kind::Range | Kind::Stepper | Kind::Checkbox | Kind::Joystick | Kind::Date | Kind::Time => {
            inputs::editor_rows(ui, c);
        }
        Kind::Clock
        | Kind::Alarm
        | Kind::Status
        | Kind::Badge
        | Kind::Shape
        | Kind::Image
        | Kind::Qr
        | Kind::Table
        | Kind::Timeline
        | Kind::Spinner
        | Kind::Ring
        | Kind::Divider
        | Kind::Panel
        | Kind::Markdown
        | Kind::Code => display::editor_rows(ui, c),
        Kind::Video => video::editor_rows(ui, c),
        Kind::Button => {
            text_row(ui, "Caption", &mut c.label, "text on the button");
            inputs::icon_row(ui, &mut c.icon);
            text_row(ui, "Payload", &mut c.on_payload, "sent when clicked");
            ui.label("Momentary");
            ui.checkbox(&mut c.momentary, "send a second payload on release");
            ui.end_row();
            if c.momentary {
                text_row(ui, "Release payload", &mut c.off_payload, "sent when released");
            } else {
                text_row(ui, "Long-press payload", &mut c.long_payload, "optional: sent instead when held down");
                text_row(ui, "Opens dashboard", &mut c.open_dashboard, "optional: name of a dashboard to show as a pop-up");
                if !c.open_dashboard.trim().is_empty() {
                    multi_row(ui, "Parameters", &mut c.open_params, "name=value, one per line; {name} in that\ndashboard's topics and titles is replaced, e.g.\nroom=kitchen");
                    ui.label("Show as");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut c.open_panel, false, "Window");
                        ui.radio_value(&mut c.open_panel, true, "Panel at the bottom");
                    });
                    ui.end_row();
                }
                ui.label("Long press");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut c.long_ms).range(200..=5000).suffix(" ms"));
                    ui.label(RichText::new("hold time (also runs the \u{201c}on long press\u{201d} script)").weak());
                });
                ui.end_row();
            }
        }
        Kind::Switch | Kind::Led => {
            let (on_name, off_name) =
                if c.kind == Kind::Switch { ("State \u{201c}on\u{201d}", "State \u{201c}off\u{201d}") } else { ("On payload", "Off payload") };
            text_row(ui, on_name, &mut c.on_payload, "ON  (received value meaning on)");
            text_row(ui, off_name, &mut c.off_payload, "OFF  (received value meaning off)");
            if c.kind == Kind::Switch {
                multi_row(ui, "Send when on", &mut c.send_on, "empty = the state value; any text, e.g.\n1  or  set light on  or  {\"power\":true}");
                multi_row(ui, "Send when off", &mut c.send_off, "empty = the state value");
                ui.label("");
                ui.label(
                    RichText::new("Sent exactly as typed. The state values are matched against what arrives on the state topic (after the JSON path, if set).")
                        .size(11.0)
                        .weak(),
                );
                ui.end_row();
            }
            if c.kind == Kind::Led {
                multi_row(ui, "Value names", &mut c.mapping, "received=shown, e.g.\nON=Running\nOFF=Stopped");
            }
        }
        Kind::Slider => {
            range_rows(ui, c, true);
            ui.label("Options");
            ui.horizontal(|ui| {
                ui.checkbox(&mut c.vertical, "Vertical");
                ui.checkbox(&mut c.continuous, "Send while dragging");
            });
            ui.end_row();
            display_rows(ui, c);
            text_row(ui, "Send template", &mut c.pub_template, "{value} or e.g. {\"brightness\":{value}}");
        }
        Kind::Text => {
            display_rows(ui, c);
            multi_row(ui, "Value names", &mut c.mapping, "received=shown, e.g.\n1=Open\n0=Closed");
            ui.label("Font size");
            ui.add(egui::DragValue::new(&mut c.font_size).range(8.0..=120.0));
            ui.end_row();
        }
        Kind::Light => {
            range_rows(ui, c, false);
            ui.label("");
            ui.label(RichText::new("Logarithmic: each step of the scale is ten times brighter. Min must be above 0.").size(11.0).weak());
            ui.end_row();
            text_row(ui, "Unit", &mut c.unit, "lx");
            ui.label("Number");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.decimals).range(-1..=4).prefix("decimals "));
                ui.label(RichText::new("-1 = automatic").weak());
                ui.checkbox(&mut c.si_prefix, "Auto prefix (klx)");
            });
            ui.end_row();
            multi_row(ui, "Levels", &mut c.levels, "lux=description, one per line, e.g.\n400=Office lighting\n10000=Daylight");
            ui.label("");
            if ui.small_button("Typical levels").clicked() {
                c.levels = DEFAULT_LIGHT_LEVELS.into();
            }
            ui.end_row();
        }
        Kind::Gauge | Kind::Thermometer => {
            range_rows(ui, c, false);
            display_rows(ui, c);
            if c.kind == Kind::Gauge {
                ui.label("Pointer");
                ui.checkbox(&mut c.pointer, "Marker and wedge at the value");
                ui.end_row();
            } else {
                ui.label("Style");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut c.classic, "Classic (brass and glass)");
                    ui.checkbox(&mut c.horizontal, "Horizontal").on_hover_text("Lying down, bulb on the left; make the card wide");
                    ui.add_enabled(c.classic, egui::Checkbox::new(&mut c.fahrenheit_scale, "Add a \u{b0}F scale"))
                        .on_hover_text("Values must be in \u{b0}C");
                });
                ui.end_row();
            }
            ui.label("Tick marks");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.ticks).range(0..=20).prefix("divisions "));
                ui.add_enabled(c.ticks > 0, egui::DragValue::new(&mut c.minor_ticks).range(0..=9).prefix("minor "));
                ui.label(RichText::new("0 = none").weak());
            });
            ui.end_row();
            ui.label("Colors");
            ui.checkbox(&mut c.gradient, "Cold \u{2192} hot (blue to red along the range)");
            ui.end_row();
        }
        Kind::Progress => {
            range_rows(ui, c, false);
            display_rows(ui, c);
        }
        Kind::Energy => {
            text_row(ui, "Unit", &mut c.unit, "kWh, Wh, m\u{b3} \u{2026}");
            ui.label("Drums");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.digits).range(1..=12).prefix("whole "));
                let mut d = c.decimals.clamp(0, 4);
                if ui.add(egui::DragValue::new(&mut d).range(0..=4).prefix("decimal (red) ")).changed() {
                    c.decimals = d;
                }
            });
            ui.end_row();
            ui.label("Disc");
            ui.checkbox(&mut c.show_disc, "Spinning disc and power");
            ui.end_row();
            text_row(
                ui,
                "Power JSON path",
                &mut c.power_json_path,
                "optional: field with the actual power in the same message, e.g. power",
            );
            if c.power_json_path.trim().is_empty() {
                ui.label("");
                ui.label(RichText::new("Without it, the power is estimated from how fast the total rises.").size(11.0).weak());
                ui.end_row();
            } else {
                text_row(ui, "Power unit", &mut c.power_unit, "W (or kW, MW)");
            }
            multi_row(
                ui,
                "Extra readings",
                &mut c.extra_fields,
                "optional, fields of the same message, one per line:\nvolts=V\ncurrent=A\nfreq=Hz\npf=PF {value}",
            );
            ui.label("Use bars");
            ui.horizontal(|ui| {
                ui.radio_value(&mut c.energy_bars, String::new(), "None");
                ui.radio_value(&mut c.energy_bars, "days".to_string(), "Per day");
                ui.radio_value(&mut c.energy_bars, "months".to_string(), "Per month");
            });
            ui.end_row();
            if !c.energy_bars.is_empty() {
                ui.label("");
                ui.label(RichText::new("Below the counter (make the widget 3 rows tall). Click them to switch between days and months. Readings are kept on disk.").size(11.0).weak());
                ui.end_row();
            }
            ui.label("This month");
            ui.checkbox(&mut c.show_month, "Show this month's total");
            ui.end_row();
            if c.show_month {
                text_row(ui, "Month topic", &mut c.month_topic, "optional; empty = worked out from the total");
                if !c.month_topic.trim().is_empty() {
                    text_row(ui, "Month JSON path", &mut c.month_json_path, "optional, e.g. energy.month");
                } else {
                    ui.label("");
                    let note = if meter_series(c).is_some() {
                        "Worked out from the readings saved in the history database (History tab): the first month may be incomplete."
                    } else {
                        "Worked out from the day readings kept for this meter."
                    };
                    ui.label(RichText::new(note).size(11.0).weak());
                    ui.end_row();
                }
            }
        }
        Kind::Meter | Kind::Digital | Kind::BarMeter => {
            if c.kind != Kind::Digital {
                range_rows(ui, c, false);
            }
            text_row(ui, "Unit", &mut c.unit, "V, A, W, Hz \u{2026}");
            ui.label("Number");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut c.decimals).range(-1..=8).prefix("decimals "));
                ui.checkbox(&mut c.si_prefix, "Auto prefix (mA, kW \u{2026})");
            });
            ui.end_row();
            multi_row(
                ui,
                "Zones",
                &mut c.zones,
                "from..to=color, one per line, e.g.\n..11.5=red\n11.5..12.2=yellow\n12.2..14.4=green\n14.4..=red",
            );
            match c.kind {
                Kind::Meter => {
                    ui.label("Scale");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut c.ticks).range(1..=20).prefix("divisions "));
                        ui.add(egui::DragValue::new(&mut c.minor_ticks).range(0..=9).prefix("minor "));
                        ui.checkbox(&mut c.int_scale, "Whole numbers")
                            .on_hover_text("Number the scale at round whole values (about as many as the divisions); off splits the range exactly into the divisions");
                    });
                    ui.end_row();
                }
                Kind::Digital => {
                    ui.label("Extras");
                    ui.checkbox(&mut c.show_minmax, "Show min / max since start");
                    ui.end_row();
                }
                _ => {
                    ui.label("Bar");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut c.segments).range(4..=60).prefix("segments "));
                        ui.checkbox(&mut c.vertical, "Vertical");
                        ui.checkbox(&mut c.peak_hold, "Peak hold");
                        ui.checkbox(&mut c.log_scale, "Logarithmic")
                            .on_hover_text("For values spanning several powers of ten (light, sound, radio). Min must be above 0.");
                    });
                    ui.end_row();
                }
            }
        }
        Kind::Chart => chart::editor_rows(ui, c),
        Kind::Log => {
            ui.label("Lines kept");
            ui.add(egui::DragValue::new(&mut c.history).range(2..=2000));
            ui.end_row();
        }
        Kind::TextInput => {
            text_row(ui, "Send template", &mut c.pub_template, "{value} or e.g. {\"text\":\"{value}\"}");
            ui.label("Options");
            ui.horizontal(|ui| {
                ui.checkbox(&mut c.password, "Hide text (password)");
                ui.checkbox(&mut c.clear_button, "Clear button");
                ui.add(egui::DragValue::new(&mut c.max_len).range(0..=10_000).prefix("max length "));
                ui.label(RichText::new("0 = no limit").weak());
            });
            ui.end_row();
        }
        Kind::Combo | Kind::Radio => {
            multi_row(ui, "Choices", &mut c.options, "label=payload, one per line\nLow=1\nHigh=2");
            if c.kind == Kind::Radio {
                ui.label("Style");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut c.radio_list, false, "Segmented buttons");
                    ui.radio_value(&mut c.radio_list, true, "Radio list");
                    ui.add_enabled(c.radio_list, egui::Checkbox::new(&mut c.vertical, "Vertical"));
                });
                ui.end_row();
            }
        }
        Kind::Color => {
            ui.label("Color format");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut c.color_format, ColorFormat::Hex, "#rrggbb");
                ui.selectable_value(&mut c.color_format, ColorFormat::Rgb, "r,g,b");
                ui.selectable_value(&mut c.color_format, ColorFormat::Json, "JSON");
            });
            ui.end_row();
            text_row(ui, "Send template", &mut c.pub_template, "{value}");
        }
    }

    ui.label("Size (cells)");
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut c.w).range(1..=16).prefix("w "));
        ui.label("\u{d7}");
        ui.add(egui::DragValue::new(&mut c.h).range(1..=24).prefix("h "));
    });
    ui.end_row();
    let color_unused = matches!(c.kind, Kind::Log | Kind::Meter | Kind::BarMeter)
        || (c.gradient && matches!(c.kind, Kind::Gauge | Kind::Thermometer));
    if !color_unused {
        ui.label("Color");
        egui::color_picker::color_edit_button_srgb(ui, &mut c.color);
        ui.end_row();
    }
}

fn range_rows(ui: &mut egui::Ui, c: &mut WidgetCfg, with_step: bool) {
    ui.label("Range");
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut c.min).prefix("min ").speed(0.5));
        ui.add(egui::DragValue::new(&mut c.max).prefix("max ").speed(0.5));
        if with_step {
            ui.add(egui::DragValue::new(&mut c.step).prefix("step ").speed(0.1).range(0.0..=f64::MAX));
        }
    });
    ui.end_row();
}

fn display_rows(ui: &mut egui::Ui, c: &mut WidgetCfg) {
    text_row(ui, "Display format", &mut c.format, "{value}, e.g. {value} \u{b0}C");
    ui.label("Decimals");
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut c.decimals).range(-1..=8));
        ui.label(RichText::new("-1 = as received").weak());
    });
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_labels_and_light() {
        assert_eq!(tick_label(-2.5, 2.5), "-2.5");
        assert_eq!(tick_label(2.0, 1.0), "2");
        assert_eq!(tick_label(0.25, 0.25), "0.25");
        assert_eq!(tick_label(-0.0000001, 2.5), "0");
        // 0..5 V in 6 divisions: whole numbers, not 0.833 steps.
        let (m, step) = meter_marks(true, 0.0, 5.0, 6, 1);
        assert_eq!(step, 1.0);
        let majors: Vec<f64> = m.iter().filter(|x| x.1).map(|x| x.0).collect();
        assert_eq!(majors, vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        let (m, step) = meter_marks(true, -3.0, 7.0, 4, 0);
        assert_eq!(step, 2.0);
        assert_eq!(m.iter().map(|x| x.0).collect::<Vec<_>>(), vec![-2.0, 0.0, 2.0, 4.0, 6.0]);
        let (_, step) = meter_marks(false, 0.0, 5.0, 6, 1);
        assert!((step - 5.0 / 6.0).abs() < 1e-9);
        let l = light_levels(DEFAULT_LIGHT_LEVELS);
        assert_eq!(l.iter().rev().find(|(v, _)| 640.0 >= *v).unwrap().1, "Office lighting");
        assert_eq!(l.first().unwrap().1, "Dark");
    }

    #[test]
    fn energy_drums() {
        let p = odo_positions(1234.5, 6, 1);
        assert_eq!(p.len(), 7);
        let digits: Vec<i32> = p.iter().map(|v| v.floor() as i32).collect();
        assert_eq!(digits, [0, 0, 1, 2, 3, 4, 5]);
        // 19.95: the lowest drum is half way from 9 to 0, and the carry
        // turns the units and tens drums by the same half step.
        let p = odo_positions(19.95, 3, 1);
        assert!((p[3] - 9.5).abs() < 1e-6);
        assert!((p[2] - 9.5).abs() < 1e-6);
        assert!((p[1] - 1.5).abs() < 1e-6);
        assert!((p[0] - 0.0).abs() < 1e-6);
        assert_eq!(power_unit("kWh"), "kW");
        assert_eq!(power_unit("Wh"), "W");
        assert_eq!(power_unit("m\u{b3}"), "m\u{b3}/h");
    }

    #[test]
    fn energy_month_and_power() {
        use chrono::TimeZone;
        let mut c = WidgetCfg::new(Kind::Energy, 1);
        c.show_month = true;
        let t = |y, m, d| chrono::Local.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap().timestamp() as f64;
        let mut st = WState::default();
        st.energy_reading(&c, 100.0, t(2026, 11, 20));
        // First month: counted from the first day with a reading.
        assert_eq!(st.month_total(&c, t(2026, 11, 20)), (Some(0.0), Some("2026-11-20".into())));
        st.energy_reading(&c, 101.0, t(2026, 11, 20) + 3600.0);
        assert_eq!(st.power, Some(1.0)); // 1 kWh in one hour = 1 kW
        st.energy_reading(&c, 150.0, t(2026, 11, 30));
        assert_eq!(st.month_total(&c, t(2026, 11, 30)).0, Some(50.0));
        // The next month is complete. Use between two readings counts for the
        // day of the first: the night of the 30th went to November.
        st.energy_reading(&c, 155.0, t(2026, 12, 1));
        st.energy_reading(&c, 160.0, t(2026, 12, 2));
        assert_eq!(st.month_total(&c, t(2026, 12, 2)), (Some(5.0), None));
        st.energy_reading(&c, 161.5, t(2026, 12, 2) + 3600.0);
        assert_eq!(st.month_total(&c, t(2026, 12, 2)), (Some(6.5), None));
        // A month without readings shows nothing yet.
        assert_eq!(st.month_total(&c, t(2027, 1, 5)), (Some(0.0), None));
        // A measured power field wins over the estimate.
        c.json_path = "total".into();
        c.power_json_path = "power".into();
        st.on_message(&c, "t", br#"{"total": 161, "power": 1830}"#, t(2026, 12, 2) + 10.0);
        assert_eq!(st.power_reading(&c, t(2026, 12, 2) + 11.0), Some((1830.0, "W".to_string())));
        st.on_message(&c, "t", br#"{"power": 950}"#, t(2026, 12, 2) + 20.0);
        assert_eq!(st.power_reading(&c, t(2026, 12, 2) + 21.0).unwrap().0, 950.0);
        assert!((disc_speed("W", 1000.0) - 0.6).abs() < 1e-9);
        c.extra_fields = "volts=V\n current = A \n\npf=PF {value}\nmissing=x".into();
        st.on_message(&c, "t", br#"{"total": 162, "volts": 230.4, "current": 7.95, "pf": 0.98}"#, t(2026, 12, 2) + 30.0);
        let shown: Vec<String> = st.extras.iter().flatten().cloned().collect();
        assert_eq!(shown, ["230.4 V", "7.95 A", "PF 0.98"]);
        c.extra_fields.clear();
        c.json_path.clear();
        c.power_json_path.clear();
        // Older settings with a month base still load, and it is not saved again.
        let mut old: WidgetCfg = serde_json::from_str(r#"{"kind":"energy","month_base":{"month":"2026-12","value":3353.6}}"#).unwrap();
        assert!(old.month_base.is_some());
        old.title = "x".into();
        assert!(!serde_json::to_string(&old).unwrap().contains("month_base"));
    }

    #[test]
    fn switch_payloads() {
        let mut c = WidgetCfg::new(Kind::Switch, 1);
        assert_eq!(c.switch_payload(true), "ON");
        c.on_payload = "1".into();
        c.off_payload = "0".into();
        c.send_on = "set light on".into();
        c.send_off = "cmd={value}".into();
        assert_eq!(c.switch_payload(true), "set light on");
        assert_eq!(c.switch_payload(false), "cmd=0");
        assert_eq!(c.state_of(" 1 "), Some(true));
        assert_eq!(c.state_of("0"), Some(false));
    }

    #[test]
    fn zones() {
        let z = parse_zones("..11.5=red\n11.5..12.2=yellow\n12.2..14.4 = green\n14.4..=#0000ff\nnonsense");
        assert_eq!(z.len(), 4);
        assert_eq!(zone_at(&z, 10.0), named_color("red"));
        assert_eq!(zone_at(&z, 12.0), named_color("yellow"));
        assert_eq!(zone_at(&z, 13.0), named_color("green"));
        assert_eq!(zone_at(&z, 20.0), Some(Color32::from_rgb(0, 0, 255)));
    }

    #[test]
    fn measures() {
        let mut c = WidgetCfg::new(Kind::Digital, 1);
        c.unit = "A".into();
        c.decimals = -1;
        c.si_prefix = true;
        assert_eq!(measure_text(&c, 0.0123), ("12.30".into(), "mA".into()));
        assert_eq!(measure_text(&c, 1530.0), ("1.530".into(), "kA".into()));
        c.si_prefix = false;
        c.decimals = 2;
        assert_eq!(measure_string(&c, 12.346), "12.35 A");
    }

    #[test]
    fn seven_segments() {
        assert_eq!(seven_seg_mask('8'), 0x7f);
        assert_eq!(seven_seg_mask('1'), 0b110);
        assert_eq!(seven_seg_mask('?'), 0);
    }
}
