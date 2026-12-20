//! Data model shared between the poller, the store and the UI.

use serde::{Deserialize, Serialize};

/// What kind of peripheral a card represents.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
    #[default]
    Other,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Mouse => "Мышь",
            DeviceKind::Keyboard => "Клавиатура",
            DeviceKind::Headset => "Наушники",
            DeviceKind::Controller => "Геймпад",
            DeviceKind::Other => "Устройство",
        }
    }

    /// Rough guess from a product name when the transport does not tell us.
    pub fn guess(name: &str) -> Self {
        let n = name.to_lowercase();
        if ["mouse", "мышь", "g502", "g304", "g305", "g pro", "superlight", "viper", "deathadder", "basilisk"]
            .iter()
            .any(|k| n.contains(k))
        {
            DeviceKind::Mouse
        } else if ["keyboard", "клавиатур", "keychron", "mx keys", "blackwidow", "huntsman"]
            .iter()
            .any(|k| n.contains(k))
        {
            DeviceKind::Keyboard
        } else if ["headset", "headphone", "airpods", "наушник", "earbud", "arctis", "void", "g435", "g733", "g535", "kraken", "barracuda"]
            .iter()
            .any(|k| n.contains(k))
        {
            DeviceKind::Headset
        } else if ["controller", "gamepad", "геймпад", "xbox", "dualsense", "dualshock", "8bitdo", "joy-con", "pro controller"]
            .iter()
            .any(|k| n.contains(k))
        {
            DeviceKind::Controller
        } else {
            DeviceKind::Other
        }
    }
}

/// One battery reading.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// Charge level, 0..=100.
    pub capacity: u8,
    /// `None` when the device does not tell us.
    pub charging: Option<bool>,
    pub voltage_mv: Option<u16>,
}

impl Reading {
    pub fn new(capacity: u8, charging: Option<bool>) -> Self {
        Self {
            capacity: capacity.min(100),
            charging,
            voltage_mv: None,
        }
    }

    pub fn is_charging(self) -> bool {
        self.charging == Some(true)
    }
}

/// How a raw HID report is requested for a manually calibrated device.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FrameKind {
    Feature,
    Input,
}

fn default_read_length() -> u16 {
    64
}

/// Calibration profile produced by the setup wizard for a device with no known protocol: which
/// collection/report to read, which byte holds the level and how raw values map to 0..100 %.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GenericProfile {
    pub usage_page: u16,
    #[serde(default)]
    pub usage: u16,
    pub report_kind: FrameKind,
    pub report_id: u8,
    #[serde(default = "default_read_length")]
    pub read_length: u16,
    pub byte_offset: usize,
    pub scale_min: u16,
    pub scale_max: u16,
}

impl GenericProfile {
    /// Map a raw byte value onto 0..=100 % using the profile's scale.
    pub fn to_percent(&self, raw: u16) -> u8 {
        if self.scale_max == self.scale_min {
            return raw.min(100) as u8;
        }
        let pct = (raw as f32 - self.scale_min as f32) / (self.scale_max as f32 - self.scale_min as f32) * 100.0;
        pct.round().clamp(0.0, 100.0) as u8
    }
}

/// One raw report captured while probing an unknown device for the setup wizard.
#[derive(Clone, Debug)]
pub struct ProbedFrame {
    pub channel: String,
    pub usage_page: u16,
    pub usage: u16,
    pub kind: FrameKind,
    pub report_id: u8,
    pub read_length: u16,
    pub bytes: Vec<u8>,
}

/// A point in the charge history (unix seconds).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct HistoryPoint {
    pub t: i64,
    pub c: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ch: Option<bool>,
}

/// How a device was discovered — shown as a badge in lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    Usb,
    Receiver { slot: u8 },
    Bluetooth,
    BluetoothLe,
    XInput,
}

impl Connection {
    pub fn label(&self) -> String {
        match self {
            Connection::Usb => "USB".into(),
            Connection::Receiver { slot } => format!("HID++ #{}", slot),
            Connection::Bluetooth => "Bluetooth".into(),
            Connection::BluetoothLe => "Bluetooth LE".into(),
            Connection::XInput => "Xbox".into(),
        }
    }

}

/// A device found during a scan (runtime only; persisted cards live in `TrackedDevice`).
#[derive(Clone, Debug)]
pub struct Discovered {
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub kind: DeviceKind,
    /// Driver id: "hidpp", "bt", "xinput".
    pub driver: &'static str,
    pub supported: bool,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub serial: Option<String>,
    pub connection: Connection,
}

/// Result of one scan for one discovered device.
#[derive(Clone, Debug)]
pub struct ScanEntry {
    pub device: Discovered,
    /// Present this scan (for Bluetooth: link is up; for HID: the handle/route answered).
    pub connected: bool,
    pub reading: Option<Reading>,
    /// Why the read failed (only for tracked devices that were polled).
    pub error: Option<String>,
    /// The receiver/dongle is present and answers, but the wireless device itself is asleep or
    /// did not respond. Treated as "still available with the last known charge" instead of
    /// "offline", so sleeping mice/keyboards do not flip the card and tray icon to empty.
    pub sleeping: bool,
}

