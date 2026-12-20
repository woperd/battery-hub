//! System tray icons: either one shared battery/ring glyph for the weakest device, or a separate
//! icon with the percentage for every device. Shape (battery / ring), colouring (by level / accent /
//! black-and-white), tooltip detail, click action and context-menu items are configurable.

use crate::i18n;
use crate::model::{Lang, Settings, TrackedDevice, TrayColor, TrayIconShape, TrayMode, TrayTooltip};
use crate::theme::palette_for;
use crate::widgets::charge_color;
use eframe::egui::Color32;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use tray_icon::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum TrayMsg {
    Show,
    Settings,
    Refresh,
    Click,
    Quit,
}

/// Wakes the egui event loop from tray/menu callbacks (runs on whatever thread delivers them).
pub type TrayWake = Arc<dyn Fn() + Send + Sync + 'static>;

const ID_SHOW: &str = "bh.show";
const ID_SETTINGS: &str = "bh.settings";
const ID_REFRESH: &str = "bh.refresh";
const ID_QUIT: &str = "bh.quit";

pub struct Tray {
    list: Option<TrayIcon>,
    list_menu_key: String,
    list_icon_key: String,
    list_tooltip: String,
    per_device: HashMap<String, TrayIcon>,
    per_device_menu_key: String,
    per_device_keys: HashMap<String, (String, String)>,
}

/// Identifies everything the shared tray icon pixels depend on, so the icon is only re-rendered
/// and pushed to Explorer when something actually changed.
fn list_icon_key(devices: &[TrackedDevice], s: &Settings) -> String {
    let worst = worst_of(devices)
        .map(|(_, r)| format!("{}:{}", r.capacity, r.is_charging()))
        .unwrap_or_else(|| format!("none:{}", devices.iter().any(|d| !d.hidden)));
    format!(
        "{}|{:?}|{:?}|{:?}|{:?}|{:?}",
        worst, s.tray_icon_shape, s.tray_color, s.accent, s.background, s.tray_tooltip
    )
}

fn device_icon_key(dev: &TrackedDevice, s: &Settings) -> String {
    let r = dev.last;
    format!(
        "{}:{}:{}|{:?}|{:?}|{:?}|{:?}",
        dev.connected,
        r.map(|r| r.capacity).unwrap_or(255),
        r.map(|r| r.is_charging()).unwrap_or(false),
        s.tray_icon_shape,
        s.tray_color,
        s.accent,
        s.background
    )
}

fn clip_tooltip(mut text: String) -> String {
    // Windows tray tooltips are limited to 127 characters.
    if text.chars().count() > 127 {
        text = text.chars().take(124).collect::<String>() + "...";
    }
    text
}

fn build_menu(devices: &[TrackedDevice], s: &Settings) -> Option<Menu> {
    let lang = s.language;
    let show = MenuItem::with_id(ID_SHOW, i18n::tr(lang, "Открыть Battery Hub"), true, None);
    let settings = MenuItem::with_id(ID_SETTINGS, i18n::tr(lang, "Настройки…"), true, None);
    let refresh = MenuItem::with_id(ID_REFRESH, i18n::tr(lang, "Обновить заряд"), true, None);
    let quit = MenuItem::with_id(ID_QUIT, i18n::tr(lang, "Выход"), true, None);
    let mut dev_items: Vec<MenuItem> = Vec::new();
    if s.tray_menu_devices {
        for d in devices.iter().filter(|d| !d.hidden) {
            if d.last.is_none() && !d.connected {
                continue;
            }
            let name = truncate_chars(&d.display_name(), 26);
            dev_items.push(MenuItem::with_id(ID_SHOW, format!("{name} — {}", device_state(d, lang)), true, None));
        }
    }
    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    let mut refs: Vec<&dyn IsMenuItem> = Vec::new();
    refs.push(&show);
    refs.push(&settings);
    if s.tray_menu_refresh {
        refs.push(&refresh);
    }
    if !dev_items.is_empty() {
        refs.push(&sep1);
        for it in &dev_items {
            refs.push(it);
        }
    }
    refs.push(&sep2);
    refs.push(&quit);
    Menu::with_items(&refs).ok()
}

