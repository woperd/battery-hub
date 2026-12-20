//! The egui application: header, search bar, device cards, settings, action row and event log —
//! laid out after the blue/purple glass reference design.

use crate::model::*;
use crate::poller::{PollCommand, PollEvent, WantedDevice};
use crate::store;
use crate::theme::{self, Palette};
use crate::tray::{Tray, TrayMsg};
use crate::widgets::{self, Icon, PillStyle};
use crate::{autostart, i18n, notify};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Pos2, Rect, ResizeDirection,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Height of the custom-drawn window title bar (the native one is disabled).
const TITLE_BAR_HEIGHT: f32 = 42.0;

struct LogItem {
    t: i64,
    text: String,
}

/// Time span of the history chart in the detail window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DetailSpan {
    H1,
    H6,
    H24,
    D7,
}

impl DetailSpan {
    fn secs(self) -> i64 {
        match self {
            DetailSpan::H1 => 3600,
            DetailSpan::H6 => 6 * 3600,
            DetailSpan::H24 => 24 * 3600,
            DetailSpan::D7 => 7 * 24 * 3600,
        }
    }

    fn label(self) -> &'static str {
        match self {
            DetailSpan::H1 => "1 ч",
            DetailSpan::H6 => "6 ч",
            DetailSpan::H24 => "24 ч",
            DetailSpan::D7 => "7 дн",
        }
    }

    fn left_label(self) -> &'static str {
        match self {
            DetailSpan::H1 => "-1 ч",
            DetailSpan::H6 => "-6 ч",
            DetailSpan::H24 => "-24 ч",
            DetailSpan::D7 => "-7 дн",
        }
    }

    fn mid_label(self) -> &'static str {
        match self {
            DetailSpan::H1 => "-30 мин",
            DetailSpan::H6 => "-3 ч",
            DetailSpan::H24 => "-12 ч",
            DetailSpan::D7 => "-3 дн",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Look,
    Behavior,
    Tray,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardAction {
    Open,
    Rename,
    Hide,
    Remove,
}

#[derive(Default, Clone)]
struct NotifyState {
    low_notified: bool,
    charged_notified: bool,
    last_charging: Option<bool>,
    eta_low_notified: bool,
    eta_full_notified: bool,
}

#[derive(Default)]
struct SettingsOutcome {
    changed: bool,
    compact_log: bool,
    tray_changed: bool,
    launch_toggle: Option<bool>,
    export: bool,
    import: bool,
}

/// Built-in appearance presets (style + theme + accent + background + glass).
struct ThemePreset {
    name: &'static str,
    style: UiStyle,
    accent: Accent,
    background: Background,
    glass: bool,
    theme: ThemePref,
}

const PRESETS: [ThemePreset; 8] = [
    ThemePreset { name: "Ночь", style: UiStyle::Ios27, accent: Accent::Aurora, background: Background::Liquid, glass: true, theme: ThemePref::Dark },
    ThemePreset { name: "День", style: UiStyle::Ios27, accent: Accent::Aurora, background: Background::Liquid, glass: true, theme: ThemePref::Light },
    ThemePreset { name: "Изумруд", style: UiStyle::Ios27, accent: Accent::Emerald, background: Background::Liquid, glass: true, theme: ThemePref::Dark },
    ThemePreset { name: "Закат", style: UiStyle::Ios27, accent: Accent::Sunset, background: Background::Sunset, glass: true, theme: ThemePref::Dark },
    ThemePreset { name: "Океан", style: UiStyle::Ios27, accent: Accent::Ocean, background: Background::Ocean, glass: true, theme: ThemePref::Dark },
    ThemePreset { name: "Минимал", style: UiStyle::Ios27, accent: Accent::Ocean, background: Background::Minimal, glass: false, theme: ThemePref::Dark },
    ThemePreset { name: "Ч/Б", style: UiStyle::Ios27, accent: Accent::Black, background: Background::Mono, glass: true, theme: ThemePref::Dark },
    ThemePreset { name: "Классика", style: UiStyle::Aurora, accent: Accent::Aurora, background: Background::Nebula, glass: true, theme: ThemePref::Dark },
];

/// State of the setup wizard for a device without a known protocol.
struct WizardState {
    device_id: String,
    device_name: String,
    probing: bool,
    frames: Vec<ProbedFrame>,
    selected: usize,
    byte_offset: usize,
    scale_min: i32,
    scale_max: i32,
}

/// Best first guess for the wizard: the frame with the most byte values in the plausible 1..=100
/// range, and the first such byte after the report header.
fn guess_wizard_frame(frames: &[ProbedFrame]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None; // (score, frame index, offset)
    for (fi, f) in frames.iter().enumerate() {
        let mut count = 0usize;
        let mut first_good: Option<usize> = None;
        for (i, &b) in f.bytes.iter().enumerate().skip(3) {
            if (1..=100).contains(&b) {
                count += 1;
                if first_good.is_none() && (20..=100).contains(&b) {
                    first_good = Some(i);
                }
            }
        }
        let offset = first_good.or_else(|| f.bytes.iter().enumerate().skip(3).find(|(_, b)| (1..=100).contains(*b)).map(|(i, _)| i));
        if let Some(off) = offset {
            let better = best.as_ref().map(|(s, _, _)| count > *s).unwrap_or(true);
            if better {
                best = Some((count, fi, off));
            }
        }
    }
    best.map(|(_, fi, off)| (fi, off))
}

/// Parse a probed frame with a profile (same rules as the generic driver).
fn preview_reading(frame: &ProbedFrame, profile: &GenericProfile) -> Option<Reading> {
    let raw = *frame.bytes.get(profile.byte_offset)? as u16;
    if frame.bytes.len() > 1 && frame.bytes[1..].iter().all(|&b| b == 0) {
        return None;
    }
    Some(Reading { capacity: profile.to_percent(raw), charging: None, voltage_mv: None })
}

pub struct BatteryHubApp {
    state: PersistedState,
    cmd_tx: Sender<PollCommand>,
    /// Kept so UI tests can feed synthetic poller events; production code only sends via the clone
    /// owned by the poller thread.
    #[cfg_attr(not(test), allow(dead_code))]
    evt_tx: Sender<PollEvent>,
    evt_rx: Receiver<PollEvent>,
    tray: Option<Tray>,
    tray_rx: Option<Receiver<TrayMsg>>,
    tray_tx: Option<Sender<TrayMsg>>,
    /// Wakes the egui event loop from background threads (poller, tray callbacks).
    waker: Arc<dyn Fn() + Send + Sync>,
    /// True while the window is hidden in the tray / minimized so no UI frames are scheduled.
    window_hidden: bool,
    /// Shared with the poller thread: when set, it trims our working set every 2 seconds.
    hidden_flag: Arc<AtomicBool>,
    /// egui input time of the last pass and our animation clock (advanced only while focused).
    last_ui_time: f32,
    anim_time: f32,
    tray_failed: bool,

    discovered: Vec<ScanEntry>,
    log: Vec<LogItem>,
    last_scan_at: Option<i64>,
    scan_started: Instant,
    polling: bool,
    scan_count: u64,

    search: String,
    show_add: bool,
    show_settings: bool,
    settings_tab: SettingsTab,
    selected: Option<String>,
    rename: Option<(String, String)>,

    wanted_dirty: bool,
    theme_key: (ThemePref, UiStyle, bool, Accent, Background, bool),
    last_interval_sent: u64,
    quitting: bool,
    notify_state: HashMap<String, NotifyState>,
    detail_span: DetailSpan,
    start_hidden: bool,
    hidden_once: bool,
    wizard: Option<WizardState>,
    /// Diagnostic (BH_WIZARD_ID=<hid id>): open the setup wizard for that device automatically.
    wizard_auto_pending: Option<String>,

    // Diagnostic modes (environment variables):
    //   BH_DEMO=1            – show sample cards, never write the state file
    //   BH_SCREENSHOT=<png>  – render a few frames, save a PNG of the window and exit
    demo: bool,
    screenshot: Option<PathBuf>,
    screenshot_sent: bool,
    screenshot_done: Arc<AtomicBool>,
    /// Diagnostic: hide the window automatically after a few frames (`BH_TEST_HIDE=1`).
    test_hide: bool,
    /// Accent the window/taskbar icon was last rendered with.
    icon_accent: Option<Accent>,
    frame_count: u32,
    auto_add: bool,
    /// Last export/import result shown in the Settings window.
    backup_note: Option<String>,
    /// Diagnostic (`BH_TEST_TRAY=settings|show|refresh|click|quit`): after `BH_TEST_HIDE` hides the
    /// window, deliver that tray action from a background thread (including the wake-up call) so
    /// the hidden-window tray path can be verified automatically.
    test_tray: Option<String>,
    /// True in headless unit tests: no log file writes, no real tray, no process exit.
    test_mode: bool,
    /// When set, backup export/import use this directory instead of `%APPDATA%\BatteryHubRS`
    /// (unit tests must not overwrite the user's real backup).
    backup_dir: Option<PathBuf>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn fmt_ago(secs: i64, lang: Lang) -> String {
    let s = secs.max(0);
    match lang {
        Lang::Ru => {
            if s < 5 {
                "только что".into()
            } else if s < 60 {
                format!("{s} с назад")
            } else if s < 3600 {
                format!("{} мин назад", s / 60)
            } else if s < 86_400 {
                format!("{} ч назад", s / 3600)
            } else {
                format!("{} дн назад", s / 86_400)
            }
        }
        Lang::En => {
            if s < 5 {
                "just now".into()
            } else if s < 60 {
                format!("{s}s ago")
            } else if s < 3600 {
                format!("{} min ago", s / 60)
            } else if s < 86_400 {
                format!("{} h ago", s / 3600)
            } else {
                format!("{} d ago", s / 86_400)
            }
        }
    }
}

fn fmt_hours(hours: f32, lang: Lang) -> String {
    let total_min = (hours * 60.0).round().max(1.0) as i64;
    match lang {
        Lang::Ru => {
            if total_min >= 60 {
                format!("{} ч {} мин", total_min / 60, total_min % 60)
            } else {
                format!("{total_min} мин")
            }
        }
        Lang::En => {
            if total_min >= 60 {
                format!("{} h {} min", total_min / 60, total_min % 60)
            } else {
                format!("{total_min} min")
            }
        }
    }
}

/// Time of a history point: `HH:MM`, or `DD.MM HH:MM` for the 7-day chart.
fn fmt_hm(t: i64, with_date: bool) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|dt| {
            let dt = dt.with_timezone(&chrono::Local);
            if with_date {
                dt.format("%d.%m %H:%M").to_string()
            } else {
                dt.format("%H:%M").to_string()
            }
        })
        .unwrap_or_default()
}

/// Time of day (or date and time when further away than a day) for forecast tooltips.
fn fmt_eta(t: i64, now: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|dt| {
            let dt = dt.with_timezone(&chrono::Local);
            if t - now > 24 * 3600 {
                dt.format("%d.%m %H:%M").to_string()
            } else {
                dt.format("%H:%M").to_string()
            }
        })
        .unwrap_or_default()
}

fn fmt_clock(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

fn interval_label(sec: u64, lang: Lang) -> &'static str {
    match lang {
        Lang::En => match sec {
            0..=20 => "15 seconds",
            21..=40 => "30 seconds",
            41..=80 => "1 minute",
            81..=150 => "2 minutes",
            151..=400 => "5 minutes",
            _ => "10 minutes",
        },
        Lang::Ru => match sec {
            0..=20 => "15 секунд",
            21..=40 => "30 секунд",
            41..=80 => "1 минута",
            81..=150 => "2 минуты",
            151..=400 => "5 минут",
            _ => "10 минут",
        },
    }
}

/// Context for the `EnumWindows` callback: which process to look for and where to put the result.
#[repr(C)]
struct HwndSearch {
    pid: u32,
    hwnd: *mut std::ffi::c_void,
}

unsafe extern "system" fn find_main_window_cb(hwnd: *mut std::ffi::c_void, lparam: *mut std::ffi::c_void) -> crate::win::ffi::Bool {
    use crate::win::ffi::*;
    unsafe {
        let ctx = &mut *(lparam as *mut HwndSearch);
        let mut pid: Dword = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != ctx.pid {
            return 1;
        }
        let mut buf = [0u16; 128];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        if title == "Battery Hub" {
            ctx.hwnd = hwnd;
            return 0; // stop enumeration
        }
        1
    }
}

/// Top-level window of this process by title (works for hidden windows too, unlike `FindWindowW`).
fn main_window_hwnd() -> *mut std::ffi::c_void {
    use crate::win::ffi::*;
    let mut ctx = HwndSearch { pid: unsafe { GetCurrentProcessId() }, hwnd: std::ptr::null_mut() };
    unsafe {
        EnumWindows(find_main_window_cb, &mut ctx as *mut HwndSearch as *mut std::ffi::c_void);
    }
    ctx.hwnd
}

/// Hide the top-level window directly through Win32 (in addition to the viewport command).
fn native_hide_main_window() {
    use crate::win::ffi::*;
    let hwnd = main_window_hwnd();
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, 0); // SW_HIDE
        }
    }
}

/// Windows 11: round the corners of our borderless window so the custom-drawn frame matches the
/// rounded glass panels. Older Windows versions simply ignore the attribute.
fn apply_dwm_window_style() {
    use crate::win::ffi::*;
    unsafe {
        let hwnd = main_window_hwnd();
        if hwnd.is_null() {
            return;
        }
        let lib_name = wide("dwmapi.dll");
        let lib = LoadLibraryW(lib_name.as_ptr());
        if lib.is_null() {
            return;
        }
        let proc_name = b"DwmSetWindowAttribute\0";
        let proc = GetProcAddress(lib, proc_name.as_ptr());
        if proc.is_null() {
            return;
        }
        let set_attr: unsafe extern "system" fn(*mut std::ffi::c_void, u32, *const std::ffi::c_void, u32) -> i32 =
            std::mem::transmute(proc);
        // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2.
        let round: u32 = 2;
        set_attr(hwnd, 33, &round as *const u32 as *const std::ffi::c_void, std::mem::size_of::<u32>() as u32);
    }
}

