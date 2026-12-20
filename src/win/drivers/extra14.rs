//! Next `table.js` block (part 1): MCHOSE X9 / V9 Turbo / V9 PRO headsets, MCHOSE G75 V2 / G87 V2 /
//! K87S / K99 V3 and K87 V3 / G87 V3 keyboards, ASUS ROG Strix Go 2.4 (wireless + cable) and
//! ASUS ROG Delta II / Pelta / Cetra SpeedNova.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

fn find_channel<'a>(dev: &'a HidDevice, page: u16, usage: Option<u16>, require_no_usage: bool) -> Option<&'a HidChannel> {
    dev.channels.iter().find(|c| {
        c.usage_page == page
            && match usage {
                Some(u) => c.usage == u,
                None => !require_no_usage || c.usage == 0,
            }
    })
}

// ---- MCHOSE headsets (mchoseStatus) ----

const HEADSET_PIDS: [u16; 2] = [0x6045, 0x600d]; // X9, V9 Turbo

fn headset_channel(dev: &HidDevice) -> Option<&HidChannel> {
    if dev.vendor_id == 0x3837 && HEADSET_PIDS.contains(&dev.product_id) {
        return find_channel(dev, 0xff90, Some(0x01), false).or_else(|| find_channel(dev, 0xff90, None, false));
    }
    // MCHOSE V9 PRO under vendor 0x291d, only when the product name says V9/G9 PRO
    if dev.vendor_id == 0x291d && dev.product_id == 0x385d {
        let p = dev.product.to_uppercase();
        let is_pro = p.contains("V9 PRO") || p.contains("V9PRO") || p.contains("G9 PRO") || p.contains("G9PRO");
        if is_pro {
            return find_channel(dev, 0xff90, None, false);
        }
    }
    None
}

/// `55 65 <percent> <state>`: state 2 battery, 3 charging, 4 full, 0x1A asleep/off; `55 0A` = off.
pub fn parse_mchose_status(f: &[u8]) -> Option<Result<Reading, ()>> {
    if f.len() < 4 || f[0] != 0x55 {
        return None;
    }
    if f[1] == 0x0a {
        return Some(Err(()));
    }
    if f[1] != 0x65 {
        return None;
    }
    if f[3] == 26 {
        return Some(Err(()));
    }
    if !(2..=4).contains(&f[3]) {
        return None;
    }
    Some(Ok(Reading::new(f[2].min(100), Some(f[3] == 3))))
}

// ---- MCHOSE keyboards ----

fn keyboard_g75_channel(dev: &HidDevice) -> Option<&HidChannel> {
    if dev.vendor_id == 0x3837 && dev.product_id == 0x3033 {
        // channel { usagePage: 0x01, usage: null }: the keyboard collection without a usage
        find_channel(dev, 0x01, None, true).or_else(|| find_channel(dev, 0x01, None, false))
    } else {
        None
    }
}

fn k87_channel(dev: &HidDevice) -> Option<&HidChannel> {
    if dev.vendor_id == 0x3837 && dev.product_id == 0x1015 {
        find_channel(dev, 0xff80, Some(0x01), false)
    } else {
        None
    }
}

/// ASUS ROG Delta II, Pelta, Cetra SpeedNova: 0xCC 12 07 (level, 0xCC 12 08 (charging)).
fn delta_channel(dev: &HidDevice) -> Option<&HidChannel> {
    if dev.vendor_id == 0x0b05 && matches!(dev.product_id, 0x1afa | 0x1d41 | 0x1b84 | 0x1ad3) {
        find_channel(dev, 0xff00, Some(0x01), false)
    } else {
        None
    }
}

// ---- ASUS ROG Strix Go 2.4 (feature exchange, avnera) ----

fn strix_go(dev: &HidDevice) -> Option<(bool, bool)> {
    // (matched, wired/cable)
    if dev.vendor_id != 0x0b05 {
        return None;
    }
    match dev.product_id {
        0x18d6 => Some((true, false)),
        0x18d7 => Some((true, true)),
        _ => None,
    }
}