fn make_tray(id: &str, icon: Icon, tooltip: &str, devices: &[TrackedDevice], s: &Settings) -> Option<TrayIcon> {
    let menu = build_menu(devices, s)?;
    TrayIconBuilder::new()
        .with_id(id)
        .with_menu(Box::new(menu))
        .with_tooltip(tooltip)
        .with_icon(icon)
        .build()
        .ok()
}

fn menu_key(devices: &[TrackedDevice], s: &Settings) -> String {
    let mut key = format!("{}|{}|{:?}|", s.tray_menu_refresh, s.tray_menu_devices, s.language);
    if s.tray_menu_devices {
        for d in devices.iter().filter(|d| !d.hidden) {
            key.push_str(&format!(
                "{}:{}:{}:{}:{}:{};",
                d.display_name(),
                d.last.map(|r| r.capacity as i16).unwrap_or(-1),
                d.connected,
                d.last.map(|r| r.is_charging()).unwrap_or(false),
                d.hours_left().map(|h| (h * 6.0).round() as i64).unwrap_or(-1),
                d.hours_to_full().map(|h| (h * 6.0).round() as i64).unwrap_or(-1)
            ));
        }
    }
    key
}

impl Tray {
    /// Create the tray state and install the global menu/click handlers. No polling thread is
    /// needed: the handlers only run when the user actually interacts with the tray and they wake
    /// the egui event loop through `wake`.
    pub fn create(wake: TrayWake) -> Option<(Tray, Receiver<TrayMsg>, Sender<TrayMsg>)> {
        let (tx, rx): (Sender<TrayMsg>, Receiver<TrayMsg>) = mpsc::channel();
        let menu_tx = tx.clone();
        let menu_wake = wake.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            let msg = match ev.id.0.as_str() {
                ID_SHOW => Some(TrayMsg::Show),
                ID_SETTINGS => Some(TrayMsg::Settings),
                ID_REFRESH => Some(TrayMsg::Refresh),
                ID_QUIT => Some(TrayMsg::Quit),
                _ => None,
            };
            if let Some(msg) = msg {
                let _ = menu_tx.send(msg);
                menu_wake();
            }
        })));
        let tray_tx = tx.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            let msg = match ev {
                // single left click: configurable action; double click always opens the window
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                    Some(TrayMsg::Click)
                }
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => Some(TrayMsg::Show),
                _ => None,
            };
            if let Some(msg) = msg {
                let _ = tray_tx.send(msg);
                wake();
            }
        }));
        let tray = Tray {
            list: None,
            list_menu_key: String::new(),
            list_icon_key: String::new(),
            list_tooltip: String::new(),
            per_device: HashMap::new(),
            per_device_menu_key: String::new(),
            per_device_keys: HashMap::new(),
        };
        Some((tray, rx, tx))
    }

    /// Synchronise tray icons, tooltips and menus with the current devices and settings.
    /// Icons, tooltips and menus are only pushed to Explorer when their content actually changed.
    pub fn update(&mut self, devices: &[TrackedDevice], s: &Settings) {
        if !s.tray_enabled {
            self.list.take();
            self.per_device.clear();
            self.list_menu_key.clear();
            self.list_icon_key.clear();
            self.list_tooltip.clear();
            self.per_device_menu_key.clear();
            self.per_device_keys.clear();
            return;
        }
        let mkey = menu_key(devices, s);
        match s.tray_mode {
            TrayMode::List => {
                self.per_device.clear();
                self.per_device_menu_key.clear();
                self.per_device_keys.clear();
                let tip = tooltip_text(devices, s);
                let ikey = list_icon_key(devices, s);
                match &self.list {
                    Some(t) => {
                        if self.list_icon_key != ikey {
                            if let Some(icon) =
                                Icon::from_rgba(render_icon_rgba_with(devices, s), ICON_SIZE as u32, ICON_SIZE as u32).ok()
                            {
                                let _ = t.set_icon(Some(icon));
                                self.list_icon_key = ikey;
                            }
                        }
                        if self.list_tooltip != tip {
                            let _ = t.set_tooltip(Some(tip.clone()));
                            self.list_tooltip = tip;
                        }
                        if self.list_menu_key != mkey {
                            if let Some(menu) = build_menu(devices, s) {
                                t.set_menu(Some(Box::new(menu)));
                                self.list_menu_key = mkey;
                            }
                        }
                    }
                    None => {
                        let Some(icon) = Icon::from_rgba(render_icon_rgba_with(devices, s), ICON_SIZE as u32, ICON_SIZE as u32).ok() else {
                            return;
                        };
                        if let Some(t) = make_tray("bh-list", icon, &tip, devices, s) {
                            self.list = Some(t);
                            self.list_menu_key = mkey;
                            self.list_icon_key = ikey;
                            self.list_tooltip = tip;
                        }
                    }
                }
            }
            TrayMode::PerDevice => {
                self.list.take();
                self.list_menu_key.clear();
                self.list_icon_key.clear();
                self.list_tooltip.clear();
                let visible: Vec<&TrackedDevice> = devices
                    .iter()
                    .filter(|d| !d.hidden && (!s.tray_hide_offline || (d.connected && d.last.is_some())))
                    .collect();
                let mut alive_ids: HashSet<String> = HashSet::new();
                for dev in &visible {
                    alive_ids.insert(dev.id.clone());
                    let tip = device_tooltip(dev, s);
                    let ikey = device_icon_key(dev, s);
                    if let Some(t) = self.per_device.get(&dev.id) {
                        let (old_icon, old_tip) = self.per_device_keys.get(&dev.id).cloned().unwrap_or_default();
                        let mut new_icon = old_icon;
                        let mut new_tip = old_tip;
                        if new_icon != ikey {
                            if let Some(icon) =
                                Icon::from_rgba(render_device_icon_rgba_with(dev, s), ICON_SIZE as u32, ICON_SIZE as u32).ok()
                            {
                                let _ = t.set_icon(Some(icon));
                                new_icon = ikey;
                            }
                        }
                        if new_tip != tip {
                            let _ = t.set_tooltip(Some(tip.clone()));
                            new_tip = tip;
                        }
                        if self.per_device_keys.get(&dev.id).is_none_or(|(a, b)| a != &new_icon || b != &new_tip) {
                            self.per_device_keys.insert(dev.id.clone(), (new_icon, new_tip));
                        }
                    } else if let Some(icon) =
                        Icon::from_rgba(render_device_icon_rgba_with(dev, s), ICON_SIZE as u32, ICON_SIZE as u32).ok()
                    {
                        let key = format!("bh-dev-{}", dev.id);
                        if let Some(t) = make_tray(&key, icon, &tip, devices, s) {
                            self.per_device.insert(dev.id.clone(), t);
                            self.per_device_keys.insert(dev.id.clone(), (ikey, tip));
                        }
                    }
                }
                self.per_device.retain(|id, _| alive_ids.contains(id));
                self.per_device_keys.retain(|id, _| alive_ids.contains(id));
                if self.per_device_menu_key != mkey && !self.per_device.is_empty() {
                    for t in self.per_device.values() {
                        if let Some(menu) = build_menu(devices, s) {
                            t.set_menu(Some(Box::new(menu)));
                        }
                    }
                    self.per_device_menu_key = mkey;
                }
            }
        }
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Short duration for tray forecast text: "45 мин" / "2 ч 10 мин" (EN: "45 min" / "2 h 10 min").
fn short_duration(hours: f32, lang: Lang) -> String {
    let m = (hours * 60.0).round().max(1.0) as i64;
    match lang {
        Lang::En => {
            if m >= 60 {
                format!("{} h {} min", m / 60, m % 60)
            } else {
                format!("{m} min")
            }
        }
        Lang::Ru => {
            if m >= 60 {
                format!("{} ч {} мин", m / 60, m % 60)
            } else {
                format!("{m} мин")
            }
        }
    }
}

/// Forecast suffix for a device line: " · осталось ~2 ч 10 мин" / " · до 100% ~25 мин".
fn forecast_suffix(dev: &TrackedDevice, lang: Lang) -> String {
    let Some(r) = dev.last else { return String::new() };
    if !dev.connected {
        return String::new();
    }
    if r.is_charging() {
        if r.capacity >= 100 {
            return String::new();
        }
        match dev.hours_to_full() {
            Some(h) => format!(" · {} ~{}", i18n::tr(lang, "до 100%"), short_duration(h, lang)),
            None => String::new(),
        }
    } else {
        match dev.hours_left() {
            Some(h) => format!(" · {} ~{}", i18n::tr(lang, "осталось"), short_duration(h, lang)),
            None => String::new(),
        }
    }
}

fn device_state(dev: &TrackedDevice, lang: Lang) -> String {
    let Some(r) = dev.last else {
        return i18n::tr(lang, "нет данных").into();
    };
    if !dev.connected {
        return i18n::fmt(lang, "не в сети (последний заряд {}%)", &[&r.capacity.to_string()]);
    }
    if r.is_charging() {
        let mut s = r.capacity.to_string();
        s.push_str("% (");
        s.push_str(i18n::tr(lang, "заряжается"));
        let suffix = forecast_suffix(dev, lang);
        if !suffix.is_empty() {
            s.push_str(", ");
            s.push_str(suffix.trim_start_matches(" · "));
        }
        s.push(')');
        s
    } else {
        format!("{}%{}", r.capacity, forecast_suffix(dev, lang))
    }
}

/// The weakest online device (the one the shared tray icon shows).
fn worst_of(devices: &[TrackedDevice]) -> Option<(&TrackedDevice, crate::model::Reading)> {
    devices
        .iter()
        .filter(|d| !d.hidden && d.connected)
        .filter_map(|d| d.last.map(|r| (d, r)))
        .min_by_key(|(_, r)| if r.is_charging() { 101 + r.capacity } else { r.capacity })
}

fn tooltip_text(devices: &[TrackedDevice], s: &Settings) -> String {
    let lang = s.language;
    match s.tray_tooltip {
        TrayTooltip::Minimal => "Battery Hub".into(),
        TrayTooltip::Compact => match worst_of(devices) {
            Some((d, r)) => clip_tooltip(format!(
                "Battery Hub — {}%{}: {}{}",
                r.capacity,
                if r.is_charging() { " ⚡" } else { "" },
                d.display_name(),
                forecast_suffix(d, lang)
            )),
            None => format!("Battery Hub — {}", i18n::tr(lang, "нет данных")),
        },
        TrayTooltip::Full => {
            let mut lines = vec!["Battery Hub".to_string()];
            let mut any = false;
            for d in devices.iter().filter(|d| !d.hidden) {
                if d.last.is_none() {
                    continue;
                }
                any = true;
                lines.push(format!("{}: {}", d.display_name(), device_state(d, lang)));
                if lines.len() >= 10 {
                    break;
                }
            }
            if !any {
                lines.push(i18n::tr(lang, "Нет устройств").into());
            }
            clip_tooltip(lines.join("\n"))
        }
    }
}

fn device_tooltip(dev: &TrackedDevice, s: &Settings) -> String {
    let lang = s.language;
    match s.tray_tooltip {
        TrayTooltip::Minimal => "Battery Hub".into(),
        TrayTooltip::Compact => clip_tooltip(format!("Battery Hub — {}", device_state(dev, lang))),
        TrayTooltip::Full => clip_tooltip(format!("Battery Hub\n{}: {}", dev.display_name(), device_state(dev, lang))),
    }
}

const ICON_SIZE: usize = 32;

struct Canvas {
    rgba: Vec<u8>,
}

impl Canvas {
    fn new() -> Self {
        Self { rgba: vec![0u8; ICON_SIZE * ICON_SIZE * 4] }
    }

    fn put(&mut self, x: usize, y: usize, c: Color32, alpha: f32) {
        if x >= ICON_SIZE || y >= ICON_SIZE {
            return;
        }
        let a = (alpha * c.a() as f32).clamp(0.0, 255.0) as u8;
        let i = (y * ICON_SIZE + x) * 4;
        self.rgba[i] = c.r();
        self.rgba[i + 1] = c.g();
        self.rgba[i + 2] = c.b();
        self.rgba[i + 3] = a;
    }

    fn rect(&mut self, x0: usize, y0: usize, x1: usize, y1: usize, c: Color32, alpha: f32) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.put(x, y, c, alpha);
            }
        }
    }
}