/// A card the user has added; persisted in the state file.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TrackedDevice {
    pub id: String,
    /// Product name reported by the device.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub custom_name: Option<String>,
    #[serde(default)]
    pub kind: DeviceKind,
    #[serde(default)]
    pub manufacturer: String,
    #[serde(default)]
    pub driver: String,
    #[serde(default)]
    pub connection: String,
    #[serde(default)]
    pub vid: Option<u16>,
    #[serde(default)]
    pub pid: Option<u16>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    /// Position in manual sort order (lower goes first).
    #[serde(default)]
    pub order: i64,
    #[serde(default)]
    pub last: Option<Reading>,
    /// Unix seconds of the last successful reading.
    #[serde(default)]
    pub last_at: Option<i64>,
    #[serde(default)]
    pub last_error: Option<String>,
    /// Calibration profile for manually configured devices (driver "generic").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<GenericProfile>,
    /// Runtime: seen in the latest scan.
    #[serde(skip)]
    pub connected: bool,
    #[serde(default)]
    pub history: Vec<HistoryPoint>,
    /// Per-device low-battery threshold (%), overrides the global setting when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_threshold: Option<u8>,
}

impl TrackedDevice {
    pub fn from_discovered(d: &Discovered) -> Self {
        Self {
            id: d.id.clone(),
            name: d.name.clone(),
            custom_name: None,
            kind: d.kind,
            manufacturer: d.manufacturer.clone(),
            driver: d.driver.to_string(),
            connection: d.connection.label(),
            vid: d.vid,
            pid: d.pid,
            serial: d.serial.clone(),
            hidden: false,
            order: 0,
            last: None,
            last_at: None,
            last_error: None,
            profile: None,
            connected: false,
            history: Vec::new(),
            low_threshold: None,
        }
    }

    /// Effective low-battery threshold: the device's own value or the global setting.
    pub fn threshold(&self, global: u8) -> u8 {
        self.low_threshold.unwrap_or(global).clamp(5, 95)
    }

    /// Measured charging rate (%/h) over the current charging session (up to three hours back).
    /// Uses the last reading where the level actually changed as the end point, so periodic flat
    /// samples after that change do not stretch the duration and creep the "time to full" value.
    pub fn charge_rate_per_hour_at(&self, now: i64) -> Option<f32> {
        let cutoff = now - 3 * 3600;
        // Only the trailing uninterrupted charging run belongs to the current session.
        let mut pts: Vec<&HistoryPoint> = Vec::new();
        for p in self.history.iter().rev() {
            if p.t < cutoff {
                break;
            }
            if p.ch == Some(true) {
                pts.push(p);
            } else {
                break;
            }
        }
        pts.reverse();
        if pts.len() < 2 {
            return None;
        }
        let end = (1..pts.len()).rev().find(|&i| pts[i].c != pts[i - 1].c)?;
        let first = pts[0];
        let last = pts[end];
        let dt_h = (last.t - first.t) as f32 / 3600.0;
        let gain = last.c as f32 - first.c as f32;
        if dt_h >= 0.03 && gain > 0.0 {
            Some((gain / dt_h).max(0.1))
        } else {
            None
        }
    }

    /// Last moment the device was on charge: a charging flag, or an unflagged rise bigger than a
    /// reading wobble (the same rule as the original Battery Hub).
    pub fn last_charged_at(&self) -> Option<i64> {
        for i in (0..self.history.len()).rev() {
            let p = self.history[i];
            if p.ch == Some(true) {
                return Some(p.t);
            }
            if i > 0 && p.c as i32 - self.history[i - 1].c as i32 > 15 {
                return Some(p.t);
            }
        }
        None
    }

    /// Number of charge sessions (rising edge of charging, or an unflagged jump) in the last `days`.
    pub fn charge_sessions(&self, days: i64, now: i64) -> usize {
        let cutoff = now - days * 24 * 3600;
        let mut count = 0;
        for i in 0..self.history.len() {
            let p = self.history[i];
            if p.t < cutoff {
                continue;
            }
            let prev = if i > 0 { Some(self.history[i - 1]) } else { None };
            let started = match prev {
                Some(prev) => {
                    (p.ch == Some(true) && prev.ch != Some(true)) || (p.c as i32 - prev.c as i32 > 15 && prev.ch != Some(true))
                }
                None => p.ch == Some(true) || p.c >= 99,
            };
            if started {
                count += 1;
            }
        }
        count
    }

