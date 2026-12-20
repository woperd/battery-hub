//! Taskbar charge panel: a small borderless, always-on-top, click-through-free window docked to the
//! taskbar just left of the system tray. It shows each device's kind icon and percentage right next
//! to the clock (lightweight GDI painting, no UI loop; redrawn only when readings change).
//!
//! Clicking the panel opens the main Battery Hub window.

use crate::model::DeviceKind;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

type Handle = *mut c_void;
type Hwnd = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Size {
    cx: i32,
    cy: i32,
}

#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
    l_private: u32,
}

#[repr(C)]
struct PaintStruct {
    hdc: Handle,
    f_erase: i32,
    rc_paint: Rect,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: Handle,
    h_icon: Handle,
    h_cursor: Handle,
    hbr_background: Handle,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: Handle,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(class: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: Handle,
        instance: Handle,
        param: *mut c_void,
    ) -> Hwnd;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn PostQuitMessage(code: i32);
    fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> Hwnd;
    fn FindWindowExW(parent: Hwnd, after: Hwnd, class_name: *const u16, window_name: *const u16) -> Hwnd;
    fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, u32)>) -> usize;
    fn SetWindowRgn(hwnd: Hwnd, rgn: Handle, redraw: i32) -> i32;
    fn BeginPaint(hwnd: Hwnd, ps: *mut PaintStruct) -> Handle;
    fn EndPaint(hwnd: Hwnd, ps: *const PaintStruct) -> i32;
    fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: i32) -> i32;
    fn UpdateWindow(hwnd: Hwnd) -> i32;
    fn GetDC(hwnd: Hwnd) -> Handle;
    fn ReleaseDC(hwnd: Hwnd, hdc: Handle) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> Handle;
    fn SelectObject(hdc: Handle, obj: Handle) -> Handle;
    fn DeleteObject(obj: Handle) -> i32;
    fn CreateCompatibleDC(hdc: Handle) -> Handle;
    fn CreateCompatibleBitmap(hdc: Handle, w: i32, h: i32) -> Handle;
    fn DeleteDC(hdc: Handle) -> i32;
    fn BitBlt(dst: Handle, x: i32, y: i32, w: i32, h: i32, src: Handle, sx: i32, sy: i32, rop: u32) -> i32;
    fn CreateSolidBrush(color: u32) -> Handle;
    fn CreatePen(style: i32, width: i32, color: u32) -> Handle;
    fn GetStockObject(index: i32) -> Handle;
    fn FillRect(hdc: Handle, rect: *const Rect, brush: Handle) -> i32;
    fn RoundRect(hdc: Handle, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
    fn Ellipse(hdc: Handle, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn MoveToEx(hdc: Handle, x: i32, y: i32, old: *mut Point) -> i32;
    fn LineTo(hdc: Handle, x: i32, y: i32) -> i32;
    fn SetBkMode(hdc: Handle, mode: i32) -> i32;
    fn SetTextColor(hdc: Handle, color: u32) -> u32;
    fn TextOutW(hdc: Handle, x: i32, y: i32, text: *const u16, len: i32) -> i32;
    fn GetTextExtentPoint32W(hdc: Handle, text: *const u16, len: i32, size: *mut Size) -> i32;
    fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> Handle;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHQueryUserNotificationState(state: *mut i32) -> i32;
}

const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_TIMER: u32 = 0x0113;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_APP_UPDATE: u32 = 0x8001;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;

const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;
const HWND_TOPMOST: isize = -1;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;
const MA_NOACTIVATE: isize = 3;

const TRANSPARENT: i32 = 1;
const NULL_BRUSH_INDEX: i32 = 5; // HOLLOW_BRUSH
const SRCCOPY: u32 = 0x00CC_0020;
const PS_SOLID: i32 = 0;

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const COLOR_BG: u32 = rgb(21, 22, 27);
const COLOR_BORDER: u32 = rgb(58, 61, 74);
const COLOR_TEXT: u32 = rgb(243, 245, 251);
const COLOR_ICON: u32 = rgb(176, 184, 204);
const COLOR_ACCENT: u32 = rgb(126, 190, 255);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TaskbarItem {
    pub kind: DeviceKind,
    pub capacity: u8,
    pub charging: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Snapshot {
    enabled: bool,
    items: Vec<TaskbarItem>,
}

#[derive(Clone, Default)]
struct Display {
    width: i32,
    height: i32,
    scale: f32,
    items: Vec<TaskbarItem>,
    plus: usize,
}

struct Shared {
    snapshot: Mutex<Snapshot>,
    display: Mutex<Display>,
    version: AtomicU64,
    hwnd: AtomicIsize,
    clicked: AtomicBool,
    started: AtomicBool,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

fn shared() -> &'static Arc<Shared> {
    static S: OnceLock<Arc<Shared>> = OnceLock::new();
    S.get_or_init(|| {
        Arc::new(Shared {
            snapshot: Mutex::new(Snapshot::default()),
            display: Mutex::new(Display::default()),
            version: AtomicU64::new(0),
            hwnd: AtomicIsize::new(0),
            clicked: AtomicBool::new(false),
            started: AtomicBool::new(false),
            wake: Mutex::new(None),
        })
    })
}

/// Start the taskbar panel thread (once) and remember the callback that wakes the app on click.
pub fn start(wake: Arc<dyn Fn() + Send + Sync>) {
    let shared = shared();
    if shared.started.swap(true, Ordering::SeqCst) {
        *shared.wake.lock().unwrap() = Some(wake);
        return;
    }
    *shared.wake.lock().unwrap() = Some(wake.clone());
    let s = shared.clone();
    let _ = std::thread::Builder::new()
        .name("taskbar-widget".into())
        .spawn(move || unsafe { run(s, wake) });
}

/// Update what the taskbar panel shows. Cheap when nothing changed (no window message is sent).
pub fn set_data(enabled: bool, items: Vec<TaskbarItem>) {
    let shared = shared();
    let next = Snapshot { enabled, items };
    let changed = {
        let mut s = shared.snapshot.lock().unwrap();
        if *s == next {
            false
        } else {
            *s = next;
            shared.version.fetch_add(1, Ordering::SeqCst);
            true
        }
    };
    if changed {
        let h = shared.hwnd.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                PostMessageW(h as Hwnd, WM_APP_UPDATE, 0, 0);
            }
        }
    }
}

