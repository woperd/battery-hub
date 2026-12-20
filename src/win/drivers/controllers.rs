//! Game controllers whose battery SDL / Linux read over HID (the original Battery Hub's
//! controllers.js): Flydigi Vader/Apex pads and their Charging Dock 2 Pro, 8BitDo Ultimate 2/3
//! (D-input and the 0xFF7A config channel), Steam Controller 2015 and 2026, NVIDIA SHIELD,
//! Amazon Luna, SInput pads and GameSir Cyclone 2 / G7 Pro 8K.
//! None of these switches a controller's mode: either the battery is already in the reports it
//! sends, or a read-only info request asks for it.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    Reading(Reading),
    Offline,
    /// Level only in bars while charging (Flydigi dock)
    Charging,
    /// Device type code (8BitDo 0xFF7A)
    DeviceType(u16),
}

type ParseFn<'a> = &'a dyn Fn(&[u8]) -> Option<Parsed>;

/// Reads frames for up to `ms`, sending `request(turn)` every `repoke_ms` if set, until `parse`
/// accepts a frame. Ported from controllers.js `listen`.
fn listen(handle: &HidHandle, parse: ParseFn, ms: u64, request: Option<&dyn Fn(usize) -> Vec<u8>>, repoke_ms: u64) -> Result<Option<Parsed>, String> {
    if request.is_none() {
        // Frames that arrived between polls.
        let mut last: Option<Parsed> = None;
        while let Some(f) = handle.read_timeout(5) {
            if let Some(p) = parse(&f) {
                last = Some(p);
            }
        }
        if last.is_some() {
            return Ok(last);
        }
    } else {
        handle.drain();
    }

    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut next_poke = Instant::now();
    let mut turn = 0usize;
    while Instant::now() < deadline {
        if let Some(req_fn) = request {
            if Instant::now() >= next_poke {
                let req = req_fn(turn);
                turn += 1;
                handle.write(&req, 400)?;
                next_poke = Instant::now() + Duration::from_millis(repoke_ms);
            }
        }
        if let Some(f) = handle.read_timeout(100) {
            if let Some(p) = parse(&f) {
                return Ok(Some(p));
            }
        }
    }
    Ok(None)
}

fn has(dev: &HidDevice, page: u16, usage: Option<u16>) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == page && usage.map(|u| c.usage == u).unwrap_or(true))
}

fn pad_channel(dev: &HidDevice) -> Option<&HidChannel> {
    has(dev, 0x01, Some(0x05)).or_else(|| has(dev, 0x01, Some(0x04)))
}

// ---- Flydigi ----

const FLYDIGI: u16 = 0x37d7;
const FLYDIGI_PIDS: [u16; 3] = [0x2401, 0x2501, 0x2502];
const FLYDIGI_DOCK: u16 = 0x6001;

fn flydigi_requests(pid: u16) -> [Vec<u8>; 2] {
    let id = if pid == 0x2501 { 0x03 } else { 0x00 };
    vec![
        vec![id, 0x5a, 0xa5, 0x01, 0x02, 0x03],
        vec![id, 0x5a, 0xa5, 0x01, 0x02, 0x00],
    ]
    .try_into()
    .unwrap()
}

/// Reply `r[11]`: high nibble 0 battery, 1 charging, 2 full; low nibble the level (×10 on the
/// Apex 6 / 0x2502, ×20 on the others).
pub fn parse_flydigi(f: &[u8], product_id: u16) -> Option<Parsed> {
    let r: &[u8] = if f.len() > 2 && f[1] == 0x5a && f[2] == 0xa5 { &f[1..] } else { f };
    if r.len() < 12 || r[0] != 0x5a || r[1] != 0xa5 || r[2] != 0x01 {
        return None;
    }
    let status = r[11] >> 4;
    if status > 2 {
        return None;
    }
    if status == 2 {
        return Some(Parsed::Reading(Reading::new(100, Some(false))));
    }
    let step = if product_id == 0x2502 { 10 } else { 20 };
    let level = (r[11] & 0x0f) * step;
    if (1..=100).contains(&level) {
        Some(Parsed::Reading(Reading::new(level, Some(status == 1))))
    } else {
        None
    }
}