    pub fn display_name(&self) -> &str {
        self.custom_name.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&self.name)
    }

    /// Record a successful reading, keeping history compact.
    pub fn apply_reading(&mut self, r: Reading, now: i64) {
        self.last = Some(r);
        self.last_at = Some(now);
        self.last_error = None;
        self.connected = true;

        // Append to history when it is the first point, the level changed, or 10 minutes passed.
        let push = match self.history.last() {
            None => true,
            Some(p) => p.c != r.capacity || p.ch != r.charging || now - p.t >= 600,
        };
        if push {
            self.history.push(HistoryPoint { t: now, c: r.capacity, ch: r.charging });
        }
        // Note: an unchanged reading does NOT move the timestamp of the last history point. That
        // timestamp marks when this level was actually observed/changed; moving it on every poll
        // used to stretch the last interval and make the forecast drift continuously. Flat
        // samples are added only once every 10 minutes (see `push` above).
        // Keep seven days.
        let cutoff = now - 7 * 24 * 3600;
        let drop_to = self.history.iter().position(|p| p.t >= cutoff).unwrap_or(self.history.len().saturating_sub(1));
        if drop_to > 0 {
            self.history.drain(0..drop_to);
        }
    }

    /// Average discharge rate (% per hour) over up to seven days of history: total % lost over the
    /// time spent not charging (the original Battery Hub's drain-rate maths). Intervals touching a
    /// charge are skipped, a small rise counts as reading wobble and cancels the preceding drop, a
    /// larger rise is treated as an unflagged charge, and multi-day gaps (device off) are ignored.
    pub fn drain_rate_per_hour_at(&self, now: i64) -> Option<f32> {
        const WOBBLE: i32 = 15;
        let cutoff = now - 7 * 24 * 3600;
        let pts: Vec<&HistoryPoint> = self.history.iter().filter(|p| p.t >= cutoff).collect();
        if pts.len() < 2 {
            return None;
        }
        // Per-interval contribution (window index, drop in %, duration in hours).
        let mut intervals: Vec<(usize, i32, f32)> = Vec::new();
        for (i, w) in pts.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            if a.ch == Some(true) || b.ch == Some(true) {
                continue;
            }
            let drop = a.c as i32 - b.c as i32;
            let hours = (b.t - a.t) as f32 / 3600.0;
            if drop < -WOBBLE || hours <= 0.0 || hours > 72.0 {
                continue;
            }
            intervals.push((i, drop, hours));
        }
        // Ignore the flat tail after the last actual level change: periodic flat samples while
        // the charge stays the same would otherwise keep stretching total_hours and the forecast
        // would creep on every poll (and saw-tooth right after each step).
        let last_change = intervals.iter().rev().find(|(_, drop, _)| *drop != 0).map(|(i, _, _)| *i)?;
        let mut total_drop = 0.0f32;
        let mut total_hours = 0.0f32;
        for (i, drop, hours) in intervals {
            if i > last_change {
                break;
            }
            total_drop += drop as f32;
            total_hours += hours;
        }
        // Relaxed thresholds (vs. 2 % / 0.25 h) so a fresh device already gets a forecast from a
        // short observation window; larger samples dominate because both sums are accumulative.
        if total_drop < 1.0 || total_hours < 0.05 {
            return None;
        }
        let rate = total_drop / total_hours;
        if rate <= 0.05 {
            None
        } else {
            Some(rate)
        }
    }

    /// True when the discharge forecast comes from real history rather than the typical-rate fallback.
    pub fn forecast_from_history(&self, now: i64) -> bool {
        self.last.map(|r| !r.is_charging()).unwrap_or(false) && self.drain_rate_per_hour_at(now).is_some()
    }

    /// Estimated hours left while discharging. Uses the history drain rate when there is enough of
    /// it, otherwise a typical discharge rate for the device kind (so the forecast is never just a
    /// dash on a freshly added device).
    pub fn hours_left(&self) -> Option<f32> {
        self.hours_left_at(chrono::Utc::now().timestamp())
    }

    pub fn hours_left_at(&self, now: i64) -> Option<f32> {
        let r = self.last?;
        if r.is_charging() {
            return None;
        }
        let rate = self.drain_rate_per_hour_at(now).unwrap_or_else(|| typical_drain_per_hour(self.kind));
        if rate <= 0.05 {
            return None;
        }
        Some((r.capacity as f32 / rate).clamp(0.05, 999.0))
    }

    /// Estimated hours until full while charging: from the charging slope of the last 3 hours when
    /// available, otherwise from a typical charging rate for the device kind.
    pub fn hours_to_full(&self) -> Option<f32> {
        self.hours_to_full_at(chrono::Utc::now().timestamp())
    }

    pub fn hours_to_full_at(&self, now: i64) -> Option<f32> {
        let r = self.last?;
        if !r.is_charging() || r.capacity >= 100 || !self.connected {
            return None;
        }
        let rate = self.charge_rate_per_hour_at(now).unwrap_or_else(|| typical_charge_per_hour(self.kind));
        Some(((100 - r.capacity) as f32 / rate).clamp(0.02, 48.0))
    }
}

