#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod i18n;
mod model;
mod notify;
mod poller;
mod store;
mod theme;
mod tray;
mod widgets;
mod win;

use eframe::egui;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--probe") {
        let hid = win::hid::enumerate();
        println!("HID-устройств в системе: {}", hid.len());
        for d in &hid {
            println!(
                "  {:04x}:{:04x} «{}» (serial «{}»), коллекций: {} [{}]",
                d.vendor_id,
                d.product_id,
                d.product,
                d.serial,
                d.channels.len(),
                d.channels
                    .iter()
                    .map(|c| format!("{:04x}:{:04x}(in {}, out {}, feat {})", c.usage_page, c.usage, c.input_len, c.output_len, c.feature_len))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let entries = poller::probe_once();
        println!("Найдено устройств с батареей: {}", entries.len());
        print!("{}", poller::probe_report(&entries));
        return Ok(());
    }

    if args.iter().any(|a| a == "--probe-headset") {
        probe_headset();
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|a| a == "--dump-icons") {
        let dir = args.get(pos + 1).cloned().unwrap_or_else(|| ".".into());
        dump_icons(&dir);
        return Ok(());
    }

    // Only one copy of the app may run: a second launch (shortcut clicked twice, old copy still in
    // the tray, etc.) would otherwise add a second tray icon and poll every device twice.
    if !ensure_single_instance() {
        return Ok(());
    }

    // Window/taskbar icon = the same bolt tile as the embedded exe icon and the header logo.
    let icon = egui::IconData { rgba: theme::app_icon_rgba(model::Accent::Aurora, 64), width: 64, height: 64 };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Battery Hub")
            .with_inner_size([1300.0, 742.0])
            .with_min_inner_size([720.0, 580.0])
            // Custom title bar drawn in the app's Aurora Glass style (see `app::title_bar`).
            .with_decorations(false)
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "Battery Hub",
        options,
        Box::new(|cc| Ok(Box::new(app::BatteryHubApp::new(cc)))),
    )
}

/// Returns `true` when this is the first instance. If another copy already runs, its window is
/// brought to the front and `false` is returned, so the caller exits quietly.
fn ensure_single_instance() -> bool {
    use win::ffi::*;
    unsafe {
        let name = wide("Local\\BatteryHubRS_single_instance");
        let mutex = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if mutex.is_null() {
            return true; // could not create the mutex: never block startup because of this
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title = wide("Battery Hub");
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, 9); // SW_RESTORE
                SetForegroundWindow(hwnd);
            }
            return false;
        }
        // The handle stays open for the whole process lifetime (no CloseHandle on purpose).
        true
    }
}

/// Diagnostic (`--probe-headset`): try every feature report id on vendor collections and listen
/// passively to their input reports for a few seconds (read-only, nothing is written).
fn probe_headset() {
    use std::time::{Duration, Instant};
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
    for dev in win::hid::enumerate() {
        if dev.vendor_id != 0x4c4a {
            continue;
        }
        println!("== {:04x}:{:04x} «{}»", dev.vendor_id, dev.product_id, dev.product);
        for ch in &dev.channels {
            println!("  -- {:04x}:{:04x} (in {}, out {}, feat {})", ch.usage_page, ch.usage, ch.input_len, ch.output_len, ch.feature_len);
            let Ok(h) = win::hid::HidHandle::open(ch) else {
                println!("     open failed");
                continue;
            };
            if ch.feature_len > 0 {
                let mut found = 0;
                for rid in 0..=255u16 {
                    if let Ok(f) = h.get_feature(rid as u8, ch.feature_len as usize) {
                        if f.iter().skip(1).any(|&b| b != 0) {
                            println!("     feature {rid:02x}: {}", hex(&f[..f.len().min(64)]));
                            found += 1;
                            if found >= 8 {
                                break;
                            }
                        }
                    }
                }
                if found == 0 {
                    println!("     feature reports 0..255: нет непустых ответов");
                }
            }
            if ch.input_len > 0 && ch.usage_page >= 0xff00 {
                h.drain();
                let deadline = Instant::now() + Duration::from_millis(4000);
                let mut n = 0;
                while Instant::now() < deadline && n < 24 {
                    if let Some(f) = h.read_timeout(150) {
                        if f.iter().skip(1).any(|&b| b != 0) {
                            println!("     <- {} {}", f.len(), hex(&f[..f.len().min(64)]));
                            n += 1;
                        }
                    }
                }
            }
        }
    }
}

