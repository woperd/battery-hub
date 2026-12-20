//! Next `table.js` block (part 2): ASUS ROG keyboards (Claymore II/Azoth/Strix Scope, Falchion),
//! ASUS mice from the `ASUS_MICE` table (wireless and cable ids), ROG Strix Impact II Wireless,
//! ROG Harpe II Ace receiver, ROG Cetra Open Wireless, and MCHOSE V9 Pro 2 / R9 headsets.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const ASUS: u16 = 0x0b05;
const MCHOSE: u16 = 0x3837;

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

fn parse_result(r: Option<Result<Reading, ()>>) -> Option<Result<Reading, ()>> {
    r
}

// ---- ASUS mice ----

/// `12 07 …` reply (optionally after a leading 0x03 report id): level f[o+4], >100 or zero
/// without charging = offline, charging = f[o+9] != 0. `ff aa` = asleep / nothing paired.
pub fn asus_mouse(f: &[u8]) -> Option<Result<Reading, ()>> {
    let o: usize = if f.first() == Some(&0x03) { 1 } else { 0 };
    if f.len() < o + 2 {
        return None;
    }
    if f[o] == 0xff && f[o + 1] == 0xaa {
        return Some(Err(()));
    }
    if f.len() < 10 + o || f[o] != 0x12 || f[o + 1] != 0x07 {
        return None;
    }
    let charging = f[o + 9] != 0;
    let level = f[o + 4];
    if level > 100 || (level == 0 && !charging) {
        return Some(Err(()));
    }
    Some(Ok(Reading::new(level, Some(charging))))
}

/// The same reply with the level as 0–4 quarters (Strix Impact II Wireless, ROG Chakram).
fn asus_mouse_quarters(f: &[u8]) -> Option<Result<Reading, ()>> {
    match asus_mouse(f)? {
        Err(()) => Some(Err(())),
        Ok(r) if r.capacity > 4 => None,
        Ok(r) => Some(Ok(Reading::new(r.capacity * 25, r.charging))),
    }
}

/// [wireless pid, cable pid, model name, iface, short request (64 instead of 65), quarters level]
const ASUS_MICE: [(Option<u16>, Option<u16>, &str, u8, bool, bool); 20] = [
    (Some(0x1a1a), Some(0x1a18), "ASUS ROG Chakram X", 0, false, false),
    (Some(0x18e5), Some(0x18e3), "ASUS ROG Chakram", 0, false, true),
    (Some(0x197f), Some(0x197d), "ASUS ROG Gladius III Wireless", 0, false, false),
    (None, Some(0x1a70), "ASUS ROG Gladius III AimPoint", 0, false, false),
    (Some(0x1b0c), Some(0x1b0a), "ASUS ROG Gladius III AimPoint EVA-02", 0, false, false),
    (Some(0x1a94), Some(0x1a92), "ASUS ROG Harpe Ace Aim Lab Edition", 0, false, false),
    (None, Some(0x1b67), "ASUS ROG Harpe Ace Extreme", 0, false, false),
    (None, Some(0x1b63), "ASUS ROG Harpe Ace Mini", 0, true, false),
    (None, Some(0x1c69), "ASUS ROG Harpe II Ace", 0, true, false),
    (None, Some(0x1b16), "ASUS ROG Keris II Ace", 0, false, false),
    (None, Some(0x1c0c), "ASUS ROG Keris II Origin", 0, true, false),
    (None, Some(0x1d4c), "ASUS ROG Keris II Origin", 0, true, false),
    (Some(0x1a68), Some(0x1a66), "ASUS ROG Keris Wireless AimPoint", 0, false, false),
    (Some(0x1a24), None, "ASUS MD200", 2, false, false),
    (Some(0x1cd3), Some(0x1cd5), "ASUS ProArt MD301", 3, false, false),
    (Some(0x1979), Some(0x1977), "ASUS ROG Spatha X", 0, false, false),
    (Some(0x19f4), None, "ASUS TUF Gaming M4 Wireless", 0, false, false),
    (Some(0x1a8d), None, "ASUS TX Gaming Mouse", 0, false, false),
    (Some(0x1af5), Some(0x1af3), "ASUS TX Gaming Mouse Mini", 0, false, false),
    (Some(0x1c57), Some(0x1c56), "ASUS TUF Gaming Mini Miku Edition", 0, false, false),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum AsusMouse {
    Table { iface: u8, short: bool, quarters: bool },
    GladiusIiiAimPoint,
    CetraOpen,
    HarpeIIAceReceiver,
}

fn asus_mouse_kind(pid: u16) -> Option<AsusMouse> {
    for (wireless, cable, _name, iface, short, quarters) in ASUS_MICE {
        if wireless == Some(pid) {
            return Some(AsusMouse::Table { iface, short: false, quarters });
        }
        if cable == Some(pid) {
            return Some(AsusMouse::Table { iface, short, quarters });
        }
    }
    Some(match pid {
        0x1949 => AsusMouse::Table { iface: 0, short: false, quarters: true }, // ROG Strix Impact II Wireless
        0x1a72 => AsusMouse::GladiusIiiAimPoint,
        0x1cac => AsusMouse::CetraOpen,
        0x1ad0 => AsusMouse::HarpeIIAceReceiver,
        _ => return None,
    })
}

/// Family name for wired↔wireless pairing (`cable.js` tabled entries): the entry's `family` or its
/// name without " (cable)", and whether this is a cable entry.
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    if dev.vendor_id == MCHOSE {
        return Some(match dev.product_id {
            0x6011 => ("MCHOSE V9 Pro 2", false),
            0x6013 => ("MCHOSE R9", false),
            _ => return None,
        });
    }
    if dev.vendor_id != ASUS {
        return None;
    }
    let pid = dev.product_id;
    if let Some(level_at) = asus_keyboard_level_at(pid) {
        let _ = level_at;
        let name = if matches!(pid, 0x193c | 0x193e | 0x1b04) { "ASUS ROG Falchion" } else { "ASUS ROG Claymore II, Azoth, Strix Scope" };
        return Some((name, false));
    }
    if pid == 0x1949 {
        return Some(("ASUS ROG Strix Impact II Wireless", false));
    }
    if pid == 0x1cac {
        return Some(("ASUS ROG Cetra Open Wireless", false));
    }
    if pid == 0x1a72 {
        return Some(("ASUS ROG Gladius III AimPoint", false));
    }
    if pid == 0x1ad0 {
        return Some(("ASUS ROG Harpe II Ace", false));
    }
    for (wireless, cable, name, _, _, _) in ASUS_MICE {
        if wireless == Some(pid) {
            return Some((name, false));
        }
        if cable == Some(pid) {
            if wireless.is_some() {
                return Some((name, true));
            }
            return Some(match name {
                "ASUS ROG Gladius III AimPoint" => ("ASUS ROG Gladius III AimPoint", true),
                "ASUS ROG Harpe II Ace" => ("ASUS ROG Harpe II Ace", true),
                _ => ("ASUS ROG OMNI receiver", true),
            });
        }
    }
    None
}