/// Typical discharge rate (%/h) when there is not enough history yet. Deliberately conservative.
fn typical_drain_per_hour(kind: DeviceKind) -> f32 {
    match kind {
        DeviceKind::Mouse => 3.0,
        DeviceKind::Keyboard => 1.5,
        DeviceKind::Headset => 6.0,
        DeviceKind::Controller => 8.0,
        DeviceKind::Other => 3.0,
    }
}

/// Typical charging rate (%/h) used until the charging slope is known.
fn typical_charge_per_hour(kind: DeviceKind) -> f32 {
    match kind {
        DeviceKind::Mouse => 30.0,
        DeviceKind::Keyboard => 24.0,
        DeviceKind::Headset => 36.0,
        DeviceKind::Controller => 40.0,
        DeviceKind::Other => 30.0,
    }
}

/// How cards are ordered on the dashboard.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    /// Weakest online devices first.
    #[default]
    Urgent,
    /// User-defined order (drag cards by the grip handle).
    Manual,
}

/// What the system tray shows.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrayMode {
    /// One icon for all devices (the weakest one decides the level).
    #[default]
    List,
    /// A separate battery icon with the percentage for every device.
    PerDevice,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Detailed,
    Compact,
}

/// Overall visual language of the interface.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiStyle {
    /// Classic Aurora Glass look (dark neon glass, pill controls).
    Aurora,
    /// iOS 27 Liquid Glass look: floating translucent capsules, concentric corners, soft depth.
    #[default]
    Ios27,
}

impl UiStyle {
    pub const ALL: [UiStyle; 2] = [UiStyle::Ios27, UiStyle::Aurora];

    pub fn label(self) -> &'static str {
        match self {
            UiStyle::Ios27 => "iOS 27",
            UiStyle::Aurora => "Aurora Glass",
        }
    }

    #[allow(dead_code)]
    pub fn key(self) -> &'static str {
        match self {
            UiStyle::Ios27 => "ios27",
            UiStyle::Aurora => "aurora",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            UiStyle::Ios27 => "Жидкое стекло iOS 27: плавающие капсулы, глубина, настраиваемые цвет и фон",
            UiStyle::Aurora => "Классический Aurora Glass: тёмное неоновое стекло",
        }
    }
}

/// Accent colour of the interface.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Aurora,
    Ocean,
    Emerald,
    Sunset,
    Rose,
    Mono,
    White,
    Black,
}

impl Accent {
    pub const ALL: [Accent; 8] = [
        Accent::Aurora,
        Accent::Ocean,
        Accent::Emerald,
        Accent::Sunset,
        Accent::Rose,
        Accent::Mono,
        Accent::White,
        Accent::Black,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Aurora => "Аврора",
            Accent::Ocean => "Океан",
            Accent::Emerald => "Изумруд",
            Accent::Sunset => "Закат",
            Accent::Rose => "Роза",
            Accent::Mono => "Моно",
            Accent::White => "Белый",
            Accent::Black => "Чёрный",
        }
    }

    #[allow(dead_code)]
    pub fn key(self) -> &'static str {
        match self {
            Accent::Aurora => "aurora",
            Accent::Ocean => "ocean",
            Accent::Emerald => "emerald",
            Accent::Sunset => "sunset",
            Accent::Rose => "rose",
            Accent::Mono => "mono",
            Accent::White => "white",
            Accent::Black => "black",
        }
    }
}

/// Background scene behind the glass panels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    /// iOS 27 Liquid wallpaper: soft blurred colour fields and floating glass orbs.
    #[default]
    Liquid,
    Nebula,
    Aurora,
    Sunset,
    Ocean,
    Minimal,
    Mono,
}

impl Background {
    pub const ALL: [Background; 7] = [
        Background::Liquid,
        Background::Nebula,
        Background::Aurora,
        Background::Sunset,
        Background::Ocean,
        Background::Minimal,
        Background::Mono,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Background::Liquid => "Liquid",
            Background::Nebula => "Туманность",
            Background::Aurora => "Аврора",
            Background::Sunset => "Закат",
            Background::Ocean => "Океан",
            Background::Minimal => "Минимал",
            Background::Mono => "Ч/Б",
        }
    }

    #[allow(dead_code)]
    pub fn key(self) -> &'static str {
        match self {
            Background::Liquid => "liquid",
            Background::Nebula => "nebula",
            Background::Aurora => "aurora",
            Background::Sunset => "sunset",
            Background::Ocean => "ocean",
            Background::Minimal => "minimal",
            Background::Mono => "mono",
        }
    }
}

/// Shape of the tray icons.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrayIconShape {
    #[default]
    Battery,
    Ring,
}

