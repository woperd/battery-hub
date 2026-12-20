//! Taskbar charge panel: a small glass-styled, borderless, always-on-top window docked to the
//! taskbar just left of the system tray. It shows each device's kind icon and percentage right next
//! to the clock (crisp per-pixel alpha glass via GDI+ into a layered window; no UI loop, redrawn
//! only when readings/taskbar geometry change). Clicking the panel opens the main Battery Hub window.

use crate::model::{DeviceKind, TaskbarStyle, TaskbarTint};
use std::cell::OnceCell;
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
#[derive(Clone, Copy, Default)]
struct PointF {
    x: f32,
    y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RectF {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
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

#[repr(C)]
struct BlendFunction {
    blend_op: u8,
    blend_flags: u8,
    source_constant_alpha: u8,
    alpha_format: u8,
}

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct StartupInput {
    version: u32,
    debug_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[repr(C)]
struct TrackMouseEventData {
    cb_size: u32,
    flags: u32,
    hwnd_track: Hwnd,
    hover_time: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn LoadLibraryW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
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
    fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> Hwnd;
    fn FindWindowExW(parent: Hwnd, after: Hwnd, class_name: *const u16, window_name: *const u16) -> Hwnd;
    fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, u32)>) -> usize;
    fn BeginPaint(hwnd: Hwnd, ps: *mut PaintStruct) -> Handle;
    fn EndPaint(hwnd: Hwnd, ps: *const PaintStruct) -> i32;
    fn GetDC(hwnd: Hwnd) -> Handle;
    fn ReleaseDC(hwnd: Hwnd, hdc: Handle) -> i32;
    fn TrackMouseEvent(data: *mut TrackMouseEventData) -> i32;
    fn UpdateLayeredWindow(
        hwnd: Hwnd,
        hdc_dst: Handle,
        dst: *const Point,
        size: *const Size,
        hdc_src: Handle,
        src: *const Point,
        key: u32,
        blend: *const BlendFunction,
        flags: u32,
    ) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: Handle) -> Handle;
    fn DeleteDC(hdc: Handle) -> i32;
    fn SelectObject(hdc: Handle, obj: Handle) -> Handle;
    fn DeleteObject(obj: Handle) -> i32;
    fn CreateDIBSection(
        hdc: Handle,
        bmi: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: Handle,
        offset: u32,
    ) -> Handle;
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
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_UPDATE: u32 = 0x8001;
const TME_LEAVE: u32 = 0x0002;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;

const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;
const MA_NOACTIVATE: isize = 3;

const ULW_ALPHA: u32 = 2;
const AC_SRC_OVER: u8 = 0;
const AC_SRC_ALPHA: u8 = 1;

// Premultiplied ARGB canvas (UpdateLayeredWindow with AC_SRC_ALPHA needs premultiplied pixels).
const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;

const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

fn mixf(a: f32, b: f32, t: f32) -> f32 {
    (a + (b - a) * t).clamp(0.0, 255.0)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------------------------
// GDI+ flat API loaded dynamically (no import library needed for gdiplus.dll).
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct GdiPlus {
    create_bitmap_from_scan0: unsafe extern "system" fn(i32, i32, i32, i32, *mut u8, *mut *mut c_void) -> i32,
    get_image_graphics_context: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    create_from_hdc: unsafe extern "system" fn(Handle, *mut *mut c_void) -> i32,
    dispose_image: unsafe extern "system" fn(*mut c_void) -> i32,
    delete_graphics: unsafe extern "system" fn(*mut c_void) -> i32,
    graphics_clear: unsafe extern "system" fn(*mut c_void, u32) -> i32,
    set_smoothing_mode: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    set_pixel_offset_mode: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    set_text_rendering_hint: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    set_compositing_quality: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    create_solid_fill: unsafe extern "system" fn(u32, *mut *mut c_void) -> i32,
    create_line_gradient:
        unsafe extern "system" fn(*const RectF, u32, u32, i32, i32, *mut *mut c_void) -> i32,
    delete_brush: unsafe extern "system" fn(*mut c_void) -> i32,
    create_pen1: unsafe extern "system" fn(u32, f32, i32, *mut *mut c_void) -> i32,
    delete_pen: unsafe extern "system" fn(*mut c_void) -> i32,
    set_pen_start_cap: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    set_pen_end_cap: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    set_pen_line_join: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    create_path: unsafe extern "system" fn(i32, *mut *mut c_void) -> i32,
    delete_path: unsafe extern "system" fn(*mut c_void) -> i32,
    add_path_arc: unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32, f32, f32) -> i32,
    add_path_line: unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32) -> i32,
    add_path_line2: unsafe extern "system" fn(*mut c_void, *const PointF, i32) -> i32,
    add_path_ellipse: unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32) -> i32,
    close_path_figure: unsafe extern "system" fn(*mut c_void) -> i32,
    fill_path: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
    draw_path: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
    create_font_family_from_name: unsafe extern "system" fn(*const u16, *mut c_void, *mut *mut c_void) -> i32,
    delete_font_family: unsafe extern "system" fn(*mut c_void) -> i32,
    create_font: unsafe extern "system" fn(*mut c_void, f32, i32, i32, *mut *mut c_void) -> i32,
    delete_font: unsafe extern "system" fn(*mut c_void) -> i32,
    create_string_format: unsafe extern "system" fn(i32, u16, *mut *mut c_void) -> i32,
    delete_string_format: unsafe extern "system" fn(*mut c_void) -> i32,
    set_string_format_align: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    set_string_format_line_align: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    draw_string:
        unsafe extern "system" fn(*mut c_void, *const u16, i32, *mut c_void, *const RectF, *mut c_void, *mut c_void) -> i32,
    measure_string: unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        i32,
        *mut c_void,
        *const RectF,
        *mut c_void,
        *mut RectF,
        *mut i32,
        *mut i32,
    ) -> i32,
}

macro_rules! gp_api {
    ($lib:expr, $($field:ident => $name:literal : $ty:ty),* $(,)?) => {
        GdiPlus {
            $($field: {
                let p = GetProcAddress($lib, concat!($name, "\0").as_ptr());
                if p.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut c_void, $ty>(p)
            }),*
        }
    };
}