fn mouse_channels<'a>(dev: &'a HidDevice, iface: Option<u8>) -> Vec<&'a HidChannel> {
    let needle = iface.map(|n| format!("mi_{:02x}", n));
    let mut out: Vec<&HidChannel> = Vec::new();
    let push = |c: &'a HidChannel, out: &mut Vec<&'a HidChannel>| {
        if !out.iter().any(|x| x.path == c.path) {
            out.push(c);
        }
    };
    if let Some(n) = &needle {
        for c in dev.channels.iter().filter(|c| c.usage_page == 0xff01 && c.path.to_lowercase().contains(n)) {
            push(c, &mut out);
        }
    }
    for c in dev.channels.iter().filter(|c| c.usage_page == 0xff01) {
        push(c, &mut out);
    }
    if let Some(n) = &needle {
        for c in dev.channels.iter().filter(|c| c.path.to_lowercase().contains(n)) {
            push(c, &mut out);
        }
    }
    for c in dev.channels.iter().filter(|c| c.usage_page >= 0xff00) {
        push(c, &mut out);
    }
    if out.is_empty() {
        for c in dev.channels.iter() {
            push(c, &mut out);
        }
    }
    out
}

fn exchange(handle: &HidHandle, request: &[u8], parse: &dyn Fn(&[u8]) -> Option<Result<Reading, ()>>) -> Result<Reading, String> {
    handle.drain();
    handle.write(request, 400)?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(r) = parse(&f) {
                return match r {
                    Ok(reading) => Ok(reading),
                    Err(()) => Err("Устройство выключено или спит".into()),
                };
            }
        }
    }
    Err("Устройство не отвечает".into())
}