impl TrayIconShape {
    pub const ALL: [TrayIconShape; 2] = [TrayIconShape::Battery, TrayIconShape::Ring];

    pub fn label(self) -> &'static str {
        match self {
            TrayIconShape::Battery => "Батарейка",
            TrayIconShape::Ring => "Кольцо",
        }
    }
}

/// Colouring of the tray icons.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrayColor {
    /// Green / amber / red by charge level, accent-blue while charging.
    #[default]
    Auto,
    /// The active accent colour.
    Accent,
    /// Black-and-white (light monochrome glyph).
    Mono,
}

impl TrayColor {
    pub const ALL: [TrayColor; 3] = [TrayColor::Auto, TrayColor::Accent, TrayColor::Mono];

    pub fn label(self) -> &'static str {
        match self {
            TrayColor::Auto => "По уровню",
            TrayColor::Accent => "Акцент",
            TrayColor::Mono => "Ч/Б",
        }
    }
}

/// Visual style of the charge panel on the taskbar next to the clock.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarStyle {
    /// Black "Dynamic Island" capsule with a green activity LED and green charging indicator.
    #[default]
    DynamicIsland,
    /// iOS 27 Liquid Glass capsule (tinted gradient glass, bright rim, soft shadow).
    LiquidGlass,
    /// Transparent at rest, soft glass pill only on hover (classic Aurora Glass behaviour).
    Blend,
}

impl TaskbarStyle {
    pub const ALL: [TaskbarStyle; 3] = [TaskbarStyle::DynamicIsland, TaskbarStyle::LiquidGlass, TaskbarStyle::Blend];

    pub fn label(self) -> &'static str {
        match self {
            TaskbarStyle::DynamicIsland => "Dynamic Island",
            TaskbarStyle::LiquidGlass => "Liquid Glass",
            TaskbarStyle::Blend => "Прозрачная",
        }
    }
}

/// Colour of the taskbar charge panel capsule.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarTint {
    /// Deep black / graphite capsule (as in the Dynamic Island reference).
    #[default]
    Black,
    /// Capsule tinted with the active accent colour.
    Accent,
}

impl TaskbarTint {
    pub const ALL: [TaskbarTint; 2] = [TaskbarTint::Black, TaskbarTint::Accent];

    pub fn label(self) -> &'static str {
        match self {
            TaskbarTint::Black => "Чёрная",
            TaskbarTint::Accent => "В цвет акцента",
        }
    }
}

/// How much the tray tooltip shows.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrayTooltip {
    /// The list of devices with their charge (shared icon) / device and charge (per-device).
    #[default]
    Full,
    /// Only the weakest device ("Battery Hub — 18%: Sony WH-1000XM5").
    Compact,
    /// Just the app name.
    Minimal,
}

impl TrayTooltip {
    pub const ALL: [TrayTooltip; 3] = [TrayTooltip::Full, TrayTooltip::Compact, TrayTooltip::Minimal];

    pub fn label(self) -> &'static str {
        match self {
            TrayTooltip::Full => "Подробная",
            TrayTooltip::Compact => "Краткая",
            TrayTooltip::Minimal => "Минимум",
        }
    }
}

/// What a single left click on a tray icon does (double click always opens the window).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrayClick {
    #[default]
    Window,
    Settings,
    Refresh,
    Nothing,
}

impl TrayClick {
    pub const ALL: [TrayClick; 4] = [TrayClick::Window, TrayClick::Settings, TrayClick::Refresh, TrayClick::Nothing];

    pub fn label(self) -> &'static str {
        match self {
            TrayClick::Window => "Открыть окно",
            TrayClick::Settings => "Настройки",
            TrayClick::Refresh => "Обновить",
            TrayClick::Nothing => "Ничего",
        }
    }
}

/// Speed of the animated background.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnimSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
}

