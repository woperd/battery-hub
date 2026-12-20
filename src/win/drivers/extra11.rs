//! HyperX headsets and mice from the original Battery Hub's `table.js` (first brand block):
//! Cloud Alpha Wireless, Cloud Flight / Flight (HP) / Flight S / Flight 2, Cloud III / III S /
//! II Core, Cloud II Wireless / Cloud Stinger 2 Wireless, Cloud Core / Stinger Core,
//! Cloud Alpha 2 Wireless, Pulsefire Haste 2 Wireless and Pulsefire Dart.
//! Each model keeps its own request/parse logic, mirroring the table entries.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const HP: u16 = 0x03f0;
const KINGSTON: u16 = 0x0951;
const CLOUD_FLIGHT_CHARGING_MV: u16 = 0x100b;
const CLOUD_FLIGHT_CURVE: [(u16, u8); 6] = [(3975, 100), (3900, 80), (3800, 50), (3700, 25), (3648, 8), (0, 0)];
const MV_MIN: i32 = 2500;
const MV_MAX: i32 = 4500;

fn clamp_percent(v: u8) -> u8 {
    v.min(100)
}

/// Level from a cell voltage, interpolated between descending [mV, percent] points.
pub fn from_voltage(mv: u16, curve: &[(u16, u8)]) -> u8 {
    if curve.is_empty() {
        return 0;
    }
    if mv >= curve[0].0 {
        return curve[0].1;
    }
    for i in 1..curve.len() {
        let (v, p) = curve[i];
        if mv >= v {
            let (hi_v, hi_p) = curve[i - 1];
            let span = (hi_v - v) as f32;
            if span <= 0.0 {
                return p;
            }
            return (p as f32 + ((mv - v) as f32) * (hi_p as f32 - p as f32) / span).round().clamp(0.0, 100.0) as u8;
        }
    }
    0
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

#[derive(Default, Clone, Copy, Debug)]
struct Part {
    offline: bool,
    capacity: Option<u8>,
    charging: Option<bool>,
    voltage: Option<u16>,
}

fn merge(mut sofar: Part, p: Part) -> Part {
    if p.offline {
        sofar.offline = true;
    }
    if p.capacity.is_some() {
        sofar.capacity = p.capacity;
    }
    if p.charging.is_some() {
        sofar.charging = p.charging;
    }
    if p.voltage.is_some() {
        sofar.voltage = p.voltage;
    }
    sofar
}

fn to_reading(p: Part) -> Result<Reading, String> {
    if p.offline {
        return Err("Устройство выключено или спит".into());
    }
    match p.capacity {
        Some(c) => Ok(Reading { capacity: c, charging: p.charging, voltage_mv: p.voltage }),
        None => Err("Устройство не отвечает".into()),
    }
}

/// One output-report exchange: write the request, then read input frames until the parser
/// accepts one (or the timeout expires).
fn run_step(handle: &HidHandle, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8], Part) -> Option<Part>, sofar: Part) -> Result<Option<Part>, String> {
    handle.drain();
    handle.write(request, 400)?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(p) = parse(&f, sofar) {
                return Ok(Some(merge(sofar, p)));
            }
        }
    }
    Ok(None)
}