pub fn parse_strix_go(f: &[u8], cable: bool) -> Option<Result<Reading, ()>> {
    if f.len() < 13 || f[0] != 0xff {
        return None;
    }
    if f[1] == 0x00 {
        return Some(Err(()));
    }
    if f[1] != 0x1b {
        return None;
    }
    let mut charging = f[9] == 0x0a;
    if cable {
        charging = true;
    }
    let raw = f[11] as i32 | ((f[12] as i32) << 8);
    if !(2500..=4500).contains(&raw) {
        return if raw == 0 { Some(Err(())) } else { None };
    }
    let mv = raw - if f[9] == 0x0a { 160 } else { 0 };
    let capacity = if mv >= 4100 {
        100
    } else if mv >= 3800 {
        75
    } else if mv >= 3700 {
        50
    } else if mv >= 3500 {
        25
    } else {
        10
    };
    Some(Ok(Reading { capacity, charging: Some(charging), voltage_mv: Some(mv as u16) }))
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

/// Single output-report exchange (write the request, accept input frames until the parser
/// returns something or 1.5 s pass).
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

/// Feature-report exchange (`via: 'feature'`): send the request as a feature report, then read
/// feature report 0xFF `tries` times, `wait_ms` apart.
fn feature_exchange(handle: &HidHandle, ch: &HidChannel, request: &[u8], wait_ms: u64, tries: usize, parse: &dyn Fn(&[u8]) -> Option<Result<Reading, ()>>) -> Result<Reading, String> {
    let len = 64.max(ch.feature_len as usize);
    let mut req = request.to_vec();
    if req.len() < len {
        req.resize(len, 0);
    }
    handle.set_feature(&req)?;
    for _ in 0..tries {
        std::thread::sleep(Duration::from_millis(wait_ms));
        let Ok(f) = handle.get_feature(0xff, len) else { continue };
        if let Some(r) = parse(&f) {
            return match r {
                Ok(reading) => Ok(reading),
                Err(()) => Err("Устройство выключено или спит".into()),
            };
        }
    }
    Err("Устройство не отвечает".into())
}

fn qhw_request() -> Vec<u8> {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = (SEQ.fetch_add(1, Ordering::Relaxed) + 1) & 0xff;
    let f = [0x4du8, 1, 3, 0, 4, 9, 0, seq as u8];
    let xor = f[2..].iter().fold(0u8, |a, &b| a ^ b);
    let mut v = f.to_vec();
    v.push(xor);
    v
}

fn read_delta(handle: &HidHandle) -> Result<Reading, String> {
    // step 1: level
    let p1 = |f: &[u8]| -> Option<Result<Reading, ()>> {
        if f.len() < 9 || f[0] != 0xcc {
            return None;
        }
        if (f[1] == 0xff && f[2] == 0xaa) || (f[1] == 0x12 && f[2] == 0x07 && f[5] == 0xff && f[6] == 0xaa) {
            return Some(Err(()));
        }
        if f[1] != 0x12 || f[2] != 0x07 || f[6] > 100 {
            return None;
        }
        Some(Ok(Reading::new(f[6], None)))
    };
    let mut reading = exchange(handle, &padded(&[0xcc, 0x12, 0x07], 64), &p1)?;
    // step 2: charging
    let p2 = |f: &[u8]| -> Option<Result<Reading, ()>> {
        if f.len() < 6 || f[0] != 0xcc || f[1] != 0x12 || f[2] != 0x08 {
            return None;
        }
        Some(Ok(Reading::new(0, Some(f[5] == 1))))
    };
    if let Ok(ch) = exchange(handle, &padded(&[0xcc, 0x12, 0x08], 64), &p2) {
        reading.charging = ch.charging;
    }
    Ok(reading)
}

pub fn matches(dev: &HidDevice) -> bool {
    headset_channel(dev).is_some() || keyboard_g75_channel(dev).is_some() || k87_channel(dev).is_some() || delta_channel(dev).is_some() || strix_go(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    if delta_channel(dev).is_some() || strix_go(dev).is_some() || headset_channel(dev).is_some() {
        DeviceKind::Headset
    } else {
        DeviceKind::Keyboard
    }
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    if headset_channel(dev).is_some() {
        return Some(match (dev.vendor_id, dev.product_id) {
            (0x3837, 0x6045) => ("MCHOSE X9", false),
            (0x3837, 0x600d) => ("MCHOSE V9 Turbo", false),
            (0x291d, 0x385d) => ("MCHOSE V9 PRO", false),
            _ => return None,
        });
    }
    if keyboard_g75_channel(dev).is_some() {
        return Some(("MCHOSE G75 V2, G87 V2, K87S, K99 V3 (2.4G)", false));
    }
    if k87_channel(dev).is_some() {
        return Some(("MCHOSE K87 V3, G87 V3 (2.4G)", false));
    }
    if delta_channel(dev).is_some() {
        return Some(("ASUS ROG Delta II, Pelta, Cetra SpeedNova", false));
    }
    if let Some((_, cable)) = strix_go(dev) {
        return Some(("ASUS ROG Strix Go 2.4", cable));
    }
    None
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    if let Some(ch) = headset_channel(dev) {
        let handle = HidHandle::open(ch)?;
        return exchange(&handle, &padded(&[0x55, 0x65, 0x01], 64), &parse_mchose_status);
    }
    if let Some(ch) = keyboard_g75_channel(dev) {
        let handle = HidHandle::open(ch)?;
        let parse = |f: &[u8]| -> Option<Result<Reading, ()>> {
            if f.len() < 41 || f[0] != 0xaa || f[1] != 0x05 || f[5] != 0 || f[6] != 0 {
                return None;
            }
            let level = f[40] & 0x7f;
            if level == 0 {
                return None;
            }
            Some(Ok(Reading::new(level.min(100), Some(f[40] & 0x80 != 0))))
        };
        return exchange(&handle, &padded(&[0x00, 0x55, 0x05, 0x00, 0x38, 0x38, 0x00, 0x00, 0x00], 65), &parse);
    }
    if let Some(ch) = k87_channel(dev) {
        let handle = HidHandle::open(ch)?;
        let parse = |f: &[u8]| -> Option<Result<Reading, ()>> {
            if f.len() < 10 || f[0] != 0x4d || f[1] != 1 || f[2] != 3 || f[3] != 2 || f[4] != 4 || f[5] != 9 {
                return None;
            }
            if f[8] > 2 || !(1..=100).contains(&f[9]) {
                return None;
            }
            Some(Ok(Reading::new(f[9], Some(f[8] == 1))))
        };
        return exchange(&handle, &qhw_request(), &parse);
    }
    if let Some(ch) = delta_channel(dev) {
        let handle = HidHandle::open(ch)?;
        return read_delta(&handle);
    }
    if let Some((_, cable)) = strix_go(dev) {
        // avneraStep: the feature report lives on the vendor collection (usually 0xFF00 / 0xFF13)
        let channels: Vec<&HidChannel> = dev.channels.iter().filter(|c| c.usage_page >= 0xff00 && c.feature_len > 0).collect();
        let channels = if channels.is_empty() { dev.channels.iter().collect::<Vec<_>>() } else { channels };
        let request = padded(&[0xff, 0x08, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x03, 0x52, 0x01], 64);
        let mut last = "Устройство не отвечает".to_string();
        for ch in channels {
            if let Ok(handle) = HidHandle::open(ch) {
                match feature_exchange(&handle, ch, &request, 35, 3, &|f| parse_strix_go(f, cable)) {
                    Ok(r) => return Ok(r),
                    Err(e) => {
                        if e.starts_with("Устройство выключено") {
                            return Err(e);
                        }
                        last = e;
                    }
                }
            }
        }
        return Err(last);
    }
    Err("Неподдерживаемое устройство".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mchose_status_frames() {
        assert_eq!(parse_mchose_status(&[0x55, 0x65, 80, 2]).map(|r| r.unwrap()), Some(Reading::new(80, Some(false))));
        assert_eq!(parse_mchose_status(&[0x55, 0x65, 45, 3]).map(|r| r.unwrap()), Some(Reading::new(45, Some(true))));
        assert_eq!(parse_mchose_status(&[0x55, 0x65, 100, 4]).map(|r| r.unwrap()), Some(Reading::new(100, Some(false))));
        assert_eq!(parse_mchose_status(&[0x55, 0x65, 0, 26]), Some(Err(())));
        assert_eq!(parse_mchose_status(&[0x55, 0x0a, 0, 0]), Some(Err(())));
        assert_eq!(parse_mchose_status(&[0x55, 0x65, 50, 1]), None);
        assert_eq!(parse_mchose_status(&[0x54, 0x65, 50, 2]), None);
    }

    #[test]
    fn parses_asus_frames() {
        // Strix Go: ff 1b .. .. .. .. .. .. .. <flags> .. <mv lo> <mv hi>
        let mut f = vec![0u8; 16];
        f[0] = 0xff;
        f[1] = 0x1b;
        f[9] = 0x0a; // charging → raw - 160
        let raw: i32 = 3960; // 3960 - 160 = 3800 → 75 %
        f[11] = (raw & 0xff) as u8;
        f[12] = (raw >> 8) as u8;
        let r = parse_strix_go(&f, false).unwrap().unwrap();
        assert_eq!((r.capacity, r.charging, r.voltage_mv), (75, Some(true), Some(3800)));
        // cable forces charging even without the flag
        f[9] = 0;
        let r = parse_strix_go(&f, true).unwrap().unwrap();
        assert_eq!((r.capacity, r.charging, r.voltage_mv), (75, Some(true), Some(3960)));
        // offline: f[1] == 0x00 or raw == 0
        f[1] = 0x00;
        assert_eq!(parse_strix_go(&f, false), Some(Err(())));
        f[1] = 0x1b;
        f[11] = 0;
        f[12] = 0;
        assert_eq!(parse_strix_go(&f, false), Some(Err(())));
        // out-of-range raw voltage is ignored (not an answer for this step)
        f[11] = 0xff;
        f[12] = 0xff;
        assert!(parse_strix_go(&f, false).is_none());

        // qhw request shape: 4d 01 03 00 04 09 00 <seq> <xor of bytes 2..>
        let q = qhw_request();
        assert_eq!(q.len(), 9);
        assert_eq!(&q[..7], &[0x4d, 0x01, 0x03, 0x00, 0x04, 0x09, 0x00]);
        let xor = q[2..8].iter().fold(0u8, |a, &b| a ^ b);
        assert_eq!(q[8], xor);
    }
}