fn load_gdiplus(lib: Handle) -> Option<GdiPlus> {
    unsafe {
        Some(gp_api!(
            lib,
            create_bitmap_from_scan0 => "GdipCreateBitmapFromScan0": unsafe extern "system" fn(i32, i32, i32, i32, *mut u8, *mut *mut c_void) -> i32,
            get_image_graphics_context => "GdipGetImageGraphicsContext": unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
            create_from_hdc => "GdipCreateFromHDC": unsafe extern "system" fn(Handle, *mut *mut c_void) -> i32,
            dispose_image => "GdipDisposeImage": unsafe extern "system" fn(*mut c_void) -> i32,
            delete_graphics => "GdipDeleteGraphics": unsafe extern "system" fn(*mut c_void) -> i32,
            graphics_clear => "GdipGraphicsClear": unsafe extern "system" fn(*mut c_void, u32) -> i32,
            set_smoothing_mode => "GdipSetSmoothingMode": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            set_pixel_offset_mode => "GdipSetPixelOffsetMode": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            set_text_rendering_hint => "GdipSetTextRenderingHint": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            set_compositing_quality => "GdipSetCompositingQuality": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            create_solid_fill => "GdipCreateSolidFill": unsafe extern "system" fn(u32, *mut *mut c_void) -> i32,
            create_line_gradient => "GdipCreateLineBrushFromRect": unsafe extern "system" fn(*const RectF, u32, u32, i32, i32, *mut *mut c_void) -> i32,
            delete_brush => "GdipDeleteBrush": unsafe extern "system" fn(*mut c_void) -> i32,
            create_pen1 => "GdipCreatePen1": unsafe extern "system" fn(u32, f32, i32, *mut *mut c_void) -> i32,
            delete_pen => "GdipDeletePen": unsafe extern "system" fn(*mut c_void) -> i32,
            set_pen_start_cap => "GdipSetPenStartCap": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            set_pen_end_cap => "GdipSetPenEndCap": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            set_pen_line_join => "GdipSetPenLineJoin": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            create_path => "GdipCreatePath": unsafe extern "system" fn(i32, *mut *mut c_void) -> i32,
            delete_path => "GdipDeletePath": unsafe extern "system" fn(*mut c_void) -> i32,
            add_path_arc => "GdipAddPathArc": unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32, f32, f32) -> i32,
            add_path_line => "GdipAddPathLine": unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32) -> i32,
            add_path_line2 => "GdipAddPathLine2": unsafe extern "system" fn(*mut c_void, *const PointF, i32) -> i32,
            add_path_ellipse => "GdipAddPathEllipse": unsafe extern "system" fn(*mut c_void, f32, f32, f32, f32) -> i32,
            close_path_figure => "GdipClosePathFigure": unsafe extern "system" fn(*mut c_void) -> i32,
            fill_path => "GdipFillPath": unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
            draw_path => "GdipDrawPath": unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
            create_font_family_from_name => "GdipCreateFontFamilyFromName": unsafe extern "system" fn(*const u16, *mut c_void, *mut *mut c_void) -> i32,
            delete_font_family => "GdipDeleteFontFamily": unsafe extern "system" fn(*mut c_void) -> i32,
            create_font => "GdipCreateFont": unsafe extern "system" fn(*mut c_void, f32, i32, i32, *mut *mut c_void) -> i32,
            delete_font => "GdipDeleteFont": unsafe extern "system" fn(*mut c_void) -> i32,
            create_string_format => "GdipCreateStringFormat": unsafe extern "system" fn(i32, u16, *mut *mut c_void) -> i32,
            delete_string_format => "GdipDeleteStringFormat": unsafe extern "system" fn(*mut c_void) -> i32,
            set_string_format_align => "GdipSetStringFormatAlign": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            set_string_format_line_align => "GdipSetStringFormatLineAlign": unsafe extern "system" fn(*mut c_void, i32) -> i32,
            draw_string => "GdipDrawString": unsafe extern "system" fn(*mut c_void, *const u16, i32, *mut c_void, *const RectF, *mut c_void, *mut c_void) -> i32,
            measure_string => "GdipMeasureString": unsafe extern "system" fn(*mut c_void, *const u16, i32, *mut c_void, *const RectF, *mut c_void, *mut RectF, *mut i32, *mut i32) -> i32,
        ))
    }
}

impl GdiPlus {
    unsafe fn solid(&self, color: u32) -> Handle {
        unsafe {
            let mut b = std::ptr::null_mut();
            (self.create_solid_fill)(color, &mut b);
            b
        }
    }

    /// Vertical two-colour gradient brush filling the given rect (clamped at the edges).
    unsafe fn gradient(&self, rect: RectF, top: u32, bottom: u32) -> Handle {
        unsafe {
            let mut b = std::ptr::null_mut();
            // LinearGradientModeVertical = 1, WrapModeClamp = 4.
            (self.create_line_gradient)(&rect, top, bottom, 1, 4, &mut b);
            b
        }
    }

    unsafe fn pen(&self, color: u32, width: f32) -> Handle {
        unsafe {
            let mut p = std::ptr::null_mut();
            (self.create_pen1)(color, width, 2, &mut p); // UnitPixel
            (self.set_pen_start_cap)(p, 2); // LineCapRound
            (self.set_pen_end_cap)(p, 2);
            (self.set_pen_line_join)(p, 2); // LineJoinRound
            p
        }
    }

    unsafe fn path(&self) -> Handle {
        unsafe {
            let mut p = std::ptr::null_mut();
            (self.create_path)(0, &mut p); // FillModeAlternate
            p
        }
    }
}

struct TextCtx {
    family: Handle,
    font: Handle,
    format: Handle,
}

unsafe fn create_text_ctx(gp: &GdiPlus, scale: f32) -> Option<TextCtx> {
    unsafe {
        let mut family = std::ptr::null_mut();
        let mut style = 0i32;
        let mut make = |name: &str, name_style: i32| -> bool {
            let w = wide(name);
            let mut f = std::ptr::null_mut();
            if (gp.create_font_family_from_name)(w.as_ptr(), std::ptr::null_mut(), &mut f) == 0 && !f.is_null() {
                family = f;
                style = name_style;
                true
            } else {
                false
            }
        };
        if !make("Segoe UI Semibold", 0) && !make("Segoe UI", 1) && !make("Arial", 1) {
            return None;
        }
        let mut font = std::ptr::null_mut();
        if (gp.create_font)(family, 13.4 * scale, style, 2, &mut font) != 0 || font.is_null() {
            (gp.delete_font_family)(family);
            return None;
        }
        let mut format = std::ptr::null_mut();
        (gp.create_string_format)(0, 0, &mut format);
        (gp.set_string_format_align)(format, 0); // Near
        (gp.set_string_format_line_align)(format, 0); // Near
        Some(TextCtx { family, font, format })
    }
}

unsafe fn free_text_ctx(gp: &GdiPlus, t: TextCtx) {
    unsafe {
        (gp.delete_string_format)(t.format);
        (gp.delete_font)(t.font);
        (gp.delete_font_family)(t.family);
    }
}