/// Feature-report exchange (`via: 'feature'` in the table): send the request as a feature
/// report, then read feature report 0xFF up to `tries` times, `wait_ms` apart.
fn run_feature(handle: &HidHandle, ch: &HidChannel, request: &[u8], wait_ms: u64, tries: usize, parse: &dyn Fn(&[u8], Part) -> Option<Part>, sofar: Part) -> Result<Option<Part>, String> {
    let len = 64.max(ch.feature_len as usize);
    let mut req = request.to_vec();
    req.resize(len.max(request.len()), 0);
    handle.set_feature(&req)?;
    for _ in 0..tries {
        std::thread::sleep(Duration::from_millis(wait_ms));
        if let Ok(f) = handle.get_feature(0xff, len) {
            if let Some(p) = parse(&f, sofar) {
                return Ok(Some(merge(sofar, p)));
            }
        }
    }
    Ok(None)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Proto {
    AlphaWireless,
    Flight,
    FlightS,
    Cloud3,
    Cloud3S,
    Cloud2 { len: usize },
    Flight2,
    Core,
    Alpha2,
    Dart,
}

fn plan(dev: &HidDevice) -> Option<(Proto, DeviceKind)> {
    use DeviceKind::{Headset, Mouse};
    Some(match (dev.vendor_id, dev.product_id) {
        (HP, 0x098d) => (Proto::AlphaWireless, Headset),
        (HP, 0x0e90) => (Proto::Flight, Headset),
        (HP, 0x05b7) | (HP, 0x0c9d) | (HP, 0x0fcc) => (Proto::Cloud3, Headset),
        (HP, 0x0995) | (HP, 0x0795) | (HP, 0x069f) => (Proto::Cloud3, Headset),
        (HP, 0x06be) | (HP, 0x02cc) => (Proto::Cloud3S, Headset),
        (HP, 0x0696) => (Proto::Cloud2 { len: 52 }, Headset),
        (HP, 0x018b) | (HP, 0x0d93) => (Proto::Cloud2 { len: 20 }, Headset),
        (HP, 0x0ac1) => (Proto::Flight2, Headset),
        (HP, 0x08be) => (Proto::Alpha2, Headset),
        (HP, 0x0f98) | (HP, 0x0d97) | (HP, 0x0ab5) => (Proto::Alpha2, Mouse),
        (HP, 0x0a93) | (HP, 0x0a8e) => (Proto::Core, Headset),
        (KINGSTON, 0x16c4) | (KINGSTON, 0x1723) | (KINGSTON, 0x1749) => (Proto::Flight, Headset),
        (KINGSTON, 0x16ea) | (KINGSTON, 0x16eb) | (KINGSTON, 0x1718) | (KINGSTON, 0x0b92) => (Proto::FlightS, Headset),
        (KINGSTON, 0x173f) | (KINGSTON, 0x1740) | (KINGSTON, 0x170b) => (Proto::Core, Headset),
        (KINGSTON, 0x16e1) | (KINGSTON, 0x16e2) => (Proto::Dart, Mouse),
        _ => return None,
    })
}

pub fn matches(dev: &HidDevice) -> bool {
    plan(dev).is_some()
}

pub fn is_headset(dev: &HidDevice) -> bool {
    matches!(plan(dev), Some((_, DeviceKind::Headset)))
}

pub fn vendor_name(vid: u16) -> &'static str {
    if vid == KINGSTON {
        "HyperX (Kingston)"
    } else {
        "HyperX (HP)"
    }
}

fn find_channel<'a>(dev: &'a HidDevice, page: u16, usage: Option<u16>) -> Option<&'a HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == page && usage.map(|u| c.usage == u).unwrap_or(true))
}

/// Candidate channels for entries with no explicit channel: vendor collections, 0xFF13:0x0001
/// first (the table's preference).
fn vendor_channels(dev: &HidDevice) -> Vec<&HidChannel> {
    let mut v: Vec<&HidChannel> = dev.channels.iter().filter(|c| c.usage_page >= 0xff00).collect();
    v.sort_by_key(|c| if c.usage_page == 0xff13 && c.usage == 0x01 { 0u8 } else { 1u8 });
    v
}

fn alpha_request(command: u8) -> Vec<u8> {
    padded(&[0x21, 0xbb, command], 31)
}