/// Flydigi Controller Charging Dock 2 Pro: it sends `5A A5 EF` frames by itself; byte 7 = 1 while
/// a controller sits on it, byte 8 = level in bars (1–5) or 6 while charging.
pub fn parse_flydigi_dock(f: &[u8]) -> Option<Parsed> {
    let r: &[u8] = if f.len() > 1 && f[0] != 0x5a && f[1] == 0x5a { &f[1..] } else { f };
    if r.len() < 9 || r[0] != 0x5a || r[1] != 0xa5 || r[2] != 0xef {
        return None;
    }
    if r[7] != 1 {
        return Some(Parsed::Offline);
    }
    if (1..=5).contains(&r[8]) {
        return Some(Parsed::Reading(Reading::new(r[8] * 20, Some(false))));
    }
    if r[8] == 6 {
        return Some(Parsed::Charging);
    }
    None
}

// ---- 8BitDo ----

const EIGHTBITDO: u16 = 0x2dc8;
const EIGHTBITDO_PIDS: [u16; 3] = [0x6012, 0x6011, 0x202f];
const EIGHTBITDO_CONFIG: u16 = 0x310b;
const ULTIMATE2_ON_DONGLE: u16 = 0x6013;

/// D-input mode: f[14] bit 7 charging, bits 0–6 percent.
pub fn parse_8bitdo(f: &[u8]) -> Option<Parsed> {
    if f.len() < 15 || ![0x01u8, 0x03, 0x04].contains(&f[0]) {
        return None;
    }
    let level = f[14] & 0x7f;
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Parsed::Reading(Reading::new(level, Some(level < 100 && (f[14] & 0x80) != 0))))
}

pub fn parse_device_type(f: &[u8]) -> Option<Parsed> {
    if f.len() < 24 || f[0] != 0x02 || f[1] != 0x04 || f[4] == 0x21 || f[5] != 0x01 {
        return None;
    }
    Some(Parsed::DeviceType(f[22] as u16 | ((f[23] as u16) << 8)))
}

pub fn parse_ultimate2(f: &[u8]) -> Option<Parsed> {
    if f.len() < 19 || f[0] != 0x02 || f[1] != 0x04 || f[4] != 0x21 || f[5] != 0x01 {
        return None;
    }
    let level = f[18] & 0x7f;
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Parsed::Reading(Reading::new(level, Some(level < 100 && (f[18] & 0x80) != 0))))
}

// ---- Steam Controller ----

/// Steam Controller (2015): status `01 00 04 …` with the percent at f[14]; `01 00 03 .. 01` means
/// the controller went away.
pub fn parse_steam2015(f: &[u8]) -> Option<Parsed> {
    if f.len() < 15 || f[0] != 0x01 || f[1] != 0x00 {
        return None;
    }
    if f[2] == 0x03 && f[4] == 0x01 {
        return Some(Parsed::Offline);
    }
    if f[2] != 0x04 || !(1..=100).contains(&f[14]) {
        return None;
    }
    Some(Parsed::Reading(Reading::new(f[14], None)))
}

/// Steam Controller (2026): input report 0x43, f[1] 1 discharging / 2 charging / 4 done, f[2] %.
pub fn parse_steam2026(f: &[u8]) -> Option<Parsed> {
    if f.len() < 3 || f[0] != 0x43 || !(1..=100).contains(&f[2]) || ![1u8, 2, 4].contains(&f[1]) {
        return None;
    }
    let charging = match f[1] {
        2 => Some(true),
        4 => Some(true),
        _ => Some(false),
    };
    Some(Parsed::Reading(Reading::new(f[2], charging)))
}

// ---- NVIDIA SHIELD ----