/// Interface language.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    #[default]
    Ru,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Ru, Lang::En];

    pub fn label(self) -> &'static str {
        match self {
            Lang::Ru => "Русский",
            Lang::En => "English",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub poll_interval_sec: u64,
    pub theme: ThemePref,
    pub density: Density,
    pub reduce_motion: bool,
    pub tray_enabled: bool,
    pub tray_mode: TrayMode,
    pub close_to_tray: bool,
    pub sort_mode: SortMode,
    pub notify_enabled: bool,
    pub notify_threshold: u8,
    pub launch_at_login: bool,
    pub start_minimized: bool,
    /// Overall visual style (iOS 27 Liquid Glass or classic Aurora Glass).
    pub style: UiStyle,
    /// Accent colour of buttons, chips and highlights.
    pub accent: Accent,
    /// Background scene behind the panels.
    pub background: Background,
    /// Glass (translucent) panels; off = solid opaque surfaces.
    pub glass: bool,
    /// Floating sparkles in the background.
    pub particles: bool,
    /// Speed of the animated background.
    pub anim_speed: AnimSpeed,
    /// Tray icon shape.
    pub tray_icon_shape: TrayIconShape,
    /// Tray icon colouring.
    pub tray_color: TrayColor,
    /// Tray tooltip detail.
    pub tray_tooltip: TrayTooltip,
    /// Action of a single left click on a tray icon.
    pub tray_click: TrayClick,
    /// Per-device mode: hide icons of devices that are off/offline.
    pub tray_hide_offline: bool,
    /// Tray menu: show the "Обновить заряд" item.
    pub tray_menu_refresh: bool,
    /// Tray menu: list the devices with their charge.
    pub tray_menu_devices: bool,
    /// Show device icons and percentages in a small panel on the taskbar next to the clock.
    pub taskbar_widget: bool,
    /// Visual style of the taskbar charge panel (Dynamic Island / Liquid Glass / transparent).
    pub taskbar_style: TaskbarStyle,
    /// Capsule colour of the taskbar charge panel (black or accent-tinted).
    pub taskbar_tint: TaskbarTint,
    /// Show the green activity LED in the Dynamic Island capsule.
    pub taskbar_led: bool,
    /// Forecast notifications ("will run out in 30 min", "will be full in 15 min").
    pub forecast_notify: bool,
    /// Quiet hours: suppress notification toasts in the time window below.
    pub quiet_hours: bool,
    /// Quiet hours start (local hour 0..23, inclusive).
    pub quiet_start: u8,
    /// Quiet hours end (local hour 0..23, exclusive).
    pub quiet_end: u8,
    /// Compact "rings only" view of the dashboard.
    pub mini_mode: bool,
    /// Interface language.
    pub language: Lang,
}