fn read_alpha_wireless(handle: &HidHandle) -> Result<Reading, String> {
    // 0x03: f[3] == 1 → offline
    let p03 = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 4 || f[0] != 0x21 || f[1] != 0xbb || f[2] != 0x03 {
            return None;
        }
        let mut p = Part::default();
        if f[3] == 0x01 {
            p.offline = true;
        }
        Some(p)
    };
    let sofar = match run_step(handle, &alpha_request(0x03), 1500, &p03, Part::default())? {
        Some(p) => p,
        None => return Err("Гарнитура не отвечает".into()),
    };
    if sofar.offline {
        return Err("Гарнитура выключена или спит".into());
    }
    // 0x0C: charging flag in f[3]
    let p0c = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 4 || f[0] != 0x21 || f[1] != 0xbb || f[2] != 0x0c {
            return None;
        }
        Some(Part { charging: Some(f[3] == 0x01), ..Part::default() })
    };
    let sofar = match run_step(handle, &alpha_request(0x0c), 1500, &p0c, sofar)? {
        Some(p) => p,
        None => return Err("Гарнитура не отвечает".into()),
    };
    // 0x0B: level in f[3]; a zero level counts as offline unless charging was just reported
    let p0b = |f: &[u8], sofar: Part| -> Option<Part> {
        if f.len() < 4 || f[0] != 0x21 || f[1] != 0xbb || f[2] != 0x0b {
            return None;
        }
        if f[3] > 0 {
            Some(Part { capacity: Some(clamp_percent(f[3])), ..Part::default() })
        } else if sofar.charging == Some(true) {
            Some(Part::default())
        } else {
            Some(Part { offline: true, ..Part::default() })
        }
    };
    match run_step(handle, &alpha_request(0x0b), 1500, &p0b, sofar)? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_flight(handle: &HidHandle) -> Result<Reading, String> {
    let parse = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() != 15 && f.len() != 20 {
            return None;
        }
        let mv = ((f[3] as u16) << 8) | f[4] as u16;
        Some(Part {
            capacity: Some(from_voltage(mv, &CLOUD_FLIGHT_CURVE)),
            charging: Some(mv > CLOUD_FLIGHT_CHARGING_MV),
            voltage: Some(mv),
            ..Part::default()
        })
    };
    match run_step(handle, &padded(&[0x21, 0xff, 0x05], 20), 1500, &parse, Part::default())? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_flight_s(handle: &HidHandle) -> Result<Reading, String> {
    let req = padded(&[0x06, 0x00, 0x02, 0x00, 0x9a, 0x00, 0x00, 0x68, 0x4a, 0x8e, 0x0a, 0x00, 0x00, 0x00, 0xbb, 0x02], 62);
    let parse = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 8 || f[0] == 0x0a || f[2] != 0xbb || f[3] != 0x02 {
            return None;
        }
        if f[7] == 0 || f[7] > 100 {
            return Some(Part { offline: true, ..Part::default() });
        }
        Some(Part { capacity: Some(f[7]), ..Part::default() })
    };
    match run_step(handle, &req, 1500, &parse, Part::default())? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_cloud3(handle: &HidHandle) -> Result<Reading, String> {
    let parse = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 5 || f[0] != 0x66 || f[1] != 0x89 {
            return None;
        }
        if f[4] > 100 {
            return Some(Part { offline: true, ..Part::default() });
        }
        Some(Part { capacity: Some(f[4]), ..Part::default() })
    };
    match run_step(handle, &padded(&[0x66, 0x89], 52), 1500, &parse, Part::default())? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_cloud3_s(handle: &HidHandle) -> Result<Reading, String> {
    let parse = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 7 || f[0] != 0x0c || f[5] != 0x06 {
            return None;
        }
        if f[6] > 100 {
            return Some(Part { offline: true, ..Part::default() });
        }
        Some(Part { capacity: Some(f[6]), ..Part::default() })
    };
    match run_step(handle, &padded(&[0x0c, 0x02, 0x03, 0x01, 0x00, 0x06], 52), 1500, &parse, Part::default())? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_cloud2(handle: &HidHandle, len: usize) -> Result<Reading, String> {
    let p02 = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 8 || f[0] != 0x06 || f[1] != 0xff || f[2] != 0xbb || f[3] != 0x02 {
            return None;
        }
        Some(Part { capacity: Some(clamp_percent(f[7])), ..Part::default() })
    };
    let sofar = match run_step(handle, &padded(&[0x06, 0xff, 0xbb, 0x02, 0x00], len), 1500, &p02, Part::default())? {
        Some(p) => p,
        None => return Err("Гарнитура не отвечает".into()),
    };
    let p03 = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 8 || f[0] != 0x06 || f[1] != 0xff || f[2] != 0xbb || f[3] != 0x03 {
            return None;
        }
        Some(Part { charging: Some(f[4] == 1), ..Part::default() })
    };
    match run_step(handle, &padded(&[0x06, 0xff, 0xbb, 0x03, 0x00], len), 1500, &p03, sofar)? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_flight2(handle: &HidHandle) -> Result<Reading, String> {
    let parse = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 4 {
            return None;
        }
        if f[0] == 0x51 && f[1] == 0x02 && (1..=100).contains(&f[2]) {
            return Some(Part { capacity: Some(f[2]), charging: Some(f[3] == 1), ..Part::default() });
        }
        if f[0] == 0xfb && f[1] == 0x13 && (1..=100).contains(&f[3]) {
            return Some(Part { capacity: Some(f[3]), ..Part::default() });
        }
        None
    };
    match run_step(handle, &[0x50, 0x02], 1500, &parse, Part::default())? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_core(handle: &HidHandle, ch: &HidChannel) -> Result<Reading, String> {
    let req = padded(&[0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01, 0x04, 0xf0, 0x0c], 64);
    let parse = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 13 || f[0] != 0xff || f[1] != 0x12 || f[3] != 0xfe {
            return None;
        }
        let mv = f[11] as i32 | ((f[12] as i32) << 8);
        if mv < MV_MIN || mv > MV_MAX {
            return if mv == 0 { Some(Part { offline: true, ..Part::default() }) } else { None };
        }
        Some(Part {
            capacity: Some(from_voltage(mv as u16, &CLOUD_FLIGHT_CURVE)),
            charging: Some(f[9] == 0x05),
            voltage: Some(mv as u16),
            ..Part::default()
        })
    };
    match run_feature(handle, ch, &req, 20, 8, &parse, Part::default())? {
        Some(p) => to_reading(p),
        None => Err("Гарнитура не отвечает".into()),
    }
}