pub fn parse_shield(f: &[u8]) -> Option<Parsed> {
    if f.len() < 6 || f[0] != 0x03 || f[1] != 0x07 || f[5] > 5 {
        return None;
    }
    Some(Parsed::Reading(Reading::new(f[5] * 20, None)))
}

// ---- Amazon Luna ----

pub fn parse_luna(f: &[u8]) -> Option<Parsed> {
    if f.len() < 2 || f[0] != 0x04 || f[1] == 0 {
        return None;
    }
    Some(Parsed::Reading(Reading::new(((f[1] as f32 / 255.0) * 100.0).round() as u8, None)))
}

// ---- SInput ----

const SINPUT_IDS: [(u16, u16); 6] = [(0x2e8a, 0x10c6), (0x2e8a, 0x10df), (0x2e8a, 0x10dd), (0x2e8a, 0x10e0), (0x2e8a, 0x10e5), (0x38d2, 0x1014)];

/// Report 1: f[1] plug state (2 charging, 3 charged, 4 on battery), f[2] percent.
pub fn parse_sinput(f: &[u8]) -> Option<Parsed> {
    if f.len() < 3 || f[0] != 0x01 || ![2u8, 3, 4].contains(&f[1]) {
        return None;
    }
    if f[1] == 3 {
        return Some(Parsed::Reading(Reading::new(100, Some(false))));
    }
    if !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Parsed::Reading(Reading::new(f[2], Some(f[1] == 2))))
}

// ---- GameSir ----

const GAMESIR: u16 = 0x3537;
const GAMESIR_C2: [u16; 5] = [0x0575, 0x101d, 0x102a, 0x1053, 0x100b];
const GAMESIR_G7: [u16; 29] = [
    0x10b7, 0x10b9, 0x10cd, 0x10ce, 0x10c5, 0x10c6, 0x10fd, 0x10fe, 0x10c7, 0x10c8, 0x10c9, 0x10ca, 0x10cb, 0x10cc, 0x1032, 0x1033, 0x1034, 0x1035, 0x1036, 0x1037, 0x0913,
    0x0914, 0x0929, 0x092a, 0x0927, 0x0928, 0x10fb, 0x10fc, 0x10b8,
];
const GAMESIR_HEARTBEAT: [u8; 3] = [0x0f, 0xf2, 0x00];

/// GameSir Cyclone 2: byte 35 charge state, byte 36 percent (charging only when 1).
pub fn parse_gamesir_c2(f: &[u8]) -> Option<Parsed> {
    if f.len() < 37 || f[0] != 0x12 || !(1..=100).contains(&f[36]) {
        return None;
    }
    Some(Parsed::Reading(Reading::new(f[36], Some(f[35] == 1))))
}

/// GameSir G7 Pro 8K: bit 0 of byte 35 is charging.
pub fn parse_gamesir_g7(f: &[u8]) -> Option<Parsed> {
    if f.len() < 37 || f[0] != 0x12 || !(1..=100).contains(&f[36]) {
        return None;
    }
    Some(Parsed::Reading(Reading::new(f[36], Some((f[35] & 1) == 1))))
}

fn is_empty_gamesir(f: &[u8]) -> bool {
    f.len() >= 37 && f[0] == 0x12 && f[1] == 0 && f[2] == 0 && f[3] == 0 && f[4] == 0 && f[36] == 0
}