impl Settings {
    /// True when notification toasts should be suppressed right now (quiet hours).
    pub fn is_quiet_at(&self, now: i64) -> bool {
        use chrono::Timelike;
        if !self.quiet_hours {
            return false;
        }
        let Some(dt) = chrono::DateTime::from_timestamp(now, 0) else { return false };
        let h = dt.with_timezone(&chrono::Local).hour() as u8;
        let (start, end) = (self.quiet_start % 24, self.quiet_end % 24);
        if start == end {
            return false;
        }
        if start < end {
            h >= start && h < end
        } else {
            h >= start || h < end
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            poll_interval_sec: 60,
            theme: ThemePref::System,
            density: Density::Detailed,
            reduce_motion: false,
            tray_enabled: true,
            tray_mode: TrayMode::List,
            close_to_tray: true,
            sort_mode: SortMode::Urgent,
            notify_enabled: true,
            notify_threshold: 20,
            launch_at_login: false,
            start_minimized: false,
            style: UiStyle::Ios27,
            accent: Accent::Aurora,
            background: Background::Liquid,
            glass: true,
            particles: true,
            anim_speed: AnimSpeed::Normal,
            tray_icon_shape: TrayIconShape::Battery,
            tray_color: TrayColor::Auto,
            tray_tooltip: TrayTooltip::Full,
            tray_click: TrayClick::Window,
            tray_hide_offline: false,
            tray_menu_refresh: true,
            tray_menu_devices: true,
            taskbar_widget: true,
            taskbar_style: TaskbarStyle::DynamicIsland,
            taskbar_tint: TaskbarTint::Black,
            taskbar_led: true,
            forecast_notify: true,
            quiet_hours: false,
            quiet_start: 23,
            quiet_end: 8,
            mini_mode: false,
            language: Lang::Ru,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct PersistedState {
    pub devices: Vec<TrackedDevice>,
    pub settings: Settings,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(kind: DeviceKind, history: Vec<(i64, u8, Option<bool>)>) -> TrackedDevice {
        let mut d = TrackedDevice {
            id: "t".into(),
            name: "Test".into(),
            custom_name: None,
            kind,
            manufacturer: String::new(),
            driver: String::new(),
            connection: String::new(),
            vid: None,
            pid: None,
            serial: None,
            hidden: false,
            order: 0,
            last: None,
            last_at: None,
            last_error: None,
            profile: None,
            connected: true,
            history: Vec::new(),
            low_threshold: None,
        };
        d.history = history.into_iter().map(|(t, c, ch)| HistoryPoint { t, c, ch }).collect();
        d
    }

    #[test]
    fn forecast_fallback_and_history() {
        let now = 1_700_000_000i64;
        // Single reading: typical-rate fallback (mouse 3 %/h → 60 % = 20 h), never a dash.
        let mut m = dev(DeviceKind::Mouse, vec![(now - 10, 60, Some(false))]);
        m.last = Some(Reading::new(60, Some(false)));
        assert!(!m.forecast_from_history(now));
        let h = m.hours_left_at(now).unwrap();
        assert!((h - 20.0).abs() < 0.01, "got {h}");

        // 10 % drop over 5 h → 2 %/h → 60 % = 30 h (history wins over the typical rate).
        let mut m = dev(DeviceKind::Mouse, vec![(now - 5 * 3600, 70, Some(false)), (now, 60, Some(false))]);
        m.last = Some(Reading::new(60, Some(false)));
        assert!(m.forecast_from_history(now));
        let h = m.hours_left_at(now).unwrap();
        assert!((h - 30.0).abs() < 0.01, "got {h}");

        // A wobble between two steps (55 → 45 → 55) cancels itself and gives no drain rate.
        let hist = vec![(now - 2 * 3600, 55, None), (now - 3600, 45, None), (now, 55, None)];
        let wob = dev(DeviceKind::Mouse, hist);
        assert!(wob.drain_rate_per_hour_at(now).is_none());

        // Charging: a single reading falls back to the typical rate (keyboard 24 %/h; 80 % → 0.83 h).
        let mut c = dev(DeviceKind::Keyboard, vec![(now - 30, 80, Some(true))]);
        c.last = Some(Reading::new(80, Some(true)));
        let h = c.hours_to_full_at(now).unwrap();
        assert!((h - 20.0 / 24.0).abs() < 0.01, "got {h}");

        // Charging slope: +10 % over 20 min → 30 %/h → 20 % left = 0.67 h.
        let mut c = dev(DeviceKind::Keyboard, vec![(now - 1200, 70, Some(true)), (now, 80, Some(true))]);
        c.last = Some(Reading::new(80, Some(true)));
        let h = c.hours_to_full_at(now).unwrap();
        assert!((h - 20.0 / 30.0).abs() < 0.01, "got {h}");

        // Full while charging: no time-to-full; offline charging: stale flag ignored.
        let mut full = dev(DeviceKind::Mouse, vec![]);
        full.last = Some(Reading::new(100, Some(true)));
        assert!(full.hours_to_full_at(now).is_none());
        let mut off = dev(DeviceKind::Mouse, vec![]);
        off.last = Some(Reading::new(50, Some(true)));
        off.connected = false;
        assert!(off.hours_to_full_at(now).is_none());
        assert!(off.hours_left_at(now).is_none());
    }

    #[test]
    fn forecast_is_stable_between_level_changes() {
        // Discharge: 80% -> 70% over 2 h (5 %/h). Repeated unchanged polls (including flat samples
        // every 10 minutes) must not move the forecast.
        let t0 = 1_700_000_000i64;
        let mut d = dev(DeviceKind::Mouse, vec![]);
        d.apply_reading(Reading::new(80, Some(false)), t0);
        d.apply_reading(Reading::new(70, Some(false)), t0 + 2 * 3600);
        let base = d.hours_left_at(t0 + 2 * 3600).unwrap();
        assert!((base - 14.0).abs() < 0.01, "got {base}");
        for k in 1..=45 {
            let t = t0 + 2 * 3600 + k * 60;
            d.apply_reading(Reading::new(70, Some(false)), t);
            let h = d.hours_left_at(t).unwrap();
            assert!((h - base).abs() < 0.001, "прогноз разряда уплыл на +{k} мин: {base} -> {h}");
        }
        // Only a real level change updates it: 60% after another 2 h → 20 % over 4 h → 12 h.
        d.apply_reading(Reading::new(60, Some(false)), t0 + 4 * 3600);
        let h = d.hours_left_at(t0 + 4 * 3600).unwrap();
        assert!((h - 12.0).abs() < 0.01, "got {h}");

        // Charging: 60% -> 70% over 20 min (30 %/h), then unchanged polls for 40 minutes.
        let t0 = 1_700_100_000i64;
        let mut c = dev(DeviceKind::Keyboard, vec![]);
        c.apply_reading(Reading::new(60, Some(true)), t0);
        c.apply_reading(Reading::new(70, Some(true)), t0 + 20 * 60);
        let base = c.hours_to_full_at(t0 + 20 * 60).unwrap();
        assert!((base - 1.0).abs() < 0.01, "got {base}");
        for k in 1..=40 {
            let t = t0 + 20 * 60 + k * 60;
            c.apply_reading(Reading::new(70, Some(true)), t);
            let h = c.hours_to_full_at(t).unwrap();
            assert!((h - base).abs() < 0.001, "прогноз зарядки уплыл на +{k} мин: {base} -> {h}");
        }

        // Real-world case (ATK mouse, step-wise 65% -> 55%): the flat time before the step counts
        // once, and later unchanged polls / flat samples do not change the forecast.
        let now = 1_700_200_000i64;
        let mut a = dev(
            DeviceKind::Mouse,
            vec![
                (now - 201 * 60, 65, Some(false)),
                (now - 60 * 60, 65, Some(false)),
                (now - 48 * 60, 55, Some(false)),
                (now - 1 * 60, 55, Some(false)),
            ],
        );
        a.last = Some(Reading::new(55, Some(false)));
        let rate = a.drain_rate_per_hour_at(now).unwrap();
        // 10 % lost over (201 - 48) min = 2.55 h -> 3.92 %/h (the trailing flat minute is ignored).
        let want_rate = 10.0 / (153.0 / 60.0);
        assert!((rate - want_rate).abs() < 0.01, "rate {rate} != {want_rate}");
        let h0 = a.hours_left_at(now).unwrap();
        for k in 1..=30 {
            let t = now + k * 60;
            a.apply_reading(Reading::new(55, Some(false)), t);
            let h = a.hours_left_at(t).unwrap();
            assert!((h - h0).abs() < 0.001, "forecast changed at +{k} min: {h0} -> {h}");
        }
    }

    #[test]
    fn per_device_threshold_sessions_and_quiet_hours() {
        // Per-device low threshold overrides the global one.
        let mut m = dev(DeviceKind::Mouse, vec![]);
        assert_eq!(m.threshold(20), 20);
        m.low_threshold = Some(30);
        assert_eq!(m.threshold(20), 30);
        m.low_threshold = None;
        assert_eq!(m.threshold(15), 15);

        // Charge sessions: charging runs inside the window are counted once; old ones are ignored.
        let now = 1_700_000_000i64;
        let hist = vec![
            (now - 8 * 86_400, 50, Some(true)),    // outside 7 days
            (now - 2 * 86_400, 40, Some(false)),
            (now - 2 * 86_400 + 600, 42, Some(true)), // session 1 starts
            (now - 2 * 86_400 + 1200, 44, Some(true)),
            (now - 86_400, 50, Some(false)),          // idle (one reading, not enough to look like charging)
            (now - 86_400 + 300, 51, Some(false)),
            (now - 3600, 60, Some(true)),             // session 2 starts
            (now - 1800, 65, Some(true)),
            (now, 65, Some(true)),
        ];
        let d = dev(DeviceKind::Mouse, hist);
        assert_eq!(d.charge_sessions(7, now), 2);
        assert_eq!(d.last_charged_at(), Some(now));

        // Quiet hours: window containing the current local hour suppresses toasts; another window doesn't.
        let hour = {
            let dt = chrono::DateTime::from_timestamp(now, 0).unwrap().with_timezone(&chrono::Local);
            use chrono::Timelike;
            dt.hour() as u8
        };
        let mut s = Settings::default();
        assert!(!s.is_quiet_at(now));
        s.quiet_hours = true;
        s.quiet_start = hour;
        s.quiet_end = (hour + 1) % 24;
        assert!(s.is_quiet_at(now));
        s.quiet_start = (hour + 2) % 24;
        s.quiet_end = (hour + 3) % 24;
        assert!(!s.is_quiet_at(now));
        // Equal start/end disables the window instead of muting all day.
        s.quiet_start = 5;
        s.quiet_end = 5;
        assert!(!s.is_quiet_at(now));
    }

    #[test]
    fn ios27_style_defaults_and_round_trip() {
        let s = Settings::default();
        assert_eq!(s.style, UiStyle::Ios27);
        assert_eq!(s.background, Background::Liquid);
        assert_eq!(Background::ALL[0], Background::Liquid);
        assert_eq!(UiStyle::ALL, [UiStyle::Ios27, UiStyle::Aurora]);
        // Old state files without `style`/`background` migrate to the iOS 27 look and keep the
        // rest of the user's settings.
        let old: Settings = serde_json::from_str("{\"accent\":\"ocean\",\"glass\":false}").unwrap();
        assert_eq!(old.style, UiStyle::Ios27);
        assert_eq!(old.background, Background::Liquid);
        assert_eq!(old.accent, Accent::Ocean);
        assert!(!old.glass);
        // Taskbar panel defaults to the black Dynamic Island capsule with its green LED.
        assert_eq!(s.taskbar_style, TaskbarStyle::DynamicIsland);
        assert_eq!(s.taskbar_tint, TaskbarTint::Black);
        assert!(s.taskbar_led);
        assert_eq!(old.taskbar_style, TaskbarStyle::DynamicIsland);
        let mut island = s.clone();
        island.taskbar_style = TaskbarStyle::LiquidGlass;
        island.taskbar_tint = TaskbarTint::Accent;
        island.taskbar_led = false;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&island).unwrap()).unwrap();
        assert_eq!((back.taskbar_style, back.taskbar_tint, back.taskbar_led), (TaskbarStyle::LiquidGlass, TaskbarTint::Accent, false));
        // Serialization keeps the chosen style and background.
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"style\":\"ios27\""), "{json}");
        assert!(json.contains("\"background\":\"liquid\""), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!((back.style, back.background), (UiStyle::Ios27, Background::Liquid));
        let mut aurora = s.clone();
        aurora.style = UiStyle::Aurora;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&aurora).unwrap()).unwrap();
        assert_eq!(back.style, UiStyle::Aurora);
    }
}