/// Battery body drawing for the classic icon shape.
fn draw_battery_glyph(canvas: &mut Canvas, color: Color32, pct: Option<u8>, charging: bool, bg: Option<Color32>) {
    let (bx0, bx1, by0, by1) = (2usize, 25usize, 7usize, 25usize);
    let border = 2usize;
    let r = 3usize;
    let in_rounded = |x: usize, y: usize, x0: usize, y0: usize, x1: usize, y1: usize, rad: usize| -> bool {
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return false;
        }
        let cx = if x < x0 + rad { Some(x0 + rad) } else if x > x1 - rad { Some(x1 - rad) } else { None };
        let cy = if y < y0 + rad { Some(y0 + rad) } else if y > y1 - rad { Some(y1 - rad) } else { None };
        match (cx, cy) {
            (Some(cx), Some(cy)) => {
                let dx = x as f32 - cx as f32;
                let dy = y as f32 - cy as f32;
                dx * dx + dy * dy <= (rad as f32 + 0.3) * (rad as f32 + 0.3)
            }
            _ => true,
        }
    };
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            if in_rounded(x, y, bx0, by0, bx1, by1, r) {
                let inner = in_rounded(x, y, bx0 + border, by0 + border, bx1 - border, by1 - border, r.saturating_sub(1));
                if !inner {
                    canvas.put(x, y, color, 1.0);
                } else if let Some(bg) = bg {
                    canvas.put(x, y, bg, 0.82);
                }
            }
            if (26..=29).contains(&x) && (12..=19).contains(&y) {
                canvas.put(x, y, color, 1.0);
            }
        }
    }
    if let Some(p) = pct {
        let ix0 = bx0 + border + 2;
        let ix1 = bx1 - border - 2;
        let iy0 = by0 + border + 2;
        let iy1 = by1 - border - 2;
        let full_w = (ix1 - ix0 + 1) as f32;
        let w = (full_w * (p as f32 / 100.0)).ceil() as usize;
        if w > 0 {
            let fx1 = (ix0 + w - 1).min(ix1);
            canvas.rect(ix0, iy0, fx1, iy1, color, 1.0);
        }
        if charging {
            let cx = 14i32;
            let cy = 16i32;
            for (dx, dy) in [(-2, -5), (-1, -4), (0, -3), (-2, -3), (-1, -2), (0, -2), (1, -2), (-1, -1), (0, -1), (1, -1), (-2, -1), (1, 0), (2, 0), (0, 1), (1, 1), (0, 2), (1, 2), (-1, 3), (0, 3)] {
                let x = cx + dx;
                let y = cy + dy;
                if x >= 0 && y >= 0 {
                    canvas.put(x as usize, y as usize, Color32::from_rgb(14, 18, 44), 1.0);
                }
            }
        }
    }
}