/// True once after the user clicked the taskbar panel (used to open the main window).
pub fn take_clicked() -> bool {
    shared().clicked.swap(false, Ordering::SeqCst)
}

/// Split the items into the ones that fit into `max_width` and the number of hidden ones.
/// `measure(text)` returns the text width in pixels for the current font.
fn fit_items(
    items: &[TaskbarItem],
    max_width: i32,
    pad: i32,
    icon_w: i32,
    icon_gap: i32,
    spacing: i32,
    measure: &dyn Fn(&str) -> i32,
) -> (usize, usize, i32) {
    let mut widths: Vec<i32> = items.iter().map(|it| icon_w + icon_gap + measure(&format!("{}%", it.capacity))).collect();
    let mut n = items.len();
    let total = |n: usize, plus: usize, widths: &[i32]| -> i32 {
        let mut w = pad * 2;
        if n > 0 {
            w += widths[..n].iter().sum::<i32>();
            if n > 1 {
                w += spacing * (n as i32 - 1);
            }
        }
        if plus > 0 {
            if n > 0 {
                w += spacing;
            }
            w += measure(&format!("+{plus}"));
        }
        w
    };
    if n == 0 {
        return (0, 0, pad * 2);
    }
    while n > 1 && total(n, items.len() - n, &widths) > max_width {
        n -= 1;
        widths.truncate(n);
    }
    let plus = items.len() - n;
    (n, plus, total(n, plus, &widths))
}

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        WM_LBUTTONUP => {
            let shared = shared();
            shared.clicked.store(true, Ordering::SeqCst);
            let wake = shared.wake.lock().unwrap().clone();
            if let Some(w) = wake {
                w();
            }
            0
        }
        WM_PAINT => {
            unsafe {
                let mut ps: PaintStruct = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let shared = shared();
                let display = shared.display.lock().unwrap().clone();
                if display.width > 0 && display.height > 0 {
                    paint(hdc, &display);
                }
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_TIMER => {
            // Taskbar geometry can change (resolution, DPI, auto-hide): re-check periodically.
            let shared = shared();
            let h = shared.hwnd.load(Ordering::SeqCst);
            if h != 0 {
                unsafe { update_window(h as Hwnd, shared, false, true) };
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn run(shared: Arc<Shared>, _wake: Arc<dyn Fn() + Send + Sync>) {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class_name = wide("BatteryHubTaskbarWidget");
        let wc = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: Some(wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: std::ptr::null_mut(),
            // IDC_HAND — the panel is clickable.
            h_cursor: LoadCursorW(std::ptr::null_mut(), 32649usize as *const u16),
            hbr_background: std::ptr::null_mut(),
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let title = wide("Battery Hub");
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            10,
            10,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            return;
        }
        shared.hwnd.store(hwnd as isize, Ordering::SeqCst);
        SetTimer(hwnd, 1, 1000, None);
        update_window(hwnd, &shared, true, true);
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_APP_UPDATE {
                update_window(hwnd, &shared, false, false);
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        shared.hwnd.store(0, Ordering::SeqCst);
    }
}

#[derive(Clone, Copy, Default)]
struct GeometryState {
    visible: bool,
    rect: (i32, i32, i32, i32),
    radius: i32,
}

thread_local! {
    static GEOMETRY: std::cell::RefCell<GeometryState> =
        std::cell::RefCell::new(GeometryState::default());
}

/// Compute layout/position from the taskbar and snapshot; show/hide and repaint when needed.
unsafe fn update_window(hwnd: Hwnd, shared: &Arc<Shared>, _first: bool, _from_timer: bool) {
    unsafe {
        let snap = shared.snapshot.lock().unwrap().clone();
        // When notifications are suppressed by a fullscreen app / lock screen / presentation, hide.
        let mut qstate: i32 = 0;
        let ok = SHQueryUserNotificationState(&mut qstate) >= 0;
        let suppressed = ok && (1..=4).contains(&qstate);

        let mut visible = false;
        let mut new_rect = (0, 0, 0, 0);
        let mut display = Display::default();

        if snap.enabled && !snap.items.is_empty() && !suppressed {
            if let Some((d, r)) = compute_layout(&snap.items) {
                display = d;
                new_rect = r;
                visible = true;
            }
        }

        let was = GEOMETRY.with(|g| *g.borrow());
        let rect_changed = was.rect != new_rect;
        let radius = (10.0 * display.scale).round().max(8.0) as i32;
        let radius_changed = was.radius != radius;

        if visible {
            if rect_changed || !was.visible {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST as Hwnd,
                    new_rect.0,
                    new_rect.1,
                    new_rect.2,
                    new_rect.3,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            if rect_changed || radius_changed {
                let rgn = CreateRoundRectRgn(0, 0, new_rect.2 + 1, new_rect.3 + 1, radius * 2, radius * 2);
                if !rgn.is_null() {
                    SetWindowRgn(hwnd, rgn, 1);
                }
            }
            if !was.visible && !rect_changed {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        } else if was.visible {
            ShowWindow(hwnd, SW_HIDE);
        }
        GEOMETRY.with(|g| *g.borrow_mut() = GeometryState { visible, rect: new_rect, radius });

        let old_display = shared.display.lock().unwrap().clone();
        let display_changed = old_display.width != display.width
            || old_display.height != display.height
            || old_display.items != display.items
            || old_display.plus != display.plus
            || (old_display.scale - display.scale).abs() > f32::EPSILON;
        *shared.display.lock().unwrap() = display;

        if visible && (rect_changed || display_changed) {
            InvalidateRect(hwnd, std::ptr::null(), 0);
            UpdateWindow(hwnd);
        }
    }
}

/// Returns (Display, (x, y, w, h)) if the panel should be visible.
unsafe fn compute_layout(items: &[TaskbarItem]) -> Option<(Display, (i32, i32, i32, i32))> {
    unsafe {
        let taskbar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null());
        if taskbar.is_null() {
            return None;
        }
        let mut tb = Rect::default();
        if GetWindowRect(taskbar, &mut tb) == 0 {
            return None;
        }
        let tb_w = tb.right - tb.left;
        let tb_h = tb.bottom - tb.top;
        if tb_h < 24 || tb_w < tb_h || tb_w < 200 {
            return None;
        }
        let scale = (tb_h as f32 / 48.0).clamp(0.8, 3.0);
        let mut tray_right = tb.right - (240.0 * scale).round() as i32;
        let tray = FindWindowExW(taskbar, std::ptr::null_mut(), wide("TrayNotifyWnd").as_ptr(), std::ptr::null());
        if !tray.is_null() {
            let mut tr = Rect::default();
            if GetWindowRect(tray, &mut tr) != 0 && tr.right > tr.left && tr.left > tb.left {
                tray_right = tr.left;
            }
        }

        let panel_h = (((32.0 * scale).round() as i32).min(tb_h - (12.0 * scale).round() as i32)).max(20);
        let pad = (13.0 * scale).round() as i32;
        let icon_w = (18.0 * scale).round() as i32;
        let icon_gap = (5.0 * scale).round() as i32;
        let spacing = (13.0 * scale).round() as i32;
        let font_h = -(((13.0 * scale).round() as i32).max(9));
        let max_w = ((440.0 * scale).round() as i32).min(tray_right - tb.left - 16);

        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let font = create_font(font_h, true);
        let old_font = SelectObject(screen_dc, font);
        let measure = |text: &str| -> i32 {
            let w = wide(text);
            let mut size = Size::default();
            GetTextExtentPoint32W(screen_dc, w.as_ptr(), (w.len() - 1) as i32, &mut size);
            size.cx
        };
        let (n, plus, total_w) = fit_items(items, max_w, pad, icon_w, icon_gap, spacing, &measure);
        SelectObject(screen_dc, old_font);
        DeleteObject(font);
        ReleaseDC(std::ptr::null_mut(), screen_dc);
        if n == 0 {
            return None;
        }
        let w = total_w.max(40);
        let mut x = tray_right - (6.0 * scale).round() as i32 - w;
        if x < tb.left + 4 {
            x = tb.left + 4;
        }
        let y = tb.top + (tb_h - panel_h) / 2;
        let display = Display { width: w, height: panel_h, scale, items: items[..n].to_vec(), plus };
        Some((display, (x, y, w, panel_h)))
    }
}

unsafe fn create_font(height: i32, bold: bool) -> Handle {
    unsafe {
        let face = wide("Segoe UI");
        CreateFontW(
            height,
            0,
            0,
            0,
            if bold { 600 } else { 400 },
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0, // OUT_DEFAULT_PRECIS
            0, // CLIP_DEFAULT_PRECIS
            5, // CLEARTYPE_QUALITY
            0,
            face.as_ptr(),
        )
    }
}

unsafe fn paint(target_dc: Handle, display: &Display) {
    unsafe {
        let w = display.width;
        let h = display.height;
        let scale = display.scale;
        let mem_dc = CreateCompatibleDC(target_dc);
        if mem_dc.is_null() {
            return;
        }
        let bmp = CreateCompatibleBitmap(target_dc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        // Background + subtle inner border (the window itself is clipped to a rounded region).
        let bg = CreateSolidBrush(COLOR_BG);
        let full = Rect { left: 0, top: 0, right: w, bottom: h };
        FillRect(mem_dc, &full, bg);
        DeleteObject(bg);
        let border_pen = CreatePen(PS_SOLID, 1, COLOR_BORDER);
        let old_pen = SelectObject(mem_dc, border_pen);
        let null_brush = GetStockObject(NULL_BRUSH_INDEX);
        let old_brush = SelectObject(mem_dc, null_brush);
        let radius = (10.0 * scale).round() as i32;
        RoundRect(mem_dc, 0, 0, w, h, radius * 2, radius * 2);
        SelectObject(mem_dc, old_brush);
        SelectObject(mem_dc, old_pen);
        DeleteObject(border_pen);

        let pad = (13.0 * scale).round() as i32;
        let icon_w = (18.0 * scale).round() as i32;
        let icon_gap = (5.0 * scale).round() as i32;
        let spacing = (13.0 * scale).round() as i32;
        let font_h = -(((13.0 * scale).round() as i32).max(9));
        let font = create_font(font_h, true);
        let old_font = SelectObject(mem_dc, font);
        SetBkMode(mem_dc, TRANSPARENT);

        let pen_w = (1.6 * scale).round().max(1.0) as i32;
        let mut x = pad;
        for it in &display.items {
            let text = format!("{}%", it.capacity);
            let tw = wide(&text);
            let mut size = Size::default();
            GetTextExtentPoint32W(mem_dc, tw.as_ptr(), (tw.len() - 1) as i32, &mut size);
            let icon_cx = x + icon_w / 2;
            let cy = h / 2;
            draw_kind_icon(mem_dc, icon_cx, cy, scale, it.kind, pen_w, it.charging);
            let tx = x + icon_w + icon_gap;
            let ty = (h - size.cy) / 2;
            SetTextColor(mem_dc, COLOR_TEXT);
            TextOutW(mem_dc, tx, ty, tw.as_ptr(), (tw.len() - 1) as i32);
            x = tx + size.cx + spacing;
        }
        if display.plus > 0 {
            let text = format!("+{}", display.plus);
            let tw = wide(&text);
            let mut size = Size::default();
            GetTextExtentPoint32W(mem_dc, tw.as_ptr(), (tw.len() - 1) as i32, &mut size);
            let tx = if display.items.is_empty() { pad } else { x };
            SetTextColor(mem_dc, COLOR_ICON);
            TextOutW(mem_dc, tx, (h - size.cy) / 2, tw.as_ptr(), (tw.len() - 1) as i32);
        }

        SelectObject(mem_dc, old_font);
        DeleteObject(font);
        // Copy the finished bitmap first, then restore the original bitmap in the memory DC.
        BitBlt(target_dc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}

/// Small line icons for device kinds (same silhouettes as the app's cards where practical).
unsafe fn draw_kind_icon(hdc: Handle, cx: i32, cy: i32, scale: f32, kind: DeviceKind, pen_w: i32, charging: bool) {
    unsafe {
        let pen = CreatePen(PS_SOLID, pen_w, COLOR_ICON);
        let old_pen = SelectObject(hdc, pen);
        let null_brush = GetStockObject(NULL_BRUSH_INDEX);
        let old_brush = SelectObject(hdc, null_brush);
        let s = scale;
        let r = |v: f32| -> i32 { (v * s).round() as i32 };
        match kind {
            DeviceKind::Mouse => {
                // Rounded body with a short centre line (buttons).
                let (bw, bh) = (r(8.0), r(13.0));
                RoundRect(hdc, cx - bw, cy - bh, cx + bw, cy + bh, bw * 2, bh * 2);
                MoveToEx(hdc, cx, cy - bh, std::ptr::null_mut());
                LineTo(hdc, cx, cy - r(3.0));
            }
            DeviceKind::Keyboard => {
                let (bw, bh) = (r(9.0), r(6.0));
                RoundRect(hdc, cx - bw, cy - bh, cx + bw, cy + bh, r(3.0), r(3.0));
                for dy in [cy - r(2.5), cy + r(1.5)] {
                    MoveToEx(hdc, cx - r(5.0), dy, std::ptr::null_mut());
                    LineTo(hdc, cx + r(5.0), dy);
                }
            }
            DeviceKind::Headset => {
                // Headband arc + two ear cups.
                let (bw, bh) = (r(8.0), r(8.5));
                let mut prev: Option<Point> = None;
                for i in 0..=12 {
                    let a = std::f32::consts::PI + (i as f32 / 12.0) * std::f32::consts::PI;
                    let p = Point { x: cx + (a.cos() * bw as f32).round() as i32, y: cy + (a.sin() * bh as f32).round() as i32 };
                    if let Some(q) = prev {
                        MoveToEx(hdc, q.x, q.y, std::ptr::null_mut());
                        LineTo(hdc, p.x, p.y);
                    }
                    prev = Some(p);
                }
                let ew = r(2.4);
                let eh = r(4.2);
                for sx in [-1, 1] {
                    let ex = cx + sx * r(8.0);
                    RoundRect(hdc, ex - ew, cy - eh + r(1.0), ex + ew, cy + eh + r(1.0), r(3.0), r(3.0));
                }
            }
            DeviceKind::Controller => {
                let (bw, bh) = (r(9.0), r(5.5));
                RoundRect(hdc, cx - bw, cy - bh, cx + bw, cy + bh, r(7.0), r(7.0));
                // D-pad cross on the left, two buttons on the right.
                MoveToEx(hdc, cx - r(5.5), cy, std::ptr::null_mut());
                LineTo(hdc, cx - r(2.5), cy);
                MoveToEx(hdc, cx - r(4.0), cy - r(1.6), std::ptr::null_mut());
                LineTo(hdc, cx - r(4.0), cy + r(1.6));
                let br = (1.15 * s).round().max(1.0) as i32;
                Ellipse(hdc, cx + r(2.6) - br, cy - r(1.4) - br, cx + r(2.6) + br, cy - r(1.4) + br);
                Ellipse(hdc, cx + r(5.0) - br, cy + r(0.6) - br, cx + r(5.0) + br, cy + r(0.6) + br);
            }
            DeviceKind::Other => {
                let (bw, bh) = (r(6.0), r(9.0));
                RoundRect(hdc, cx - bw, cy - bh, cx + bw, cy + bh, r(3.0), r(3.0));
                MoveToEx(hdc, cx, cy - r(4.0), std::ptr::null_mut());
                LineTo(hdc, cx - r(2.0), cy + r(0.5));
                LineTo(hdc, cx + r(2.0), cy + r(0.5));
                LineTo(hdc, cx, cy + r(4.0));
            }
        }
        if charging {
            SelectObject(hdc, old_pen);
            let bolt_pen = CreatePen(PS_SOLID, 2, COLOR_ACCENT);
            let old2 = SelectObject(hdc, bolt_pen);
            let bx = cx + r(6.0);
            let by = cy - r(6.0);
            MoveToEx(hdc, bx + r(1.5), by - r(3.0), std::ptr::null_mut());
            LineTo(hdc, bx - r(1.5), by + r(0.5));
            LineTo(hdc, bx + r(1.2), by + r(0.5));
            LineTo(hdc, bx - r(1.2), by + r(3.5));
            SelectObject(hdc, old2);
            DeleteObject(bolt_pen);
            SelectObject(hdc, old_pen); // restore icon pen slot? (already restored; harmless)
        }
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        DeleteObject(pen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(cap: u8) -> TaskbarItem {
        TaskbarItem { kind: DeviceKind::Mouse, capacity: cap, charging: false }
    }

    #[test]
    fn fit_items_respects_max_width_and_reports_overflow() {
        let items = vec![item(10), item(20), item(30), item(40), item(50)];
        let measure = |text: &str| -> i32 { (text.chars().count() as i32) * 8 };
        // 5 items × (18 + 5 + 24) + 4 × 13 + 2 × 13 = 235 + 52 + 26 = 313 — fits.
        let (n, plus, w) = fit_items(&items, 400, 13, 18, 5, 13, &measure);
        assert_eq!((n, plus, w), (5, 0, 313));
        // Narrow panel: only what fits; the rest becomes "+N".
        let (n, plus, w) = fit_items(&items, 200, 13, 18, 5, 13, &measure);
        assert!(n >= 1 && n < 5);
        assert_eq!(plus, 5 - n);
        assert!(w <= 200, "width {w} > 200");
        // Even one item fits when max_width is tiny.
        let (n, plus, _) = fit_items(&items[..1], 10, 13, 18, 5, 13, &measure);
        assert_eq!((n, plus), (1, 0));
        // No items at all.
        assert_eq!(fit_items(&[], 200, 13, 18, 5, 13, &measure), (0, 0, 26));
    }
}