fn read_cetra(handle: &HidHandle) -> Result<Reading, String> {
    let p1 = |f: &[u8]| -> Option<Result<Reading, ()>> {
        if f.len() < 8 || f[0] != 0xcc {
            return None;
        }
        if f[1] == 0xff && f[2] == 0xaa {
            return Some(Err(()));
        }
        if f[1] != 0x12 || f[2] != 0x12 {
            return None;
        }
        let buds: Vec<u8> = [f[5], f[6]].into_iter().filter(|v| (1..=100).contains(v)).collect();
        Some(match buds.iter().min() {
            Some(&min) => Ok(Reading::new(min, None)),
            None => Err(()),
        })
    };
    let mut reading = exchange(handle, &padded(&[0xcc, 0x12, 0x12, 0x00, 0x00], 64), &p1)?;
    let p2 = |f: &[u8]| -> Option<Result<Reading, ()>> {
        if f.len() < 6 || f[0] != 0xcc || f[1] != 0x12 || f[2] != 0x11 {
            return None;
        }
        Some(Ok(Reading::new(0, Some(f[5] & 0x03 != 0))))
    };
    if let Ok(ch) = exchange(handle, &padded(&[0xcc, 0x12, 0x11, 0x00, 0x00], 64), &p2) {
        reading.charging = ch.charging;
    }
    Ok(reading)
}

fn read_asus_mouse(dev: &HidDevice, kind: AsusMouse) -> Result<Reading, String> {
    let iface = match kind {
        AsusMouse::Table { iface, .. } => Some(iface),
        _ => None,
    };
    let channels = mouse_channels(dev, iface);
    let mut last = "Мышь не отвечает".to_string();
    for ch in channels {
        let Ok(handle) = HidHandle::open(ch) else { continue };
        let result = match kind {
            AsusMouse::Table { short, quarters, .. } => {
                let request = padded(&[0x00, 0x12, 0x07], if short { 64 } else { 65 });
                if quarters {
                    exchange(&handle, &request, &|f| parse_result(asus_mouse_quarters(f)))
                } else {
                    exchange(&handle, &request, &|f| parse_result(asus_mouse(f)))
                }
            }
            AsusMouse::GladiusIiiAimPoint => exchange(&handle, &padded(&[0x00, 0x12, 0x07], 65), &|f| parse_result(asus_mouse(f))),
            AsusMouse::HarpeIIAceReceiver => exchange(&handle, &padded(&[0x03, 0x12, 0x07], 64), &|f| parse_result(asus_mouse(f))),
            AsusMouse::CetraOpen => read_cetra(&handle),
        };
        match result {
            Ok(r) => return Ok(r),
            Err(e) => {
                if e.starts_with("Устройство выключено") {
                    return Err(e);
                }
                last = e;
            }
        }
    }
    Err(last)
}

// ---- ASUS keyboards ----

/// `12 01 …` reply: `ff aa` / `12 .. ff aa` = offline; level at `f[level_at]` (1..100), charging f[8]==1.
pub fn asus_keyboard(f: &[u8], level_at: usize) -> Option<Result<Reading, ()>> {
    if (f.len() >= 2 && f[0] == 0xff && f[1] == 0xaa) || (f.len() >= 7 && f[0] == 0x12 && f[5] == 0xff && f[6] == 0xaa) {
        return Some(Err(()));
    }
    if f.len() < 9.max(level_at + 1) || f[0] != 0x12 || f[1] != 0x01 {
        return None;
    }
    let level = f[level_at];
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Ok(Reading::new(level, Some(f[8] == 1))))
}

fn asus_keyboard_level_at(pid: u16) -> Option<usize> {
    match pid {
        0x196b | 0x1a83 | 0x1a85 | 0x1c24 | 0x1c25 | 0x1b3f | 0x1cef | 0x1aae | 0x1b78 | 0x1a07 => Some(5),
        0x193c | 0x193e | 0x1b04 => Some(10),
        _ => None,
    }
}

// ---- MCHOSE headsets (V9 Pro 2, R9) ----

fn mchose_headset(dev: &HidDevice) -> Option<&HidChannel> {
    if dev.vendor_id != MCHOSE || (dev.product_id != 0x6011 && dev.product_id != 0x6013) {
        return None;
    }
    dev.channels
        .iter()
        .find(|c| c.usage_page == 0xff07 && c.usage == 0x0222)
        .or_else(|| dev.channels.iter().find(|c| c.usage_page == 0xff07))
}

pub fn parse_mchose_headset(f: &[u8]) -> Option<Result<Reading, ()>> {
    if f.len() < 10 || f[0] != 0x55 || f[1] != 0xaa || f[5] != 0x00 {
        return None;
    }
    let reply = f[6] == 0x01 && f[7] == 0x0b;
    let pushed = f[6] == 0x04 && f[7] == 0x22;
    if !reply && !pushed {
        return None;
    }
    if f[8] == 0 {
        return Some(Err(()));
    }
    Some(Ok(Reading::new((f[9] & 0x7f).min(100), Some(f[9] & 0x80 != 0))))
}