/// Small charging bolt tick (top-right corner for the ring icon).
fn draw_bolt_tick(canvas: &mut Canvas, color: Color32) {
    for (dx, dy) in [(1i32, 0i32), (0, 1), (0, 2), (-1, 2), (-2, 3), (-1, 3), (0, 3), (0, 4), (-1, 5), (0, 5)] {
        let x = 23 + dx;
        let y = 3 + dy;
        if x >= 0 && y >= 0 {
            canvas.put(x as usize, y as usize, color, 1.0);
        }
    }
}

/// Ring charge glyph: a circular progress arc with the percentage digits in the middle.
fn draw_ring_glyph(canvas: &mut Canvas, color: Color32, track: Color32, pct: Option<u8>, charging: bool) {
    let c = (ICON_SIZE as f32 - 1.0) * 0.5;
    let outer = 14.2f32;
    let inner = 10.0f32;
    let frac = pct.map(|p| (p as f32 / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0);
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= outer && dist >= inner {
                let mut ang = dx.atan2(-dy) / std::f32::consts::TAU;
                if ang < 0.0 {
                    ang += 1.0;
                }
                if pct.is_some() && ang <= frac {
                    canvas.put(x, y, color, 1.0);
                } else {
                    canvas.put(x, y, track, 1.0);
                }
            }
        }
    }
    match pct {
        Some(p) => {
            let text = p.to_string();
            let scale = 1usize;
            let n = text.chars().count();
            let width = n * 3 * scale + n.saturating_sub(1) * scale;
            let x0 = (ICON_SIZE - width) / 2;
            draw_number(canvas, &text, x0, (ICON_SIZE - 5 * scale) / 2, scale, color);
        }
        None => {
            canvas.rect(11, 15, 14, 16, color, 1.0);
            canvas.rect(17, 15, 20, 16, color, 1.0);
        }
    }
    if charging {
        draw_bolt_tick(canvas, color);
    }
}