/// Layout rect of a single-line text (x/y offsets, width, height) for the current font.
unsafe fn measure_text(gp: &GdiPlus, g: Handle, t: &TextCtx, text: &str) -> RectF {
    unsafe {
        let w: Vec<u16> = text.encode_utf16().collect();
        let layout = RectF { x: 0.0, y: 0.0, width: 1000.0, height: 1000.0 };
        let mut bb = RectF::default();
        let mut fitted = 0i32;
        let mut lines = 0i32;
        (gp.measure_string)(g, w.as_ptr(), w.len() as i32, t.font, &layout, t.format, &mut bb, &mut fitted, &mut lines);
        bb
    }
}

unsafe fn draw_text(gp: &GdiPlus, g: Handle, t: &TextCtx, brush: Handle, text: &str, bb: &RectF, left: f32, center_y: f32) {
    unsafe {
        let w: Vec<u16> = text.encode_utf16().collect();
        let layout = RectF {
            x: left - bb.x,
            y: center_y - bb.y - bb.height / 2.0,
            width: 1000.0,
            height: 1000.0,
        };
        (gp.draw_string)(g, w.as_ptr(), w.len() as i32, t.font, &layout, t.format, brush);
    }
}

/// Rounded rectangle path. `r` is the corner radius.
unsafe fn rounded_rect(gp: &GdiPlus, x: f32, y: f32, w: f32, h: f32, r: f32) -> Handle {
    unsafe {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        let path = gp.path();
        if r <= 0.01 {
            // Degenerate radius: plain rectangle polygon.
            let pts = [
                PointF { x, y },
                PointF { x: x + w, y },
                PointF { x: x + w, y: y + h },
                PointF { x, y: y + h },
            ];
            (gp.add_path_line2)(path, pts.as_ptr(), 4);
            (gp.close_path_figure)(path);
            return path;
        }
        let d = r * 2.0;
        (gp.add_path_arc)(path, x, y, d, d, 180.0, 90.0);
        (gp.add_path_arc)(path, x + w - d, y, d, d, 270.0, 90.0);
        (gp.add_path_arc)(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        (gp.add_path_arc)(path, x, y + h - d, d, d, 90.0, 90.0);
        (gp.close_path_figure)(path);
        path
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TaskbarItem {
    pub kind: DeviceKind,
    pub capacity: u8,
    pub charging: bool,
}

/// User-configurable appearance of the taskbar charge panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TaskbarOptions {
    /// Capsule style: Dynamic Island (black), Liquid Glass or transparent-at-rest Blend.
    pub style: TaskbarStyle,
    /// Capsule colour: black/graphite or tinted with the active accent.
    pub tint: TaskbarTint,
    /// Green activity LED inside the Dynamic Island capsule.
    pub led: bool,
}

impl Default for TaskbarOptions {
    fn default() -> Self {
        Self { style: TaskbarStyle::DynamicIsland, tint: TaskbarTint::Black, led: true }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Snapshot {
    enabled: bool,
    items: Vec<TaskbarItem>,
    accent: [u8; 3],
    options: TaskbarOptions,
}

#[derive(Clone, Default)]
struct Display {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    panel_w: i32,
    panel_h: i32,
    scale: f32,
    items: Vec<TaskbarItem>,
    plus: usize,
    accent: [u8; 3],
    options: TaskbarOptions,
    hovered: bool,
}

struct Shared {
    snapshot: Mutex<Snapshot>,
    display: Mutex<Display>,
    version: AtomicU64,
    hwnd: AtomicIsize,
    clicked: AtomicBool,
    hovered: AtomicBool,
    tracking_mouse: AtomicBool,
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
            hovered: AtomicBool::new(false),
            tracking_mouse: AtomicBool::new(false),
            started: AtomicBool::new(false),
            wake: Mutex::new(None),
        })
    })
}

thread_local! {
    static GP: OnceCell<GdiPlus> = const { OnceCell::new() };
    static GEOMETRY: std::cell::RefCell<GeometryState> = std::cell::RefCell::new(GeometryState::default());
}