fn read_alpha2(handle: &HidHandle) -> Result<Reading, String> {
    // 0x52 0x01 → 53 01 <online != 0>
    let p1 = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 3 || f[0] != 0x53 || f[1] != 0x01 {
            return None;
        }
        if f[2] != 0 {
            Some(Part::default())
        } else {
            Some(Part { offline: true, ..Part::default() })
        }
    };
    let sofar = match run_step(handle, &padded(&[0x52, 0x01], 64), 1500, &p1, Part::default())? {
        Some(p) => p,
        None => return Err("Устройство не отвечает".into()),
    };
    if sofar.offline {
        return Err("Устройство выключено или спит".into());
    }
    // 0x50 0x02 → 51 02 <level 1..100> <charging == 1>
    let p2 = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 4 || f[0] != 0x51 || f[1] != 0x02 || !(1..=100).contains(&f[2]) {
            return None;
        }
        Some(Part { capacity: Some(f[2]), charging: Some(f[3] == 1), ..Part::default() })
    };
    match run_step(handle, &padded(&[0x50, 0x02], 64), 1500, &p2, sofar)? {
        Some(p) => to_reading(p),
        None => Err("Устройство не отвечает".into()),
    }
}

fn read_dart(handle: &HidHandle) -> Result<Reading, String> {
    let parse = |f: &[u8], _: Part| -> Option<Part> {
        if f.len() < 6 || f[0] != 0x51 || !(1..=100).contains(&f[4]) {
            return None;
        }
        Some(Part { capacity: Some(f[4]), charging: Some(f[5] == 1), ..Part::default() })
    };
    match run_step(handle, &padded(&[0x00, 0x51], 65), 1500, &parse, Part::default())? {
        Some(p) => to_reading(p),
        None => Err("Мышь не отвечает".into()),
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some((proto, _)) = plan(dev) else { return Err("Неподдерживаемое устройство HyperX".into()) };

    // Channels to try: explicit for most protocols, or the vendor collections in preference order.
    let channels: Vec<&HidChannel> = match proto {
        Proto::AlphaWireless | Proto::Flight => vendor_channels(dev),
        Proto::FlightS | Proto::Cloud3S => find_channel(dev, if proto == Proto::Cloud3S { 0x01c0 } else { 0xff13 }, Some(0x01)).into_iter().collect(),
        Proto::Cloud3 => find_channel(dev, 0xff13, Some(0x01)).into_iter().chain(vendor_channels(dev)).collect(),
        Proto::Cloud2 { .. } | Proto::Flight2 => find_channel(dev, 0xff90, Some(if proto == Proto::Flight2 { 0xff00 } else { 0x0303 })).into_iter().collect(),
        Proto::Core => find_channel(dev, 0xff00, Some(0x01)).into_iter().collect(),
        Proto::Alpha2 => {
            let preferred = if dev.vendor_id == HP && dev.product_id == 0x08be {
                find_channel(dev, 0xff13, Some(0xff00))
            } else {
                find_channel(dev, 0xff00, Some(0x01))
            };
            preferred.into_iter().collect()
        }
        Proto::Dart => find_channel(dev, 0xff00, None).into_iter().chain(find_channel(dev, 0xff13, None)).collect(),
    };
    if channels.is_empty() {
        return Err("Нет подходящей HID-коллекции HyperX".into());
    }
    let mut last_error = "Устройство не отвечает".to_string();
    for ch in channels {
        let Ok(handle) = HidHandle::open(ch) else { continue };
        let result = match proto {
            Proto::AlphaWireless => read_alpha_wireless(&handle),
            Proto::Flight => read_flight(&handle),
            Proto::FlightS => read_flight_s(&handle),
            Proto::Cloud3 => read_cloud3(&handle),
            Proto::Cloud3S => read_cloud3_s(&handle),
            Proto::Cloud2 { len } => read_cloud2(&handle, len),
            Proto::Flight2 => read_flight2(&handle),
            Proto::Core => read_core(&handle, ch),
            Proto::Alpha2 => read_alpha2(&handle),
            Proto::Dart => read_dart(&handle),
        };
        match result {
            Ok(r) => return Ok(r),
            Err(e) => {
                if e.starts_with("Устройство выключено") || e.starts_with("Гарнитура выключена") {
                    return Err(e); // offline is a definite answer
                }
                last_error = e;
            }
        }
    }
    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyperx_curves() {
        assert_eq!(from_voltage(4000, &CLOUD_FLIGHT_CURVE), 100);
        assert_eq!(from_voltage(3975, &CLOUD_FLIGHT_CURVE), 100);
        assert_eq!(from_voltage(3900, &CLOUD_FLIGHT_CURVE), 80);
        assert_eq!(from_voltage(3800, &CLOUD_FLIGHT_CURVE), 50);
        assert_eq!(from_voltage(3674, &CLOUD_FLIGHT_CURVE), 17); // 3648 (8%) .. 3700 (25%)
        // below 3648 mV the curve continues linearly towards (0 mV, 0 %): 3000·8/3648 ≈ 6.6 → 7
        assert_eq!(from_voltage(3000, &CLOUD_FLIGHT_CURVE), 7);
        assert_eq!(from_voltage(0, &CLOUD_FLIGHT_CURVE), 0);
        assert!(4108 > CLOUD_FLIGHT_CHARGING_MV && 4107 == CLOUD_FLIGHT_CHARGING_MV);
    }

    #[test]
    fn hyperx_frames() {
        // Cloud Flight answer: len 20, mv at bytes 3-4 (big endian)
        let f = |mv: u16| {
            let mut v = vec![0u8; 20];
            v[3] = (mv >> 8) as u8;
            v[4] = (mv & 0xff) as u8;
            v
        };
        let mv = 3900u16;
        let frame = f(mv);
        assert_eq!(frame[3], 0x0f);
        assert_eq!(frame[4], 0x3c);
        assert_eq!(from_voltage(((frame[3] as u16) << 8) | frame[4] as u16, &CLOUD_FLIGHT_CURVE), 80);

        // Alpha step requests: 31 bytes, 21 bb <cmd>
        let r = alpha_request(0x0b);
        assert_eq!(r.len(), 31);
        assert_eq!(&r[..3], &[0x21, 0xbb, 0x0b]);
        // Cloud II step request
        assert_eq!(&padded(&[0x06, 0xff, 0xbb, 0x02, 0x00], 52)[..5], &[0x06, 0xff, 0xbb, 0x02, 0x00]);
        // Core feature request payload
        let core = padded(&[0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01, 0x04, 0xf0, 0x0c], 64);
        assert_eq!(core.len(), 64);
        assert_eq!(&core[..3], &[0xff, 0x07, 0x00]);
    }
}