// 3x5 pixel font for the percentage digits of per-device tray icons.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

fn draw_number(canvas: &mut Canvas, text: &str, x0: usize, y0: usize, scale: usize, color: Color32) {
    let mut x = x0;
    for ch in text.chars() {
        if let Some(d) = ch.to_digit(10) {
            let pattern = &DIGITS[d as usize];
            for (row, bits) in pattern.iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) != 0 {
                        canvas.rect(x + col * scale, y0 + row * scale, x + col * scale + scale - 1, y0 + row * scale + scale - 1, color, 1.0);
                    }
                }
            }
        }
        x += 4 * scale;
    }
}

/// Glyph colour from the tray colour setting (Auto by level / Accent / black-and-white).
fn icon_color(r: Option<crate::model::Reading>, online: bool, s: &Settings) -> Color32 {
    let pal = palette_for(s.style, true, s.accent, s.background, false);
    match s.tray_color {
        TrayColor::Mono => {
            if online && r.is_some() {
                Color32::from_rgb(240, 242, 248)
            } else {
                Color32::from_rgb(150, 154, 168)
            }
        }
        TrayColor::Accent => match r {
            Some(r) if online => {
                if r.is_charging() {
                    pal.charging
                } else {
                    pal.accent
                }
            }
            _ => Color32::from_rgb(128, 138, 168),
        },
        TrayColor::Auto => match r {
            Some(r) if online => charge_color(&pal, r.capacity, r.is_charging()),
            Some(_) | None => Color32::from_rgb(128, 138, 178),
        },
    }
}