/// Diagnostic: write the tray icon bitmaps (scaled 4x) as PNG files for visual inspection.
fn dump_icons(dir: &str) {
    use model::{DeviceKind, Reading, TrackedDevice};
    let mk = |name: &str, cap: Option<u8>, charging: bool, connected: bool| {
        let mut d = TrackedDevice {
            id: name.into(),
            name: name.into(),
            custom_name: None,
            kind: DeviceKind::Mouse,
            manufacturer: String::new(),
            driver: String::new(),
            connection: String::new(),
            vid: None,
            pid: None,
            serial: None,
            hidden: false,
            order: 0,
            last: cap.map(|c| Reading::new(c, Some(charging))),
            last_at: None,
            last_error: None,
            profile: None,
            connected,
            history: Vec::new(),
            low_threshold: None,
        };
        if cap.is_none() {
            d.connected = connected;
        }
        d
    };
    let mut ring = model::Settings::default();
    ring.tray_icon_shape = model::TrayIconShape::Ring;
    let mut mono = ring.clone();
    mono.tray_color = model::TrayColor::Mono;
    let samples: Vec<(&str, Vec<u8>)> = vec![
        ("list-65", tray::render_icon_rgba(&[mk("a", Some(65), false, true)])),
        ("list-18", tray::render_icon_rgba(&[mk("a", Some(18), false, true)])),
        ("list-charging", tray::render_icon_rgba(&[mk("a", Some(93), true, true)])),
        ("dev-100", tray::render_device_icon_rgba(&mk("a", Some(100), false, true))),
        ("dev-65", tray::render_device_icon_rgba(&mk("a", Some(65), false, true))),
        ("dev-42-charging", tray::render_device_icon_rgba(&mk("a", Some(42), true, true))),
        ("dev-18-offline", tray::render_device_icon_rgba(&mk("a", Some(18), false, false))),
        ("dev-none", tray::render_device_icon_rgba(&mk("a", None, false, false))),
        ("ring-list-65", tray::render_icon_rgba_with(&[mk("a", Some(65), false, true)], &ring)),
        ("ring-list-charging", tray::render_icon_rgba_with(&[mk("a", Some(93), true, true)], &ring)),
        ("ring-dev-42-charging", tray::render_device_icon_rgba_with(&mk("a", Some(42), true, true), &ring)),
        ("ring-dev-18-offline", tray::render_device_icon_rgba_with(&mk("a", Some(18), false, false), &ring)),
        ("ring-mono-65", tray::render_icon_rgba_with(&[mk("a", Some(65), false, true)], &mono)),
        ("ring-mono-charging", tray::render_icon_rgba_with(&[mk("a", Some(93), true, true)], &mono)),
        ("app-icon-aurora", theme::app_icon_rgba(model::Accent::Aurora, 32)),
        ("app-icon-emerald", theme::app_icon_rgba(model::Accent::Emerald, 32)),
    ];
    for (name, rgba) in samples {
        let scale = 4usize;
        let w = 32 * scale;
        let mut data = vec![0u8; w * w * 4];
        // dark tile background like a taskbar
        for px in data.chunks_exact_mut(4) {
            px.copy_from_slice(&[24, 28, 48, 255]);
        }
        for y in 0..32 {
            for x in 0..32 {
                let i = (y * 32 + x) * 4;
                let a = rgba[i + 3] as u32;
                let (r, g, b) = (rgba[i] as u32, rgba[i + 1] as u32, rgba[i + 2] as u32);
                for dy in 0..scale {
                    for dx in 0..scale {
                        let j = ((y * scale + dy) * w + x * scale + dx) * 4;
                        data[j] = ((r * a + data[j] as u32 * (255 - a)) / 255) as u8;
                        data[j + 1] = ((g * a + data[j + 1] as u32 * (255 - a)) / 255) as u8;
                        data[j + 2] = ((b * a + data[j + 2] as u32 * (255 - a)) / 255) as u8;
                    }
                }
            }
        }
        let path = std::path::Path::new(dir).join(format!("{name}.png"));
        if let Ok(file) = std::fs::File::create(&path) {
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, w as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            if let Ok(mut writer) = enc.write_header() {
                let _ = writer.write_image_data(&data);
            }
        }
    }
    println!("Иконки записаны в {}", dir);
}