/// Invisible resize grips along the edges and corners of the borderless window.
fn window_resize_handles(ctx: &egui::Context) {
    let screen = ctx.content_rect();
    let t = 5.0f32;
    let c = 9.0f32;
    let (l, r, top, b) = (screen.left(), screen.right(), screen.top(), screen.bottom());
    let regions: [(Rect, ResizeDirection, CursorIcon); 8] = [
        (Rect::from_min_max(Pos2::new(l, top), Pos2::new(r, top + t)), ResizeDirection::North, CursorIcon::ResizeNorth),
        (Rect::from_min_max(Pos2::new(l, b - t), Pos2::new(r, b)), ResizeDirection::South, CursorIcon::ResizeSouth),
        (Rect::from_min_max(Pos2::new(l, top), Pos2::new(l + t, b)), ResizeDirection::West, CursorIcon::ResizeWest),
        (Rect::from_min_max(Pos2::new(r - t, top), Pos2::new(r, b)), ResizeDirection::East, CursorIcon::ResizeEast),
        (Rect::from_min_max(Pos2::new(l, top), Pos2::new(l + c, top + c)), ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (Rect::from_min_max(Pos2::new(r - c, top), Pos2::new(r, top + c)), ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (Rect::from_min_max(Pos2::new(l, b - c), Pos2::new(l + c, b)), ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (Rect::from_min_max(Pos2::new(r - c, b - c), Pos2::new(r, b)), ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
    ];
    egui::Area::new(egui::Id::unique("bh_resize_handles"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            for (i, (rect, dir, cursor)) in regions.iter().enumerate() {
                let resp = ui.interact(*rect, egui::Id::unique(("bh_resize", i)), Sense::drag());
                if resp.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(*dir));
                }
                let _ = resp.on_hover_cursor(*cursor);
            }
        });
}

/// Ask Windows to trim this process's working set. Called when the window is hidden/minimized:
/// the UI pages are no longer touched while in the tray and are paged back in on demand when the
/// window is shown again.
fn trim_working_set() {
    use crate::win::ffi::*;
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Restore, show and focus the top-level window directly through Win32.
fn native_show_main_window() {
    use crate::win::ffi::*;
    let hwnd = main_window_hwnd();
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, 9); // SW_RESTORE
            ShowWindow(hwnd, 5); // SW_SHOW
            SetForegroundWindow(hwnd);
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

impl BatteryHubApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        let mut state = store::load();
        // The registry is the source of truth for "launch at login".
        state.settings.launch_at_login = autostart::is_enabled();
        let settings = state.settings.clone();
        theme::apply(&cc.egui_ctx, &settings);
        let dark = theme::is_dark(&cc.egui_ctx, settings.theme);
        let start_hidden = std::env::args().any(|a| a == "--minimized") || (settings.start_minimized && settings.tray_enabled);

        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let (evt_tx, evt_rx) = std::sync::mpsc::channel();
        let waker: Arc<dyn Fn() + Send + Sync> = {
            let ctx = cc.egui_ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        let hidden_flag = Arc::new(AtomicBool::new(false));
        {
            let ctx = cc.egui_ctx.clone();
            let flag = hidden_flag.clone();
            crate::poller::spawn(
                cmd_rx,
                evt_tx.clone(),
                move || ctx.request_repaint(),
                move || {
                    if flag.load(Ordering::Relaxed) {
                        trim_working_set();
                    }
                },
            );
        }

        let wanted: Vec<WantedDevice> = state
            .devices
            .iter()
            .map(|d| WantedDevice { id: d.id.clone(), profile: d.profile.clone() })
            .collect();
        let _ = cmd_tx.send(PollCommand::SetWanted(wanted));
        let _ = cmd_tx.send(PollCommand::SetInterval(settings.poll_interval_sec));

        let demo = std::env::var("BH_DEMO").map(|v| v == "1").unwrap_or(false);
        let screenshot = std::env::var_os("BH_SCREENSHOT").map(PathBuf::from);
        let auto_add = std::env::var("BH_AUTOADD").map(|v| v == "1").unwrap_or(false);

        let mut app = Self {
            last_interval_sent: settings.poll_interval_sec,
            state,
            cmd_tx,
            evt_tx,
            evt_rx,
            tray: None,
            tray_rx: None,
            tray_tx: None,
            waker,
            window_hidden: false,
            hidden_flag,
            last_ui_time: 0.0,
            anim_time: 0.0,
            tray_failed: false,
            discovered: Vec::new(),
            log: Vec::new(),
            last_scan_at: None,
            scan_started: Instant::now(),
            polling: true,
            scan_count: 0,
            search: String::new(),
            show_add: false,
            show_settings: false,
            settings_tab: SettingsTab::Look,
            selected: None,
            rename: None,
            wanted_dirty: false,
            theme_key: (settings.theme, settings.style, dark, settings.accent, settings.background, settings.glass),
            quitting: false,
            notify_state: HashMap::new(),
            detail_span: DetailSpan::H24,
            start_hidden,
            hidden_once: false,
            wizard: None,
            wizard_auto_pending: std::env::var("BH_WIZARD_ID").ok(),
            demo,
            screenshot,
            screenshot_sent: false,
            screenshot_done: Arc::new(AtomicBool::new(false)),
            test_hide: std::env::var("BH_TEST_HIDE").map(|v| v == "1").unwrap_or(false),
            icon_accent: None,
            frame_count: 0,
            auto_add,
            backup_note: None,
            test_tray: std::env::var("BH_TEST_TRAY").ok(),
            test_mode: false,
            backup_dir: None,
        };
        apply_dwm_window_style();
        if !app.demo && app.screenshot.is_none() && !app.test_hide {
            crate::win::taskbar::start(app.waker.clone());
        }
        app.push_log("Приложение запущено".into());
        app.push_log("Опрашиваю подключённые устройства…".into());
        if demo {
            app.load_demo();
            match std::env::var("BH_OPEN").ok().as_deref() {
                Some("add") => app.show_add = true,
                Some("settings") => app.show_settings = true,
                Some("detail") => app.selected = app.state.devices.first().map(|d| d.id.clone()),
                Some("rename") => app.rename = app.state.devices.first().map(|d| (d.id.clone(), d.display_name().to_string())),
                Some("wizard") => {
                    let mut bytes = vec![0u8; 64];
                    bytes[0] = 0x06;
                    bytes[1] = 0xfb;
                    bytes[5] = 0x3c;
                    bytes[6] = 0x41;
                    bytes[20] = 0x5a;
                    let mut bytes2 = bytes.clone();
                    bytes2[0] = 0x05;
                    bytes2[6] = 0x44;
                    app.wizard = Some(WizardState {
                        device_id: "demo:unknown".into(),
                        device_name: "Graphite 2 Pro Wireless".into(),
                        probing: false,
                        frames: vec![
                            ProbedFrame { channel: "ff22:0001".into(), usage_page: 0xff22, usage: 1, kind: FrameKind::Feature, report_id: 6, read_length: 64, bytes },
                            ProbedFrame { channel: "ff90:0001".into(), usage_page: 0xff90, usage: 1, kind: FrameKind::Input, report_id: 5, read_length: 64, bytes: bytes2 },
                        ],
                        selected: 0,
                        byte_offset: 6,
                        scale_min: 0,
                        scale_max: 100,
                    });
                }
                _ => {}
            }
            if std::env::var("BH_THEME").map(|v| v == "light").unwrap_or(false) {
                app.state.settings.theme = ThemePref::Light;
            }
            if std::env::var("BH_COMPACT").map(|v| v == "1").unwrap_or(false) {
                app.state.settings.density = Density::Compact;
            }
            if std::env::var("BH_SORT").map(|v| v == "manual").unwrap_or(false) {
                app.state.settings.sort_mode = SortMode::Manual;
            }
            if let Ok(v) = std::env::var("BH_ACCENT") {
                app.state.settings.accent = match v.as_str() {
                    "ocean" => Accent::Ocean,
                    "emerald" => Accent::Emerald,
                    "sunset" => Accent::Sunset,
                    "rose" => Accent::Rose,
                    "mono" => Accent::Mono,
                    "white" => Accent::White,
                    "black" => Accent::Black,
                    _ => Accent::Aurora,
                };
            }
            if let Ok(v) = std::env::var("BH_STYLE") {
                app.state.settings.style = match v.as_str() {
                    "aurora" => UiStyle::Aurora,
                    _ => UiStyle::Ios27,
                };
            }
            if let Ok(v) = std::env::var("BH_BG") {
                app.state.settings.background = match v.as_str() {
                    "liquid" => Background::Liquid,
                    "aurora" => Background::Aurora,
                    "sunset" => Background::Sunset,
                    "ocean" => Background::Ocean,
                    "minimal" => Background::Minimal,
                    "mono" => Background::Mono,
                    _ => Background::Nebula,
                };
            }
            if std::env::var("BH_GLASS").map(|v| v == "0").unwrap_or(false) {
                app.state.settings.glass = false;
            }
            if std::env::var("BH_PARTICLES").map(|v| v == "0").unwrap_or(false) {
                app.state.settings.particles = false;
            }
            if std::env::var("BH_CLOSE_TRAY").map(|v| v == "0").unwrap_or(false) {
                app.state.settings.close_to_tray = false;
            }
            if let Ok(v) = std::env::var("BH_SETTINGS_TAB") {
                app.settings_tab = match v.as_str() {
                    "behavior" => SettingsTab::Behavior,
                    "tray" => SettingsTab::Tray,
                    _ => SettingsTab::Look,
                };
            }
            if let Ok(v) = std::env::var("BH_SPEED") {
                app.state.settings.anim_speed = match v.as_str() {
                    "slow" => AnimSpeed::Slow,
                    "fast" => AnimSpeed::Fast,
                    _ => AnimSpeed::Normal,
                };
            }
            if std::env::var("BH_LANG").map(|v| v == "en").unwrap_or(false) {
                app.state.settings.language = Lang::En;
            }
            if std::env::var("BH_MINI").map(|v| v == "1").unwrap_or(false) {
                app.state.settings.mini_mode = true;
            }
        }
        app
    }

    /// Sample devices for design previews (`BH_DEMO=1`): nothing is persisted.
    fn load_demo(&mut self) {
        let now_ts = now();
        let make = |name: &str, kind: DeviceKind, conn: &str, driver: &str, manufacturer: &str, cap: u8, charging: bool, start: u8, voltage: Option<u16>, ago: i64| -> TrackedDevice {
            let mut d = TrackedDevice {
                id: format!("demo:{name}"),
                name: name.to_string(),
                custom_name: None,
                kind,
                manufacturer: manufacturer.to_string(),
                driver: driver.to_string(),
                connection: conn.to_string(),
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
            // Hourly history from `start` down to `cap` over the last 24 hours.
            let start_c = start.max(cap);
            for i in 0..=24 {
                let t = now_ts - (24 - i) * 3600;
                let frac = i as f32 / 24.0;
                let c = (start_c as f32 - (start_c as f32 - cap as f32) * frac).round() as u8;
                d.history.push(HistoryPoint { t, c, ch: Some(false) });
            }
            let mut r = Reading::new(cap, Some(charging));
            r.voltage_mv = voltage;
            d.last = Some(r);
            d.last_at = Some(now_ts - ago);
            d.history.push(HistoryPoint { t: now_ts - ago, c: cap, ch: Some(charging) });
            d
        };
        self.state.devices = vec![
            make("Wireless mouse 8k dongle-L", DeviceKind::Mouse, "USB", "kysona", "ATK / VXE", 65, false, 92, Some(3890), 14),
            make("Logitech MX Keys", DeviceKind::Keyboard, "HID++ #1", "hidpp", "Logitech", 42, false, 68, None, 40),
            make("Sony WH-1000XM5", DeviceKind::Headset, "Bluetooth", "bt", "Bluetooth", 18, false, 35, None, 130),
            make("Xbox контроллер 1", DeviceKind::Controller, "Xbox", "xinput", "Xbox", 100, true, 35, None, 22),
        ];
        for (i, d) in self.state.devices.iter_mut().enumerate() {
            d.connected = true;
            d.order = i as i64;
        }
        // Charging history for the Xbox controller, so the "time to full" estimate has data.
        if let Some(pad) = self.state.devices.iter_mut().find(|d| d.driver == "xinput") {
            let start = now_ts - 40 * 60;
            pad.history = vec![
                HistoryPoint { t: start, c: 62, ch: Some(true) },
                HistoryPoint { t: start + 20 * 60, c: 81, ch: Some(true) },
                HistoryPoint { t: now_ts - 22, c: 100, ch: Some(true) },
            ];
            pad.last = Some(Reading::new(93, Some(true)));
            pad.history[2].c = 93;
            pad.last_at = Some(now_ts - 22);
        }
        self.push_log("Демо-режим: показаны примеры устройств".into());
        self.push_log("«Wireless mouse 8k dongle-L»: заряд 65%".into());
        self.push_log("«Sony WH-1000XM5»: заряд 18%, низкий заряд".into());
        // Demo data is ready immediately (keeps design screenshots deterministic in fast release builds).
        self.polling = false;
        self.last_scan_at = Some(now_ts);
        self.update_tray();
    }

    fn push_log(&mut self, text: String) {
        if !self.test_mode {
            store::log_line(&text);
        }
        self.log.push(LogItem { t: now(), text });
        if self.log.len() > 300 {
            let extra = self.log.len() - 300;
            self.log.drain(0..extra);
        }
    }

    fn save(&self) {
        if !self.demo && !self.test_mode {
            store::save(&self.state);
        }
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let _ = self.cmd_tx.send(PollCommand::RefreshNow);
        self.polling = true;
        self.scan_started = Instant::now();
        self.push_log("Запрошено внеочередное обновление".into());
        ctx.request_repaint();
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        // Make sure there is a tray icon to come back from: create it on demand if the setting is on
        // (e.g. if the first attempt failed or the tray was re-enabled just now).
        if self.tray.is_none() && self.state.settings.tray_enabled && !self.test_mode {
            self.tray_failed = false;
            if let Some((tray, rx, tx)) = Tray::create(self.waker.clone()) {
                self.tray = Some(tray);
                self.tray_rx = Some(rx);
                self.tray_tx = Some(tx);
                self.update_tray();
            }
        }
        if self.tray.is_some() {
            self.window_hidden = true;
            self.hidden_flag.store(true, Ordering::Relaxed);
            self.hidden_once = true;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            // Direct Win32 fallback: on some driver/winit combinations the viewport command alone
            // leaves the top-level window on screen or in the taskbar.
            native_hide_main_window();
            trim_working_set();
            self.push_log("Свёрнуто в системный трей".into());
            self.spawn_test_tray_action();
        } else {
            // No tray icon to come back from: at least minimize to the taskbar.
            self.window_hidden = true;
            self.hidden_flag.store(true, Ordering::Relaxed);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            trim_working_set();
            self.push_log("Свёрнуто".into());
        }
    }

    /// Custom title bar "close" button: same rules as closing the window with the OS X button.
    fn close_clicked(&mut self, ctx: &egui::Context) {
        if self.state.settings.close_to_tray && (self.tray.is_some() || self.state.settings.tray_enabled) {
            self.hide_to_tray(ctx);
        } else {
            self.quitting = true;
            self.save();
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.window_hidden = false;
        self.hidden_flag.store(false, Ordering::Relaxed);
        self.hidden_once = true;
        self.start_hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        native_show_main_window();
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// Diagnostic only: deliver a tray action after `BH_TEST_HIDE` has hidden the window, using the
    /// same channel and waker as the real tray handlers so the hidden-window wake path is exercised.
    fn spawn_test_tray_action(&self) {
        let (Some(action), Some(tx)) = (self.test_tray.clone(), self.tray_tx.clone()) else { return };
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            let msg = match action.as_str() {
                "settings" => TrayMsg::Settings,
                "show" => TrayMsg::Show,
                "refresh" => TrayMsg::Refresh,
                "click" => TrayMsg::Click,
                "quit" => TrayMsg::Quit,
                _ => return,
            };
            let _ = tx.send(msg);
            waker();
        });
    }

    fn mark_wanted_dirty(&mut self) {
        self.wanted_dirty = true;
    }

    /// Devices (in the chosen order) shown in the taskbar panel: visible cards with a reading.
    fn taskbar_items_for(&self) -> Vec<crate::win::taskbar::TaskbarItem> {
        let order = self.visible_order();
        order
            .into_iter()
            .filter_map(|i| {
                let d = &self.state.devices[i];
                if d.hidden {
                    return None;
                }
                let r = d.last?;
                Some(crate::win::taskbar::TaskbarItem {
                    kind: d.kind,
                    capacity: r.capacity,
                    charging: r.is_charging() && d.connected,
                })
            })
            .collect()
    }

    /// Push the current visible devices (in the chosen order) to the taskbar panel.
    fn sync_taskbar(&mut self) {
        let enabled = self.state.settings.taskbar_widget;
        let items = self.taskbar_items_for();
        // The glass panel is tinted with the active accent colour (as are the rest of the UI).
        let (c1, c2, _) = theme::vivid_colors(self.state.settings.accent);
        let m = theme::mix(c1, c2, 0.5);
        let s = &self.state.settings;
        let options = crate::win::taskbar::TaskbarOptions {
            style: s.taskbar_style,
            tint: s.taskbar_tint,
            led: s.taskbar_led,
        };
        crate::win::taskbar::set_data(enabled, items, [m.r(), m.g(), m.b()], options);
    }

    /// How long until one of the "updated N ago" labels can change. Used when the window is not
    /// animating (unfocused/occluded, or "animations: off"), so it repaints rarely instead of every
    /// frame. `fresh_seconds`: while focused, keep the seconds counter accurate (1 s); in the
    /// background label updates every 5 s are plenty.
    fn next_ago_delay_ms(&self, fresh_seconds: bool) -> Option<u64> {
        let now_ts = now();
        let mut min_age: Option<i64> = None;
        let mut consider = |t: i64| {
            let age = (now_ts - t).max(0);
            min_age = Some(min_age.map_or(age, |m: i64| m.min(age)));
        };
        if let Some(t) = self.last_scan_at {
            consider(t);
        }
        for d in self.state.devices.iter().filter(|d| !d.hidden) {
            if let Some(t) = d.last_at {
                consider(t);
            }
        }
        let age = min_age?;
        Some(if age < 60 {
            if fresh_seconds { 1000 } else { 5000 }
        } else if age < 3600 {
            10_000
        } else if age < 86_400 {
            300_000
        } else {
            3_600_000
        })
    }

    fn update_tray(&mut self) {
        if let Some(tray) = &mut self.tray {
            tray.update(&self.state.devices, &self.state.settings);
        }
    }

    // ---- tray ----

    fn handle_tray(&mut self, ctx: &egui::Context) {
        if self.tray.is_none() && self.state.settings.tray_enabled && !self.tray_failed && !self.test_mode {
            match Tray::create(self.waker.clone()) {
                Some((tray, rx, tx)) => {
                    self.tray = Some(tray);
                    self.tray_rx = Some(rx);
                    self.tray_tx = Some(tx);
                    self.update_tray();
                }
                None => {
                    self.tray_failed = true;
                    self.push_log("Не удалось создать значок в системном трее".into());
                }
            }
        } else if self.tray.is_some() && !self.state.settings.tray_enabled {
            self.tray = None;
            self.tray_rx = None;
            self.tray_tx = None;
        }

        let mut msgs = Vec::new();
        if let Some(rx) = &self.tray_rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        for m in msgs {
            match m {
                TrayMsg::Show => self.show_window(ctx),
                TrayMsg::Settings => {
                    self.show_window(ctx);
                    self.show_settings = true;
                }
                TrayMsg::Refresh => self.refresh(ctx),
                TrayMsg::Click => match self.state.settings.tray_click {
                    TrayClick::Window => self.show_window(ctx),
                    TrayClick::Settings => {
                        self.show_window(ctx);
                        self.show_settings = true;
                    }
                    TrayClick::Refresh => self.refresh(ctx),
                    TrayClick::Nothing => {}
                },
                TrayMsg::Quit => {
                    self.quitting = true;
                    self.save();
                    // Works in every window state (visible, minimized, hidden in the tray): the
                    // state is already saved and Windows removes the tray icon of an exited process.
                    if !self.test_mode {
                        std::process::exit(0);
                    }
                }
            }
        }
    }

    // ---- polling events ----

    fn handle_poll_events(&mut self, ctx: &egui::Context) {
        loop {
            match self.evt_rx.try_recv() {
                Ok(PollEvent::Scan(entries)) => {
                    self.apply_scan(entries);
                    ctx.request_repaint();
                }
                Ok(PollEvent::Probed { device_id, frames }) => {
                    self.on_probed(device_id, frames);
                    ctx.request_repaint();
                }
                Err(_) => break,
            }
        }
    }

    // ---- setup wizard for devices without a known protocol ----

    fn open_wizard(&mut self, id: &str) {
        let Some(entry) = self.discovered.iter().find(|e| e.device.id == id) else { return };
        let name = entry.device.name.clone();
        self.wizard = Some(WizardState {
            device_id: id.to_string(),
            device_name: name.clone(),
            probing: true,
            frames: Vec::new(),
            selected: 0,
            byte_offset: 0,
            scale_min: 0,
            scale_max: 100,
        });
        let _ = self.cmd_tx.send(PollCommand::Probe(id.to_string()));
        self.push_log(format!("Сканирование отчётов устройства «{name}»…"));
    }

    fn on_probed(&mut self, device_id: String, frames: Vec<ProbedFrame>) {
        let Some(w) = self.wizard.as_mut() else { return };
        if w.device_id != device_id {
            return;
        }
        w.probing = false;
        w.frames = frames;
        w.selected = 0;
        w.scale_min = 0;
        w.scale_max = 100;
        if let Some((fi, off)) = guess_wizard_frame(&w.frames) {
            w.selected = fi;
            w.byte_offset = off;
        }
        let name = w.device_name.clone();
        let count = w.frames.len();
        self.push_log(format!("Сканирование «{name}»: найдено отчётов — {count}"));
    }

    fn wizard_profile(w: &WizardState) -> Option<GenericProfile> {
        let f = w.frames.get(w.selected)?;
        let max_off = f.bytes.len().saturating_sub(1);
        Some(GenericProfile {
            usage_page: f.usage_page,
            usage: f.usage,
            report_kind: f.kind,
            report_id: f.report_id,
            read_length: f.read_length.max(f.bytes.len() as u16),
            byte_offset: w.byte_offset.min(max_off),
            scale_min: w.scale_min.clamp(0, 65535) as u16,
            scale_max: w.scale_max.clamp(0, 65535) as u16,
        })
    }

    fn finish_wizard(&mut self) {
        let Some(w) = self.wizard.take() else { return };
        let Some(profile) = Self::wizard_profile(&w) else { return };
        let now_ts = now();
        let preview = w.frames.get(w.selected).and_then(|f| preview_reading(f, &profile));
        if let Some(dev) = self.state.devices.iter_mut().find(|d| d.id == w.device_id) {
            dev.profile = Some(profile);
            dev.last_error = None;
        } else if let Some(entry) = self.discovered.iter().find(|e| e.device.id == w.device_id).cloned() {
            let mut dev = TrackedDevice::from_discovered(&entry.device);
            dev.driver = "generic".into();
            dev.profile = Some(profile);
            dev.connected = false;
            dev.order = self.state.devices.iter().map(|d| d.order).max().unwrap_or(-1) + 1;
            if let Some(r) = preview {
                dev.apply_reading(r, now_ts);
                dev.connected = false; // confirmed by the next poll
            }
            self.state.devices.push(dev);
        } else {
            self.push_log(format!("Устройство «{}» больше не подключено", w.device_name));
            return;
        }
        self.mark_wanted_dirty();
        self.push_log(format!("Устройство настроено: «{}» (профиль сохранён)", w.device_name));
        self.save();
        self.update_tray();
    }

    fn apply_scan(&mut self, entries: Vec<ScanEntry>) {
        let now = now();
        self.polling = false;
        self.last_scan_at = Some(now);
        self.scan_count += 1;

        let mut logs: Vec<String> = Vec::new();
        let mut toasts: Vec<(String, String)> = Vec::new();
        let mut changed = false;
        let stg = self.state.settings.clone();
        let quiet = stg.is_quiet_at(now);
        let lang = stg.language;
        {
            let map: HashMap<&str, &ScanEntry> = entries.iter().map(|e| (e.device.id.as_str(), e)).collect();
            for dev in &mut self.state.devices {
                if dev.id.starts_with("demo:") {
                    continue;
                }
                let before_pct = dev.last.map(|r| r.capacity);
                let before_last = dev.last;
                let before_hist_len = dev.history.len();
                let before_name = dev.name.clone();
                let was_conn = dev.connected;
                let was_err = dev.last_error.clone();

                if let Some(entry) = map.get(dev.id.as_str()) {
                    // Keep the card name in sync with the discovered model name (unless the user
                    // renamed the card by hand).
                    if dev.custom_name.is_none() && !entry.device.name.is_empty() && dev.name != entry.device.name {
                        dev.name = entry.device.name.clone();
                    }
                    if entry.sleeping {
                        // The receiver/dongle is present, the wireless device is just asleep:
                        // keep it available with the last known charge instead of flipping the
                        // card to "Не в сети" and the tray icon to an empty placeholder.
                        dev.connected = true;
                        dev.last_error = None;
                    } else if entry.connected && entry.reading.is_none() && entry.error.is_none() {
                        // The device was only listed, not polled in this scan: keep the previous state.
                    } else {
                        dev.connected = entry.connected;
                        if entry.connected {
                            if let Some(r) = entry.reading {
                                dev.last_error = None;
                                dev.apply_reading(r, now);
                            } else if let Some(err) = &entry.error {
                                dev.last_error = Some(err.clone());
                            }
                        } else {
                            dev.last_error = None;
                        }
                    }
                } else {
                    dev.connected = false;
                    dev.last_error = None;
                }

                if was_conn != dev.connected {
                    if dev.connected {
                        logs.push(format!("«{}» снова на связи", dev.display_name()));
                    } else {
                        logs.push(format!("«{}» не в сети", dev.display_name()));
                    }
                }
                if let Some(err) = &dev.last_error {
                    if was_err.as_deref() != Some(err.as_str()) {
                        logs.push(format!("«{}»: {err}", dev.display_name()));
                    }
                }
                if dev.connected {
                    if let Some(r) = dev.last {
                        match before_pct {
                            None => logs.push(format!(
                                "«{}»: заряд {}%{}",
                                dev.display_name(),
                                r.capacity,
                                if r.is_charging() { " (заряжается)" } else { "" }
                            )),
                            Some(prev) if prev != r.capacity => logs.push(format!("«{}»: {prev}% → {}%", dev.display_name(), r.capacity)),
                            _ => {}
                        }
                    }
                }

                // Only write the state file and touch the tray when a tracked device really changed.
                if dev.last != before_last
                    || dev.history.len() != before_hist_len
                    || dev.connected != was_conn
                    || dev.last_error != was_err
                    || dev.name != before_name
                {
                    changed = true;
                }

                // Notifications: charging started, fully charged, low battery (device's own
                // threshold or the global one), and forecast ones ("will run out in 30 min",
                // "will be full in 15 min"). Quiet hours suppress all toasts.
                if dev.connected && dev.last_error.is_none() {
                    if let Some(r) = dev.last {
                        let threshold = dev.threshold(stg.notify_threshold);
                        let name = dev.display_name().to_string();
                        let charging = r.is_charging();
                        let left_h = if charging { None } else { dev.hours_left_at(now) };
                        let full_h = if charging { dev.hours_to_full_at(now) } else { None };
                        let st = self.notify_state.entry(dev.id.clone()).or_default();
                        if st.last_charging == Some(false) && charging && !quiet {
                            toasts.push((
                                i18n::fmt(lang, "«{}» заряжается", &[&name]),
                                i18n::fmt(lang, "Текущий заряд: {}%", &[&r.capacity.to_string()]),
                            ));
                        }
                        if charging && r.capacity >= 100 {
                            if !st.charged_notified && !quiet {
                                toasts.push((i18n::fmt(lang, "«{}» заряжен", &[&name]), i18n::tr(lang, "Заряд 100%").to_string()));
                                st.charged_notified = true;
                            }
                        } else if r.capacity < 95 {
                            st.charged_notified = false;
                        }
                        if !charging && r.capacity <= threshold {
                            if !st.low_notified && !quiet {
                                toasts.push((
                                    i18n::fmt(lang, "Низкий заряд: {} — {}%", &[&name, &r.capacity.to_string()]),
                                    i18n::tr(lang, "Подключите устройство к зарядке.").to_string(),
                                ));
                                st.low_notified = true;
                            }
                        } else if charging || r.capacity > threshold.saturating_add(5) {
                            st.low_notified = false;
                        }
                        // Forecast: the battery will run out within 30 minutes.
                        if stg.forecast_notify && !charging {
                            match left_h {
                                Some(h) => {
                                    let mins = (h * 60.0).round() as i64;
                                    if mins <= 30 {
                                        if !st.eta_low_notified && !quiet {
                                            toasts.push((
                                                i18n::fmt(lang, "«{}» скоро разрядится", &[&name]),
                                                i18n::fmt(
                                                    lang,
                                                    "Осталось ~{} ({}%). Подключите устройство к зарядке.",
                                                    &[&fmt_hours(h, lang), &r.capacity.to_string()],
                                                ),
                                            ));
                                            st.eta_low_notified = true;
                                        }
                                    } else if mins > 45 {
                                        st.eta_low_notified = false;
                                    }
                                }
                                None => st.eta_low_notified = false,
                            }
                        } else {
                            st.eta_low_notified = false;
                        }
                        // Forecast: full charge within 15 minutes.
                        if stg.forecast_notify && charging && r.capacity < 100 {
                            match full_h {
                                Some(h) => {
                                    let mins = (h * 60.0).round() as i64;
                                    if mins <= 15 {
                                        if !st.eta_full_notified && !quiet {
                                            toasts.push((
                                                i18n::fmt(lang, "«{}» скоро зарядится полностью", &[&name]),
                                                i18n::fmt(
                                                    lang,
                                                    "До 100% осталось ~{} ({}%).",
                                                    &[&fmt_hours(h, lang), &r.capacity.to_string()],
                                                ),
                                            ));
                                            st.eta_full_notified = true;
                                        }
                                    } else if mins > 25 {
                                        st.eta_full_notified = false;
                                    }
                                }
                                None => st.eta_full_notified = false,
                            }
                        } else {
                            st.eta_full_notified = false;
                        }
                        st.last_charging = Some(charging);
                    }
                }
            }
        }

        self.discovered = entries;
        for line in logs {
            self.push_log(line);
        }
        let known: HashSet<String> = self.state.devices.iter().map(|d| d.id.clone()).collect();
        self.notify_state.retain(|id, _| known.contains(id));
        if self.state.settings.notify_enabled {
            for (title, body) in toasts {
                self.push_log(format!("Уведомление: {title} — {body}"));
                notify::toast(&title, &body);
            }
        }
        if self.auto_add && !self.demo {
            let tracked: HashSet<String> = self.state.devices.iter().map(|d| d.id.clone()).collect();
            if let Some(id) = self
                .discovered
                .iter()
                .find(|e| e.device.supported && !tracked.contains(&e.device.id))
                .map(|e| e.device.id.clone())
            {
                self.add_device(&id);
            }
        }

        if changed {
            self.update_tray();
            self.save();
        }
    }

    // ---- device actions ----

    fn add_device(&mut self, id: &str) {
        if self.state.devices.iter().any(|d| d.id == id) {
            return;
        }
        let Some(entry) = self.discovered.iter().find(|e| e.device.id == id).cloned() else { return };
        let mut dev = TrackedDevice::from_discovered(&entry.device);
        dev.connected = entry.connected;
        if entry.connected {
            if let Some(r) = entry.reading {
                dev.apply_reading(r, now());
            }
        }
        dev.order = self.state.devices.iter().map(|d| d.order).max().unwrap_or(-1) + 1;
        let name = dev.display_name().to_string();
        self.state.devices.push(dev);
        self.mark_wanted_dirty();
        self.push_log(format!("Добавлено устройство: «{name}»"));
        self.save();
        self.update_tray();
    }

    fn remove_device(&mut self, id: &str) {
        if let Some(pos) = self.state.devices.iter().position(|d| d.id == id) {
            let dev = self.state.devices.remove(pos);
            self.push_log(format!("Устройство удалено: «{}»", dev.display_name()));
            if self.selected.as_deref() == Some(id) {
                self.selected = None;
            }
            self.mark_wanted_dirty();
            self.notify_state.remove(id);
            self.save();
            self.update_tray();
        }
    }

    fn set_hidden(&mut self, id: &str, hidden: bool) {
        if let Some(dev) = self.state.devices.iter_mut().find(|d| d.id == id) {
            dev.hidden = hidden;
            let name = dev.display_name().to_string();
            self.push_log(if hidden {
                format!("Устройство скрыто: «{name}»")
            } else {
                format!("Устройство возвращено: «{name}»")
            });
            self.save();
            self.update_tray();
        }
    }

    fn rename_device(&mut self, id: &str, name: &str) {
        if let Some(dev) = self.state.devices.iter_mut().find(|d| d.id == id) {
            let trimmed = name.trim();
            dev.custom_name = if trimmed.is_empty() || trimmed == dev.name { None } else { Some(trimmed.to_string()) };
            self.save();
            self.update_tray();
        }
    }

    /// Move the dragged card so that it sits right before the target card (manual sort mode).
    fn move_device_before(&mut self, dragged_id: &str, target_id: &str) {
        if dragged_id == target_id {
            return;
        }
        let Some(from) = self.state.devices.iter().position(|d| d.id == dragged_id) else { return };
        let moved = self.state.devices.remove(from);
        let moved_name = moved.display_name().to_string();
        match self.state.devices.iter().position(|d| d.id == target_id) {
            Some(to) => self.state.devices.insert(to, moved),
            None => self.state.devices.push(moved),
        }
        for (i, d) in self.state.devices.iter_mut().enumerate() {
            d.order = i as i64;
        }
        self.push_log(format!("Порядок карточек изменён: «{moved_name}»"));
        self.save();
    }

    fn status_of(&self, dev: &TrackedDevice, pal: &Palette) -> (String, Color32) {
        let lang = self.state.settings.language;
        if let Some(err) = &dev.last_error {
            return (err.clone(), pal.bad);
        }
        let Some(r) = dev.last else {
            return if dev.connected {
                (i18n::tr(lang, "Ожидание данных…").into(), pal.text_muted)
            } else {
                (i18n::tr(lang, "Не в сети").into(), pal.text_muted)
            };
        };
        if !dev.connected {
            return (i18n::tr(lang, "Не в сети").into(), pal.text_muted);
        }
        if r.is_charging() {
            if let Some(h) = dev.hours_to_full() {
                return (
                    i18n::fmt(lang, "Заряжается · до 100% ~{}", &[&fmt_hours(h, lang)]),
                    pal.charging,
                );
            }
            return (i18n::tr(lang, "Заряжается").into(), pal.charging);
        }
        if let Some(h) = dev.hours_left() {
            return (i18n::fmt(lang, "Осталось ~{}", &[&fmt_hours(h, lang)]), pal.text_secondary);
        }
        (i18n::tr(lang, "Работает от батареи").into(), pal.text_secondary)
    }

    // ---- layout ----

    fn header(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        let lang = self.state.settings.language;
        ui.horizontal(|ui| {
            let (tile, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
            widgets::draw_app_tile(ui.painter(), tile, pal);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(RichText::new(i18n::tr(lang, "Заряд устройств")).font(theme::font_bold(27.0)).color(pal.text));
                ui.add_space(-6.0);
                ui.label(
                    RichText::new(i18n::tr(lang, "Батарея мышей, клавиатур, гарнитур и геймпадов — в одном месте"))
                        .size(13.0)
                        .color(pal.text_secondary),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.polling { i18n::tr(lang, "Опрашиваю…") } else { i18n::tr(lang, "Обновить") };
                if widgets::icon_pill(ui, pal, Some(Icon::Refresh), label, PillStyle::Secondary, !self.polling).clicked() {
                    self.refresh(ctx);
                }
                ui.add_space(6.0);
                if widgets::icon_pill(ui, pal, Some(Icon::Settings), i18n::tr(lang, "Настройки"), PillStyle::Secondary, true).clicked() {
                    self.show_settings = true;
                }
                ui.add_space(6.0);
                let mini_label = if self.state.settings.mini_mode { i18n::tr(lang, "Обычный вид") } else { i18n::tr(lang, "Мини-режим") };
                if widgets::icon_pill(ui, pal, None, mini_label, PillStyle::Secondary, true).clicked() {
                    self.state.settings.mini_mode = !self.state.settings.mini_mode;
                    self.save();
                }
                ui.add_space(8.0);
                // Live status pill.
                Frame::NONE
                    .fill(pal.panel_fill)
                    .stroke(Stroke::new(1.0, pal.panel_stroke))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                            let dot = if self.polling { pal.accent_blue } else { pal.good };
                            ui.painter().circle_filled(dr.center(), 3.6, dot);
                            if self.polling {
                                ui.painter().circle_stroke(dr.center(), 7.0, Stroke::new(1.2, theme::fade(dot, 0.45)));
                            }
                            let status = if self.polling {
                                i18n::tr(lang, "Опрос…").to_string()
                            } else {
                                match self.last_scan_at {
                                    Some(t) => i18n::fmt(lang, "Обновлено {}", &[&fmt_ago(now() - t, lang)]),
                                    None => i18n::tr(lang, "Готов").to_string(),
                                }
                            };
                            ui.label(RichText::new(status).size(13.0).color(pal.text_secondary));
                        });
                    });
            });
        });
        // Summary chips: totals, online, charging, low battery.
        let visible: Vec<&TrackedDevice> = self.state.devices.iter().filter(|d| !d.hidden).collect();
        if !visible.is_empty() {
            let total = visible.len();
            let online = visible.iter().filter(|d| d.connected && d.last.is_some()).count();
            let charging = visible.iter().filter(|d| d.connected && d.last.map(|r| r.is_charging()).unwrap_or(false)).count();
            let thr = self.state.settings.notify_threshold;
            let low = visible
                .iter()
                .filter(|d| d.connected && d.last.map(|r| r.capacity <= d.threshold(thr) && !r.is_charging()).unwrap_or(false))
                .count();
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                widgets::stat_chip(ui, pal, pal.accent_blue, &total.to_string(), i18n::tr(lang, "устройств"));
                widgets::stat_chip(ui, pal, pal.good, &online.to_string(), i18n::tr(lang, "в сети"));
                if charging > 0 {
                    widgets::stat_chip(ui, pal, pal.charging, &charging.to_string(), i18n::tr(lang, "заряжается"));
                }
                if low > 0 {
                    widgets::stat_chip(ui, pal, pal.bad, &low.to_string(), i18n::tr(lang, "низкий заряд"));
                }
            });
        }
    }

    fn search_row(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        let lang = self.state.settings.language;
        let radius = if pal.is_ios { 25 } else { 18 };
        let mut frame = Frame::NONE
            .fill(pal.panel_hi_fill)
            .stroke(Stroke::new(1.0, pal.panel_stroke))
            .corner_radius(CornerRadius::same(radius))
            .inner_margin(Margin::symmetric(18, 7));
        if pal.is_ios {
            frame = frame.shadow(widgets::card_shadow(pal));
        }
        let resp = frame
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    widgets::draw_icon(ui.painter(), ir.center(), 16.0, Icon::Search, pal.text_secondary);
                    let button_w = 214.0;
                    let edit_w = (ui.available_width() - button_w - 14.0).max(80.0);
                    let edit = egui::TextEdit::singleline(&mut self.search)
                        .hint_text(RichText::new(i18n::tr(lang, "Поиск устройства…")).color(pal.text_muted))
                        .frame(Frame::NONE)
                        .desired_width(edit_w)
                        .font(FontId::proportional(15.5))
                        .text_color(pal.text)
                        .align(Align2::LEFT_CENTER);
                    ui.add_sized(Vec2::new(edit_w, 36.0), edit);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_pill(ui, pal, Some(Icon::Plus), i18n::tr(lang, "Добавить устройство"), PillStyle::Secondary, true).clicked() {
                            self.show_add = true;
                            if !self.polling {
                                self.refresh(ctx);
                            }
                        }
                    });
                });
            });
        widgets::paint_glass_rim(ui.painter(), resp.response.rect, radius, pal);
    }

    fn visible_order(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        let mut idx: Vec<usize> = self
            .state
            .devices
            .iter()
            .enumerate()
            .filter(|(_, d)| !d.hidden)
            .filter(|(_, d)| {
                q.is_empty()
                    || d.display_name().to_lowercase().contains(&q)
                    || d.kind.label().to_lowercase().contains(&q)
                    || i18n::tr(Lang::En, d.kind.label()).to_lowercase().contains(&q)
                    || d.manufacturer.to_lowercase().contains(&q)
                    || d.connection.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        match self.state.settings.sort_mode {
            SortMode::Urgent => idx.sort_by_key(|&i| {
                let d = &self.state.devices[i];
                if d.connected {
                    let key = d
                        .last
                        .map(|r| if r.is_charging() { 300 + r.capacity as u16 } else { r.capacity as u16 })
                        .unwrap_or(250);
                    (0u8, key)
                } else {
                    (1u8, 0u16)
                }
            }),
            SortMode::Manual => idx.sort_by_key(|&i| (self.state.devices[i].order, i)),
        }
        idx
    }

    fn devices_section(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        let lang = self.state.settings.language;
        let order = self.visible_order();
        let total_visible = self.state.devices.iter().filter(|d| !d.hidden).count();

        if total_visible == 0 {
            // Empty state.
            widgets::panel_frame(pal).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                    ui.painter().rect(
                        ir,
                        CornerRadius::same(20),
                        theme::fade(pal.accent_blue, 0.14),
                        Stroke::new(1.0, theme::fade(pal.accent_blue, 0.35)),
                        StrokeKind::Inside,
                    );
                    widgets::draw_kind_icon(ui.painter(), ir.center(), 30.0, DeviceKind::Mouse, pal.text);
                    ui.add_space(6.0);
                    ui.label(widgets::strong(i18n::tr(lang, "Пока нет устройств"), 19.0, pal.text));
                    ui.label(
                        RichText::new(i18n::tr(lang, "Подключите беспроводную мышь, клавиатуру или гарнитуру и нажмите «Добавить устройство»."))
                            .size(13.5)
                            .color(pal.text_secondary),
                    );
                    ui.add_space(6.0);
                    if widgets::icon_pill(ui, pal, Some(Icon::Plus), i18n::tr(lang, "Добавить устройство"), PillStyle::Primary, true).clicked() {
                        self.show_add = true;
                        if !self.polling {
                            self.refresh(ctx);
                        }
                    }
                    ui.add_space(8.0);
                });
            });
            return;
        }

        if order.is_empty() {
            ui.label(
                RichText::new(i18n::fmt(lang, "По запросу «{}» ничего не найдено", &[self.search.trim()])).size(14.0).color(pal.text_muted),
            );
            return;
        }

        let avail = ui.available_width();
        let cols: usize = if avail >= 840.0 { 2 } else { 1 };
        let gap = 14.0;
        let card_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let manual = self.state.settings.sort_mode == SortMode::Manual;
        // Card actions are applied after the whole list is drawn: removing a device in the middle
        // of the loop would shift the indices still used by the remaining cards in this frame.
        let mut card_action: Option<(String, CardAction)> = None;
        for chunk in order.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &i in chunk {
                    if manual {
                        let dev_id = self.state.devices[i].id.clone();
                        // A frame with its own (invisible) styling: otherwise the drop zone paints
                        // the default inactive widget box around every card.
                        let drop_frame = Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 1))
                            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 0)));
                        let (_, dropped) = ui.dnd_drop_zone::<String, _>(drop_frame, |ui| {
                            self.device_card(ui, pal, i, card_w, ctx, true, &mut card_action);
                        });
                        if let Some(dragged) = dropped {
                            if *dragged != dev_id {
                                self.move_device_before(&dragged, &dev_id);
                                ctx.request_repaint();
                            }
                        }
                    } else {
                        self.device_card(ui, pal, i, card_w, ctx, false, &mut card_action);
                    }
                }
            });
        }
        if let Some((id, action)) = card_action {
            match action {
                CardAction::Open => self.selected = Some(id),
                CardAction::Rename => {
                    if let Some(dev) = self.state.devices.iter().find(|d| d.id == id) {
                        self.rename = Some((id.clone(), dev.display_name().to_string()));
                    }
                }
                CardAction::Hide => self.set_hidden(&id, true),
                CardAction::Remove => self.remove_device(&id),
            }
        }
    }

    fn device_card(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        index: usize,
        card_w: f32,
        _ctx: &egui::Context,
        manual: bool,
        card_action_out: &mut Option<(String, CardAction)>,
    ) {
        let dev = self.state.devices[index].clone();
        let lang = self.state.settings.language;
        let compact = self.state.settings.density == Density::Compact;
        let card_h = if compact { 98.0 } else { 126.0 };
        let now_ts = now();
        let (status_text, status_color) = self.status_of(&dev, pal);
        let low = dev
            .last
            .map(|r| r.capacity <= dev.threshold(self.state.settings.notify_threshold) && !r.is_charging() && dev.connected)
            .unwrap_or(false);

        let mut action: Option<CardAction> = None;

        // The clickable card surface is registered *before* its content is drawn, so the "⋯" menu
        // button, the manual-sort grip and other inner widgets are on top of it and receive their
        // own clicks instead of being swallowed by the card.
        let card_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(card_w, card_h));
        let card_click = ui.interact(card_rect, ui.scope_id().with(("bh-card", dev.id.as_str())), Sense::click());
        let card_label = format!("{} — {}%", dev.display_name(), dev.last.map(|r| r.capacity).unwrap_or(0));
        card_click.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &card_label));

        let _ = ui.allocate_ui_with_layout(Vec2::new(card_w, card_h), Layout::top_down(Align::Min), |ui| {
            let stroke_col = if low { theme::fade(pal.bad, 0.55) } else { pal.panel_stroke };
            let mut frame = Frame::NONE
                .fill(pal.panel_fill)
                .stroke(Stroke::new(1.0, stroke_col))
                .corner_radius(CornerRadius::same(pal.radius_card))
                .inner_margin(Margin::same(14));
            if pal.is_ios {
                frame = frame.shadow(widgets::card_shadow(pal));
            }
            frame
                .show(ui, |ui| {
                    ui.set_width(card_w - 28.0);
                    ui.set_min_height(card_h - 28.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        // Circular glass disc with the charge ring and a soft glow around it.
                        let ring_box = if compact { 74.0 } else { 92.0 };
                        let (rrect, _) = ui.allocate_exact_size(Vec2::splat(ring_box), Sense::hover());
                        let p = ui.painter();
                        let c = rrect.center();
                        let disc_r = ring_box * 0.5 - 1.0;
                        let radius = ring_box * 0.335;
                        let thickness = if compact { 5.5 } else { 7.0 };
                        match dev.last {
                            Some(r) if dev.connected || r.capacity > 0 => {
                                let col = widgets::charge_color(pal, r.capacity, r.is_charging());
                                // Offline cards keep a muted ring.
                                let ring_col = if dev.connected { col } else { theme::fade(col, 0.45) };
                                // outer halo + glass disc
                                p.circle_filled(c, disc_r + 3.5, theme::fade(ring_col, if dev.connected { 0.10 } else { 0.04 }));
                                p.circle_filled(c, disc_r, pal.nested_fill);
                                p.circle_stroke(c, disc_r, Stroke::new(1.0, pal.nested_stroke));
                                widgets::draw_ring(p, c, radius, thickness, r.capacity as f32 / 100.0, ring_col, pal.ring_track);
                                p.circle_filled(c, radius, theme::fade(ring_col, if dev.connected { 0.07 } else { 0.02 }));
                                p.text(
                                    c,
                                    Align2::CENTER_CENTER,
                                    format!("{}%", r.capacity),
                                    theme::font_bold(if compact { 17.0 } else { 21.0 }),
                                    if dev.connected { pal.text } else { pal.text_muted },
                                );
                            }
                            _ => {
                                p.circle_filled(c, disc_r, pal.nested_fill);
                                p.circle_stroke(c, disc_r, Stroke::new(1.0, pal.nested_stroke));
                                widgets::draw_ring(p, c, radius, thickness, 0.0, pal.text_muted, pal.ring_track);
                                p.text(c, Align2::CENTER_CENTER, "—", theme::font_bold(if compact { 17.0 } else { 22.0 }), pal.text_muted);
                            }
                        }

                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);

                            // Name + menu.
                            ui.horizontal(|ui| {
                                let name = truncate_chars(dev.display_name(), if compact { 22 } else { 28 });
                                ui.add(
                                    egui::Label::new(widgets::strong(name, if compact { 15.5 } else { 17.0 }, if dev.connected { pal.text } else { pal.text_secondary }))
                                        .truncate(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().button_padding = Vec2::new(7.0, 1.0);
                                    ui.menu_button(RichText::new("⋯").size(17.0).color(pal.text_secondary), |ui| {
                                        if ui.button(i18n::tr(lang, "Открыть")).clicked() {
                                            action = Some(CardAction::Open);
                                            ui.close();
                                        }
                                        if ui.button(i18n::tr(lang, "Переименовать")).clicked() {
                                            action = Some(CardAction::Rename);
                                            ui.close();
                                        }
                                        if ui.button(i18n::tr(lang, "Скрыть")).clicked() {
                                            action = Some(CardAction::Hide);
                                            ui.close();
                                        }
                                        if ui.button(i18n::tr(lang, "Удалить")).clicked() {
                                            action = Some(CardAction::Remove);
                                            ui.close();
                                        }
                                    });
                                    if manual {
                                        // Drag handle: grab these dots to reorder the card in manual sort mode.
                                        ui.dnd_drag_source(egui::Id::unique(("bh-grip", dev.id.as_str())), dev.id.clone(), |ui| {
                                            let (r, _) = ui.allocate_exact_size(Vec2::new(12.0, 20.0), Sense::hover());
                                            let p = ui.painter();
                                            for dy in [-4.5f32, 0.0, 4.5] {
                                                for dx in [-2.6f32, 2.6] {
                                                    p.circle_filled(r.center() + Vec2::new(dx, dy), 1.45, pal.text_muted);
                                                }
                                            }
                                        });
                                    }
                                });
                            });

                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{} · {}", i18n::tr(lang, dev.kind.label()), dev.connection)).size(12.0).color(pal.text_muted),
                                )
                                .truncate(),
                            );

                            // Status with coloured dot.
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                let dot_color = if let Some(r) = dev.last {
                                    if dev.connected && dev.last_error.is_none() {
                                        widgets::charge_color(pal, r.capacity, r.is_charging())
                                    } else if dev.last_error.is_some() {
                                        pal.bad
                                    } else {
                                        pal.text_muted
                                    }
                                } else if dev.last_error.is_some() {
                                    pal.bad
                                } else {
                                    pal.text_muted
                                };
                                ui.painter().circle_filled(dr.center(), 3.4, dot_color);
                                ui.add(egui::Label::new(RichText::new(status_text).size(13.0).color(status_color)).truncate());
                            });

                            if !compact {
                                ui.add_space(2.0);
                                let col = dev
                                    .last
                                    .map(|r| widgets::charge_color(pal, r.capacity, r.is_charging()))
                                    .unwrap_or(pal.text_muted);
                                let (srect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(40.0), 20.0), Sense::hover());
                                widgets::draw_sparkline(ui.painter(), srect, &dev.history, now_ts, 24 * 3600, col, theme::fade(col, 0.14));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let text = match dev.last_at {
                                        Some(t) if dev.connected => i18n::fmt(lang, "обновлено {}", &[&fmt_ago(now_ts - t, lang)]),
                                        Some(t) => i18n::fmt(lang, "последний заряд {}", &[&fmt_ago(now_ts - t, lang)]),
                                        None => i18n::tr(lang, "ещё не опрашивалось").to_string(),
                                    };
                                    ui.label(RichText::new(text).size(11.0).color(pal.text_muted));
                                });
                            }
                        });
                    });
                })
        });

        widgets::paint_glass_rim(ui.painter(), card_rect, pal.radius_card, pal);
        let resp = if card_click.hovered() {
            ui.painter().rect_stroke(
                card_rect.shrink(0.5),
                CornerRadius::same(pal.radius_card),
                Stroke::new(if pal.is_ios { 1.6 } else { 1.0 }, theme::fade(pal.accent, 0.62)),
                StrokeKind::Inside,
            );
            card_click.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            card_click
        };
        if resp.clicked() {
            action = Some(CardAction::Open);
        }

        if let Some(act) = action {
            *card_action_out = Some((dev.id.clone(), act));
        }
    }

    fn settings_label(ui: &mut Ui, pal: &Palette, text: &str, width: f32) {
        ui.allocate_ui_with_layout(Vec2::new(width, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(14.0).color(pal.text_secondary)).truncate());
        });
    }

    fn settings_section(ui: &mut Ui, pal: &Palette, title: &str) {
        ui.add_space(1.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(4.0, 14.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(2), pal.accent);
            ui.label(widgets::strong(title, 13.5, pal.accent));
        });
        ui.add_space(1.0);
    }

    /// Left column of Settings: theme, accent, background, glass and animation options, card density.
    /// Left half of the "Оформление" tab: theme, accent colour, background scene.
    fn settings_look_left(&mut self, ui: &mut Ui, pal: &Palette, out: &mut SettingsOutcome) {
        let lang = self.state.settings.language;
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let label_w = 84.0;
        Self::settings_section(ui, pal, i18n::tr(lang, "Стиль"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            for st in UiStyle::ALL {
                let active = self.state.settings.style == st;
                if widgets::radio_chip(ui, pal, active, st.label())
                    .on_hover_text(i18n::tr(lang, st.hint()))
                    .clicked()
                    && !active
                {
                    self.state.settings.style = st;
                    out.changed = true;
                }
            }
        });
        ui.add_space(1.0);
        Self::settings_section(ui, pal, i18n::tr(lang, "Пресеты"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            for p in &PRESETS {
                let s = &self.state.settings;
                let active =
                    s.style == p.style && s.accent == p.accent && s.background == p.background && s.glass == p.glass && s.theme == p.theme;
                if widgets::radio_chip(ui, pal, active, i18n::tr(lang, p.name))
                    .on_hover_text(i18n::tr(lang, "Готовая комбинация стиля, темы, акцента, фона и стекла"))
                    .clicked()
                    && !active
                {
                    let s = &mut self.state.settings;
                    s.style = p.style;
                    s.accent = p.accent;
                    s.background = p.background;
                    s.glass = p.glass;
                    s.theme = p.theme;
                    out.changed = true;
                }
            }
        });
        ui.add_space(2.0);
        Self::settings_section(ui, pal, i18n::tr(lang, "Тема и цвет"));

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Тема"), label_w);
            for (pref, label) in [
                (ThemePref::System, i18n::tr(lang, "Системная")),
                (ThemePref::Dark, i18n::tr(lang, "Тёмная")),
                (ThemePref::Light, i18n::tr(lang, "Светлая")),
            ] {
                if widgets::radio_chip(ui, pal, self.state.settings.theme == pref, label).clicked() && self.state.settings.theme != pref {
                    self.state.settings.theme = pref;
                    out.changed = true;
                }
            }
        });

        ui.add_space(2.0);
        ui.label(RichText::new(i18n::tr(lang, "Цвет акцента")).size(12.5).color(pal.text_muted));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            for a in Accent::ALL {
                let (c1, c2) = theme::accent_pair(a, pal.dark);
                if widgets::swatch_chip(ui, pal, self.state.settings.accent == a, c1, c2, i18n::tr(lang, a.label())).clicked()
                    && self.state.settings.accent != a
                {
                    self.state.settings.accent = a;
                    out.changed = true;
                }
            }
        });

        ui.add_space(2.0);
        ui.label(RichText::new(i18n::tr(lang, "Фон")).size(12.5).color(pal.text_muted));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            for bg in Background::ALL {
                if widgets::bg_thumb(ui, pal, self.state.settings.background == bg, self.state.settings.style, bg, pal.dark, self.state.settings.accent, i18n::tr(lang, bg.label())).clicked()
                    && self.state.settings.background != bg
                {
                    self.state.settings.background = bg;
                    out.changed = true;
                }
            }
        });
    }

    /// Right half of the "Оформление" tab: glass, animations, particles, density.
    fn settings_look_right(&mut self, ui: &mut Ui, pal: &Palette, out: &mut SettingsOutcome) {
        let lang = self.state.settings.language;
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let label_w = 104.0;
        Self::settings_section(ui, pal, i18n::tr(lang, "Эффекты"));

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Стекло"), label_w);
            for (glass, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.glass == glass, label).clicked() && self.state.settings.glass != glass {
                    self.state.settings.glass = glass;
                    out.changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Анимации"), label_w);
            for (reduce, label) in [(false, i18n::tr(lang, "Вкл")), (true, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.reduce_motion == reduce, label).clicked()
                    && self.state.settings.reduce_motion != reduce
                {
                    self.state.settings.reduce_motion = reduce;
                    out.changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Скорость"), label_w);
            for speed in [AnimSpeed::Slow, AnimSpeed::Normal, AnimSpeed::Fast] {
                if widgets::radio_chip(ui, pal, self.state.settings.anim_speed == speed, i18n::tr(lang, speed.label())).clicked()
                    && self.state.settings.anim_speed != speed
                {
                    self.state.settings.anim_speed = speed;
                    out.changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Частицы"), label_w);
            for (on, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.particles == on, label).clicked() && self.state.settings.particles != on {
                    self.state.settings.particles = on;
                    out.changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Карточки"), label_w);
            for (density, label) in [(Density::Detailed, i18n::tr(lang, "Подробно")), (Density::Compact, i18n::tr(lang, "Компактно"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.density == density, label).clicked() && self.state.settings.density != density {
                    self.state.settings.density = density;
                    out.changed = true;
                    out.compact_log = density == Density::Compact;
                }
            }
        });

        ui.add_space(4.0);
        Self::settings_section(ui, pal, i18n::tr(lang, "Язык интерфейса"));
        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Язык"), label_w);
            for l in Lang::ALL {
                if widgets::radio_chip(ui, pal, self.state.settings.language == l, l.label()).clicked()
                    && self.state.settings.language != l
                {
                    self.state.settings.language = l;
                    out.changed = true;
                }
            }
        });
        ui.label(
            RichText::new(i18n::tr(lang, "English переводит основные экраны и настройки; журнал событий остаётся на русском."))
                .size(12.0)
                .color(pal.text_muted),
        );
    }
    fn settings_behavior_left(&mut self, ui: &mut Ui, pal: &Palette, out: &mut SettingsOutcome) {
        let lang = self.state.settings.language;
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let label_w = 128.0;
        Self::settings_section(ui, pal, i18n::tr(lang, "Опрос и окно"));

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Интервал опроса"), label_w);
            let before = self.state.settings.poll_interval_sec;
            egui::ComboBox::from_id_salt("poll_interval")
                .width(158.0)
                .selected_text(RichText::new(interval_label(before, lang)).color(pal.text))
                .show_ui(ui, |ui| {
                    for sec in [15u64, 30, 60, 120, 300] {
                        ui.selectable_value(&mut self.state.settings.poll_interval_sec, sec, interval_label(sec, lang));
                    }
                });
            if self.state.settings.poll_interval_sec != before {
                out.changed = true;
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Сортировка"), label_w);
            for (mode, label) in [
                (SortMode::Urgent, i18n::tr(lang, "По важности")),
                (SortMode::Manual, i18n::tr(lang, "Вручную")),
            ] {
                if widgets::radio_chip(ui, pal, self.state.settings.sort_mode == mode, label).clicked() && self.state.settings.sort_mode != mode {
                    self.state.settings.sort_mode = mode;
                    out.changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Закрытие окна"), label_w);
            for (to_tray, label) in [
                (true, i18n::tr(lang, "Свернуть в трей")),
                (false, i18n::tr(lang, "Выходить")),
            ] {
                if widgets::radio_chip(ui, pal, self.state.settings.close_to_tray == to_tray, label).clicked()
                    && self.state.settings.close_to_tray != to_tray
                {
                    self.state.settings.close_to_tray = to_tray;
                    out.changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "При запуске"), label_w);
            for (min, label) in [
                (true, i18n::tr(lang, "Свёрнутым")),
                (false, i18n::tr(lang, "Обычное окно")),
            ] {
                if widgets::radio_chip(ui, pal, self.state.settings.start_minimized == min, label).clicked()
                    && self.state.settings.start_minimized != min
                {
                    self.state.settings.start_minimized = min;
                    out.changed = true;
                }
            }
        });
    }

    /// "Поведение" tab, right column: notifications, autostart, hidden devices.
    fn settings_behavior_right(&mut self, ui: &mut Ui, pal: &Palette, out: &mut SettingsOutcome) {
        let lang = self.state.settings.language;
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let label_w = 124.0;
        Self::settings_section(ui, pal, i18n::tr(lang, "Уведомления и запуск"));

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Уведомления"), label_w);
            for (en, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.notify_enabled == en, label).clicked()
                    && self.state.settings.notify_enabled != en
                {
                    self.state.settings.notify_enabled = en;
                    out.changed = true;
                }
            }
            let before = self.state.settings.notify_threshold;
            egui::ComboBox::from_id_salt("notify_threshold")
                .width(62.0)
                .selected_text(RichText::new(format!("{before}%")).color(pal.text))
                .show_ui(ui, |ui| {
                    for v in [10u8, 15, 20, 25, 30] {
                        ui.selectable_value(&mut self.state.settings.notify_threshold, v, format!("{v}%"));
                    }
                });
            if self.state.settings.notify_threshold != before {
                out.changed = true;
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Автозапуск"), label_w);
            for (en, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.launch_at_login == en, label).clicked()
                    && self.state.settings.launch_at_login != en
                {
                    out.launch_toggle = Some(en);
                }
            }
        });

        let hidden = self.state.devices.iter().filter(|d| d.hidden).count();
        if hidden > 0 {
            ui.horizontal(|ui| {
                Self::settings_label(ui, pal, i18n::tr(lang, "Скрытые"), label_w);
                if widgets::icon_pill(ui, pal, Some(Icon::Eye), &i18n::fmt(lang, "Показать ({})", &[&hidden.to_string()]), PillStyle::Secondary, true).clicked() {
                    // Open the add window on top (closing Settings, otherwise it would cover it).
                    self.show_add = true;
                    self.show_settings = false;
                }
            });
        }
        ui.add_space(4.0);
        Self::settings_section(ui, pal, i18n::tr(lang, "Прогноз и тихие часы"));
        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Прогноз-уведомления"), label_w);
            for (on, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.forecast_notify == on, label).clicked()
                    && self.state.settings.forecast_notify != on
                {
                    self.state.settings.forecast_notify = on;
                    out.changed = true;
                }
            }
        });
        ui.label(
            RichText::new(i18n::tr(lang, "Предупреждения «скоро разрядится» (≤ 30 мин) и «скоро зарядится полностью» (≤ 15 мин)."))
                .size(12.0)
                .color(pal.text_muted),
        );

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Тихие часы"), label_w);
            for (on, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.quiet_hours == on, label).clicked()
                    && self.state.settings.quiet_hours != on
                {
                    self.state.settings.quiet_hours = on;
                    out.changed = true;
                }
            }
        });
        if self.state.settings.quiet_hours {
            ui.horizontal(|ui| {
                Self::settings_label(ui, pal, i18n::tr(lang, "Не беспокоить"), label_w);
                let hour_label = |h: u8| format!("{:02}:00", h % 24);
                let before = self.state.settings.quiet_start;
                egui::ComboBox::from_id_salt("quiet_start")
                    .width(78.0)
                    .selected_text(RichText::new(hour_label(before)).color(pal.text))
                    .show_ui(ui, |ui| {
                        for h in 0u8..24 {
                            ui.selectable_value(&mut self.state.settings.quiet_start, h, hour_label(h));
                        }
                    });
                ui.label(RichText::new("—").color(pal.text_muted));
                let before_end = self.state.settings.quiet_end;
                egui::ComboBox::from_id_salt("quiet_end")
                    .width(78.0)
                    .selected_text(RichText::new(hour_label(before_end)).color(pal.text))
                    .show_ui(ui, |ui| {
                        for h in 0u8..24 {
                            ui.selectable_value(&mut self.state.settings.quiet_end, h, hour_label(h));
                        }
                    });
                if self.state.settings.quiet_start != before || self.state.settings.quiet_end != before_end {
                    out.changed = true;
                }
            });
            let quiet_now = self.state.settings.is_quiet_at(now());
            ui.label(
                RichText::new(i18n::tr(
                    lang,
                    if quiet_now {
                        "Сейчас тихие часы: всплывающие уведомления подавляются (события по-прежнему пишутся в журнал)."
                    } else {
                        "В тихие часы всплывающие уведомления подавляются; окно через полночь поддерживается."
                    },
                ))
                .size(12.0)
                .color(pal.text_muted),
            );
        }

        ui.add_space(4.0);
        Self::settings_section(ui, pal, i18n::tr(lang, "Резервная копия"));
        ui.horizontal_wrapped(|ui| {
            if widgets::icon_pill(ui, pal, Some(Icon::Refresh), i18n::tr(lang, "Экспорт (JSON + CSV)"), PillStyle::Secondary, true)
                .on_hover_text(i18n::tr(lang, "Сохранить настройки, устройства и историю в backup.json, а точки истории — в history.csv (папка %APPDATA%\\BatteryHubRS)"))
                .clicked()
            {
                out.export = true;
            }
            if widgets::icon_pill(ui, pal, Some(Icon::Plus), i18n::tr(lang, "Импорт из backup.json"), PillStyle::Secondary, true)
                .on_hover_text(i18n::tr(lang, "Заменить текущие настройки, устройства и историю содержимым backup.json"))
                .clicked()
            {
                out.import = true;
            }
        });
        if let Some(note) = &self.backup_note {
            ui.label(RichText::new(note).size(12.0).color(pal.text_secondary));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(i18n::tr(lang, "Настройки сохраняются автоматически и применяются сразу."))
                .size(12.0)
                .color(pal.text_muted),
        );
    }

    /// "Трей" tab: icon mode, shape, colour, offline filter.
    fn settings_tray_left(&mut self, ui: &mut Ui, pal: &Palette, out: &mut SettingsOutcome) {
        let lang = self.state.settings.language;
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let label_w = 172.0;
        Self::settings_section(ui, pal, i18n::tr(lang, "Значок"));

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Значок в трее"), label_w);
            let enabled = self.state.settings.tray_enabled;
            let mode = self.state.settings.tray_mode;
            for (en, md, label) in [
                (true, TrayMode::List, i18n::tr(lang, "Общий")),
                (true, TrayMode::PerDevice, i18n::tr(lang, "По устройствам")),
                (false, TrayMode::List, i18n::tr(lang, "Скрыть")),
            ] {
                let selected = enabled == en && (!en || mode == md);
                if widgets::radio_chip(ui, pal, selected, label).clicked() && !selected {
                    self.state.settings.tray_enabled = en;
                    self.state.settings.tray_mode = md;
                    self.tray_failed = false;
                    out.changed = true;
                    out.tray_changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Вид значка"), label_w);
            for shape in TrayIconShape::ALL {
                if widgets::radio_chip(ui, pal, self.state.settings.tray_icon_shape == shape, i18n::tr(lang, shape.label())).clicked()
                    && self.state.settings.tray_icon_shape != shape
                {
                    self.state.settings.tray_icon_shape = shape;
                    out.changed = true;
                    out.tray_changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Цвет значка"), label_w);
            for color in TrayColor::ALL {
                if widgets::radio_chip(ui, pal, self.state.settings.tray_color == color, i18n::tr(lang, color.label())).clicked()
                    && self.state.settings.tray_color != color
                {
                    self.state.settings.tray_color = color;
                    out.changed = true;
                    out.tray_changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Скрывать выключенные"), label_w);
            for (on, label) in [(false, i18n::tr(lang, "Нет")), (true, i18n::tr(lang, "Да"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.tray_hide_offline == on, label).clicked()
                    && self.state.settings.tray_hide_offline != on
                {
                    self.state.settings.tray_hide_offline = on;
                    out.changed = true;
                    out.tray_changed = true;
                }
            }
        });
        ui.label(
            RichText::new(i18n::tr(lang, "«Скрывать выключенные» работает в режиме «По устройствам»: значки выключенных или спящих устройств убираются из трея, пока они не ответят."))
                .size(12.0)
                .color(pal.text_muted),
        );
        ui.add_space(4.0);
        self.settings_tray_taskbar(ui, pal, out);
    }

    /// "Трей" tab: charge panel on the taskbar (style, capsule colour, LED indicator).
    fn settings_tray_taskbar(&mut self, ui: &mut Ui, pal: &Palette, out: &mut SettingsOutcome) {
        let lang = self.state.settings.language;
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let label_w = 172.0;
        Self::settings_section(ui, pal, i18n::tr(lang, "Панель задач"));
        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Показывать заряд"), label_w);
            for (on, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.taskbar_widget == on, label).clicked()
                    && self.state.settings.taskbar_widget != on
                {
                    self.state.settings.taskbar_widget = on;
                    out.changed = true;
                }
            }
        });
        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Стиль панели"), label_w);
            for st in TaskbarStyle::ALL {
                if widgets::radio_chip(ui, pal, self.state.settings.taskbar_style == st, i18n::tr(lang, st.label())).clicked()
                    && self.state.settings.taskbar_style != st
                {
                    self.state.settings.taskbar_style = st;
                    out.changed = true;
                }
            }
        });
        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Цвет капсулы"), label_w);
            for tint in TaskbarTint::ALL {
                if widgets::radio_chip(ui, pal, self.state.settings.taskbar_tint == tint, i18n::tr(lang, tint.label())).clicked()
                    && self.state.settings.taskbar_tint != tint
                {
                    self.state.settings.taskbar_tint = tint;
                    out.changed = true;
                }
            }
        });
        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Зелёный индикатор"), label_w);
            for (on, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.taskbar_led == on, label).clicked()
                    && self.state.settings.taskbar_led != on
                {
                    self.state.settings.taskbar_led = on;
                    out.changed = true;
                }
            }
        });
        ui.label(
            RichText::new(i18n::tr(
                lang,
                "Заряд устройств рядом с часами; клик по панели открывает Battery Hub. «Dynamic Island» — чёрная капсула с зелёной точкой и молнией зарядки, «Liquid Glass» — стеклянная капсула, «Прозрачная» — без фона в покое.",
            ))
            .size(12.0)
            .color(pal.text_muted),
        );
    }

    /// "Трей" tab: tooltip, click action and context-menu items.
    fn settings_tray_right(&mut self, ui: &mut Ui, pal: &Palette, out: &mut SettingsOutcome) {
        let lang = self.state.settings.language;
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
        let label_w = 172.0;
        Self::settings_section(ui, pal, i18n::tr(lang, "Подсказка и клик"));

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Подсказка"), label_w);
            for tip in TrayTooltip::ALL {
                if widgets::radio_chip(ui, pal, self.state.settings.tray_tooltip == tip, i18n::tr(lang, tip.label())).clicked()
                    && self.state.settings.tray_tooltip != tip
                {
                    self.state.settings.tray_tooltip = tip;
                    out.changed = true;
                    out.tray_changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Клик по значку"), label_w);
            for click in TrayClick::ALL {
                if widgets::radio_chip(ui, pal, self.state.settings.tray_click == click, i18n::tr(lang, click.label())).clicked()
                    && self.state.settings.tray_click != click
                {
                    self.state.settings.tray_click = click;
                    out.changed = true;
                }
            }
        });
        ui.label(
            RichText::new(i18n::tr(lang, "Двойной клик по значку всегда открывает окно Battery Hub."))
                .size(12.0)
                .color(pal.text_muted),
        );

        ui.add_space(4.0);
        Self::settings_section(ui, pal, i18n::tr(lang, "Меню трея"));

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Обновить заряд"), label_w);
            for (on, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.tray_menu_refresh == on, label).clicked()
                    && self.state.settings.tray_menu_refresh != on
                {
                    self.state.settings.tray_menu_refresh = on;
                    out.changed = true;
                    out.tray_changed = true;
                }
            }
        });

        ui.horizontal(|ui| {
            Self::settings_label(ui, pal, i18n::tr(lang, "Список устройств"), label_w);
            for (on, label) in [(true, i18n::tr(lang, "Вкл")), (false, i18n::tr(lang, "Выкл"))] {
                if widgets::radio_chip(ui, pal, self.state.settings.tray_menu_devices == on, label).clicked()
                    && self.state.settings.tray_menu_devices != on
                {
                    self.state.settings.tray_menu_devices = on;
                    out.changed = true;
                    out.tray_changed = true;
                }
            }
        });
        ui.label(
            RichText::new(i18n::tr(lang, "В меню трея всегда есть «Открыть Battery Hub», «Настройки…» и «Выход»."))
                .size(12.0)
                .color(pal.text_muted),
        );
    }

    fn apply_settings_outcome(&mut self, out: SettingsOutcome, ctx: &egui::Context) {
        let lang = self.state.settings.language;
        if let Some(enable) = out.launch_toggle {
            let lang = self.state.settings.language;
            let result = if self.test_mode { Ok(()) } else { autostart::set_enabled(enable) };
            match result {
                Ok(()) => {
                    self.state.settings.launch_at_login = enable;
                    self.push_log(
                        i18n::tr(
                            lang,
                            if enable {
                                "Автозапуск при входе включён"
                            } else {
                                "Автозапуск при входе выключен"
                            },
                        )
                        .into(),
                    );
                }
                Err(e) => {
                    self.push_log(format!("Автозапуск: {e}"));
                    self.state.settings.launch_at_login = autostart::is_enabled();
                }
            }
            self.save();
        }

        if out.export {
            let lang = self.state.settings.language;
            let result = match &self.backup_dir {
                Some(dir) => store::export_backup_in(&self.state, dir),
                None => store::export_backup(&self.state),
            };
            match result {
                Ok((json, csv)) => {
                    let note = i18n::fmt(lang, "Экспортировано: {} и {}", &[&json.display().to_string(), &csv.display().to_string()]);
                    self.push_log(note.clone());
                    self.backup_note = Some(note);
                }
                Err(e) => {
                    let note = i18n::fmt(lang, "Не удалось экспортировать: {}", &[&e.to_string()]);
                    self.push_log(note.clone());
                    self.backup_note = Some(note);
                }
            }
        }
        if out.import {
            let lang = self.state.settings.language;
            let result = match &self.backup_dir {
                Some(dir) => store::import_backup_from(dir),
                None => store::import_backup(),
            };
            match result {
                Ok(loaded) => {
                    let devices = loaded.devices.len();
                    self.state = loaded;
                    self.state.settings.launch_at_login = autostart::is_enabled();
                    self.notify_state.clear();
                    self.mark_wanted_dirty();
                    self.polling = true;
                    self.scan_started = Instant::now();
                    let note = i18n::fmt(lang, "Импортировано из backup.json: устройств — {}", &[&devices.to_string()]);
                    self.push_log(note.clone());
                    self.backup_note = Some(note);
                    self.save();
                    self.update_tray();
                }
                Err(e) => {
                    let note = i18n::fmt(lang, "Не удалось импортировать backup.json: {}", &[&e.to_string()]);
                    self.push_log(note.clone());
                    self.backup_note = Some(note);
                }
            }
            ctx.request_repaint();
        }
        if out.changed {
            self.save();
            if self.state.settings.poll_interval_sec != self.last_interval_sent {
                self.last_interval_sent = self.state.settings.poll_interval_sec;
                let _ = self.cmd_tx.send(PollCommand::SetInterval(self.last_interval_sent));
                self.polling = true;
                self.scan_started = Instant::now();
                self.push_log(format!("Интервал опроса: {}", interval_label(self.last_interval_sent, lang)));
            }
            if out.compact_log {
                self.push_log("Плотность карточек: компактно".into());
            }
            if out.tray_changed {
                self.tray_failed = false;
            }
            // Any appearance change (accent, background, theme, glass) also re-colours tray icons.
            self.update_tray();
            ctx.request_repaint();
        }
    }

    /// Separate Settings window with tabs: "Оформление", "Поведение", "Трей".
    fn settings_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        let mut close = false;
        let mut out = SettingsOutcome::default();
        let lang = self.state.settings.language;
        let mut win = egui::Window::new(i18n::tr(lang, "Настройки"))
            .id(egui::Id::unique("bh_settings_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(880.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0]);
        if pal.is_ios {
            win = win.frame(widgets::window_frame(pal));
        }
        let shown = win.show(ctx, |ui| {
                ui.set_min_width(860.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (tab, label) in [
                        (SettingsTab::Look, i18n::tr(lang, "Оформление")),
                        (SettingsTab::Behavior, i18n::tr(lang, "Поведение")),
                        (SettingsTab::Tray, i18n::tr(lang, "Трей")),
                    ] {
                        if widgets::tab_chip(ui, pal, self.settings_tab == tab, label).clicked() {
                            self.settings_tab = tab;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_pill(ui, pal, None, i18n::tr(lang, "Готово"), PillStyle::Primary, true).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
                Frame::NONE
                    .fill(pal.nested_fill)
                    .stroke(Stroke::new(1.0, pal.nested_stroke))
                    .corner_radius(CornerRadius::same(if pal.is_ios { 20 } else { 16 }))
                    .inner_margin(Margin::symmetric(18, 14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ScrollArea::vertical().id_salt("settings_scroll").max_height(490.0).min_scrolled_height(490.0).auto_shrink([false, true]).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            match self.settings_tab {
                                SettingsTab::Look => {
                                    ui.columns(2, |cols| {
                                        self.settings_look_left(&mut cols[0], pal, &mut out);
                                        self.settings_look_right(&mut cols[1], pal, &mut out);
                                    });
                                }
                                SettingsTab::Behavior => {
                                    ui.columns(2, |cols| {
                                        self.settings_behavior_left(&mut cols[0], pal, &mut out);
                                        self.settings_behavior_right(&mut cols[1], pal, &mut out);
                                    });
                                }
                                SettingsTab::Tray => {
                                    self.settings_tray_left(ui, pal, &mut out);
                                    ui.add_space(8.0);
                                    self.settings_tray_right(ui, pal, &mut out);
                                }
                            }
                        });
                    });
            });
        if let Some(r) = shown {
            widgets::paint_window_rim(ctx, r.response.rect, pal);
        }
        if close || !open {
            self.show_settings = false;
        }
        self.apply_settings_outcome(out, ctx);
    }

    fn actions_row(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        let lang = self.state.settings.language;
        ui.horizontal(|ui| {
            let label = if self.polling { i18n::tr(lang, "Проверяю…") } else { i18n::tr(lang, "Проверить заряд") };
            if widgets::icon_pill(ui, pal, Some(Icon::Refresh), label, PillStyle::Primary, !self.polling).clicked() {
                self.refresh(ctx);
            }
            ui.add_space(4.0);
            let can_hide = self.tray.is_some() || self.state.settings.tray_enabled;
            if widgets::icon_pill(ui, pal, Some(Icon::Minimize), i18n::tr(lang, "Свернуть в трей"), PillStyle::Secondary, can_hide).clicked() {
                self.hide_to_tray(ctx);
            }
            ui.add_space(8.0);
            // status dot + text
            let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            let dot = if self.polling { pal.accent_blue } else { pal.good };
            ui.painter().circle_filled(dr.center(), 4.0, dot);
            if self.polling {
                ui.painter().circle_stroke(dr.center(), 7.0, Stroke::new(1.2, theme::fade(dot, 0.4)));
            }
            let status = if self.polling {
                i18n::tr(lang, "Опрос устройств…").to_string()
            } else {
                match self.last_scan_at {
                    Some(t) => i18n::fmt(lang, "Готов к работе. · обновлено {}", &[&fmt_ago(now() - t, lang)]),
                    None => i18n::tr(lang, "Готов к работе.").to_string(),
                }
            };
            ui.label(RichText::new(status).size(14.5).color(pal.text));
        });
        ui.add_space(2.0);
        let frac = if self.polling {
            let t = self.anim_time;
            Some(0.18 + 0.22 * (t * 4.0).sin().abs())
        } else if self.last_scan_at.is_some() {
            None
        } else {
            None
        };
        let width = ui.available_width();
        widgets::progress_line(ui, pal, frac, width);
    }

    fn log_panel(&mut self, ui: &mut Ui, pal: &Palette) {
        let lang = self.state.settings.language;
        let mut frame = Frame::NONE
            .fill(pal.panel_fill)
            .stroke(Stroke::new(1.0, pal.panel_stroke))
            .corner_radius(CornerRadius::same(pal.radius_panel))
            .inner_margin(Margin::symmetric(16, 11));
        if pal.is_ios {
            frame = frame.shadow(widgets::card_shadow(pal));
        }
        let outer = frame
            .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.label(widgets::strong(i18n::tr(lang, "Журнал событий"), 13.5, pal.text_secondary));
            Frame::NONE
                .fill(pal.nested_fill)
                .stroke(Stroke::new(1.0, pal.nested_stroke))
                .corner_radius(CornerRadius::same(if pal.is_ios { 14 } else { 12 }))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::vertical()
                        .id_salt("log_scroll")
                        .max_height(80.0)
                        .min_scrolled_height(80.0)
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            if self.log.is_empty() {
                                ui.label(RichText::new(i18n::tr(lang, "Здесь появятся события: найденные устройства, обновления заряда, отключения.")).size(13.0).color(pal.text_muted));
                            }
                            for item in &self.log {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new(fmt_clock(item.t)).size(12.0).color(pal.text_muted).monospace());
                                    ui.label(RichText::new(&item.text).size(13.0).color(pal.text_secondary));
                                });
                            }
                        });
                });
        });
        widgets::paint_glass_rim(ui.painter(), outer.response.rect, pal.radius_panel, pal);
    }

    // ---- windows ----

    fn add_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.show_add {
            return;
        }
        let mut open = true;
        let mut to_add: Option<String> = None;
        let mut to_unhide: Option<String> = None;
        let mut to_configure: Option<String> = None;
        let mut refresh_clicked = false;
        let polling = self.polling;
        let lang = self.state.settings.language;

        let mut win = egui::Window::new(i18n::tr(lang, "Добавить устройство"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0]);
        if pal.is_ios {
            win = win.frame(widgets::window_frame(pal));
        }
        let shown = win.show(ctx, |ui| {
                ui.set_min_width(540.0);
                ui.label(
                    RichText::new(i18n::tr(lang, "Поддерживаются устройства Logitech (HID++), Bluetooth-устройства, заряд которых видит Windows, и геймпады Xbox."))
                        .size(13.0)
                        .color(pal.text_muted),
                );
                ui.add_space(4.0);

                let tracked: HashSet<String> = self.state.devices.iter().map(|d| d.id.clone()).collect();
                let mut seen: HashSet<String> = HashSet::new();
                let candidates: Vec<ScanEntry> = self
                    .discovered
                    .iter()
                    .filter(|e| e.device.supported && !tracked.contains(&e.device.id) && seen.insert(e.device.id.clone()))
                    .cloned()
                    .collect();

                if candidates.is_empty() {
                    Frame::NONE
                        .fill(pal.nested_fill)
                        .stroke(Stroke::new(1.0, pal.nested_stroke))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(widgets::strong(i18n::tr(lang, "Новых устройств не найдено"), 15.5, pal.text));
                            ui.label(
                                RichText::new(i18n::tr(lang, "Включите устройство или подключите приёмник и нажмите «Обновить список»."))
                                    .size(13.0)
                                    .color(pal.text_muted),
                            );
                        });
                } else {
                    ScrollArea::vertical().id_salt("add_list").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for e in &candidates {
                            Frame::NONE
                                .fill(pal.nested_fill)
                                .stroke(Stroke::new(1.0, pal.nested_stroke))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(Margin::symmetric(12, 9))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        widgets::draw_icon_badge(ui, pal, 38.0, e.device.kind, pal.accent_blue);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.add(egui::Label::new(widgets::strong(e.device.name.clone(), 15.5, pal.text)).truncate());
                                            ui.label(
                                                RichText::new(format!("{} · {}", i18n::tr(lang, e.device.kind.label()), e.device.connection.label()))
                                                    .size(12.5)
                                                    .color(pal.text_muted),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if widgets::icon_pill(ui, pal, Some(Icon::Plus), i18n::tr(lang, "Добавить"), PillStyle::Primary, true).clicked() {
                                                to_add = Some(e.device.id.clone());
                                            }
                                            if let Some(r) = e.reading {
                                                if e.connected {
                                                    ui.label(widgets::strong(
                                                        format!("{}%", r.capacity),
                                                        16.0,
                                                        widgets::charge_color(pal, r.capacity, r.is_charging()),
                                                    ));
                                                }
                                            }
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
                }

                let hidden: Vec<(String, String, DeviceKind, Option<Reading>, bool)> = self
                    .state
                    .devices
                    .iter()
                    .filter(|d| d.hidden)
                    .map(|d| (d.id.clone(), d.display_name().to_string(), d.kind, d.last, d.connected))
                    .collect();
                if !hidden.is_empty() {
                    ui.add_space(6.0);
                    ui.label(widgets::strong(i18n::tr(lang, "Скрытые устройства"), 14.0, pal.text_secondary));
                    for (id, name, kind, last, connected) in hidden {
                        Frame::NONE
                            .fill(pal.nested_fill)
                            .stroke(Stroke::new(1.0, pal.nested_stroke))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    widgets::draw_icon_badge(ui, pal, 34.0, kind, pal.accent);
                                    ui.add(egui::Label::new(widgets::strong(name, 15.0, pal.text)).truncate());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if widgets::icon_pill(ui, pal, Some(Icon::Eye), i18n::tr(lang, "Показать"), PillStyle::Secondary, true).clicked() {
                                            to_unhide = Some(id.clone());
                                        }
                                        if let Some(r) = last {
                                            let col = if connected { pal.text_secondary } else { pal.text_muted };
                                            ui.label(widgets::strong(format!("{}%", r.capacity), 15.0, col));
                                        }
                                    });
                                });
                            });
                        ui.add_space(4.0);
                    }
                }

                // Unsupported devices that can be configured by hand in the setup wizard.
                let tracked_now: HashSet<String> = self.state.devices.iter().map(|d| d.id.clone()).collect();
                let mut seen_other: HashSet<String> = HashSet::new();
                let others: Vec<ScanEntry> = self
                    .discovered
                    .iter()
                    .filter(|e| {
                        !e.device.supported && e.device.driver == "generic" && !tracked_now.contains(&e.device.id) && seen_other.insert(e.device.id.clone())
                    })
                    .cloned()
                    .collect();
                if !others.is_empty() {
                    ui.add_space(6.0);
                    ui.label(widgets::strong(i18n::tr(lang, "Другие устройства"), 14.0, pal.text_secondary));
                    ui.label(
                        RichText::new(i18n::tr(lang, "Их протокол неизвестен, но заряд можно найти вручную: «Настроить» запустит сканирование отчётов."))
                            .size(12.0)
                            .color(pal.text_muted),
                    );
                    ScrollArea::vertical().id_salt("add_other_list").max_height(200.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for e in &others {
                            Frame::NONE
                                .fill(pal.nested_fill)
                                .stroke(Stroke::new(1.0, pal.nested_stroke))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        widgets::draw_icon_badge(ui, pal, 36.0, e.device.kind, pal.accent);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.add(egui::Label::new(widgets::strong(e.device.name.clone(), 15.0, pal.text)).truncate());
                                            let vidpid = match (e.device.vid, e.device.pid) {
                                                (Some(v), Some(p)) => format!("{v:04x}:{p:04x}"),
                                                _ => String::new(),
                                            };
                                            ui.label(RichText::new(format!("{vidpid} · {}", i18n::tr(lang, "протокол неизвестен"))).size(12.0).color(pal.text_muted));
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if widgets::icon_pill(ui, pal, Some(Icon::Settings), i18n::tr(lang, "Настроить"), PillStyle::Secondary, true).clicked() {
                                                to_configure = Some(e.device.id.clone());
                                            }
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::icon_pill(ui, pal, Some(Icon::Refresh), if polling { i18n::tr(lang, "Сканирую…") } else { i18n::tr(lang, "Обновить список") }, PillStyle::Secondary, !polling).clicked() {
                        refresh_clicked = true;
                    }
                    ui.label(
                        RichText::new(i18n::fmt(lang, "Найдено устройств: {}", &[&self.discovered.iter().filter(|e| e.device.supported).count().to_string()]))
                            .size(12.5)
                            .color(pal.text_muted),
                    );
                });
            });
        if let Some(r) = shown {
            widgets::paint_window_rim(ctx, r.response.rect, pal);
        }

        if refresh_clicked {
            self.refresh(ctx);
        }
        if let Some(id) = to_add {
            self.add_device(&id);
        }
        if let Some(id) = to_unhide {
            self.set_hidden(&id, false);
        }
        if let Some(id) = to_configure {
            self.show_add = false;
            self.open_wizard(&id);
            return;
        }
        if !open {
            self.show_add = false;
        }
    }

    fn detail_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(id) = self.selected.clone() else { return };
        let Some(dev) = self.state.devices.iter().find(|d| d.id == id).cloned() else {
            self.selected = None;
            return;
        };
        let mut open = true;
        let mut action: Option<CardAction> = None;
        let mut threshold_change: Option<Option<u8>> = None;
        let mut reset_history = false;
        let now_ts = now();
        let lang = self.state.settings.language;
        let (status_text, status_color) = self.status_of(&dev, pal);
        let time = ctx.input(|i| i.time) as f32;

        let mut win = egui::Window::new(dev.display_name().to_string())
            .id(egui::Id::unique("bh_detail_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0]);
        if pal.is_ios {
            win = win.frame(widgets::window_frame(pal));
        }
        let shown = win.show(ctx, |ui| {
                ui.set_min_width(520.0);
                ui.horizontal(|ui| {
                    // Big ring.
                    let (rrect, _) = ui.allocate_exact_size(Vec2::splat(136.0), Sense::hover());
                    let p = ui.painter();
                    p.rect(rrect, CornerRadius::same(18), pal.nested_fill, Stroke::new(1.0, pal.nested_stroke), StrokeKind::Inside);
                    let c = rrect.center();
                    match dev.last {
                        Some(r) => {
                            let col = widgets::charge_color(pal, r.capacity, r.is_charging());
                            let ring_col = if dev.connected { col } else { theme::fade(col, 0.45) };
                            widgets::draw_ring(p, c, 48.0, 9.0, r.capacity as f32 / 100.0, ring_col, pal.ring_track);
                            p.text(c, Align2::CENTER_CENTER, format!("{}%", r.capacity), theme::font_bold(30.0), pal.text);
                            if r.is_charging() {
                                widgets::draw_icon(p, c + Vec2::new(0.0, 28.0), 14.0, Icon::Bolt, pal.charging);
                            }
                        }
                        None => {
                            widgets::draw_ring(p, c, 48.0, 9.0, 0.0, pal.text_muted, pal.ring_track);
                            p.text(c, Align2::CENTER_CENTER, "—", theme::font_bold(30.0), pal.text_muted);
                        }
                    }
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            let dot_col = match dev.last {
                                Some(r) if dev.connected && dev.last_error.is_none() => {
                                    widgets::charge_color(pal, r.capacity, r.is_charging())
                                }
                                Some(_) if dev.last_error.is_some() => pal.bad,
                                _ => pal.text_muted,
                            };
                            ui.painter().circle_filled(dr.center(), 4.0, dot_col);
                            let _ = (time, status_color);
                            ui.label(widgets::strong(status_text.clone(), 16.0, if dev.connected { pal.text } else { pal.text_secondary }));
                        });
                        ui.label(RichText::new(format!("{} · {}", i18n::tr(lang, dev.kind.label()), dev.connection)).size(13.0).color(pal.text_muted));
                        ui.add_space(2.0);
                        // Forecast: history-based when there is enough data, otherwise a typical-rate estimate.
                        let (forecast_value, forecast_hover) = match dev.last {
                            Some(r) if r.is_charging() && dev.connected => match dev.hours_to_full_at(now_ts) {
                                Some(h) => {
                                    let eta = now_ts + (h * 3600.0).round() as i64;
                                    (
                                        i18n::fmt(lang, "~{} до 100%", &[&fmt_hours(h, lang)]),
                                        Some(i18n::fmt(
                                            lang,
                                            "Оценка: зарядится примерно к {} — по истории зарядки, а при её нехватке по типичной скорости для типа «{}».",
                                            &[&fmt_eta(eta, now_ts), i18n::tr(lang, dev.kind.label())],
                                        )),
                                    )
                                }
                                None => (i18n::tr(lang, "Заряжается").into(), None),
                            },
                            Some(r) if !r.is_charging() => match dev.hours_left_at(now_ts) {
                                Some(h) => {
                                    let eta = now_ts + (h * 3600.0).round() as i64;
                                    let basis = if dev.forecast_from_history(now_ts) {
                                        i18n::tr(lang, "по истории разряда")
                                    } else {
                                        i18n::tr(lang, "по типичному расходу для этого типа устройства; уточнится по мере накопления истории")
                                    };
                                    (
                                        fmt_hours(h, lang),
                                        Some(i18n::fmt(
                                            lang,
                                            "Оценка: разрядится примерно к {} — {}.",
                                            &[&fmt_eta(eta, now_ts), basis],
                                        )),
                                    )
                                }
                                None => ("—".into(), None),
                            },
                            _ => ("—".into(), None),
                        };
                        // Stats boxes.
                        let stat = |ui: &mut Ui, title: &str, value: String, hover: Option<String>| {
                            let resp = Frame::NONE
                                .fill(pal.nested_fill)
                                .stroke(Stroke::new(1.0, pal.nested_stroke))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(11, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(104.0);
                                    ui.label(RichText::new(title).size(11.0).color(pal.text_muted));
                                    ui.label(widgets::strong(value, 15.0, pal.text));
                                })
                                .response;
                            if let Some(h) = hover {
                                let _ = resp.on_hover_text(h);
                            }
                        };
                        ui.horizontal(|ui| {
                            stat(
                                ui,
                                i18n::tr(lang, "Обновлено"),
                                match dev.last_at {
                                    Some(t) if dev.connected => fmt_ago(now_ts - t, lang),
                                    Some(t) => i18n::fmt(lang, "{} назад", &[&fmt_ago(now_ts - t, lang)]),
                                    None => "—".into(),
                                },
                                None,
                            );
                            stat(
                                ui,
                                i18n::tr(lang, "Напряжение"),
                                dev.last
                                    .and_then(|r| r.voltage_mv)
                                    .map(|v| format!("{:.2} {}", v as f32 / 1000.0, if lang == Lang::En { "V" } else { "В" }))
                                    .unwrap_or_else(|| "—".into()),
                                None,
                            );
                            stat(ui, i18n::tr(lang, "Прогноз"), forecast_value, forecast_hover);
                        });
                        // Second stats row: measured drain/charge rate and charge sessions.
                        let charging = dev.last.map(|r| r.is_charging()).unwrap_or(false);
                        let (rate_title, rate_value, rate_hover) = if charging {
                            match dev.charge_rate_per_hour_at(now_ts) {
                                Some(rate) => (
                                    i18n::tr(lang, "Зарядка"),
                                    format!("+{rate:.1} %/{}", if lang == Lang::En { "h" } else { "ч" }),
                                    Some(i18n::tr(lang, "Средняя скорость зарядки по истории за последние 3 часа.").to_string()),
                                ),
                                None => (
                                    i18n::tr(lang, "Зарядка"),
                                    "—".into(),
                                    Some(i18n::tr(lang, "Пока мало данных о зарядке для оценки скорости.").to_string()),
                                ),
                            }
                        } else {
                            match dev.drain_rate_per_hour_at(now_ts) {
                                Some(rate) => {
                                    let full_hours = 100.0 / rate;
                                    (
                                        i18n::tr(lang, "Расход"),
                                        format!("{rate:.1} %/{}", if lang == Lang::En { "h" } else { "ч" }),
                                        Some(i18n::fmt(
                                            lang,
                                            "Средний расход по истории разряда; от 100% хватит примерно на {}.",
                                            &[&fmt_hours(full_hours, lang)],
                                        )),
                                    )
                                }
                                None => (
                                    i18n::tr(lang, "Расход"),
                                    "—".into(),
                                    Some(i18n::tr(lang, "Пока мало данных о разряде: прогноз использует типичную скорость для этого типа устройства.").to_string()),
                                ),
                            }
                        };
                        let sessions = dev.charge_sessions(7, now_ts);
                        let last_charge = dev.last_charged_at().map(|t| i18n::fmt(lang, "{} назад", &[&fmt_ago(now_ts - t, lang)]));
                        let (sessions_value, sessions_hover) = match (sessions, &last_charge) {
                            (0, None) => ("—".to_string(), Some(i18n::tr(lang, "Зарядок в истории за 7 дней пока не было.").to_string())),
                            (n, Some(t)) => (
                                format!("{n} · {t}"),
                                Some(i18n::fmt(lang, "Подъёмов на зарядку за 7 дней: {}; последняя — {}.", &[&n.to_string(), t])),
                            ),
                            (n, None) => (
                                format!("{n}"),
                                Some(i18n::fmt(lang, "Подъёмов на зарядку за 7 дней: {}.", &[&n.to_string()])),
                            ),
                        };
                        ui.horizontal(|ui| {
                            stat(ui, rate_title, rate_value, rate_hover);
                            stat(ui, i18n::tr(lang, "Зарядок (7 дн)"), sessions_value, sessions_hover);
                        });
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(widgets::strong(i18n::tr(lang, "История заряда"), 14.0, pal.text_secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for span in [DetailSpan::D7, DetailSpan::H24, DetailSpan::H6, DetailSpan::H1] {
                            if widgets::radio_chip(ui, pal, self.detail_span == span, i18n::tr(lang, span.label())).clicked() {
                                self.detail_span = span;
                            }
                        }
                    });
                });
                let window_sec = self.detail_span.secs();
                let (left_label, mid_label) = (i18n::tr(lang, self.detail_span.left_label()), i18n::tr(lang, self.detail_span.mid_label()));
                let (crect, chart_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 140.0), Sense::hover());
                let p = ui.painter();
                p.rect(crect, CornerRadius::same(14), pal.nested_fill, Stroke::new(1.0, pal.nested_stroke), StrokeKind::Inside);
                let chart = Rect::from_min_max(crect.min + Vec2::new(34.0, 12.0), crect.max - Vec2::new(12.0, 18.0));
                for (frac, label) in [(1.0f32, "100"), (0.5, "50"), (0.0, "0")] {
                    let y = chart.bottom() - frac * chart.height();
                    p.line_segment(
                        [Pos2::new(chart.left(), y), Pos2::new(chart.right(), y)],
                        Stroke::new(1.0, theme::fade(pal.nested_stroke, 0.65)),
                    );
                    p.text(Pos2::new(crect.left() + 8.0, y), Align2::LEFT_CENTER, label, FontId::proportional(11.0), pal.text_muted);
                }
                let map_x = |t: i64| {
                    let f = (t - (now_ts - window_sec)) as f32 / window_sec as f32;
                    chart.left() + f.clamp(0.0, 1.0) * chart.width()
                };
                let map_y = |c: f32| chart.bottom() - (c / 100.0).clamp(0.0, 1.0) * chart.height();
                let col = dev.last.map(|r| widgets::charge_color(pal, r.capacity, r.is_charging())).unwrap_or(pal.spark);
                widgets::draw_sparkline(p, chart, &dev.history, now_ts, window_sec, col, theme::fade(col, 0.14));
                // Charging moments: highlighted dots on the history line.
                for pt in dev.history.iter().filter(|pt| pt.t >= now_ts - window_sec && pt.ch == Some(true)) {
                    let at = Pos2::new(map_x(pt.t), map_y(pt.c as f32));
                    p.circle_filled(at, 3.0, pal.charging);
                    p.circle_stroke(at, 5.2, Stroke::new(1.0, theme::fade(pal.charging, 0.55)));
                }
                // Forecast: dashed continuation from now to the projected empty/full moment.
                let forecast_h = match dev.last {
                    Some(r) if r.is_charging() && dev.connected => dev.hours_to_full_at(now_ts).map(|h| (h, 100.0f32)),
                    Some(r) if !r.is_charging() => dev.hours_left_at(now_ts).map(|h| (h, 0.0f32)),
                    _ => None,
                };
                if let (Some(r), Some((h, target))) = (dev.last, forecast_h) {
                    let x0 = map_x(now_ts);
                    let y0 = map_y(r.capacity as f32);
                    let end_t = now_ts + (h * 3600.0).round() as i64;
                    let x1 = map_x(end_t);
                    let y1 = map_y(target);
                    let (xe, ye) = if x1 > chart.right() {
                        let frac = (chart.right() - x0) / (x1 - x0).max(0.001);
                        (chart.right(), y0 + (y1 - y0) * frac)
                    } else {
                        (x1, y1)
                    };
                    let dx = xe - x0;
                    let dy = ye - y0;
                    let len = (dx * dx + dy * dy).sqrt();
                    if len > 2.0 {
                        let mut d = 0.0f32;
                        while d < len {
                            let d2 = (d + 4.5).min(len);
                            let (t0, t1) = (d / len, d2 / len);
                            p.line_segment(
                                [Pos2::new(x0 + dx * t0, y0 + dy * t0), Pos2::new(x0 + dx * t1, y0 + dy * t1)],
                                Stroke::new(1.6, theme::fade(pal.spark, 0.85)),
                            );
                            d += 8.0;
                        }
                        if chart.right() - x0 > 78.0 {
                            p.text(
                                Pos2::new(x0 + 6.0, (y0 - 9.0).max(chart.top() + 6.0)),
                                Align2::LEFT_CENTER,
                                i18n::tr(lang, "прогноз"),
                                FontId::proportional(10.5),
                                theme::fade(pal.spark, 0.9),
                            );
                        }
                    }
                }
                // Hover: nearest history point with time, level and charging marker.
                if let Some(pos) = chart_resp.hover_pos() {
                    if chart.contains(pos) {
                        let hover_t = now_ts - window_sec + (((pos.x - chart.left()) / chart.width()) * window_sec as f32) as i64;
                        if let Some(pt) = dev
                            .history
                            .iter()
                            .filter(|pt| pt.t >= now_ts - window_sec)
                            .min_by_key(|pt| (pt.t - hover_t).abs())
                        {
                            let x = map_x(pt.t);
                            let y = map_y(pt.c as f32);
                            p.line_segment(
                                [Pos2::new(x, chart.top()), Pos2::new(x, chart.bottom())],
                                Stroke::new(1.0, theme::fade(pal.text_muted, 0.5)),
                            );
                            p.circle_filled(Pos2::new(x, y), 3.6, col);
                            p.circle_stroke(Pos2::new(x, y), 5.6, Stroke::new(1.4, pal.text));
                            let label = format!(
                                "{} · {}%{}",
                                fmt_hm(pt.t, window_sec > 24 * 3600),
                                pt.c,
                                if pt.ch == Some(true) { i18n::tr(lang, " · зарядка") } else { "" }
                            );
                            let galley = p.layout_no_wrap(label, FontId::proportional(11.5), pal.text);
                            let tw = galley.size().x + 12.0;
                            let th = galley.size().y + 8.0;
                            let bx = (x + 8.0).min(chart.right() - tw).max(chart.left());
                            let by = (pos.y - th - 8.0).max(chart.top() + 2.0).min(chart.bottom() - th - 2.0);
                            let box_rect = Rect::from_min_size(Pos2::new(bx, by), Vec2::new(tw, th));
                            p.rect(box_rect, CornerRadius::same(8), pal.popup_bg, Stroke::new(1.0, pal.nested_stroke), StrokeKind::Inside);
                            p.galley(box_rect.min + Vec2::new(6.0, 4.0), galley, pal.text);
                        }
                    }
                }
                p.text(Pos2::new(chart.left(), crect.bottom() - 4.0), Align2::LEFT_BOTTOM, left_label, FontId::proportional(11.0), pal.text_muted);
                p.text(Pos2::new(chart.center().x, crect.bottom() - 4.0), Align2::CENTER_BOTTOM, mid_label, FontId::proportional(11.0), pal.text_muted);
                p.text(Pos2::new(chart.right(), crect.bottom() - 4.0), Align2::RIGHT_BOTTOM, i18n::tr(lang, "сейчас"), FontId::proportional(11.0), pal.text_muted);

                ui.add_space(6.0);
                // Per-device low-battery threshold and history reset.
                ui.horizontal(|ui| {
                    ui.label(RichText::new(i18n::tr(lang, "Порог низкого заряда:")).size(12.5).color(pal.text_muted));
                    let current = dev.low_threshold;
                    let text = match current {
                        None => i18n::fmt(lang, "Как в настройках ({}%)", &[&self.state.settings.notify_threshold.to_string()]),
                        Some(v) => format!("{v}%"),
                    };
                    egui::ComboBox::from_id_salt("detail_low_threshold")
                        .width(150.0)
                        .selected_text(RichText::new(text).color(pal.text))
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(current.is_none(), i18n::tr(lang, "Как в настройках")).clicked() && current.is_some() {
                                threshold_change = Some(None);
                            }
                            for v in [10u8, 15, 20, 25, 30] {
                                if ui.selectable_label(current == Some(v), format!("{v}%")).clicked() && current != Some(v) {
                                    threshold_change = Some(Some(v));
                                }
                            }
                        });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let reset_btn = widgets::icon_pill(ui, pal, Some(Icon::Refresh), i18n::tr(lang, "Сбросить историю"), PillStyle::Secondary, !dev.history.is_empty());
                        if reset_btn.on_hover_text(i18n::tr(lang, "Удалить все точки графика и статистику расхода для этого устройства")).clicked() {
                            reset_history = true;
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::icon_pill(ui, pal, Some(Icon::Edit), i18n::tr(lang, "Переименовать"), PillStyle::Secondary, true).clicked() {
                        action = Some(CardAction::Rename);
                    }
                    if widgets::icon_pill(ui, pal, Some(Icon::EyeOff), i18n::tr(lang, "Скрыть"), PillStyle::Secondary, true).clicked() {
                        action = Some(CardAction::Hide);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_pill(ui, pal, Some(Icon::Trash), i18n::tr(lang, "Удалить"), PillStyle::Danger, true).clicked() {
                            action = Some(CardAction::Remove);
                        }
                    });
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(i18n::fmt(lang, "Драйвер: {} · ID: {}", &[&dev.driver, &dev.id]))
                        .size(11.5)
                        .color(pal.text_muted),
                );
            });
        if let Some(r) = shown {
            widgets::paint_window_rim(ctx, r.response.rect, pal);
        }

        if let Some(t) = threshold_change {
            if let Some(d) = self.state.devices.iter_mut().find(|d| d.id == id) {
                d.low_threshold = t;
            }
            self.push_log(match t {
                Some(v) => format!("«{}»: порог низкого заряда {v}%", dev.display_name()),
                None => format!("«{}»: порог низкого заряда как в настройках", dev.display_name()),
            });
            self.save();
        }
        if reset_history {
            if let Some(d) = self.state.devices.iter_mut().find(|d| d.id == id) {
                d.history.clear();
            }
            self.push_log(format!("История заряда «{}» сброшена", dev.display_name()));
            self.save();
            self.update_tray();
        }
        if !open && action.is_none() {
            self.selected = None;
        }
        match action {
            Some(CardAction::Rename) => self.rename = Some((dev.id.clone(), dev.display_name().to_string())),
            Some(CardAction::Hide) => {
                self.set_hidden(&dev.id, true);
                if open {
                    self.selected = None;
                }
            }
            Some(CardAction::Remove) => self.remove_device(&dev.id),
            _ => {}
        }
    }

    fn wizard_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(mut w) = self.wizard.take() else { return };
        let mut open = true;
        let mut scan_clicked = false;
        let mut add_clicked = false;
        let mut cancel_clicked = false;
        let lang = self.state.settings.language;

        let mut win = egui::Window::new(i18n::tr(lang, "Настройка устройства"))
            .id(egui::Id::unique("bh_wizard_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(630.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0]);
        if pal.is_ios {
            win = win.frame(widgets::window_frame(pal));
        }
        let shown = win.show(ctx, |ui| {
                ui.set_min_width(600.0);
                ui.label(widgets::strong(w.device_name.clone(), 17.0, pal.text));
                ui.label(
                    RichText::new(i18n::tr(
                        lang,
                        "Шаг 1. Нажмите «Сканировать». Если устройство выключено или спит, включите его во время сканирования — многие сообщают заряд только при включении. Сканирование только читает отчёты и ничего не записывает в устройство.",
                    ))
                    .size(12.5)
                    .color(pal.text_muted),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if widgets::icon_pill(ui, pal, Some(Icon::Refresh), if w.probing { i18n::tr(lang, "Сканирую…") } else { i18n::tr(lang, "Сканировать") }, PillStyle::Secondary, !w.probing).clicked() {
                        scan_clicked = true;
                    }
                    ui.label(RichText::new(i18n::fmt(lang, "Найдено отчётов: {}", &[&w.frames.len().to_string()])).size(12.5).color(pal.text_muted));
                });

                if !w.frames.is_empty() {
                    ui.add_space(4.0);
                    ui.label(widgets::strong(i18n::tr(lang, "Шаг 2. Выберите отчёт, в котором есть заряд"), 13.5, pal.text_secondary));
                    ScrollArea::vertical().id_salt("wizard_frames").max_height(140.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for i in 0..w.frames.len() {
                            let f = &w.frames[i];
                            let kind = match f.kind {
                                FrameKind::Feature => "feature",
                                FrameKind::Input => "input",
                            };
                            let label = if lang == Lang::En {
                                format!("{} · {kind} · id {:02x} · {} bytes", f.channel, f.report_id, f.bytes.len())
                            } else {
                                format!("{} · {kind} · id {:02x} · {} байт", f.channel, f.report_id, f.bytes.len())
                            };
                            if widgets::radio_chip(ui, pal, w.selected == i, &label).clicked() && w.selected != i {
                                w.selected = i;
                                let max_off = f.bytes.len().saturating_sub(1);
                                w.byte_offset = w.byte_offset.min(max_off);
                            }
                        }
                    });
                    if let Some(f) = w.frames.get(w.selected) {
                        let max_off = f.bytes.len().saturating_sub(1);
                        w.byte_offset = w.byte_offset.min(max_off);
                        let hex: String = f.bytes.iter().take(48).map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                        ui.label(
                            RichText::new(format!("{hex}{}", if f.bytes.len() > 48 { " …" } else { "" }))
                                .size(11.5)
                                .monospace()
                                .color(pal.text_muted),
                        );

                        ui.add_space(4.0);
                        ui.label(widgets::strong(i18n::tr(lang, "Шаг 3. Байт с зарядом и шкала"), 13.5, pal.text_secondary));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(i18n::tr(lang, "Байт:")).size(13.5).color(pal.text_secondary));
                            ui.add(egui::DragValue::new(&mut w.byte_offset).range(0..=max_off).speed(0.2));
                            ui.add_space(8.0);
                            ui.label(RichText::new("0 % =").size(13.5).color(pal.text_secondary));
                            ui.add(egui::DragValue::new(&mut w.scale_min).range(0..=255).speed(0.5));
                            ui.add_space(8.0);
                            ui.label(RichText::new("100 % =").size(13.5).color(pal.text_secondary));
                            ui.add(egui::DragValue::new(&mut w.scale_max).range(0..=255).speed(0.5));
                        });
                        let raw = f.bytes.get(w.byte_offset).copied().unwrap_or(0);
                        let preview = Self::wizard_profile(&w).map(|p| p.to_percent(raw as u16)).unwrap_or(0);
                        let preview_text = if lang == Lang::En {
                            format!("Preview: {preview}%  (byte {} = {raw})", w.byte_offset)
                        } else {
                            format!("Предпросмотр: {preview}%  (байт {} = {raw})", w.byte_offset)
                        };
                        ui.label(widgets::strong(preview_text, 15.0, pal.text));
                        ui.label(
                            RichText::new(i18n::tr(lang, "Если процент не совпадает с реальным зарядом, переберите байт или отчёт (можно просканировать ещё раз, выключив и включив устройство)."))
                                .size(12.0)
                                .color(pal.text_muted),
                        );
                    }
                } else if !w.probing {
                    ui.label(RichText::new(i18n::tr(lang, "Пока ничего не найдено. Включите устройство и нажмите «Сканировать» ещё раз.")).size(13.0).color(pal.text_muted));
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let can_add = Self::wizard_profile(&w).is_some();
                    if widgets::icon_pill(ui, pal, Some(Icon::Plus), i18n::tr(lang, "Добавить устройство"), PillStyle::Primary, can_add).clicked() {
                        add_clicked = true;
                    }
                    if widgets::icon_pill(ui, pal, None, i18n::tr(lang, "Отмена"), PillStyle::Secondary, true).clicked() {
                        cancel_clicked = true;
                    }
                });
            });
        if let Some(r) = shown {
            widgets::paint_window_rim(ctx, r.response.rect, pal);
        }

        if cancel_clicked {
            open = false;
        }
        if scan_clicked {
            w.probing = true;
            let _ = self.cmd_tx.send(PollCommand::Probe(w.device_id.clone()));
        }
        if add_clicked {
            self.wizard = Some(w);
            self.finish_wizard();
            return;
        }
        if open {
            self.wizard = Some(w);
        }
    }

    fn rename_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some((id, mut name)) = self.rename.clone() else { return };
        let mut open = true;
        let mut commit = false;
        let mut cancel = false;
        let lang = self.state.settings.language;
        let original = self
            .state
            .devices
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.name.clone())
            .unwrap_or_default();

        let mut win = egui::Window::new(i18n::tr(lang, "Переименовать устройство"))
            .id(egui::Id::unique("bh_rename_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0]);
        if pal.is_ios {
            win = win.frame(widgets::window_frame(pal));
        }
        let shown = win.show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label(RichText::new(i18n::tr(lang, "Новое имя карточки")).size(13.0).color(pal.text_muted));
                let edit = egui::TextEdit::singleline(&mut name)
                    .hint_text(RichText::new(&original).color(pal.text_muted))
                    .desired_width(f32::INFINITY)
                    .font(FontId::proportional(15.5))
                    .text_color(pal.text)
                    .margin(Margin::symmetric(12, 9));
                let resp = ui.add(edit);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    commit = true;
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if widgets::icon_pill(ui, pal, None, i18n::tr(lang, "Сохранить"), PillStyle::Primary, true).clicked() {
                        commit = true;
                    }
                    if widgets::icon_pill(ui, pal, None, i18n::tr(lang, "Отмена"), PillStyle::Secondary, true).clicked() {
                        cancel = true;
                    }
                    ui.label(RichText::new(i18n::tr(lang, "Пустое имя вернёт исходное название")).size(11.5).color(pal.text_muted));
                });
            });
        if let Some(r) = shown {
            widgets::paint_window_rim(ctx, r.response.rect, pal);
        }

        if commit {
            self.rename_device(&id, &name);
            self.rename = None;
        } else if cancel || !open {
            self.rename = None;
        } else {
            self.rename = Some((id, name));
        }
    }

    // ---- main canvas ----

    /// Compact "rings only" dashboard: a grid of device tiles (ring, name, status).
    fn mini_section(&mut self, ui: &mut Ui, pal: &Palette) {
        let order = self.visible_order();
        if order.is_empty() {
            ui.label(RichText::new(i18n::tr(self.state.settings.language, "Нет устройств для отображения")).size(14.0).color(pal.text_muted));
            return;
        }
        let avail = ui.available_width();
        let cols = ((avail / 172.0).floor() as usize).clamp(2, 8);
        let gap = 12.0;
        let tile_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let thr = self.state.settings.notify_threshold;
        let now_ts = now();
        let mut open_id: Option<String> = None;
        for chunk in order.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &i in chunk {
                    let dev = self.state.devices[i].clone();
                    let (status_text, _) = self.status_of(&dev, pal);
                    let low = dev.last.map(|r| r.capacity <= dev.threshold(thr) && !r.is_charging() && dev.connected).unwrap_or(false);
                    let stroke_col = if low { theme::fade(pal.bad, 0.6) } else { pal.panel_stroke };
                    let mut tile_frame = Frame::NONE
                        .fill(pal.panel_fill)
                        .stroke(Stroke::new(1.0, stroke_col))
                        .corner_radius(CornerRadius::same(pal.radius_card))
                        .inner_margin(Margin::same(12));
                    if pal.is_ios {
                        tile_frame = tile_frame.shadow(widgets::card_shadow(pal));
                    }
                    let tile_inner = tile_frame
                        .show(ui, |ui| {
                            ui.set_width(tile_w - 24.0);
                            ui.vertical_centered(|ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                let (rrect, _) = ui.allocate_exact_size(Vec2::splat(92.0), Sense::hover());
                                let p = ui.painter();
                                let c = rrect.center();
                                let disc_r = 44.0;
                                match dev.last {
                                    Some(r) => {
                                        let col = widgets::charge_color(pal, r.capacity, r.is_charging());
                                        let ring_col = if dev.connected { col } else { theme::fade(col, 0.45) };
                                        p.circle_filled(c, disc_r + 3.5, theme::fade(ring_col, if dev.connected { 0.10 } else { 0.04 }));
                                        p.circle_filled(c, disc_r, pal.nested_fill);
                                        p.circle_stroke(c, disc_r, Stroke::new(1.0, pal.nested_stroke));
                                        widgets::draw_ring(p, c, 31.0, 7.0, r.capacity as f32 / 100.0, ring_col, pal.ring_track);
                                        p.text(
                                            c,
                                            Align2::CENTER_CENTER,
                                            format!("{}%", r.capacity),
                                            theme::font_bold(21.0),
                                            if dev.connected { pal.text } else { pal.text_muted },
                                        );
                                    }
                                    None => {
                                        p.circle_filled(c, disc_r, pal.nested_fill);
                                        p.circle_stroke(c, disc_r, Stroke::new(1.0, pal.nested_stroke));
                                        widgets::draw_ring(p, c, 31.0, 7.0, 0.0, pal.text_muted, pal.ring_track);
                                        p.text(c, Align2::CENTER_CENTER, "—", theme::font_bold(22.0), pal.text_muted);
                                    }
                                }
                                ui.add(egui::Label::new(widgets::strong(truncate_chars(dev.display_name(), 20), 13.5, if dev.connected { pal.text } else { pal.text_secondary })).truncate());
                                ui.add(egui::Label::new(RichText::new(truncate_chars(&status_text, 26)).size(11.5).color(pal.text_muted)).truncate());
                            });
                        });
                    widgets::paint_glass_rim(ui.painter(), tile_inner.response.rect, pal.radius_card, pal);
                    let resp = tile_inner.response.interact(Sense::click());
                    let tile_label = format!("{} — {}%", dev.display_name(), dev.last.map(|r| r.capacity).unwrap_or(0));
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &tile_label));
                    let _ = now_ts;
                    if resp.clicked() {
                        open_id = Some(dev.id.clone());
                    }
                    let _ = resp.on_hover_cursor(CursorIcon::PointingHand);
                }
            });
            ui.add_space(gap);
        }
        if let Some(id) = open_id {
            self.selected = Some(id);
        }
    }

    fn main_content(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        self.header(ui, pal, ctx);
        if self.state.settings.mini_mode {
            ui.add_space(10.0);
            self.mini_section(ui, pal);
            return;
        }
        ui.add_space(8.0);
        self.search_row(ui, pal, ctx);
        ui.add_space(11.0);
        self.devices_section(ui, pal, ctx);
        ui.add_space(9.0);
        self.actions_row(ui, pal, ctx);
        ui.add_space(7.0);
        self.log_panel(ui, pal);
    }
}