fn track_color(s: &Settings) -> Color32 {
    match s.tray_color {
        TrayColor::Mono => Color32::from_rgb(92, 96, 108),
        _ => Color32::from_rgb(74, 82, 120),
    }
}

fn glyph_bg(s: &Settings) -> Color32 {
    match s.tray_color {
        TrayColor::Mono => Color32::from_rgb(24, 24, 28),
        _ => Color32::from_rgb(20, 24, 56),
    }
}

/// Default-styled list icon (window icon, diagnostics).
pub fn render_icon_rgba(devices: &[TrackedDevice]) -> Vec<u8> {
    render_icon_rgba_with(devices, &Settings::default())
}

/// RGBA pixels of the shared tray icon with the chosen shape/colour settings.
pub fn render_icon_rgba_with(devices: &[TrackedDevice], s: &Settings) -> Vec<u8> {
    let mut canvas = Canvas::new();
    let worst = worst_of(devices);
    let (color, pct, charging) = match worst {
        Some((_, r)) => (icon_color(Some(r), true, s), Some(r.capacity), r.is_charging()),
        None => {
            let col = if devices.iter().any(|d| !d.hidden) {
                Color32::from_rgb(130, 142, 190)
            } else {
                Color32::from_rgb(170, 182, 230)
            };
            (col, None, false)
        }
    };
    match s.tray_icon_shape {
        TrayIconShape::Battery => draw_battery_glyph(&mut canvas, color, pct, charging, Some(glyph_bg(s))),
        TrayIconShape::Ring => draw_ring_glyph(&mut canvas, color, track_color(s), pct, charging),
    }
    canvas.rgba
}