#[derive(Clone, Copy, Default)]
struct GeometryState {
    visible: bool,
    rect: (i32, i32, i32, i32),
    key: Option<(u64, i32, i32, i32, i32, i32, i32)>,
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
pub fn set_data(enabled: bool, items: Vec<TaskbarItem>, accent: [u8; 3], options: TaskbarOptions) {
    let shared = shared();
    let next = Snapshot { enabled, items, accent, options };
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

/// Horizontal metrics of the panel content at the given DPI scale:
/// (side padding, icon width, icon-to-text gap, spacing between devices).
fn metrics(scale: f32, style: TaskbarStyle) -> (f32, f32, f32, f32) {
    match style {
        // Compact island: LED dot + tight groups (icon, percentage, bolt).
        TaskbarStyle::DynamicIsland => (11.0 * scale, 18.0 * scale, 5.2 * scale, 12.5 * scale),
        // A little more breathing room inside the Liquid Glass capsule.
        TaskbarStyle::LiquidGlass => (13.0 * scale, 18.0 * scale, 5.5 * scale, 14.0 * scale),
        // Native taskbar-like spacing for the transparent mode.
        TaskbarStyle::Blend => (11.0 * scale, 18.0 * scale, 5.5 * scale, 13.0 * scale),
    }
}

/// Extra width taken by the green activity LED at the left of the Dynamic Island capsule.
fn led_extra(scale: f32, options: TaskbarOptions) -> f32 {
    if options.style == TaskbarStyle::DynamicIsland && options.led {
        15.0 * scale
    } else {
        0.0
    }
}

/// Gap before and width of the green charging bolt that follows the percentage in Dynamic Island.
fn bolt_metrics(scale: f32) -> (f32, f32) {
    (3.2 * scale, 5.3 * scale)
}

/// Split the items into the ones that fit into `max_width` and the number of hidden ones.
/// `bolt_gap`/`bolt_w` reserve room after the percentage for charging devices (0 disables it).
#[allow(clippy::too_many_arguments)]
fn fit_items(
    items: &[TaskbarItem],
    max_width: i32,
    pad: i32,
    icon_w: i32,
    icon_gap: i32,
    spacing: i32,
    bolt_gap: i32,
    bolt_w: i32,
    measure: &dyn Fn(&str) -> i32,
) -> (usize, usize, i32) {
    let mut widths: Vec<i32> = items
        .iter()
        .map(|it| {
            let bolt = if it.charging && bolt_w > 0 { bolt_gap + bolt_w } else { 0 };
            icon_w + icon_gap + measure(&format!("{}%", it.capacity)) + bolt
        })
        .collect();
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
        WM_MOUSEMOVE => {
            let shared = shared();
            if !shared.tracking_mouse.swap(true, Ordering::SeqCst) {
                let mut tme = TrackMouseEventData {
                    cb_size: std::mem::size_of::<TrackMouseEventData>() as u32,
                    flags: TME_LEAVE,
                    hwnd_track: hwnd,
                    hover_time: 0,
                };
                unsafe { TrackMouseEvent(&mut tme) };
            }
            if !shared.hovered.swap(true, Ordering::SeqCst) {
                unsafe { PostMessageW(hwnd, WM_APP_UPDATE, 0, 0) };
            }
            0
        }
        WM_MOUSELEAVE => {
            let shared = shared();
            shared.tracking_mouse.store(false, Ordering::SeqCst);
            if shared.hovered.swap(false, Ordering::SeqCst) {
                unsafe { PostMessageW(hwnd, WM_APP_UPDATE, 0, 0) };
            }
            0
        }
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
            // Layered window content is pushed via UpdateLayeredWindow; just validate.
            unsafe {
                let mut ps: PaintStruct = std::mem::zeroed();
                BeginPaint(hwnd, &mut ps);
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_TIMER => {
            // Taskbar geometry can change (resolution, DPI, auto-hide): re-check periodically.
            let shared = shared();
            let h = shared.hwnd.load(Ordering::SeqCst);
            if h != 0 {
                unsafe { update_window(h as Hwnd, shared, true) };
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
        let lib_name = wide("gdiplus.dll");
        let lib = LoadLibraryW(lib_name.as_ptr());
        if lib.is_null() {
            return;
        }
        let gp = match load_gdiplus(lib) {
            Some(g) => g,
            None => return,
        };
        let mut token: usize = 0;
        let input = StartupInput {
            version: 1,
            debug_callback: std::ptr::null_mut(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        // GdiplusStartup exported with the same name.
        let startup_name = b"GdiplusStartup\0";
        let p = GetProcAddress(lib, startup_name.as_ptr());
        if p.is_null() {
            return;
        }
        let startup: unsafe extern "system" fn(*mut usize, *const StartupInput, *mut c_void) -> i32 = std::mem::transmute(p);
        if startup(&mut token, &input, std::ptr::null_mut()) != 0 {
            return;
        }
        GP.with(|c| {
            let _ = c.set(gp);
        });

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
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED,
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
        update_window(hwnd, &shared, false);
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_APP_UPDATE {
                update_window(hwnd, &shared, false);
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        shared.hwnd.store(0, Ordering::SeqCst);
    }
}

/// Compute layout/position from the taskbar and snapshot; show/hide and repaint when needed.
unsafe fn update_window(hwnd: Hwnd, shared: &Arc<Shared>, from_timer: bool) {
    unsafe {
        let snap = shared.snapshot.lock().unwrap().clone();
        let mut qstate: i32 = 0;
        let ok = SHQueryUserNotificationState(&mut qstate) >= 0;
        let suppressed = ok && (1..=4).contains(&qstate);

        let taskbar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null());
        let mut tb = Rect::default();
        let has_tb = !taskbar.is_null() && GetWindowRect(taskbar, &mut tb) != 0;
        let tb_w = tb.right - tb.left;
        let tb_h = tb.bottom - tb.top;
        let tb_ok = has_tb && tb_h >= 24 && tb_w >= tb_h && tb_w >= 200;
        let mut tray_left = tb.right - 240;
        if tb_ok {
            let scale = (tb_h as f32 / 48.0).clamp(0.8, 3.0);
            tray_left = tb.right - (240.0 * scale).round() as i32;
            let tray = FindWindowExW(taskbar, std::ptr::null_mut(), wide("TrayNotifyWnd").as_ptr(), std::ptr::null());
            if !tray.is_null() {
                let mut tr = Rect::default();
                if GetWindowRect(tray, &mut tr) != 0 && tr.right > tr.left && tr.left > tb.left {
                    tray_left = tr.left;
                }
            }
        }
        let version = shared.version.load(Ordering::SeqCst);
        let key = (version, tb.left, tb.top, tb.right, tb.bottom, tray_left, qstate);

        let was = GEOMETRY.with(|g| *g.borrow());
        if from_timer && was.key == Some(key) {
            return; // nothing changed since the last check
        }

        let mut visible = false;
        let mut display = Display::default();
        if snap.enabled && !snap.items.is_empty() && !suppressed && tb_ok {
            if let Some(mut d) = compute_layout(&snap.items, snap.accent, snap.options, tb, tray_left) {
                d.hovered = shared.hovered.load(Ordering::SeqCst);
                display = d;
                visible = true;
            }
        }

        let new_rect = (display.x, display.y, display.width, display.height);
        let rect_changed = was.rect != new_rect || was.visible != visible;
        let display_changed = {
            let old = shared.display.lock().unwrap();
            display.panel_w != old.panel_w
                || display.panel_h != old.panel_h
                || display.items != old.items
                || display.plus != old.plus
                || display.accent != old.accent
                || display.options != old.options
                || display.hovered != old.hovered
                || (display.scale - old.scale).abs() > f32::EPSILON
        };

        if visible {
            let need_redraw = rect_changed || display_changed || !was.visible;
            if need_redraw {
                let drew = GP.with(|c| match c.get() {
                    Some(gp) => paint_layered(hwnd, gp, &display),
                    None => false,
                });
                if !drew {
                    visible = false;
                }
            }
            if visible && !was.visible {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        } else if was.visible {
            ShowWindow(hwnd, SW_HIDE);
        }

        if visible {
            *shared.display.lock().unwrap() = display;
        }
        GEOMETRY.with(|g| {
            *g.borrow_mut() = GeometryState {
                visible,
                rect: if visible { new_rect } else { (0, 0, 0, 0) },
                key: Some(key),
            };
        });
    }
}

/// Returns a display + position if the panel should be visible.
unsafe fn compute_layout(items: &[TaskbarItem], accent: [u8; 3], options: TaskbarOptions, tb: Rect, tray_left: i32) -> Option<Display> {
    unsafe {
        let tb_h = tb.bottom - tb.top;
        let scale = (tb_h as f32 / 48.0).clamp(0.8, 3.0);
        // Panel sits in the taskbar row at the same visual height as its icons (capsule or
        // transparent icons depending on the chosen style).
        let panel_h = (((32.0 * scale).round() as i32).min(tb_h - (10.0 * scale).round() as i32)).max(20);
        let (pad_xf, icon_wf, icon_gapf, spacingf) = metrics(scale, options.style);
        let pad_x = pad_xf.round() as i32;
        let icon_w = icon_wf.round() as i32;
        let icon_gap = icon_gapf.round() as i32;
        let spacing = spacingf.round() as i32;
        let led_i = led_extra(scale, options).round() as i32;
        let island = options.style == TaskbarStyle::DynamicIsland;
        let (bolt_gapf, bolt_wf) = bolt_metrics(scale);
        let (bolt_gap, bolt_w) = if island {
            (bolt_gapf.round() as i32, bolt_wf.round() as i32)
        } else {
            (0, 0)
        };
        let max_w = ((430.0 * scale).round() as i32).min(tray_left - tb.left - 16);
        if max_w < 40 {
            return None;
        }

        // Temporary GDI+ graphics for text measurement.
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let mut g = std::ptr::null_mut();
        GP.with(|c| {
            if let Some(gp) = c.get() {
                (gp.create_from_hdc)(screen, &mut g);
            }
        });
        if g.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen);
            return None;
        }
        let (n, plus, panel_w) = GP.with(|c| {
            let gp = c.get()?;
            let ctx = create_text_ctx(gp, scale)?;
            let measure = |text: &str| -> i32 { measure_text(gp, g, &ctx, text).width.ceil() as i32 };
            let fit_max = (max_w - led_i).max(20);
            let res = fit_items(items, fit_max, pad_x, icon_w, icon_gap, spacing, bolt_gap, bolt_w, &measure);
            free_text_ctx(gp, ctx);
            Some(res)
        })?;
        GP.with(|c| {
            if let Some(gp) = c.get() {
                (gp.delete_graphics)(g);
            }
        });
        ReleaseDC(std::ptr::null_mut(), screen);
        if n == 0 {
            return None;
        }

        let panel_w = (panel_w + led_i).max(40);
        let width = panel_w;
        let height = panel_h;
        let mut x = tray_left - (4.0 * scale).round() as i32 - width;
        if x < tb.left + 4 {
            x = tb.left + 4;
        }
        let y = tb.top + (tb_h - height) / 2;
        Some(Display {
            x,
            y,
            width,
            height,
            panel_w,
            panel_h,
            scale,
            items: items[..n].to_vec(),
            plus,
            accent,
            options,
            hovered: false,
        })
    }
}

/// Render the glass pill into a 32-bit premultiplied ARGB DIB and push it to the layered window.
unsafe fn paint_layered(hwnd: Hwnd, gp: &GdiPlus, d: &Display) -> bool {
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return false;
        }
        let mem = CreateCompatibleDC(screen);
        if mem.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen);
            return false;
        }
        let bmi = BitmapInfo {
            header: BitmapInfoHeader {
                bi_size: 40,
                bi_width: d.width,
                bi_height: -d.height, // top-down DIB
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: 0, // BI_RGB
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            colors: [0],
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(screen, &bmi, 0, &mut bits, std::ptr::null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            return false;
        }
        let old = SelectObject(mem, dib);
        let mut bitmap = std::ptr::null_mut();
        let status = (gp.create_bitmap_from_scan0)(d.width, d.height, d.width * 4, PIXEL_FORMAT_PARGB, bits as *mut u8, &mut bitmap);
        if status != 0 || bitmap.is_null() {
            SelectObject(mem, old);
            DeleteObject(dib);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            return false;
        }
        let mut g = std::ptr::null_mut();
        (gp.get_image_graphics_context)(bitmap, &mut g);
        if g.is_null() {
            (gp.dispose_image)(bitmap);
            SelectObject(mem, old);
            DeleteObject(dib);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            return false;
        }
        (gp.set_smoothing_mode)(g, 4); // SmoothingModeAntiAlias
        (gp.set_pixel_offset_mode)(g, 2); // PixelOffsetModeHighQuality
        (gp.set_compositing_quality)(g, 2); // CompositingQualityHighQuality
        (gp.set_text_rendering_hint)(g, 4); // TextRenderingHintAntiAlias
        // Alpha 2 instead of 0: invisible on the taskbar, but keeps the whole panel hit-testable
        // (layered windows pass mouse input through fully transparent pixels).
        (gp.graphics_clear)(g, argb(2, 0, 0, 0));
        draw_content(gp, g, d);
        (gp.delete_graphics)(g);
        (gp.dispose_image)(bitmap);

        let dst = Point { x: d.x, y: d.y };
        let size = Size { cx: d.width, cy: d.height };
        let src = Point { x: 0, y: 0 };
        let blend = BlendFunction {
            blend_op: AC_SRC_OVER,
            blend_flags: 0,
            source_constant_alpha: 255,
            alpha_format: AC_SRC_ALPHA,
        };
        let ok = UpdateLayeredWindow(hwnd, screen, &dst, &size, mem, &src, 0, &blend, ULW_ALPHA) != 0;
        SelectObject(mem, old);
        DeleteObject(dib);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        ok
    }
}

unsafe fn draw_content(gp: &GdiPlus, g: Handle, d: &Display) {
    unsafe {
        let pw = d.width as f32;
        let ph = d.height as f32;
        let [ar, ag, ab] = d.accent;
        let (ar, ag, ab) = (ar as f32, ag as f32, ab as f32);
        let scale = d.scale;
        let opts = d.options;
        let hover = d.hovered;
        let island = opts.style == TaskbarStyle::DynamicIsland;
        let glass = opts.style == TaskbarStyle::LiquidGlass;
        let accented = opts.tint == TaskbarTint::Accent;

        if island {
            // Dynamic Island: opaque black (or accent-tinted) capsule floating on the taskbar with
            // a hairline rim, subtle top gloss and soft shadow; on hover it lifts with a soft halo.
            let mx = 1.0 * scale;
            let my = 2.0 * scale;
            let (cx, cy0, cw, ch) = (mx, my, pw - mx * 2.0, ph - my * 2.0);
            let r = ch * 0.5;

            for (grow, alpha) in [(1.4f32, 14u8), (0.7, 24)] {
                let e = grow * scale;
                let p = rounded_rect(gp, cx - e, cy0 - e + 0.45 * scale, cw + e * 2.0, ch + e * 2.0, r + e);
                let b = gp.solid(argb(if hover { alpha + 6 } else { alpha }, 0, 0, 0));
                (gp.fill_path)(g, b, p);
                (gp.delete_brush)(b);
                (gp.delete_path)(p);
            }
            if hover {
                let e = 1.15 * scale;
                let p = rounded_rect(gp, cx - e, cy0 - e + 0.35 * scale, cw + e * 2.0, ch + e * 2.0, r + e);
                let (hr, hg, hb) = if accented { (ar, ag, ab) } else { (210.0, 214.0, 232.0) };
                let b = gp.solid(argb(if accented { 48 } else { 30 }, hr as u8, hg as u8, hb as u8));
                (gp.fill_path)(g, b, p);
                (gp.delete_brush)(b);
                (gp.delete_path)(p);
            }

            let tint = if accented { if hover { 0.42 } else { 0.32 } } else { 0.0 };
            let (top_rgb, bot_rgb) = if accented {
                (
                    (mixf(40.0, ar, tint), mixf(42.0, ag, tint), mixf(58.0, ab, tint)),
                    (mixf(12.0, ar, tint * 0.8), mixf(13.0, ag, tint * 0.8), mixf(20.0, ab, tint * 0.8)),
                )
            } else if hover {
                ((36.0, 37.0, 44.0), (11.0, 11.0, 15.0))
            } else {
                ((25.0, 26.0, 32.0), (6.0, 6.0, 9.0))
            };
            let top = argb(250, top_rgb.0 as u8, top_rgb.1 as u8, top_rgb.2 as u8);
            let bot = argb(252, bot_rgb.0 as u8, bot_rgb.1 as u8, bot_rgb.2 as u8);
            let body = rounded_rect(gp, cx, cy0, cw, ch, r);
            let grad = gp.gradient(RectF { x: cx, y: cy0, width: cw, height: ch }, top, bot);
            if !grad.is_null() {
                (gp.fill_path)(g, grad, body);
                (gp.delete_brush)(grad);
            } else {
                let b = gp.solid(bot);
                (gp.fill_path)(g, b, body);
                (gp.delete_brush)(b);
            }
            (gp.delete_path)(body);

            let rim = rounded_rect(gp, cx + 0.5, cy0 + 0.5, cw - 1.0, ch - 1.0, (r - 0.5).max(1.0));
            let pen = gp.pen(argb(if hover { 88 } else { 46 }, 255, 255, 255), 1.0);
            (gp.draw_path)(g, pen, rim);
            (gp.delete_pen)(pen);
            (gp.delete_path)(rim);
            // Subtle top gloss arc (inner white sheen of the island).
            let a = 1.2 * scale;
            let arc = gp.path();
            (gp.add_path_arc)(arc, cx + a, cy0 + a, cw - a * 2.0, ch - a * 2.0, 202.0, 136.0);
            let pen = gp.pen(argb(if hover { 68 } else { 42 }, 255, 255, 255), 1.2 * scale);
            (gp.draw_path)(g, pen, arc);
            (gp.delete_pen)(pen);
            (gp.delete_path)(arc);
        } else if glass {
            // iOS 27 Liquid Glass capsule: gradient glass, bright rim, inner refraction ring and
            // soft shadow; the tint can be neutral (Black) or follow the active accent.
            let mx = 1.0 * scale;
            let my = 2.0 * scale;
            let (cx, cy0, cw, ch) = (mx, my, pw - mx * 2.0, ph - my * 2.0);
            let r = ch * 0.5;

            for (grow, alpha) in [(1.4f32, 12u8), (0.7, 20)] {
                let e = grow * scale;
                let p = rounded_rect(gp, cx - e, cy0 - e + 0.45 * scale, cw + e * 2.0, ch + e * 2.0, r + e);
                let b = gp.solid(argb(if hover { alpha + 4 } else { alpha }, 0, 0, 0));
                (gp.fill_path)(g, b, p);
                (gp.delete_brush)(b);
                (gp.delete_path)(p);
            }
            if hover {
                let e = 1.15 * scale;
                let p = rounded_rect(gp, cx - e, cy0 - e + 0.35 * scale, cw + e * 2.0, ch + e * 2.0, r + e);
                let (hr, hg, hb) = if accented { (ar, ag, ab) } else { (210.0, 214.0, 232.0) };
                let b = gp.solid(argb(if accented { 46 } else { 32 }, hr as u8, hg as u8, hb as u8));
                (gp.fill_path)(g, b, p);
                (gp.delete_brush)(b);
                (gp.delete_path)(p);
            }

            let tint = if accented { if hover { 0.40 } else { 0.30 } } else { 0.0 };
            let (top_a, bot_a) = if hover { (134u8, 148u8) } else { (110, 118) };
            let (tr, tg, tb) = if accented {
                (mixf(156.0, ar, tint), mixf(162.0, ag, tint), mixf(192.0, ab, tint))
            } else {
                (158.0, 162.0, 180.0)
            };
            let (br, bg, bb) = if accented {
                (mixf(28.0, ar, tint), mixf(30.0, ag, tint), mixf(44.0, ab, tint))
            } else {
                (24.0, 26.0, 36.0)
            };
            let top = argb(top_a, tr as u8, tg as u8, tb as u8);
            let bot = argb(bot_a, br as u8, bg as u8, bb as u8);
            let body = rounded_rect(gp, cx, cy0, cw, ch, r);
            let grad = gp.gradient(RectF { x: cx, y: cy0, width: cw, height: ch }, top, bot);
            if !grad.is_null() {
                (gp.fill_path)(g, grad, body);
                (gp.delete_brush)(grad);
            } else {
                let b = gp.solid(bot);
                (gp.fill_path)(g, b, body);
                (gp.delete_brush)(b);
            }
            if hover {
                let b = gp.solid(argb(30, 255, 255, 255));
                (gp.fill_path)(g, b, body);
                (gp.delete_brush)(b);
            }
            (gp.delete_path)(body);

            let rim = rounded_rect(gp, cx + 0.5, cy0 + 0.5, cw - 1.0, ch - 1.0, (r - 0.5).max(1.0));
            let pen = gp.pen(argb(if hover { 150 } else { 116 }, 255, 255, 255), 1.0);
            (gp.draw_path)(g, pen, rim);
            (gp.delete_pen)(pen);
            (gp.delete_path)(rim);

            let inset = 2.4 * scale;
            let inner = rounded_rect(gp, cx + inset, cy0 + inset, cw - inset * 2.0, ch - inset * 2.0, (r - inset).max(2.0));
            let pen = gp.pen(argb(if hover { 64 } else { 46 }, 255, 255, 255), 1.0);
            (gp.draw_path)(g, pen, inner);
            (gp.delete_pen)(pen);
            (gp.delete_path)(inner);

            let a = 1.2 * scale;
            let arc = gp.path();
            (gp.add_path_arc)(arc, cx + a, cy0 + a, cw - a * 2.0, ch - a * 2.0, 198.0, 144.0);
            let pen = gp.pen(argb(if hover { 232 } else { 194 }, 255, 255, 255), 1.35 * scale);
            (gp.draw_path)(g, pen, arc);
            (gp.delete_pen)(pen);
            (gp.delete_path)(arc);

            let b = 2.0 * scale;
            let arc = gp.path();
            (gp.add_path_arc)(arc, cx + b, cy0 + b, cw - b * 2.0, ch - b * 2.0, 26.0, 128.0);
            let pen = gp.pen(argb(if hover { 86 } else { 54 }, 255, 255, 255), 1.0);
            (gp.draw_path)(g, pen, arc);
            (gp.delete_pen)(pen);
            (gp.delete_path)(arc);
        } else if hover {
            // Blend (transparent at rest): icons sit directly on the taskbar; on hover a soft glass
            // pill fades in — neutral black glass or tinted with the accent.
            let r = 9.0 * scale;
            let pill = rounded_rect(gp, 0.5, 0.5, pw - 1.0, ph - 1.0, r);
            let c = if accented {
                gp.solid(argb(52, mixf(70.0, ar, 0.30) as u8, mixf(76.0, ag, 0.30) as u8, mixf(104.0, ab, 0.32) as u8))
            } else {
                gp.solid(argb(86, 24, 25, 32))
            };
            (gp.fill_path)(g, c, pill);
            (gp.delete_brush)(c);
            let pen = gp.pen(argb(if accented { 84 } else { 70 }, 255, 255, 255), 1.0);
            (gp.draw_path)(g, pen, pill);
            (gp.delete_pen)(pen);
            (gp.delete_path)(pill);
        }

        // Devices: anti-aliased vector icons + bold percentages, vertically centred in the panel.
        let (pad_x, icon_w, gap, spacing) = metrics(scale, opts.style);
        let cy = ph / 2.0;
        let led_w = led_extra(scale, opts);
        let mut x = pad_x + led_w;

        // Green activity LED at the left edge of the Dynamic Island capsule (with a soft glow).
        if island && opts.led {
            let lx = pad_x + 3.4 * scale;
            for (diam, alpha) in [(15.0f32, 34u8), (9.6, 76), (6.2, 255)] {
                let e = gp.solid(argb(alpha, 48, 209, 88));
                let p = gp.path();
                (gp.add_path_ellipse)(p, lx - diam * 0.5 * scale, cy - diam * 0.5 * scale, diam * scale, diam * scale);
                (gp.fill_path)(g, e, p);
                (gp.delete_path)(p);
                (gp.delete_brush)(e);
            }
        }

        let ctx = create_text_ctx(gp, scale);
        if let Some(t) = ctx.as_ref() {
            let text_brush = gp.solid(argb(253, 250, 251, 255));
            let charge_text_brush = gp.solid(argb(255, 141, 240, 168));
            let plus_brush = gp.solid(argb(214, 226, 232, 246));
            let icon_pen = gp.pen(argb(244, 236, 241, 252), if glass { 1.62 } else { 1.58 } * scale);
            let icon_fill = gp.solid(argb(240, 235, 240, 251));
            let corner_bolt = gp.solid(argb(
                252,
                mixf(ar, 255.0, 0.45) as u8,
                mixf(ag, 255.0, 0.45) as u8,
                mixf(ab, 255.0, 0.45) as u8,
            ));
            let green_bolt = gp.solid(argb(255, 94, 229, 138));
            let (bolt_gap, bolt_w) = bolt_metrics(scale);
            for it in &d.items {
                let label = format!("{}%", it.capacity);
                let bb = measure_text(gp, g, t, &label);
                let icx = x + icon_w / 2.0;
                // Dynamic Island draws the charging bolt after the percentage (like the reference);
                // the other styles keep a small accent bolt on the icon corner.
                let icon_charging = it.charging && !island;
                draw_icon(gp, g, icx, cy, scale, it.kind, icon_pen, icon_fill, corner_bolt, icon_charging);
                let tleft = x + icon_w + gap;
                let brush = if island && it.charging { charge_text_brush } else { text_brush };
                draw_text(gp, g, t, brush, &label, &bb, tleft, cy);
                if island && it.charging {
                    let k = 3.0 * scale;
                    let bx = tleft + bb.width + bolt_gap + 0.85 * k;
                    let bolt = gp.path();
                    let pts = [
                        PointF { x: bx + 0.35 * k, y: cy - 1.3 * k },
                        PointF { x: bx - 0.85 * k, y: cy + 0.15 * k },
                        PointF { x: bx - 0.1 * k, y: cy + 0.15 * k },
                        PointF { x: bx - 0.4 * k, y: cy + 1.3 * k },
                        PointF { x: bx + 0.9 * k, y: cy - 0.2 * k },
                        PointF { x: bx + 0.15 * k, y: cy - 0.2 * k },
                    ];
                    (gp.add_path_line2)(bolt, pts.as_ptr(), pts.len() as i32);
                    (gp.close_path_figure)(bolt);
                    (gp.fill_path)(g, green_bolt, bolt);
                    (gp.delete_path)(bolt);
                }
                x += icon_w + gap + bb.width
                    + if island && it.charging { bolt_gap + bolt_w } else { 0.0 }
                    + spacing;
            }
            if d.plus > 0 {
                let label = format!("+{}", d.plus);
                let bb = measure_text(gp, g, t, &label);
                let tx = if d.items.is_empty() { pad_x + led_w } else { x };
                draw_text(gp, g, t, plus_brush, &label, &bb, tx, cy);
            }
            (gp.delete_brush)(text_brush);
            (gp.delete_brush)(charge_text_brush);
            (gp.delete_brush)(plus_brush);
            (gp.delete_pen)(icon_pen);
            (gp.delete_brush)(icon_fill);
            (gp.delete_brush)(corner_bolt);
            (gp.delete_brush)(green_bolt);
        }
        if let Some(t) = ctx {
            free_text_ctx(gp, t);
        }
    }
}

/// Anti-aliased device-kind icons drawn with GDI+ paths (line caps/joins are round).
#[allow(clippy::too_many_arguments)]
unsafe fn draw_icon(
    gp: &GdiPlus,
    g: Handle,
    cx: f32,
    cy: f32,
    s: f32,
    kind: DeviceKind,
    pen: Handle,
    fill_brush: Handle,
    bolt_brush: Handle,
    charging: bool,
) {
    unsafe {
        match kind {
            DeviceKind::Mouse => {
                let body = rounded_rect(gp, cx - 5.2 * s, cy - 8.2 * s, 10.4 * s, 16.4 * s, 5.2 * s);
                (gp.draw_path)(g, pen, body);
                (gp.delete_path)(body);
                let line = gp.path();
                (gp.add_path_line)(line, cx, cy - 8.2 * s, cx, cy - 1.4 * s);
                (gp.draw_path)(g, pen, line);
                (gp.delete_path)(line);
            }
            DeviceKind::Keyboard => {
                let body = rounded_rect(gp, cx - 9.0 * s, cy - 5.6 * s, 18.0 * s, 11.2 * s, 2.8 * s);
                (gp.draw_path)(g, pen, body);
                (gp.delete_path)(body);
                for i in -2..=2 {
                    let kx = cx + i as f32 * 2.6 * s;
                    for ky in [cy - 2.6 * s, cy - 0.1 * s] {
                        let dots = gp.path();
                        (gp.add_path_ellipse)(dots, kx - 0.65 * s, ky - 0.65 * s, 1.3 * s, 1.3 * s);
                        (gp.fill_path)(g, fill_brush, dots);
                        (gp.delete_path)(dots);
                    }
                }
                let space = gp.path();
                (gp.add_path_line)(space, cx - 3.6 * s, cy + 3.2 * s, cx + 3.6 * s, cy + 3.2 * s);
                (gp.draw_path)(g, pen, space);
                (gp.delete_path)(space);
            }
            DeviceKind::Headset => {
                let band = gp.path();
                (gp.add_path_arc)(band, cx - 8.2 * s, cy - 6.6 * s, 16.4 * s, 15.4 * s, 180.0, 180.0);
                (gp.draw_path)(g, pen, band);
                (gp.delete_path)(band);
                for sx in [-1.0f32, 1.0] {
                    let ex = if sx < 0.0 { cx - 9.4 * s } else { cx + 5.0 * s };
                    let cup = rounded_rect(gp, ex, cy - 0.6 * s, 4.4 * s, 7.8 * s, 2.1 * s);
                    (gp.fill_path)(g, fill_brush, cup);
                    (gp.delete_path)(cup);
                }
            }
            DeviceKind::Controller => {
                let body = rounded_rect(gp, cx - 9.6 * s, cy - 5.6 * s, 19.2 * s, 11.2 * s, 5.6 * s);
                (gp.draw_path)(g, pen, body);
                (gp.delete_path)(body);
                let dpad = gp.path();
                (gp.add_path_line)(dpad, cx - 6.2 * s, cy, cx - 2.2 * s, cy);
                (gp.add_path_line)(dpad, cx - 4.2 * s, cy - 2.0 * s, cx - 4.2 * s, cy + 2.0 * s);
                (gp.draw_path)(g, pen, dpad);
                (gp.delete_path)(dpad);
                for (bx, by) in [(2.4f32, -1.6f32), (5.0f32, 1.0f32)] {
                    let dot = gp.path();
                    (gp.add_path_ellipse)(dot, cx + bx * s - 1.15 * s, cy + by * s - 1.15 * s, 2.3 * s, 2.3 * s);
                    (gp.fill_path)(g, fill_brush, dot);
                    (gp.delete_path)(dot);
                }
            }
            DeviceKind::Other => {
                let body = rounded_rect(gp, cx - 6.0 * s, cy - 7.2 * s, 12.0 * s, 14.4 * s, 3.4 * s);
                (gp.draw_path)(g, pen, body);
                (gp.delete_path)(body);
                let bolt = gp.path();
                let (bx, by, k) = (cx, cy, 3.1 * s);
                let pts = [
                    PointF { x: bx + 0.25 * k, y: by - 1.25 * k },
                    PointF { x: bx - 0.85 * k, y: by + 0.15 * k },
                    PointF { x: bx - 0.05 * k, y: by + 0.15 * k },
                    PointF { x: bx - 0.35 * k, y: by + 1.25 * k },
                    PointF { x: bx + 0.9 * k, y: by - 0.25 * k },
                    PointF { x: bx + 0.1 * k, y: by - 0.25 * k },
                ];
                (gp.add_path_line2)(bolt, pts.as_ptr(), pts.len() as i32);
                (gp.close_path_figure)(bolt);
                (gp.fill_path)(g, fill_brush, bolt);
                (gp.delete_path)(bolt);
            }
        }
        if charging {
            let bolt = gp.path();
            let (bx, by, k) = (cx + 7.2 * s, cy - 6.6 * s, 2.5 * s);
            let pts = [
                PointF { x: bx + 0.35 * k, y: by - 1.3 * k },
                PointF { x: bx - 0.85 * k, y: by + 0.15 * k },
                PointF { x: bx - 0.1 * k, y: by + 0.15 * k },
                PointF { x: bx - 0.4 * k, y: by + 1.3 * k },
                PointF { x: bx + 0.9 * k, y: by - 0.2 * k },
                PointF { x: bx + 0.15 * k, y: by - 0.2 * k },
            ];
            (gp.add_path_line2)(bolt, pts.as_ptr(), pts.len() as i32);
            (gp.close_path_figure)(bolt);
            (gp.fill_path)(g, bolt_brush, bolt);
            (gp.delete_path)(bolt);
        }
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
        let (n, plus, w) = fit_items(&items, 400, 13, 18, 5, 13, 0, 0, &measure);
        assert_eq!((n, plus, w), (5, 0, 313));
        // Narrow panel: only what fits; the rest becomes "+N".
        let (n, plus, w) = fit_items(&items, 200, 13, 18, 5, 13, 0, 0, &measure);
        assert!(n >= 1 && n < 5);
        assert_eq!(plus, 5 - n);
        assert!(w <= 200, "width {w} > 200");
        // Even one item fits when max_width is tiny.
        let (n, plus, _) = fit_items(&items[..1], 10, 13, 18, 5, 13, 0, 0, &measure);
        assert_eq!((n, plus), (1, 0));
        // No items at all.
        assert_eq!(fit_items(&[], 200, 13, 18, 5, 13, 0, 0, &measure), (0, 0, 26));
    }

    #[test]
    fn dynamic_island_reserves_room_for_led_and_charging_bolt() {
        let measure = |text: &str| -> i32 { (text.chars().count() as i32) * 8 };
        let charging = TaskbarItem { kind: DeviceKind::Controller, capacity: 42, charging: true };
        let plain = item(42);
        // Without a bolt: pad*2 (22) + icon 18 + gap 5 + "42%" 24 = 69.
        assert_eq!(fit_items(&[plain], 400, 11, 18, 5, 13, 0, 0, &measure).2, 69);
        // Dynamic Island reserves gap 3 + bolt 5 after a charging percentage:
        // 22 + 47 (first) + 13 (spacing) + 47 + 8 (bolt) = 137.
        assert_eq!(fit_items(&[plain, charging], 400, 11, 18, 5, 13, 3, 5, &measure).2, 137);
        // The green LED adds a fixed 15 px lead-in only for the Dynamic Island style when enabled.
        let island = TaskbarOptions::default();
        assert_eq!(led_extra(1.0, island), 15.0);
        assert_eq!(led_extra(1.0, TaskbarOptions { led: false, ..island }), 0.0);
        assert_eq!(led_extra(1.0, TaskbarOptions { style: TaskbarStyle::LiquidGlass, ..island }), 0.0);
        assert_eq!(led_extra(1.0, TaskbarOptions { style: TaskbarStyle::Blend, ..island }), 0.0);
        // Style defaults: black Dynamic Island with LED, accent-tinted is opt-in.
        assert_eq!(island.tint, TaskbarTint::Black);
        assert!(island.led);
    }
}