impl BatteryHubApp {
    /// Background work that must run both while the window is visible (eframe calls `logic` before
    /// every `ui` pass) and while it is hidden in the tray (eframe calls `logic` when woken by the
    /// poller or the tray handlers).
    /// Custom title bar drawn in the Aurora Glass style: accent app tile + title, draggable empty
    /// area (double click maximizes), and rounded window buttons matching the app's pills.
    fn title_bar(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        let lang = self.state.settings.language;
        let rect = ui.allocate_exact_size(Vec2::new(ui.available_width(), TITLE_BAR_HEIGHT), Sense::hover()).0;
        let painter = ui.painter().clone();
        if pal.is_ios {
            self.ios_title_bar(ui, &painter, rect, pal, ctx);
            return;
        }
        // Translucent glass strip in the same palette as the panels, with a hairline separator.
        painter.rect_filled(rect, 0.0, pal.panel_hi_fill);
        painter.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme::fade(pal.panel_stroke, 0.85)),
        );

        let btn_w = 34.0;
        let btn_h = 28.0;
        let gap = 4.0;
        let right_pad = 12.0;
        let by = rect.center().y - btn_h * 0.5;
        let close_rect = Rect::from_min_size(Pos2::new(rect.right() - right_pad - btn_w, by), Vec2::new(btn_w, btn_h));
        let max_rect = Rect::from_min_size(Pos2::new(close_rect.left() - gap - btn_w, by), Vec2::new(btn_w, btn_h));
        let min_rect = Rect::from_min_size(Pos2::new(max_rect.left() - gap - btn_w, by), Vec2::new(btn_w, btn_h));

        // Everything left of the window buttons drags the window; double click toggles maximize.
        let drag_rect = Rect::from_min_max(rect.min, Pos2::new(min_rect.left() - 6.0, rect.bottom()));
        let drag = ui.interact(drag_rect, ui.scope_id().with("bh_title_drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }

        // Brand: the same accent-gradient tile as the header/window icon + title.
        let tile = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.center().y - 12.0), Vec2::splat(24.0));
        widgets::draw_app_tile(&painter, tile, pal);
        let title_galley = painter.layout_no_wrap("Battery Hub".to_string(), theme::font_bold(14.5), pal.text);
        painter.galley(
            Pos2::new(tile.right() + 9.0, rect.center().y - title_galley.size().y * 0.5),
            title_galley,
            pal.text,
        );

        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let minimize_label = i18n::tr(lang, "Свернуть");
        if widgets::title_bar_button(ui, pal, min_rect, widgets::TitleIcon::Minimize, minimize_label)
            .on_hover_text(minimize_label)
            .clicked()
        {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        let (max_icon, max_label) = if maximized {
            (widgets::TitleIcon::Restore, i18n::tr(lang, "Восстановить"))
        } else {
            (widgets::TitleIcon::Maximize, i18n::tr(lang, "Развернуть"))
        };
        if widgets::title_bar_button(ui, pal, max_rect, max_icon, max_label)
            .on_hover_text(max_label)
            .clicked()
        {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        let close_label = i18n::tr(lang, "Закрыть");
        if widgets::title_bar_button(ui, pal, close_rect, widgets::TitleIcon::Close, close_label)
            .on_hover_text(close_label)
            .clicked()
        {
            self.close_clicked(ctx);
        }
    }

    /// iOS 27 title bar: transparent strip over the wallpaper, round traffic-light buttons on the
    /// left (close / minimize / zoom), centered title and the rest of the bar drags the window.
    fn ios_title_bar(&mut self, ui: &mut Ui, painter: &egui::Painter, rect: Rect, pal: &Palette, ctx: &egui::Context) {
        let lang = self.state.settings.language;
        painter.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme::fade(pal.panel_stroke, 0.45)),
        );
        let cy = rect.center().y;
        let close_c = Pos2::new(rect.left() + 24.0, cy);
        let min_c = Pos2::new(rect.left() + 46.0, cy);
        let max_c = Pos2::new(rect.left() + 68.0, cy);
        // Everything right of the traffic lights drags the window; double click toggles maximize.
        let drag_rect = Rect::from_min_max(Pos2::new(rect.left() + 88.0, rect.top()), rect.max);
        let drag = ui.interact(drag_rect, ui.scope_id().with("bh_title_drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        // Centered window title, like the iOS/macOS unified toolbar.
        let title = painter.layout_no_wrap("Battery Hub".to_string(), theme::font_bold(14.0), pal.text);
        painter.galley(
            Pos2::new(rect.center().x - title.size().x * 0.5, cy - title.size().y * 0.5),
            title,
            pal.text,
        );

        let close_label = i18n::tr(lang, "Закрыть");
        if widgets::traffic_light(ui, close_c, widgets::TrafficLight::Close, close_label)
            .on_hover_text(close_label)
            .clicked()
        {
            self.close_clicked(ctx);
        }
        let minimize_label = i18n::tr(lang, "Свернуть");
        if widgets::traffic_light(ui, min_c, widgets::TrafficLight::Minimize, minimize_label)
            .on_hover_text(minimize_label)
            .clicked()
        {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let (max_light, max_label) = if maximized {
            (widgets::TrafficLight::Restore, i18n::tr(lang, "Восстановить"))
        } else {
            (widgets::TrafficLight::Maximize, i18n::tr(lang, "Развернуть"))
        };
        if widgets::traffic_light(ui, max_c, max_light, max_label)
            .on_hover_text(max_label)
            .clicked()
        {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
    }

    pub(crate) fn logic_tick(&mut self, ctx: &egui::Context) {
        self.handle_tray(ctx);
        // Started at login / with "start minimized": stay in the tray if the icon exists.
        if self.start_hidden && !self.hidden_once {
            if self.tray.is_some() {
                self.hidden_once = true;
                self.window_hidden = true;
                self.hidden_flag.store(true, Ordering::Relaxed);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                native_hide_main_window();
                trim_working_set();
                ctx.request_repaint();
            } else if !self.state.settings.tray_enabled || self.tray_failed {
                self.start_hidden = false; // no tray to hide into — keep the window visible
            }
        }
        self.handle_poll_events(ctx);
        if let Some(id) = self.wizard_auto_pending.clone() {
            if self.wizard.is_none() && self.discovered.iter().any(|e| e.device.id == id) {
                self.wizard_auto_pending = None;
                self.open_wizard(&id);
            }
        }
        if crate::win::taskbar::take_clicked() {
            self.show_window(ctx);
        }
        self.sync_taskbar();
        if self.hidden_flag.load(Ordering::Relaxed) {
            // Release the pages touched during this background pass; the poller thread repeats
            // this every couple of seconds while hidden.
            trim_working_set();
        }
    }

    pub(crate) fn render(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let settings = self.state.settings.clone();

        // Animation clock: advances only while the window is focused and animations are enabled,
        // so an unfocused window shows a static scene and background frames cost nothing.
        let now_ui = ctx.input(|i| i.time) as f32;
        let frame_dt = (now_ui - self.last_ui_time).clamp(0.0, 1.0);
        self.last_ui_time = now_ui;
        let focused_opt = ctx.input(|i| i.viewport().focused);
        let focused = focused_opt.unwrap_or(true);
        let minimized_now = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let occluded_now = ctx.input(|i| i.viewport().occluded.unwrap_or(false));
        // A focused, non-minimized UI pass means the window was restored by the OS or a second
        // launch, even if that happened without `show_window` (e.g. taskbar click).
        if focused_opt == Some(true) && !minimized_now {
            self.window_hidden = false;
        }
        self.hidden_flag.store(self.window_hidden || minimized_now, Ordering::Relaxed);
        if focused && !minimized_now && !occluded_now && !settings.reduce_motion {
            self.anim_time += frame_dt;
        }

        // Theme (re-applied when the preference, system theme, accent, background or glass changes).
        let dark = theme::is_dark(&ctx, settings.theme);
        let theme_key = (settings.theme, settings.style, dark, settings.accent, settings.background, settings.glass);
        if self.theme_key != theme_key {
            theme::apply(&ctx, &settings);
            self.theme_key = theme_key;
        }
        let pal = theme::palette_for(settings.style, dark, settings.accent, settings.background, settings.glass);

        // Ctrl+, toggles the Settings window; F5 refreshes; Ctrl+M toggles the mini dashboard;
        // Esc closes the topmost window; Delete hides the device opened in the detail window.
        if ctx.input(|i| i.key_pressed(egui::Key::Comma) && i.modifiers.command) {
            self.show_settings = !self.show_settings;
        }
        if !ctx.egui_wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
                self.refresh(&ctx);
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::M)) {
                self.state.settings.mini_mode = !self.state.settings.mini_mode;
                BatteryHubApp::save(self);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                if self.show_settings {
                    self.show_settings = false;
                } else if self.rename.is_some() {
                    self.rename = None;
                } else if self.wizard.is_some() {
                    self.wizard = None;
                } else if self.show_add {
                    self.show_add = false;
                } else {
                    self.selected = None;
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Delete)) {
                if let Some(id) = self.selected.clone() {
                    self.selected = None;
                    self.set_hidden(&id, true);
                }
            }
        }

        // Keep the window/taskbar icon in sync with the active accent colour.
        if self.icon_accent != Some(settings.accent) {
            let icon = egui::IconData { rgba: theme::app_icon_rgba(settings.accent, 64), width: 64, height: 64 };
            ctx.send_viewport_cmd(ViewportCommand::Icon(Some(Arc::new(icon))));
            self.icon_accent = Some(settings.accent);
        }

        // Close button (X) of the native window frame / Alt+F4: hide to tray when configured,
        // otherwise let the app quit.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.state.settings.close_to_tray && (self.tray.is_some() || self.state.settings.tray_enabled) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_to_tray(&ctx);
            } else {
                self.quitting = true;
                BatteryHubApp::save(self);
            }
        }

        // Push wanted list / interval to the poller when they changed.
        if self.wanted_dirty {
            self.wanted_dirty = false;
            let wanted: Vec<WantedDevice> = self
                .state
                .devices
                .iter()
                .map(|d| WantedDevice { id: d.id.clone(), profile: d.profile.clone() })
                .collect();
            let _ = self.cmd_tx.send(PollCommand::SetWanted(wanted));
            ctx.request_repaint();
        }
        if self.state.settings.poll_interval_sec != self.last_interval_sent {
            self.last_interval_sent = self.state.settings.poll_interval_sec;
            let _ = self.cmd_tx.send(PollCommand::SetInterval(self.last_interval_sent));
        }

        // Background behind the whole window, including the custom title bar.
        let full = ctx.content_rect();
        theme::paint_background(ui.painter(), full, &pal, &settings, self.anim_time);

        egui::Panel::top("bh_title_bar")
            .exact_size(TITLE_BAR_HEIGHT)
            .frame(Frame::NONE)
            .show(ui, |ui| {
                self.title_bar(ui, &pal, &ctx);
            });

        egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            ScrollArea::vertical().id_salt("main_scroll").auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    ui.vertical(|ui| {
                        let w = (ui.available_width() - 22.0).max(560.0);
                        ui.set_width(w);
                        ui.set_max_width(w);
                        self.main_content(ui, &pal, &ctx);
                        ui.add_space(22.0);
                    });
                });
            });
        });

        self.add_window(&ctx, &pal);
        self.settings_window(&ctx, &pal);
        self.wizard_window(&ctx, &pal);
        self.detail_window(&ctx, &pal);
        self.rename_window(&ctx, &pal);

        let maximized_now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if !maximized_now {
            window_resize_handles(&ctx);
        }

        // Diagnostic screenshot mode: render a few frames, save the window pixels to a PNG, exit.
        self.frame_count += 1;
        if self.test_hide && self.frame_count == 40 {
            self.hide_to_tray(&ctx);
        }
        if let Some(path) = self.screenshot.clone() {
            let wizard_mode = std::env::var("BH_WIZARD_ID").is_ok();
            let target_frame = if wizard_mode { 460 } else if self.auto_add && !self.demo { 260 } else { 60 };
            // A real (non-demo) screenshot waits until the first poll has finished, otherwise it
            // could catch the app mid-scan without the device's reading/online state.
            let ready = self.demo || wizard_mode || self.last_scan_at.is_some();
            if !self.screenshot_sent && self.frame_count >= target_frame && ready {
                self.screenshot_sent = true;
                let done = self.screenshot_done.clone();
                let ctx_cb = ctx.clone();
                ctx.request_screenshot(move |image| {
                    let _ = save_color_image_png(&path, &image);
                    done.store(true, Ordering::SeqCst);
                    ctx_cb.request_repaint();
                });
            }
            if self.screenshot_done.load(Ordering::SeqCst) {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        // Keep animations / relative times fresh only while the window is actually shown:
        // - hidden in the tray or minimized: schedule nothing at all (tray handlers and the poller
        //   wake us via `waker`);
        // - focused with animations on: animate the background at ~6-7 fps (spinner ~11 fps while
        //   a poll is running);
        // - unfocused, occluded or "animations: off": static scene, wake only when an
        //   "updated N ago" label can change (1 s while fresh, then every 10 s / 5 min / hour).
        if self.screenshot.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if !self.window_hidden && !minimized_now {
            let delay = if focused && !occluded_now && !settings.reduce_motion {
                if self.polling {
                    Some(90)
                } else {
                    // Slow ambient motion doesn't need as many frames as the fast preset.
                    let anim_ms = match settings.anim_speed {
                        AnimSpeed::Slow => 220,
                        AnimSpeed::Normal => 160,
                        AnimSpeed::Fast => 110,
                    };
                    Some(anim_ms)
                }
            } else {
                // Static scene: wake up only when an "updated N ago" label can change.
                self.next_ago_delay_ms(focused)
            };
            if let Some(ms) = delay {
                ctx.request_repaint_after(Duration::from_millis(ms));
            }
        } else if minimized_now && !self.window_hidden {
            // Minimized to the taskbar by the OS's minimize button: release UI pages too.
            trim_working_set();
        }
    }
}