fn read_gamesir(dev: &HidDevice, parse: fn(&[u8]) -> Option<Parsed>) -> Result<Reading, String> {
    let mut channels: Vec<&HidChannel> = dev.channels.iter().filter(|c| c.usage_page == 0xfff0).collect();
    channels.sort_by_key(|c| if c.usage == 0x40 { 0u8 } else { 1u8 });
    if channels.is_empty() {
        return Err("Нет канала 0xFFF0".into());
    }
    let mut empty = false;
    let mut refused: Option<String> = None;
    for ch in &channels {
        let handle = match HidHandle::open(ch) {
            Ok(h) => h,
            Err(e) => {
                refused = Some(e);
                continue;
            }
        };
        handle.drain();
        let deadline = Instant::now() + Duration::from_millis(2000);
        let mut next_poke = Instant::now();
        while Instant::now() < deadline {
            if Instant::now() >= next_poke {
                if let Err(e) = handle.write(&GAMESIR_HEARTBEAT, 400) {
                    refused = Some(e);
                    break; // a channel Windows refuses the heartbeat on is skipped
                }
                next_poke = Instant::now() + Duration::from_millis(700);
            }
            if let Some(f) = handle.read_timeout(100) {
                if is_empty_gamesir(&f) {
                    empty = true;
                }
                if let Some(Parsed::Reading(r)) = parse(&f) {
                    return Ok(r);
                }
            }
        }
    }
    if empty {
        return Err("Контроллер выключен или спит".into());
    }
    if let Some(e) = refused {
        if channels.len() == 1 {
            return Err(e);
        }
    }
    Err("Контроллер не отвечает".into())
}

// ---- Plan ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plan {
    FlydigiPad(u16),
    FlydigiDock,
    EightBitDo,
    Steam2015,
    Steam2026,
    Shield,
    Luna,
    GameSirC2,
    GameSirG7,
    SInput,
}

fn plan(dev: &HidDevice) -> Option<Plan> {
    let pad = pad_channel(dev);
    if dev.vendor_id == FLYDIGI && FLYDIGI_PIDS.contains(&dev.product_id) && has(dev, 0xffa0, Some(0x01)).is_some() {
        return Some(Plan::FlydigiPad(dev.product_id));
    }
    if dev.vendor_id == FLYDIGI && dev.product_id == FLYDIGI_DOCK && has(dev, 0xffa0, Some(0x01)).is_some() {
        return Some(Plan::FlydigiDock);
    }
    if dev.vendor_id == EIGHTBITDO {
        let config = dev.product_id == EIGHTBITDO_CONFIG && has(dev, 0xff7a, Some(0x01)).is_some();
        let use_pad = EIGHTBITDO_PIDS.contains(&dev.product_id) && pad.is_some();
        if use_pad || config {
            return Some(Plan::EightBitDo);
        }
    }
    if dev.vendor_id == 0x28de && dev.product_id == 0x1142 && has(dev, 0xff00, None).is_some() {
        return Some(Plan::Steam2015);
    }
    if dev.vendor_id == 0x28de && (0x1302..=0x1305).contains(&dev.product_id) {
        if dev.channels.iter().any(|c| c.usage_page >= 0xff00) || pad.is_some() {
            return Some(Plan::Steam2026);
        }
    }
    if dev.vendor_id == 0x0955 && (dev.product_id == 0x7210 || dev.product_id == 0x7214) && (pad.is_some() || !dev.channels.is_empty()) {
        return Some(Plan::Shield);
    }
    if dev.vendor_id == 0x0171 && dev.product_id == 0x0419 && pad.is_some() {
        return Some(Plan::Luna);
    }
    if dev.vendor_id == GAMESIR && has(dev, 0xfff0, None).is_some() {
        let product_lower = dev.product.to_lowercase();
        let cyclone = GAMESIR_C2.contains(&dev.product_id) && (dev.product_id != 0x0575 || product_lower.contains("cyclone"));
        if cyclone {
            return Some(Plan::GameSirC2);
        }
        if GAMESIR_G7.contains(&dev.product_id) {
            return Some(Plan::GameSirG7);
        }
    }
    if SINPUT_IDS.contains(&(dev.vendor_id, dev.product_id)) && pad.is_some() {
        return Some(Plan::SInput);
    }
    None
}

pub fn matches(dev: &HidDevice) -> bool {
    plan(dev).is_some()
}

pub fn vendor_name(vid: u16) -> &'static str {
    match vid {
        0x37d7 => "Flydigi",
        0x2dc8 => "8BitDo",
        0x28de => "Valve",
        0x0955 => "NVIDIA",
        0x0171 => "Amazon",
        0x3537 => "GameSir",
        _ => "Контроллер",
    }
}