// ---- dispatch ----

pub fn matches(dev: &HidDevice) -> bool {
    (dev.vendor_id == ASUS && asus_mouse_kind(dev.product_id).is_some())
        || (dev.vendor_id == ASUS && asus_keyboard_level_at(dev.product_id).is_some())
        || mchose_headset(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    if dev.vendor_id == MCHOSE {
        DeviceKind::Headset
    } else if asus_keyboard_level_at(dev.product_id).is_some() {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Mouse
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    if let Some(ch) = mchose_headset(dev) {
        let handle = HidHandle::open(ch)?;
        return exchange(&handle, &padded(&[0x55, 0xaa, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0b, 0x00], 64), &|f| parse_mchose_headset(f));
    }
    if dev.vendor_id == ASUS {
        if let Some(kind) = asus_mouse_kind(dev.product_id) {
            return read_asus_mouse(dev, kind);
        }
        if let Some(level_at) = asus_keyboard_level_at(dev.product_id) {
            let ch = dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01).or_else(|| dev.channels.iter().find(|c| c.usage_page == 0xff00));
            let ch = ch.ok_or_else(|| "Нет канала 0xFF00:0001".to_string())?;
            let handle = HidHandle::open(ch)?;
            return exchange(&handle, &padded(&[0x00, 0x12, 0x01], 65), &|f| asus_keyboard(f, level_at));
        }
    }
    Err("Неподдерживаемое устройство".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_asus_mouse_frames() {
        // 12 07 .. .. <level> .. .. .. .. <charging>
        let mut f = vec![0u8; 16];
        f[0] = 0x12;
        f[1] = 0x07;
        f[4] = 64;
        f[9] = 1;
        assert_eq!(asus_mouse(&f).map(|r| r.unwrap()), Some(Reading::new(64, Some(true))));
        // with a leading 0x03 report id
        let mut g = vec![0x03u8];
        g.extend_from_slice(&f);
        assert_eq!(asus_mouse(&g).map(|r| r.unwrap()), Some(Reading::new(64, Some(true))));
        // quarters: level 3 → 75 %
        f[4] = 3;
        f[9] = 0;
        assert_eq!(asus_mouse_quarters(&f).map(|r| r.unwrap()), Some(Reading::new(75, Some(false))));
        f[4] = 5;
        assert!(asus_mouse_quarters(&f).is_none());
        // zero level without charging = offline; asleep marker
        f[4] = 0;
        assert_eq!(asus_mouse(&f), Some(Err(())));
        let off = [0x03, 0xff, 0xaa];
        assert_eq!(asus_mouse(&off), Some(Err(())));
    }

    #[test]
    fn parses_asus_keyboard_and_mchose_frames() {
        let mut k = vec![0u8; 16];
        k[0] = 0x12;
        k[1] = 0x01;
        k[8] = 1;
        k[5] = 55;
        assert_eq!(asus_keyboard(&k, 5).map(|r| r.unwrap()), Some(Reading::new(55, Some(true))));
        k[10] = 42;
        assert_eq!(asus_keyboard(&k, 10).map(|r| r.unwrap()), Some(Reading::new(42, Some(true))));
        k[10] = 0;
        assert!(asus_keyboard(&k, 10).is_none());
        let off = [0x12, 0x01, 0, 0, 0, 0xff, 0xaa, 0, 0, 0];
        assert_eq!(asus_keyboard(&off, 5), Some(Err(())));

        // MCHOSE headset battery: 55 aa .. .. .. 00 01 0b 00 <level|charging>
        let mut h = vec![0u8; 16];
        h[..10].copy_from_slice(&[0x55, 0xaa, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0b, 0x01, 0x80 | 70]);
        assert_eq!(parse_mchose_headset(&h).map(|r| r.unwrap()), Some(Reading::new(70, Some(true))));
        h[6] = 0x04;
        h[7] = 0x22; // pushed frame
        h[9] = 55;
        assert_eq!(parse_mchose_headset(&h).map(|r| r.unwrap()), Some(Reading::new(55, Some(false))));
        h[8] = 0;
        assert_eq!(parse_mchose_headset(&h), Some(Err(())));
        h[6] = 0x01;
        h[7] = 0x0b;
        h[8] = 1;
        assert_eq!(parse_mchose_headset(&h).map(|r| r.unwrap()), Some(Reading::new(55, Some(false))));
        h[1] = 0x00;
        assert!(parse_mchose_headset(&h).is_none());
    }
}