impl eframe::App for BatteryHubApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.logic_tick(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.render(ui);
    }
}

fn save_color_image_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), String> {
    let [w, h] = image.resolution();
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(image.as_raw()).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use eframe::egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT as _, Queryable};
    use egui_kittest::Harness;

    fn test_backup_dir() -> PathBuf {
        std::env::temp_dir().join(format!("battery-hub-rs-test-{}", std::process::id()))
    }

    impl BatteryHubApp {
        /// Headless app for UI tests: demo devices, no log file writes, no real tray, no poller
        /// threads, no registry changes and backup files in a temp directory.
        fn new_headless() -> Self {
            let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
            std::mem::forget(cmd_rx);
            let (evt_tx, evt_rx) = std::sync::mpsc::channel();
            let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
            let state = PersistedState::default();
            let theme_key = (state.settings.theme, state.settings.style, false, state.settings.accent, state.settings.background, state.settings.glass);
            let mut app = Self {
                last_interval_sent: state.settings.poll_interval_sec,
                state,
                cmd_tx,
                evt_tx,
                evt_rx,
                tray: None,
                tray_rx: None,
                tray_tx: None,
                waker,
                window_hidden: false,
                hidden_flag: Arc::new(AtomicBool::new(false)),
                last_ui_time: 0.0,
                anim_time: 0.0,
                tray_failed: true,
                discovered: Vec::new(),
                log: Vec::new(),
                last_scan_at: None,
                scan_started: Instant::now(),
                polling: false,
                scan_count: 0,
                search: String::new(),
                show_add: false,
                show_settings: false,
                settings_tab: SettingsTab::Look,
                selected: None,
                rename: None,
                wanted_dirty: false,
                theme_key,
                quitting: false,
                notify_state: HashMap::new(),
                detail_span: DetailSpan::H24,
                start_hidden: false,
                hidden_once: false,
                wizard: None,
                wizard_auto_pending: None,
                demo: true,
                screenshot: None,
                screenshot_sent: false,
                screenshot_done: Arc::new(AtomicBool::new(false)),
                test_hide: false,
                icon_accent: None,
                frame_count: 0,
                auto_add: false,
                backup_note: None,
                test_tray: None,
                test_mode: true,
                backup_dir: Some(test_backup_dir()),
            };
            app.state.settings.tray_enabled = false;
            app.state.settings.notify_enabled = false;
            app.load_demo();
            app
        }
    }

    fn harness(app: BatteryHubApp) -> Harness<'static, BatteryHubApp> {
        let mut h = Harness::builder()
            .with_size(egui::Vec2::new(1300.0, 742.0))
            .with_context_setup(|ctx| theme::install_fonts(ctx))
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, app: &mut BatteryHubApp| {
                    app.logic_tick(ui.ctx());
                    app.render(ui);
                },
                app,
            );
        h.run();
        h
    }

    /// Click the `nth` widget (in accesskit tree order) with the given role and label.
    /// Scrolls it into view first so widgets inside a `ScrollArea` are clickable too.
    fn click_role_nth(h: &mut Harness<'static, BatteryHubApp>, role: Role, label: &str, nth: usize) {
        {
            let nodes: Vec<_> = h.get_all_by_role_and_label(role, label).collect();
            assert!(
                nodes.len() > nth,
                "элемент {role:?} «{label}» #{nth} не найден (всего {})",
                nodes.len()
            );
            nodes[nth].scroll_to_me();
        }
        h.run();
        {
            let nodes: Vec<_> = h.get_all_by_role_and_label(role, label).collect();
            assert!(nodes.len() > nth, "элемент {role:?} «{label}» #{nth} пропал после прокрутки");
            nodes[nth].click();
        }
        h.run();
    }

    /// Like [`click_role_nth`], but picks the widget by its position: top-to-bottom, then
    /// left-to-right. Used when several controls share a label (e.g. preset "Океан" and accent
    /// "Океан").
    fn click_role_ranked(h: &mut Harness<'static, BatteryHubApp>, role: Role, label: &str, rank: usize) {
        let idx = {
            let mut v: Vec<(f32, f32, usize)> = h
                .get_all_by_role_and_label(role, label)
                .enumerate()
                .map(|(i, n)| {
                    let r = n.rect();
                    (r.top(), r.left(), i)
                })
                .collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            assert!(
                v.len() > rank,
                "элемент {role:?} «{label}» rank {rank} не найден (всего {})",
                v.len()
            );
            v[rank].2
        };
        click_role_nth(h, role, label, idx);
    }

    fn click_button(h: &mut Harness<'static, BatteryHubApp>, label: &str) {
        click_role_nth(h, Role::Button, label, 0);
    }

    fn click_radio(h: &mut Harness<'static, BatteryHubApp>, label: &str) {
        click_role_nth(h, Role::RadioButton, label, 0);
    }

    fn press(h: &mut Harness<'static, BatteryHubApp>, key: egui::Key) {
        h.key_press(key);
        h.run();
    }

    fn open_settings(h: &mut Harness<'static, BatteryHubApp>) {
        click_button(h, "Настройки");
        assert!(h.state().show_settings, "окно настроек не открылось");
    }

    fn close_settings(h: &mut Harness<'static, BatteryHubApp>) {
        click_button(h, "Готово");
        assert!(!h.state().show_settings, "окно настроек не закрылось");
    }

    #[test]
    fn smoke_main_window_renders() {
        let h = harness(BatteryHubApp::new_headless());
        assert!(h.query_by_role_and_label(Role::Button, "Настройки").is_some());
        assert!(h.query_by_role_and_label(Role::Button, "Добавить устройство").is_some());
    }

    #[test]
    fn header_actions_and_search() {
        let mut h = harness(BatteryHubApp::new_headless());
        // Mini mode toggle.
        click_button(&mut h, "Мини-режим");
        assert!(h.state().state.settings.mini_mode);
        assert!(h.query_by_role_and_label(Role::Button, "Обычный вид").is_some());
        click_button(&mut h, "Обычный вид");
        assert!(!h.state().state.settings.mini_mode);
        // Settings open / close with "Готово".
        open_settings(&mut h);
        assert!(h.query_by_role_and_label(Role::Button, "Готово").is_some());
        close_settings(&mut h);
        // Action row: "Проверить заряд".
        click_button(&mut h, "Проверить заряд");
        assert!(h.state().polling);
        assert!(h.state().log.iter().any(|l| l.text.contains("Запрошено внеочередное обновление")));
        h.state_mut().polling = false;
        h.run();
        // Header refresh button (label "Обновить" while not polling).
        click_button(&mut h, "Обновить");
        assert!(h.state().polling);
        assert!(h.query_by_role_and_label(Role::Button, "Опрашиваю…").is_some());
        h.state_mut().polling = false;
        h.run();
        // Search field filters device cards.
        {
            let input = h.get_by_role(Role::TextInput);
            input.click();
        }
        h.run();
        {
            let input = h.get_by_role(Role::TextInput);
            input.type_text("Sony");
        }
        h.run();
        assert_eq!(h.state().search, "Sony");
        assert!(h.query_by_role_and_label(Role::Button, "Sony WH-1000XM5 — 18%").is_some());
        assert!(h.query_by_role_and_label(Role::Button, "Logitech MX Keys — 42%").is_none());
        h.state_mut().search = "нет такого".into();
        h.run();
        assert!(h.query_by_label_contains("ничего не найдено").is_some());
        h.state_mut().search.clear();
        h.run();
        assert!(h.query_by_role_and_label(Role::Button, "Logitech MX Keys — 42%").is_some());
    }

    #[test]
    fn settings_look_tab_buttons() {
        let mut h = harness(BatteryHubApp::new_headless());
        open_settings(&mut h);
        // Presets: every preset sets style + theme + accent + background + glass.
        for p in &PRESETS {
            click_role_ranked(&mut h, Role::RadioButton, p.name, 0);
            let s = &h.state().state.settings;
            assert_eq!(
                (s.style, s.theme, s.accent, s.background, s.glass),
                (p.style, p.theme, p.accent, p.background, p.glass),
                "пресет «{}»",
                p.name
            );
        }
        // Visual style radios: iOS 27 Liquid Glass (default) and classic Aurora Glass.
        for (st, label) in [(UiStyle::Aurora, "Aurora Glass"), (UiStyle::Ios27, "iOS 27")] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.style, st, "стиль {label}");
        }
        // Theme radios.
        for (pref, label) in [
            (ThemePref::Light, "Светлая"),
            (ThemePref::Dark, "Тёмная"),
            (ThemePref::System, "Системная"),
        ] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.theme, pref, "тема {label}");
        }
        // Accent swatches (some labels coincide with presets/backgrounds: accent is the second
        // element top-to-bottom, after the preset chip).
        for a in Accent::ALL {
            let label = i18n::tr(Lang::Ru, a.label());
            let rank = match a {
                Accent::Ocean | Accent::Emerald | Accent::Sunset => 1,
                _ => 0,
            };
            click_role_ranked(&mut h, Role::RadioButton, label, rank);
            assert_eq!(h.state().state.settings.accent, a, "акцент {label}");
        }
        // Background thumbnails.
        for bg in Background::ALL {
            let label = i18n::tr(Lang::Ru, bg.label());
            let rank = match bg {
                Background::Aurora => 1,
                Background::Sunset => 2,
                Background::Ocean => 2,
                Background::Minimal => 1,
                Background::Mono => 1,
                Background::Nebula => 0,
                Background::Liquid => 0,
            };
            click_role_ranked(&mut h, Role::RadioButton, label, rank);
            assert_eq!(h.state().state.settings.background, bg, "фон {label}");
        }
        // Glass / animations / particles ("Вкл"/"Выкл" repeat in render order).
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 0); // glass off
        assert!(!h.state().state.settings.glass);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 0); // glass on
        assert!(h.state().state.settings.glass);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 1); // animations off
        assert!(h.state().state.settings.reduce_motion);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 1);
        assert!(!h.state().state.settings.reduce_motion);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 2); // particles off
        assert!(!h.state().state.settings.particles);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 2);
        assert!(h.state().state.settings.particles);
        // Animation speed.
        for (speed, label) in [
            (AnimSpeed::Slow, "Медленно"),
            (AnimSpeed::Fast, "Быстро"),
            (AnimSpeed::Normal, "Обычно"),
        ] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.anim_speed, speed);
        }
        // Density.
        click_radio(&mut h, "Компактно");
        assert_eq!(h.state().state.settings.density, Density::Compact);
        click_radio(&mut h, "Подробно");
        assert_eq!(h.state().state.settings.density, Density::Detailed);
        // Language switch to English and back.
        click_radio(&mut h, "English");
        assert_eq!(h.state().state.settings.language, Lang::En);
        assert!(h.query_by_role_and_label(Role::Tab, "Appearance").is_some());
        click_radio(&mut h, "Русский");
        assert_eq!(h.state().state.settings.language, Lang::Ru);
        assert!(h.query_by_role_and_label(Role::Tab, "Оформление").is_some());
        close_settings(&mut h);
    }

    fn open_combo(h: &mut Harness<'static, BatteryHubApp>, rank: usize) {
        let idx = {
            let mut v: Vec<(f32, f32, usize)> = h
                .get_all_by_role(Role::ComboBox)
                .enumerate()
                .map(|(i, n)| {
                    let r = n.rect();
                    (r.top(), r.left(), i)
                })
                .collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            assert!(v.len() > rank, "ComboBox #{rank} не найден (всего {})", v.len());
            v[rank].2
        };
        {
            let nodes: Vec<_> = h.get_all_by_role(Role::ComboBox).collect();
            nodes[idx].scroll_to_me();
        }
        h.run();
        {
            let nodes: Vec<_> = h.get_all_by_role(Role::ComboBox).collect();
            nodes[idx].click();
        }
        h.run();
    }

    #[test]
    fn settings_behavior_tab_buttons() {
        let mut h = harness(BatteryHubApp::new_headless());
        open_settings(&mut h);
        click_role_nth(&mut h, Role::Tab, "Поведение", 0);
        assert!(matches!(h.state().settings_tab, SettingsTab::Behavior));

        // Poll interval combo: 60 s -> 15 s (applies immediately, triggers a scan).
        open_combo(&mut h, 0);
        click_button(&mut h, "15 секунд");
        assert_eq!(h.state().state.settings.poll_interval_sec, 15);
        assert_eq!(h.state().last_interval_sent, 15);
        assert!(h.state().polling);
        assert!(h.state().log.iter().any(|l| l.text.contains("Интервал опроса: 15 секунд")));
        h.state_mut().polling = false;
        h.run();

        // Sort mode.
        click_radio(&mut h, "Вручную");
        assert_eq!(h.state().state.settings.sort_mode, SortMode::Manual);
        click_radio(&mut h, "По важности");
        assert_eq!(h.state().state.settings.sort_mode, SortMode::Urgent);
        // Close behaviour.
        click_radio(&mut h, "Выходить");
        assert!(!h.state().state.settings.close_to_tray);
        click_radio(&mut h, "Свернуть в трей");
        assert!(h.state().state.settings.close_to_tray);
        // Start minimized.
        click_radio(&mut h, "Свёрнутым");
        assert!(h.state().state.settings.start_minimized);
        click_radio(&mut h, "Обычное окно");
        assert!(!h.state().state.settings.start_minimized);

        // Right column: "Вкл"/"Выкл" chips top-to-bottom: notifications, autostart, forecast, quiet hours.
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 0);
        assert!(h.state().state.settings.notify_enabled);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 0);
        assert!(!h.state().state.settings.notify_enabled);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 1);
        assert!(h.state().state.settings.launch_at_login);
        assert!(h.state().log.iter().any(|l| l.text.contains("Автозапуск при входе включён")));
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 1);
        assert!(!h.state().state.settings.launch_at_login);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 2);
        assert!(!h.state().state.settings.forecast_notify);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 2);
        assert!(h.state().state.settings.forecast_notify);

        // Notification threshold combo (second ComboBox after the poll interval one).
        open_combo(&mut h, 1);
        click_button(&mut h, "25%");
        assert_eq!(h.state().state.settings.notify_threshold, 25);

        // Quiet hours: enable, change start/end (two extra combos), disable.
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 3);
        assert!(h.state().state.settings.quiet_hours);
        open_combo(&mut h, 2);
        click_button(&mut h, "05:00");
        assert_eq!(h.state().state.settings.quiet_start, 5);
        open_combo(&mut h, 3);
        click_button(&mut h, "07:00");
        assert_eq!(h.state().state.settings.quiet_end, 7);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 3);
        assert!(!h.state().state.settings.quiet_hours);

        // Backup: export, change a setting, import restores it.
        let dir = h.state().backup_dir.clone().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        click_button(&mut h, "Экспорт (JSON + CSV)");
        assert!(dir.join("backup.json").is_file(), "backup.json не создан");
        assert!(dir.join("history.csv").is_file(), "history.csv не создан");
        assert!(h.state().backup_note.as_deref().unwrap_or("").contains("Экспортировано"));
        assert!(h.state().log.iter().any(|l| l.text.contains("Экспортировано")));
        // Change the threshold after the export, then import -> back to 25%.
        open_combo(&mut h, 1);
        click_button(&mut h, "10%");
        assert_eq!(h.state().state.settings.notify_threshold, 10);
        click_button(&mut h, "Импорт из backup.json");
        assert_eq!(h.state().state.settings.notify_threshold, 25);
        assert!(h.state().backup_note.as_deref().unwrap_or("").contains("Импортировано"));
        assert!(h.state().log.iter().any(|l| l.text.contains("Импортировано из backup.json")));
        h.state_mut().polling = false;
        h.run();
        let _ = std::fs::remove_dir_all(&dir);
        close_settings(&mut h);
    }

    fn in_window(node: &egui_kittest::Node<'_>, title: &str) -> bool {
        let mut cur = Some(node.clone());
        while let Some(n) = cur {
            let ak = n.accesskit_node();
            if ak.role() == Role::Window && ak.label().as_deref() == Some(title) {
                return true;
            }
            cur = n.parent();
        }
        false
    }

    /// Click a widget with the given role/label that lives inside a window with the given title.
    fn click_in_window(h: &mut Harness<'static, BatteryHubApp>, window_title: &str, role: Role, label: &str) {
        let idx = {
            let nodes: Vec<_> = h.get_all_by_role_and_label(role, label).collect();
            let found = nodes.iter().position(|n| in_window(n, window_title));
            assert!(
                found.is_some(),
                "элемент {role:?} «{label}» в окне «{window_title}» не найден (всего с меткой: {})",
                nodes.len()
            );
            found.unwrap()
        };
        click_role_nth(h, role, label, idx);
    }

    /// Focus the text field of a window, select everything and type new text.
    fn type_in_window(h: &mut Harness<'static, BatteryHubApp>, window_title: &str, text: &str) {
        let idx = {
            let nodes: Vec<_> = h.get_all_by_role(Role::TextInput).collect();
            nodes
                .iter()
                .position(|n| in_window(n, window_title))
                .unwrap_or_else(|| panic!("текстовое поле в окне «{window_title}» не найдено"))
        };
        {
            let nodes: Vec<_> = h.get_all_by_role(Role::TextInput).collect();
            nodes[idx].click();
        }
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();
        {
            let nodes: Vec<_> = h.get_all_by_role(Role::TextInput).collect();
            nodes[idx].type_text(text);
        }
        h.run();
    }

    #[test]
    fn device_cards_menu_rename_hide_remove() {
        let mut h = harness(BatteryHubApp::new_headless());
        let sony_id = "demo:Sony WH-1000XM5";

        // Clicking a card opens the detail window; Esc closes it.
        {
            let card = h.get_by_role_and_label(Role::Button, "Sony WH-1000XM5 — 18%");
            card.click();
        }
        h.run();
        assert_eq!(h.state().selected.as_deref(), Some(sony_id));
        press(&mut h, egui::Key::Escape);
        assert!(h.state().selected.is_none());

        // Card "⋯" menu: "Открыть".
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Открыть");
        assert_eq!(h.state().selected.as_deref(), Some(sony_id));
        press(&mut h, egui::Key::Escape);
        assert!(h.state().selected.is_none());

        // Card "⋯" menu: "Переименовать" -> rename window -> "Сохранить".
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Переименовать");
        assert!(h.state().rename.is_some());
        type_in_window(&mut h, "Переименовать устройство", "Моя мышь");
        click_in_window(&mut h, "Переименовать устройство", Role::Button, "Сохранить");
        assert!(h.state().rename.is_none());
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert_eq!(sony.custom_name.as_deref(), Some("Моя мышь"));
        assert_eq!(sony.display_name(), "Моя мышь");
        assert!(h.query_by_role_and_label(Role::Button, "Моя мышь — 18%").is_some());
        assert!(h.query_by_role_and_label(Role::Button, "Sony WH-1000XM5 — 18%").is_none());

        // "⋯" menu: "Скрыть" removes the card from the dashboard.
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Скрыть");
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert!(sony.hidden);
        assert!(h.query_by_role_and_label(Role::Button, "Моя мышь — 18%").is_none());

        // Bring it back through the add window (hidden devices list has its own "Показать").
        click_button(&mut h, "Добавить устройство");
        assert!(h.state().show_add);
        h.state_mut().polling = false;
        h.run();
        assert!(h.query_by_label_contains("Скрытые устройства").is_some());
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Показать");
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert!(!sony.hidden);
        press(&mut h, egui::Key::Escape); // closes the add window (settings are not open)
        assert!(!h.state().show_add);
        assert!(h.query_by_role_and_label(Role::Button, "Моя мышь — 18%").is_some());

        // "⋯" menu: "Удалить" removes the device from the state.
        let before = h.state().state.devices.len();
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Удалить");
        assert_eq!(h.state().state.devices.len(), before - 1);
        assert!(h.state().state.devices.iter().all(|d| d.id != sony_id));
        assert!(h.query_by_role_and_label(Role::Button, "Моя мышь — 18%").is_none());
    }

    #[test]
    fn rename_window_cancel_and_enter() {
        let mut h = harness(BatteryHubApp::new_headless());
        let sony_id = "demo:Sony WH-1000XM5";

        // Cancel leaves the name untouched.
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Переименовать");
        type_in_window(&mut h, "Переименовать устройство", "Не сохранять");
        click_in_window(&mut h, "Переименовать устройство", Role::Button, "Отмена");
        assert!(h.state().rename.is_none());
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert_eq!(sony.custom_name, None);

        // Enter in the name field commits the rename.
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Переименовать");
        type_in_window(&mut h, "Переименовать устройство", "Новое имя");
        press(&mut h, egui::Key::Enter);
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert_eq!(sony.custom_name.as_deref(), Some("Новое имя"), "Enter в поле имени не сохранил имя");
        assert!(h.state().rename.is_none());

        // Empty name resets to the original product name.
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Переименовать");
        type_in_window(&mut h, "Переименовать устройство", "   ");
        click_in_window(&mut h, "Переименовать устройство", Role::Button, "Сохранить");
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert_eq!(sony.custom_name, None);
        assert_eq!(sony.display_name(), "Sony WH-1000XM5");
    }

    fn discovered_entry(id: &str, name: &str, supported: bool) -> ScanEntry {
        ScanEntry {
            device: Discovered {
                id: id.into(),
                name: name.into(),
                manufacturer: "Test".into(),
                kind: DeviceKind::Mouse,
                driver: "generic",
                supported,
                vid: Some(0x1234),
                pid: Some(0x5678),
                serial: None,
                connection: Connection::Usb,
            },
            connected: true,
            reading: Some(Reading::new(77, Some(false))),
            error: None,
            sleeping: false,
        }
    }

    #[test]
    fn add_window_and_wizard() {
        let mut app = BatteryHubApp::new_headless();
        app.discovered = vec![
            discovered_entry("test:mouse", "Test Mouse", true),
            discovered_entry("test:pad2", "Test Pad", false),
        ];
        let mut h = harness(app);

        click_button(&mut h, "Добавить устройство");
        assert!(h.state().show_add);
        h.state_mut().polling = false;
        h.run();
        assert!(h.query_by_label_contains("Найдено устройств: 1").is_some());
        assert!(h.query_by_label("Test Mouse").is_some());
        assert!(h.query_by_label("Test Pad").is_some());

        // "Обновить список" triggers a refresh.
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Обновить список");
        assert!(h.state().polling);
        h.state_mut().polling = false;
        h.run();

        // "Добавить" adds the supported device.
        let before = h.state().state.devices.len();
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Добавить");
        assert_eq!(h.state().state.devices.len(), before + 1);
        assert!(h.state().state.devices.iter().any(|d| d.id == "test:mouse"));

        // "Настроить" opens the setup wizard; "Отмена" closes it without adding.
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Настроить");
        assert!(!h.state().show_add);
        assert!(h.state().wizard.is_some());
        assert_eq!(h.state().wizard.as_ref().unwrap().device_id, "test:pad2");
        click_in_window(&mut h, "Настройка устройства", Role::Button, "Отмена");
        assert!(h.state().wizard.is_none());

        // Open the wizard again: it starts probing right away; feed probe results, then click
        // "Сканировать" for a second probe and add a calibrated device.
        click_button(&mut h, "Добавить устройство");
        h.state_mut().polling = false;
        h.run();
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Настроить");
        assert!(h.state().wizard.as_ref().unwrap().probing);
        assert!(h.query_by_role_and_label(Role::Button, "Сканирую…").is_some());

        let mut bytes0 = vec![0u8; 16];
        bytes0[0] = 6;
        bytes0[6] = 90;
        let mut bytes1 = vec![0u8; 16];
        bytes1[0] = 5;
        bytes1[6] = 44;
        let frames = vec![
            ProbedFrame {
                channel: "ff22:0001".into(),
                usage_page: 0xff22,
                usage: 1,
                kind: FrameKind::Feature,
                report_id: 6,
                read_length: 16,
                bytes: bytes0,
            },
            ProbedFrame {
                channel: "ff90:0001".into(),
                usage_page: 0xff90,
                usage: 1,
                kind: FrameKind::Input,
                report_id: 5,
                read_length: 16,
                bytes: bytes1,
            },
        ];
        h.state()
            .evt_tx
            .send(PollEvent::Probed { device_id: "test:pad2".into(), frames: frames.clone() })
            .unwrap();
        h.run();
        {
            let w = h.state().wizard.as_ref().unwrap();
            assert!(!w.probing);
            assert_eq!(w.frames.len(), 2);
            assert_eq!(w.frames[0].channel, "ff22:0001");
        }
        // "Сканировать" starts another probe.
        click_in_window(&mut h, "Настройка устройства", Role::Button, "Сканировать");
        assert!(h.state().wizard.as_ref().unwrap().probing);
        assert!(h.query_by_role_and_label(Role::Button, "Сканирую…").is_some());
        h.state()
            .evt_tx
            .send(PollEvent::Probed { device_id: "test:pad2".into(), frames })
            .unwrap();
        h.run();
        assert!(!h.state().wizard.as_ref().unwrap().probing);

        // Frame chips are selectable radio chips.
        let selected_before = h.state().wizard.as_ref().unwrap().selected;
        let other_label = if selected_before == 0 {
            "ff90:0001 · input · id 05 · 16 байт"
        } else {
            "ff22:0001 · feature · id 06 · 16 байт"
        };
        click_in_window(&mut h, "Настройка устройства", Role::RadioButton, other_label);
        let selected_after = h.state().wizard.as_ref().unwrap().selected;
        assert_ne!(selected_before, selected_after, "клик по строке отчёта не переключил выбор");

        // "Добавить устройство" saves the generic profile.
        let before = h.state().state.devices.len();
        click_in_window(&mut h, "Настройка устройства", Role::Button, "Добавить устройство");
        assert!(h.state().wizard.is_none());
        assert_eq!(h.state().state.devices.len(), before + 1);
        let pad = h.state().state.devices.iter().find(|d| d.id == "test:pad2").unwrap().clone();
        assert_eq!(pad.driver, "generic");
        assert!(pad.profile.is_some());
    }

    #[test]
    fn detail_window_buttons() {
        let mut h = harness(BatteryHubApp::new_headless());
        let sony_id = "demo:Sony WH-1000XM5";
        {
            let card = h.get_by_role_and_label(Role::Button, "Sony WH-1000XM5 — 18%");
            card.click();
        }
        h.run();
        assert_eq!(h.state().selected.as_deref(), Some(sony_id));

        // Chart spans.
        for (label, want) in [
            ("1 ч", DetailSpan::H1),
            ("6 ч", DetailSpan::H6),
            ("7 дн", DetailSpan::D7),
            ("24 ч", DetailSpan::H24),
        ] {
            click_radio(&mut h, label);
            assert!(h.state().detail_span == want, "диапазон графика {label}");
        }

        // Per-device threshold combo: choose 25 %, then back to "Как в настройках".
        open_combo(&mut h, 0);
        click_button(&mut h, "25%");
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert_eq!(sony.low_threshold, Some(25));
        open_combo(&mut h, 0);
        click_button(&mut h, "Как в настройках");
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert_eq!(sony.low_threshold, None);

        // "Сбросить историю" clears the history points.
        assert!(!h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().history.is_empty());
        click_button(&mut h, "Сбросить историю");
        assert!(h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().history.is_empty());
        assert!(h.state().log.iter().any(|l| l.text.contains("История заряда «Sony WH-1000XM5» сброшена")));

        // "Переименовать" opens the rename window; "Отмена" leaves the detail window open.
        click_button(&mut h, "Переименовать");
        assert!(h.state().rename.is_some());
        click_in_window(&mut h, "Переименовать устройство", Role::Button, "Отмена");
        assert!(h.state().rename.is_none());
        assert_eq!(h.state().selected.as_deref(), Some(sony_id));

        // "Скрыть" hides the device and closes the detail window.
        click_button(&mut h, "Скрыть");
        let sony = h.state().state.devices.iter().find(|d| d.id == sony_id).unwrap().clone();
        assert!(sony.hidden);
        assert!(h.state().selected.is_none());

        // Fresh app: "Удалить" in the detail window removes the device.
        let mut h = harness(BatteryHubApp::new_headless());
        {
            let card = h.get_by_role_and_label(Role::Button, "Logitech MX Keys — 42%");
            card.click();
        }
        h.run();
        let logi_id = "demo:Logitech MX Keys";
        assert_eq!(h.state().selected.as_deref(), Some(logi_id));
        click_button(&mut h, "Удалить");
        assert!(h.state().state.devices.iter().all(|d| d.id != logi_id));
        assert!(h.state().selected.is_none());

        // Fresh app: Delete key hides the device opened in the detail window.
        let mut h = harness(BatteryHubApp::new_headless());
        {
            let card = h.get_by_role_and_label(Role::Button, "Logitech MX Keys — 42%");
            card.click();
        }
        h.run();
        press(&mut h, egui::Key::Delete);
        let logi = h.state().state.devices.iter().find(|d| d.id == logi_id).unwrap().clone();
        assert!(logi.hidden, "Delete не скрыл устройство из окна деталей");
        assert!(h.state().selected.is_none());
    }

    #[test]
    fn hotkeys_and_escape_stack() {
        let mut h = harness(BatteryHubApp::new_headless());
        // Ctrl+, toggles settings.
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
        h.run();
        assert!(h.state().show_settings, "Ctrl+, не открыл настройки");
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
        h.run();
        assert!(!h.state().show_settings, "Ctrl+, не закрыл настройки");
        // Ctrl+M toggles the mini dashboard.
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::M);
        h.run();
        assert!(h.state().state.settings.mini_mode, "Ctrl+M не включил мини-режим");
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::M);
        h.run();
        assert!(!h.state().state.settings.mini_mode, "Ctrl+M не выключил мини-режим");
        // F5 refreshes.
        press(&mut h, egui::Key::F5);
        assert!(h.state().polling, "F5 не запустил опрос");
        h.state_mut().polling = false;
        h.run();
        // Esc closes the topmost window first: settings, then add, then detail.
        h.state_mut().show_settings = true;
        h.state_mut().show_add = true;
        h.state_mut().selected = Some("demo:Sony WH-1000XM5".into());
        h.run();
        press(&mut h, egui::Key::Escape);
        assert!(!h.state().show_settings && h.state().show_add && h.state().selected.is_some());
        press(&mut h, egui::Key::Escape);
        assert!(!h.state().show_add && h.state().selected.is_some());
        press(&mut h, egui::Key::Escape);
        assert!(h.state().selected.is_none());
    }

    #[test]
    fn tray_messages_work_while_hidden() {
        let ctx = egui::Context::default();
        let mut app = BatteryHubApp::new_headless();
        let (tx, rx) = std::sync::mpsc::channel();
        app.tray_rx = Some(rx);
        app.window_hidden = true;

        // "Настройки…" from the tray: wake while hidden, show window, open settings.
        tx.send(TrayMsg::Settings).unwrap();
        app.logic_tick(&ctx);
        assert!(!app.window_hidden, "окно не показано по «Настройки…» из трея");
        assert!(app.show_settings, "настройки не открылись по «Настройки…» из трея");

        // "Открыть Battery Hub".
        app.show_settings = false;
        app.window_hidden = true;
        tx.send(TrayMsg::Show).unwrap();
        app.logic_tick(&ctx);
        assert!(!app.window_hidden);

        // "Обновить заряд".
        tx.send(TrayMsg::Refresh).unwrap();
        app.logic_tick(&ctx);
        assert!(app.polling);
        assert!(app.log.iter().any(|l| l.text.contains("Запрошено внеочередное обновление")));
        app.polling = false;

        // Single click: every tray_click setting.
        app.state.settings.tray_click = TrayClick::Window;
        app.window_hidden = true;
        tx.send(TrayMsg::Click).unwrap();
        app.logic_tick(&ctx);
        assert!(!app.window_hidden && !app.show_settings);

        app.state.settings.tray_click = TrayClick::Settings;
        app.window_hidden = true;
        tx.send(TrayMsg::Click).unwrap();
        app.logic_tick(&ctx);
        assert!(!app.window_hidden && app.show_settings);
        app.show_settings = false;

        app.state.settings.tray_click = TrayClick::Refresh;
        tx.send(TrayMsg::Click).unwrap();
        app.logic_tick(&ctx);
        assert!(app.polling);
        app.polling = false;

        app.state.settings.tray_click = TrayClick::Nothing;
        app.window_hidden = true;
        tx.send(TrayMsg::Click).unwrap();
        app.logic_tick(&ctx);
        assert!(app.window_hidden && !app.show_settings && !app.polling);

        // "Выход" while hidden.
        tx.send(TrayMsg::Quit).unwrap();
        app.logic_tick(&ctx);
        assert!(app.quitting);
    }

    #[test]
    fn scan_events_are_processed_while_hidden() {
        let ctx = egui::Context::default();
        let mut app = BatteryHubApp::new_headless();
        app.window_hidden = true;
        // A tracked (non-demo) device that apply_scan will update.
        let mut dev = app.state.devices[0].clone();
        dev.id = "real:test".into();
        dev.name = "Real Test".into();
        dev.custom_name = None;
        dev.last = Some(Reading::new(80, Some(false)));
        dev.last_at = Some(now());
        dev.history.clear();
        app.state.devices.push(dev);

        let entry = ScanEntry {
            device: Discovered {
                id: "real:test".into(),
                name: "Real Test".into(),
                manufacturer: "Test".into(),
                kind: DeviceKind::Mouse,
                driver: "bt",
                supported: true,
                vid: None,
                pid: None,
                serial: None,
                connection: Connection::Bluetooth,
            },
            connected: true,
            reading: Some(Reading::new(18, Some(false))),
            error: None,
            sleeping: false,
        };
        app.evt_tx.send(PollEvent::Scan(vec![entry])).unwrap();
        app.logic_tick(&ctx);
        let dev = app.state.devices.iter().find(|d| d.id == "real:test").unwrap();
        assert_eq!(dev.last.unwrap().capacity, 18);
        assert!(app.log.iter().any(|l| l.text.contains("80% → 18%")));
        assert!(app.notify_state.get("real:test").map(|s| s.low_notified).unwrap_or(false));
    }

    #[test]
    fn window_close_buttons_and_show_hidden_flow() {
        let mut app = BatteryHubApp::new_headless();
        app.state.devices[0].hidden = true; // one hidden device
        let mut h = harness(app);

        // Settings -> Behavior -> "Показать (1)" closes Settings and opens the add window on top.
        open_settings(&mut h);
        click_role_nth(&mut h, Role::Tab, "Поведение", 0);
        click_button(&mut h, "Показать (1)");
        assert!(h.state().show_add, "кнопка «Показать (1)» не открыла окно добавления");
        assert!(!h.state().show_settings, "настройки остались поверх окна добавления");
        // Restore the hidden device with "Показать" inside the add window.
        assert!(h.query_by_label_contains("Скрытые устройства").is_some());
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Показать");
        assert!(h.state().state.devices.iter().all(|d| !d.hidden));
        // Close the add window via its X.
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Close window");
        assert!(!h.state().show_add);

        // Settings window X.
        open_settings(&mut h);
        click_in_window(&mut h, "Настройки", Role::Button, "Close window");
        assert!(!h.state().show_settings);

        // Detail window X.
        {
            let card = h.get_by_role_and_label(Role::Button, "Logitech MX Keys — 42%");
            card.click();
        }
        h.run();
        assert!(h.state().selected.is_some());
        click_in_window(&mut h, "Logitech MX Keys", Role::Button, "Close window");
        assert!(h.state().selected.is_none());

        // Rename window X.
        click_role_nth(&mut h, Role::Button, "⋯", 0);
        click_button(&mut h, "Переименовать");
        assert!(h.state().rename.is_some());
        click_in_window(&mut h, "Переименовать устройство", Role::Button, "Close window");
        assert!(h.state().rename.is_none());

        // Wizard window X.
        let mut app = BatteryHubApp::new_headless();
        app.discovered = vec![discovered_entry("test:pad2", "Test Pad", false)];
        let mut h = harness(app);
        click_button(&mut h, "Добавить устройство");
        h.state_mut().polling = false;
        h.run();
        click_in_window(&mut h, "Добавить устройство", Role::Button, "Настроить");
        assert!(h.state().wizard.is_some());
        click_in_window(&mut h, "Настройка устройства", Role::Button, "Close window");
        assert!(h.state().wizard.is_none());
    }

    #[test]
    fn mini_tiles_empty_state_and_minimize_button() {
        let mut h = harness(BatteryHubApp::new_headless());
        // Mini tile click opens the detail window.
        h.state_mut().state.settings.mini_mode = true;
        h.run();
        {
            let tile = h.get_by_role_and_label(Role::Button, "Sony WH-1000XM5 — 18%");
            tile.click();
        }
        h.run();
        assert_eq!(h.state().selected.as_deref(), Some("demo:Sony WH-1000XM5"));
        press(&mut h, egui::Key::Escape);
        assert!(h.state().selected.is_none());
        // Empty mini mode and empty main screen.
        h.state_mut().state.devices.clear();
        h.run();
        assert!(h.query_by_label("Нет устройств для отображения").is_some());
        h.state_mut().state.settings.mini_mode = false;
        h.run();
        assert!(h.query_by_label("Пока нет устройств").is_some());
        click_button(&mut h, "Добавить устройство");
        assert!(h.state().show_add);
        assert!(h.state().polling, "кнопка добавления в пустом состоянии должна запускать опрос");
        let mut h = harness(BatteryHubApp::new_headless());
        // "Свернуть в трей" button (test mode: no real tray icon is created).
        h.state_mut().state.settings.tray_enabled = true;
        h.run();
        click_button(&mut h, "Свернуть в трей");
        assert!(h.state().log.iter().any(|l| l.text.contains("Свёрнуто")));
    }

    /// Click a node and capture the viewport commands emitted in the frame that handled the click.
    fn click_capture_commands(
        h: &mut Harness<'static, BatteryHubApp>,
        role: Role,
        label: &str,
    ) -> Vec<egui::ViewportCommand> {
        {
            let nodes: Vec<_> = h.get_all_by_role_and_label(role, label).collect();
            assert!(!nodes.is_empty(), "элемент {role:?} «{label}» не найден");
            nodes[0].click();
        }
        h.step();
        let cmds = h
            .output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        h.run();
        cmds
    }

    #[test]
    fn custom_title_bar_buttons() {
        let mut h = harness(BatteryHubApp::new_headless());
        for label in ["Свернуть", "Развернуть", "Закрыть"] {
            assert!(h.query_by_role_and_label(Role::Button, label).is_some(), "нет кнопки титлбара «{label}»");
        }
        let cmds = click_capture_commands(&mut h, Role::Button, "Свернуть");
        assert!(
            cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Minimized(true))),
            "«Свернуть» должна отправлять Minimized(true): {cmds:?}"
        );
        let cmds = click_capture_commands(&mut h, Role::Button, "Развернуть");
        assert!(
            cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Maximized(true))),
            "«Развернуть» должна отправлять Maximized(true): {cmds:?}"
        );

        // "Закрыть" follows the close_to_tray setting: quit when off.
        h.state_mut().state.settings.close_to_tray = false;
        h.run();
        let cmds = click_capture_commands(&mut h, Role::Button, "Закрыть");
        assert!(h.state().quitting, "«Закрыть» должна завершать приложение");
        assert!(
            cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Close)),
            "«Закрыть» должна отправлять Close: {cmds:?}"
        );

        // ...and hide to tray when on + tray enabled.
        let mut h = harness(BatteryHubApp::new_headless());
        h.state_mut().state.settings.tray_enabled = true;
        h.run();
        click_button(&mut h, "Закрыть");
        assert!(!h.state().quitting);
        assert!(h.state().log.iter().any(|l| l.text.contains("Свёрнуто")), "«Закрыть» должна сворачивать в трей");

        // English labels for the titlebar buttons.
        h.state_mut().state.settings.language = Lang::En;
        h.run();
        for label in ["Minimize", "Maximize", "Close"] {
            assert!(h.query_by_role_and_label(Role::Button, label).is_some(), "нет кнопки титлбара «{label}» (EN)");
        }
    }

    #[test]
    fn window_resize_edges_emit_begin_resize() {
        let mut h = harness(BatteryHubApp::new_headless());
        let edge = Pos2::new(1297.0, 300.0); // right edge, 3 px inside the window
        h.hover_at(edge);
        h.run();
        assert_eq!(h.output().platform_output.cursor_icon, CursorIcon::ResizeEast);
        h.drag_at(edge);
        h.step();
        let cmds = h
            .output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        assert!(
            cmds.iter().any(|c| matches!(c, ViewportCommand::BeginResize(ResizeDirection::East))),
            "перетаскивание правого края должно начинать resize окна: {cmds:?}"
        );
        h.hover_at(Pos2::new(1275.0, 300.0)); // drag left while pressed
        h.step();
        h.drop_at(Pos2::new(1275.0, 300.0));
        h.run();
    }

    #[test]
    fn sleeping_receiver_device_stays_available() {
        let ctx = egui::Context::default();
        let mut app = BatteryHubApp::new_headless();
        // A tracked wireless mouse (not a demo device) with a known charge.
        let mut mouse = app.state.devices[0].clone();
        mouse.id = "real:atk".into();
        mouse.name = "ATK A9 Air".into();
        mouse.custom_name = None;
        mouse.driver = "kysona".into();
        mouse.last = Some(Reading::new(55, Some(false)));
        mouse.last_at = Some(now() - 30);
        mouse.connected = true;
        mouse.history = vec![
            HistoryPoint { t: now() - 4 * 3600, c: 65, ch: Some(false) },
            HistoryPoint { t: now() - 40 * 60, c: 55, ch: Some(false) },
        ];
        app.state.devices.push(mouse);
        let entry = |sleeping: bool, connected: bool| ScanEntry {
            device: Discovered {
                id: "real:atk".into(),
                name: "ATK A9 Air".into(),
                manufacturer: "ATK / VXE".into(),
                kind: DeviceKind::Mouse,
                driver: "kysona",
                supported: true,
                vid: Some(0x373b),
                pid: Some(0x11d9),
                serial: None,
                connection: Connection::Usb,
            },
            connected,
            reading: None,
            error: None,
            sleeping,
        };
        let dev = |app: &BatteryHubApp| app.state.devices.iter().find(|d| d.id == "real:atk").unwrap().clone();

        // The mouse goes to sleep: the receiver still answers -> keep the last charge, stay online,
        // no "не в сети" entry in the log.
        app.evt_tx.send(PollEvent::Scan(vec![entry(true, false)])).unwrap();
        app.logic_tick(&ctx);
        let d = dev(&app);
        assert!(d.connected, "спящая мышь не должна становиться «Не в сети»");
        assert_eq!(d.last.unwrap().capacity, 55);
        assert_eq!(d.last_error, None);
        assert!(!app.log.iter().any(|l| l.text.contains("не в сети")), "не должно быть записи «не в сети»");

        // Dongle unplugged (device absent from the scan): now it is really offline.
        app.evt_tx.send(PollEvent::Scan(vec![])).unwrap();
        app.logic_tick(&ctx);
        assert!(!dev(&app).connected);
        assert!(app.log.iter().any(|l| l.text.contains("«ATK A9 Air» не в сети")));

        // Dongle back, mouse still asleep (fresh app start also begins disconnected): comes back
        // online with the last reading instead of staying offline.
        app.evt_tx.send(PollEvent::Scan(vec![entry(true, false)])).unwrap();
        app.logic_tick(&ctx);
        let d = dev(&app);
        assert!(d.connected);
        assert_eq!(d.last.unwrap().capacity, 55);

        // A real I/O error is still treated as offline, not silently hidden as "sleeping".
        let mut broken = entry(false, false);
        broken.error = Some("Ошибка связи: pipe".into());
        app.evt_tx.send(PollEvent::Scan(vec![broken])).unwrap();
        app.logic_tick(&ctx);
        assert!(!dev(&app).connected, "реальная ошибка связи не должна маскироваться под сон");
    }

    #[test]
    fn sleeping_mouse_card_has_no_offline_status() {
        let mut app = BatteryHubApp::new_headless();
        // Replace the demo mouse with a tracked "ATK A9 Air" card; sleeping scan = still available.
        let mut mouse = app.state.devices[2].clone();
        mouse.id = "real:atk".into();
        mouse.name = "ATK A9 Air".into();
        mouse.custom_name = None;
        mouse.driver = "kysona".into();
        mouse.last = Some(Reading::new(55, Some(false)));
        mouse.connected = true;
        mouse.last_at = Some(now() - 60);
        mouse.history = vec![
            HistoryPoint { t: now() - 4 * 3600, c: 65, ch: Some(false) },
            HistoryPoint { t: now() - 40 * 60, c: 55, ch: Some(false) },
        ];
        app.state.devices = vec![mouse];
        let mut h = harness(app);
        assert!(h.query_by_role_and_label(Role::Button, "ATK A9 Air — 55%").is_some());
        let sleeping = ScanEntry {
            device: Discovered {
                id: "real:atk".into(),
                name: "ATK A9 Air".into(),
                manufacturer: "ATK / VXE".into(),
                kind: DeviceKind::Mouse,
                driver: "kysona",
                supported: true,
                vid: Some(0x373b),
                pid: Some(0x11d9),
                serial: None,
                connection: Connection::Usb,
            },
            connected: false,
            reading: None,
            error: None,
            sleeping: true,
        };
        h.state().evt_tx.send(PollEvent::Scan(vec![sleeping])).unwrap();
        h.run();
        assert!(h.query_by_label("Не в сети").is_none(), "карточка спящей мыши не должна показывать «Не в сети»");
        assert!(h.query_by_role_and_label(Role::Button, "ATK A9 Air — 55%").is_some());
        assert!(h.query_by_label_contains("Осталось ~").is_some(), "должен показываться прогноз по последнему заряду");
    }

    #[test]
    fn settings_tray_tab_buttons() {
        let mut h = harness(BatteryHubApp::new_headless());
        open_settings(&mut h);
        click_role_nth(&mut h, Role::Tab, "Трей", 0);
        assert!(matches!(h.state().settings_tab, SettingsTab::Tray));

        // Tray enabled + mode.
        click_radio(&mut h, "По устройствам");
        assert!(h.state().state.settings.tray_enabled);
        assert_eq!(h.state().state.settings.tray_mode, TrayMode::PerDevice);
        click_radio(&mut h, "Общий");
        assert!(h.state().state.settings.tray_enabled);
        assert_eq!(h.state().state.settings.tray_mode, TrayMode::List);
        click_radio(&mut h, "Скрыть");
        assert!(!h.state().state.settings.tray_enabled);
        // Shape.
        click_radio(&mut h, "Кольцо");
        assert_eq!(h.state().state.settings.tray_icon_shape, TrayIconShape::Ring);
        click_radio(&mut h, "Батарейка");
        assert_eq!(h.state().state.settings.tray_icon_shape, TrayIconShape::Battery);
        // Colour.
        for (color, label) in [
            (TrayColor::Accent, "Акцент"),
            (TrayColor::Mono, "Ч/Б"),
            (TrayColor::Auto, "По уровню"),
        ] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.tray_color, color);
        }
        // Hide offline.
        click_radio(&mut h, "Да");
        assert!(h.state().state.settings.tray_hide_offline);
        click_radio(&mut h, "Нет");
        assert!(!h.state().state.settings.tray_hide_offline);
        // Tooltip.
        for (tip, label) in [
            (TrayTooltip::Compact, "Краткая"),
            (TrayTooltip::Minimal, "Минимум"),
            (TrayTooltip::Full, "Подробная"),
        ] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.tray_tooltip, tip);
        }
        // Click action (note: "Настройки"/"Обновить" are RadioButtons here, the header buttons
        // have the Button role).
        for (click, label) in [
            (TrayClick::Settings, "Настройки"),
            (TrayClick::Refresh, "Обновить"),
            (TrayClick::Nothing, "Ничего"),
            (TrayClick::Window, "Открыть окно"),
        ] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.tray_click, click);
        }
        // "Вкл"/"Выкл" pairs in the Tray tab, top-to-bottom:
        // 0 — charge panel on the taskbar, 1 — green LED,
        // 2 — tray menu "Обновить заряд", 3 — tray menu device list.
        // Taskbar panel toggle.
        assert!(h.state().state.settings.taskbar_widget);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 0);
        assert!(!h.state().state.settings.taskbar_widget);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 0);
        assert!(h.state().state.settings.taskbar_widget);
        // Taskbar panel style: Dynamic Island (default) / Liquid Glass / transparent.
        assert_eq!(h.state().state.settings.taskbar_style, TaskbarStyle::DynamicIsland);
        for (st, label) in [
            (TaskbarStyle::LiquidGlass, "Liquid Glass"),
            (TaskbarStyle::Blend, "Прозрачная"),
            (TaskbarStyle::DynamicIsland, "Dynamic Island"),
        ] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.taskbar_style, st, "стиль панели {label}");
        }
        // Capsule colour: black or tinted with the accent.
        for (tint, label) in [(TaskbarTint::Accent, "В цвет акцента"), (TaskbarTint::Black, "Чёрная")] {
            click_radio(&mut h, label);
            assert_eq!(h.state().state.settings.taskbar_tint, tint, "цвет капсулы {label}");
        }
        // Green activity LED.
        assert!(h.state().state.settings.taskbar_led);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 1);
        assert!(!h.state().state.settings.taskbar_led);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 1);
        assert!(h.state().state.settings.taskbar_led);
        // Tray menu toggles: "Обновить заряд", then "Список устройств".
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 2);
        assert!(!h.state().state.settings.tray_menu_refresh);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 2);
        assert!(h.state().state.settings.tray_menu_refresh);
        click_role_ranked(&mut h, Role::RadioButton, "Выкл", 3);
        assert!(!h.state().state.settings.tray_menu_devices);
        click_role_ranked(&mut h, Role::RadioButton, "Вкл", 3);
        assert!(h.state().state.settings.tray_menu_devices);
        close_settings(&mut h);
    }

    #[test]
    fn taskbar_panel_gets_visible_devices_in_order() {
        let mut app = BatteryHubApp::new_headless();
        // Hide one demo device and give another one a known charging state.
        app.state.devices[0].hidden = true; // mouse 65% (hidden → not in the panel)
        let items = app.taskbar_items_for();
        // 3 visible devices with readings: Sony 18, Logitech 42, Xbox 93 (charging), sorted by urgency.
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].capacity, 18);
        assert_eq!(items[0].kind, DeviceKind::Headset);
        assert_eq!(items[1].capacity, 42);
        assert_eq!(items[2].capacity, 93);
        assert!(items[2].charging);
        // A device without any reading yet is skipped.
        app.state.devices[1].last = None;
        assert_eq!(app.taskbar_items_for().len(), 2);
    }
}