pub fn display_name(dev: &HidDevice) -> String {
    let product = dev.product.trim();
    if !product.is_empty() && !product.eq_ignore_ascii_case("unknown device") {
        return product.to_string();
    }
    match plan(dev) {
        Some(Plan::FlydigiPad(_)) => "Flydigi контроллер".into(),
        Some(Plan::FlydigiDock) => "Flydigi Charging Dock 2 Pro".into(),
        Some(Plan::EightBitDo) => "8BitDo Ultimate".into(),
        Some(Plan::Steam2015) | Some(Plan::Steam2026) => "Steam Controller".into(),
        Some(Plan::Shield) => "NVIDIA SHIELD".into(),
        Some(Plan::Luna) => "Amazon Luna".into(),
        Some(Plan::GameSirC2) => "GameSir Cyclone 2".into(),
        Some(Plan::GameSirG7) => "GameSir G7 Pro 8K".into(),
        Some(Plan::SInput) => "SInput контроллер".into(),
        None => "Контроллер".into(),
    }
}

fn expect(p: Option<Parsed>) -> Result<Reading, String> {
    match p {
        Some(Parsed::Reading(r)) => Ok(r),
        Some(Parsed::Offline) => Err("Контроллер выключен".into()),
        Some(Parsed::Charging) => Err("Ждём уровень контроллера (он заряжается на док-станции)".into()),
        Some(Parsed::DeviceType(_)) => Err("Контроллер не сообщил заряд".into()),
        None => Err("Контроллер не отвечает".into()),
    }
}