/// Default-styled per-device icon (diagnostics).
pub fn render_device_icon_rgba(dev: &TrackedDevice) -> Vec<u8> {
    render_device_icon_rgba_with(dev, &Settings::default())
}

/// RGBA pixels of one device's tray icon with the chosen shape/colour settings.
pub fn render_device_icon_rgba_with(dev: &TrackedDevice, s: &Settings) -> Vec<u8> {
    let mut canvas = Canvas::new();
    let online = dev.connected;
    let r = dev.last;
    let color = icon_color(r, online, s);
    let pct = r.map(|r| r.capacity);
    let charging = online && r.map(|r| r.is_charging()).unwrap_or(false);
    match s.tray_icon_shape {
        TrayIconShape::Battery => {
            match pct {
                Some(p) => {
                    let text = p.to_string();
                    let scale = 2usize;
                    let n = text.chars().count();
                    let width = n * 3 * scale + (n.saturating_sub(1)) * scale;
                    let x0 = (ICON_SIZE - width) / 2;
                    draw_number(&mut canvas, &text, x0, 2, scale, color);
                }
                None => {
                    // "—" placeholder while there is no reading yet
                    canvas.rect(9, 7, 13, 8, color, 1.0);
                    canvas.rect(18, 7, 22, 8, color, 1.0);
                }
            }
            // Battery bar at the bottom (inner fill shows the level).
            let (bx0, bx1, by0, by1) = (2usize, 28usize, 19usize, 29usize);
            canvas.rect(bx0, by0, bx1, by0, color, 1.0);
            canvas.rect(bx0, by1, bx1, by1, color, 1.0);
            canvas.rect(bx0, by0, bx0, by1, color, 1.0);
            canvas.rect(bx1, by0, bx1, by1, color, 1.0);
            for (x, y) in [(bx0, by0), (bx1, by0), (bx0, by1), (bx1, by1)] {
                let i = (y * ICON_SIZE + x) * 4;
                canvas.rgba[i + 3] = 0;
            }
            let (ix0, ix1, iy0, iy1) = (bx0 + 2, bx1 - 2, by0 + 2, by1 - 2);
            canvas.rect(ix0, iy0, ix1, iy1, glyph_bg(s), 0.55);
            if let Some(p) = pct {
                let full_w = (ix1 - ix0 + 1) as f32;
                let w = (full_w * (p as f32 / 100.0)).ceil() as usize;
                if w > 0 {
                    let fx1 = (ix0 + w - 1).min(ix1);
                    canvas.rect(ix0, iy0, fx1, iy1, color, 1.0);
                }
                if charging {
                    let c = ((ix0 + ix1) / 2, (iy0 + iy1) / 2);
                    for (dx, dy) in [(0i32, -2i32), (-1, -1), (0, -1), (0, 0), (1, 0), (0, 1), (0, 2)] {
                        let x = c.0 as i32 + dx;
                        let y = c.1 as i32 + dy;
                        if x >= 0 && y >= 0 {
                            canvas.put(x as usize, y as usize, Color32::WHITE, 1.0);
                        }
                    }
                }
            }
        }
        TrayIconShape::Ring => draw_ring_glyph(&mut canvas, color, track_color(s), pct, charging),
    }
    canvas.rgba
}