/// Read the battery of a supported controller. `dock_levels` remembers the last level seen on a
/// Flydigi charging dock (shown while the controller charges there).
pub fn read_battery(dev: &HidDevice, dock_levels: &mut HashMap<String, u8>) -> Result<Reading, String> {
    let Some(plan) = plan(dev) else { return Err("Нет подходящего канала контроллера".into()) };
    match plan {
        Plan::FlydigiPad(pid) => {
            let ch = has(dev, 0xffa0, Some(0x01)).ok_or("Нет канала 0xFFA0:0001")?;
            let handle = HidHandle::open(ch)?;
            let reqs = flydigi_requests(pid);
            let req_fn = |turn: usize| reqs[turn % 2].clone();
            let parse = |f: &[u8]| parse_flydigi(f, pid);
            expect(listen(&handle, &parse, 1500, Some(&req_fn), 500)?)
        }
        Plan::FlydigiDock => {
            let ch = has(dev, 0xffa0, Some(0x01)).ok_or("Нет канала 0xFFA0:0001")?;
            let handle = HidHandle::open(ch)?;
            match listen(&handle, &parse_flydigi_dock, 3000, None, 700)? {
                Some(Parsed::Offline) => Err("Контроллер не на док-станции".into()),
                Some(Parsed::Reading(r)) => {
                    dock_levels.insert(dev.id.clone(), r.capacity);
                    Ok(r)
                }
                Some(Parsed::Charging) => match dock_levels.get(&dev.id) {
                    Some(level) => Ok(Reading::new(*level, Some(true))),
                    None => Err("Ждём уровень контроллера (он заряжается на док-станции)".into()),
                },
                _ => Err("Док-станция не отвечает".into()),
            }
        }
        Plan::EightBitDo => {
            // 1) The pad's own input reports (D-input firmware with 34-byte reports).
            if EIGHTBITDO_PIDS.contains(&dev.product_id) {
                if let Some(ch) = pad_channel(dev) {
                    if let Ok(handle) = HidHandle::open(ch) {
                        if let Ok(Some(Parsed::Reading(r))) = listen(&handle, &parse_8bitdo, 1500, None, 700) {
                            return Ok(r);
                        }
                    }
                }
            }
            // 2) The 0xFF7A config channel: ask what is behind it; only an Ultimate 2 on its dongle
            //    (0x6013) is asked for the battery next.
            if dev.product_id == EIGHTBITDO_CONFIG {
                let ch = has(dev, 0xff7a, Some(0x01)).ok_or("Нет канала 0xFF7A:0001")?;
                let handle = HidHandle::open(ch)?;
                let req_type = |_turn: usize| vec![0x81, 0x04, 0x00, 0x01];
                let behind = listen(&handle, &parse_device_type, 1500, Some(&req_type), 500)?;
                if behind == Some(Parsed::DeviceType(ULTIMATE2_ON_DONGLE)) {
                    let req_bat = |_turn: usize| vec![0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06];
                    return expect(listen(&handle, &parse_ultimate2, 1500, Some(&req_bat), 500)?);
                }
            }
            Err("Контроллер не отвечает".into())
        }
        Plan::Steam2015 => {
            let ch = has(dev, 0xff00, None).ok_or("Нет канала 0xFF00")?;
            let handle = HidHandle::open(ch)?;
            expect(listen(&handle, &parse_steam2015, 3000, None, 700)?)
        }
        Plan::Steam2026 => {
            let ch = dev.channels.iter().find(|c| c.usage_page >= 0xff00).or_else(|| pad_channel(dev)).ok_or("Нет канала контроллера")?;
            let handle = HidHandle::open(ch)?;
            expect(listen(&handle, &parse_steam2026, 3000, None, 700)?)
        }
        Plan::Shield => {
            let ch = pad_channel(dev).or_else(|| dev.channels.first()).ok_or("Нет канала контроллера")?;
            let handle = HidHandle::open(ch)?;
            let req = |turn: usize| vec![0x04, 0x07, ((turn + 1) & 0xff) as u8];
            expect(listen(&handle, &parse_shield, 1500, Some(&req), 700)?)
        }
        Plan::Luna => {
            let ch = pad_channel(dev).ok_or("Нет канала 0x01:0x05")?;
            let handle = HidHandle::open(ch)?;
            expect(listen(&handle, &parse_luna, 2000, None, 700)?)
        }
        Plan::GameSirC2 => read_gamesir(dev, parse_gamesir_c2),
        Plan::GameSirG7 => read_gamesir(dev, parse_gamesir_g7),
        Plan::SInput => {
            let ch = pad_channel(dev).ok_or("Нет канала 0x01:0x05")?;
            let handle = HidHandle::open(ch)?;
            expect(listen(&handle, &parse_sinput, 1500, None, 700)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flydigi() {
        // 5a a5 01 ... r[11] = 0x13: charging, level 3 × 20 = 60 %
        let mut f = [0u8; 16];
        f[0] = 0x5a;
        f[1] = 0xa5;
        f[2] = 0x01;
        f[11] = 0x13;
        let r = parse_flydigi(&f, 0x2401).unwrap();
        assert_eq!(r, Parsed::Reading(Reading::new(60, Some(true))));
        f[11] = 0x24; // full
        assert_eq!(parse_flydigi(&f, 0x2401), Some(Parsed::Reading(Reading::new(100, Some(false)))));
        // with a leading report id 0x03
        let mut g = vec![0x03];
        g.extend_from_slice(&f);
        assert_eq!(parse_flydigi(&g, 0x2401), Some(Parsed::Reading(Reading::new(100, Some(false)))));
        // Apex 6 (0x2502) counts ×10
        f[11] = 0x18;
        assert_eq!(parse_flydigi(&f, 0x2502), Some(Parsed::Reading(Reading::new(80, Some(true)))));
    }

    #[test]
    fn parses_flydigi_dock() {
        let mut f = [0u8; 12];
        f[0] = 0x5a;
        f[1] = 0xa5;
        f[2] = 0xef;
        f[7] = 1;
        f[8] = 3;
        assert_eq!(parse_flydigi_dock(&f), Some(Parsed::Reading(Reading::new(60, Some(false)))));
        f[8] = 6;
        assert_eq!(parse_flydigi_dock(&f), Some(Parsed::Charging));
        f[7] = 0;
        assert_eq!(parse_flydigi_dock(&f), Some(Parsed::Offline));
    }

    #[test]
    fn parses_8bitdo() {
        let mut f = vec![0u8; 34];
        f[0] = 0x01;
        f[14] = 0x80 | 64;
        assert_eq!(parse_8bitdo(&f), Some(Parsed::Reading(Reading::new(64, Some(true)))));
        f[14] = 100;
        assert_eq!(parse_8bitdo(&f), Some(Parsed::Reading(Reading::new(100, Some(false)))));
        assert!(parse_8bitdo(&f[..14]).is_none());

        let mut t = vec![0u8; 24];
        t[0] = 0x02;
        t[1] = 0x04;
        t[5] = 0x01;
        t[22] = 0x13;
        t[23] = 0x60;
        assert_eq!(parse_device_type(&t), Some(Parsed::DeviceType(0x6013)));

        let mut u = vec![0u8; 20];
        u[0] = 0x02;
        u[1] = 0x04;
        u[4] = 0x21;
        u[5] = 0x01;
        u[18] = 0x80 | 45;
        assert_eq!(parse_ultimate2(&u), Some(Parsed::Reading(Reading::new(45, Some(true)))));
    }

    #[test]
    fn parses_steam_shield_luna_sinput() {
        // Steam 2026
        assert_eq!(parse_steam2026(&[0x43, 2, 57]), Some(Parsed::Reading(Reading::new(57, Some(true)))));
        assert_eq!(parse_steam2026(&[0x43, 1, 57]), Some(Parsed::Reading(Reading::new(57, Some(false)))));
        assert!(parse_steam2026(&[0x43, 3, 57]).is_none());
        // Steam 2015
        let mut f = [0u8; 16];
        f[0] = 0x01;
        f[2] = 0x04;
        f[14] = 42;
        assert_eq!(parse_steam2015(&f), Some(Parsed::Reading(Reading::new(42, None))));
        f[2] = 0x03;
        f[4] = 0x01;
        assert_eq!(parse_steam2015(&f), Some(Parsed::Offline));
        // Shield: level 0-5 × 20
        assert_eq!(parse_shield(&[0x03, 0x07, 0, 0, 0, 3]), Some(Parsed::Reading(Reading::new(60, None))));
        // Luna: 128/255 ≈ 50 %
        assert_eq!(parse_luna(&[0x04, 128]), Some(Parsed::Reading(Reading::new(50, None))));
        // SInput
        assert_eq!(parse_sinput(&[0x01, 3, 10]), Some(Parsed::Reading(Reading::new(100, Some(false)))));
        assert_eq!(parse_sinput(&[0x01, 2, 80]), Some(Parsed::Reading(Reading::new(80, Some(true)))));
        assert_eq!(parse_sinput(&[0x01, 4, 65]), Some(Parsed::Reading(Reading::new(65, Some(false)))));
    }

    #[test]
    fn parses_gamesir() {
        let mut f = vec![0u8; 40];
        f[0] = 0x12;
        f[35] = 1;
        f[36] = 77;
        assert_eq!(parse_gamesir_c2(&f), Some(Parsed::Reading(Reading::new(77, Some(true)))));
        assert_eq!(parse_gamesir_g7(&f), Some(Parsed::Reading(Reading::new(77, Some(true)))));
        f[35] = 2; // C2: only 1 means charging; G7: bit 0
        assert_eq!(parse_gamesir_c2(&f), Some(Parsed::Reading(Reading::new(77, Some(false)))));
        assert_eq!(parse_gamesir_g7(&f), Some(Parsed::Reading(Reading::new(77, Some(false)))));
        assert!(is_empty_gamesir(&f) == false);
        let mut e = vec![0u8; 40];
        e[0] = 0x12;
        assert!(is_empty_gamesir(&e));
    }
}
