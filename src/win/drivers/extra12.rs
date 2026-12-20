//! SteelSeries block from the original Battery Hub's `table.js`: Arctis 1 / 7 / 7+ / 9, Nova 3P/5,
//! Nova 7, Nova Pro Wireless, Nova Pro Omni / Nova Elite, Arctis GameBuds, Apex Pro Wireless (and
//! TKL cable), Aerox 3 Wireless Gen 2 (+ cable), Rival 650 Wireless (+ cable), Rival Pro, Rival 3
//! Wireless, Aerox and Prime Wireless (+ cable). Each entry keeps the table's request/parse logic.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const SS: u16 = 0x1038;
const NOVA_DISCRETE_LEVELS: [u16; 6] = [0x2202, 0x2206, 0x220a, 0x223a, 0x227a, 0x22a4];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Proto {
    Arctis1,
    Arctis7,
    Arctis7Plus,
    Arctis9,
    NovaWireless,
    Nova7,
    NovaProWireless,
    NovaProOmni,
    GameBuds,
    ApexPro,
    ApexProCable,
    Aerox3Gen2(u8),
    Rival650,
    Rival650Cable,
    RivalPro,
    Rival3,
    AeroxBattery(u8),
}

#[derive(Clone, Copy)]
struct Spec {
    proto: Proto,
    kind: DeviceKind,
    page: Option<u16>,
    usage: Option<u16>,
    iface: Option<u8>,
}

fn spec(dev: &HidDevice) -> Option<Spec> {
    if dev.vendor_id != SS {
        return None;
    }
    use DeviceKind::{Headset, Keyboard, Mouse};
    use Proto::*;
    let nova = |pid: u16, proto: Proto| -> Option<Spec> {
        Some(Spec { proto, kind: Headset, page: Some(0xffc0), usage: Some(0x01), iface: Some(3) })
            .filter(|_| pid != 0)
    };
    let s = match dev.product_id {
        // Arctis headsets
        0x12b3 | 0x12b6 | 0x12d5 | 0x12d7 => Spec { proto: Arctis1, kind: Headset, page: Some(0xff43), usage: Some(0x0202), iface: Some(3) },
        0x1252 | 0x1260 | 0x1280 | 0x12ad => Spec { proto: Arctis7, kind: Headset, page: Some(0xff43), usage: Some(0x0202), iface: Some(5) },
        0x220e | 0x2212 | 0x2216 | 0x2236 => nova(1, Arctis7Plus)?,
        0x12c2 | 0x12c4 => Spec { proto: Arctis9, kind: Headset, page: None, usage: None, iface: Some(0) },
        0x2269 | 0x226d | 0x2232 | 0x2253 | 0x2255 | 0x2264 => nova(1, NovaWireless)?,
        0x2202 | 0x2206 | 0x223a | 0x2258 | 0x227a | 0x227e | 0x229e | 0x22a1 | 0x22a4 | 0x22a5 | 0x22a9 | 0x22ad | 0x220a | 0x22a7 | 0x2298 => nova(1, Nova7)?,
        0x12e0 | 0x12e5 | 0x225d => Spec { proto: NovaProWireless, kind: Headset, page: Some(0xffc0), usage: Some(0x01), iface: Some(4) },
        0x2290 | 0x2244 => Spec { proto: NovaProOmni, kind: Headset, page: Some(0xffc0), usage: Some(0x01), iface: Some(3) },
        0x230a => nova(1, GameBuds)?,
        // Keyboards
        0x1644 | 0x1624 | 0x1630 => Spec { proto: ApexPro, kind: Keyboard, page: Some(0xffc0), usage: Some(0x01), iface: Some(3) },
        0x1646 | 0x1632 => Spec { proto: ApexProCable, kind: Keyboard, page: Some(0xffc0), usage: Some(0x01), iface: Some(3) },
        // Mice
        0x1890 => Spec { proto: Aerox3Gen2(0xd2), kind: Mouse, page: None, usage: None, iface: Some(3) },
        0x1892 => Spec { proto: Aerox3Gen2(0x92), kind: Mouse, page: None, usage: None, iface: Some(3) },
        0x1726 => Spec { proto: Rival650, kind: Mouse, page: None, usage: None, iface: Some(0) },
        0x172b => Spec { proto: Rival650Cable, kind: Mouse, page: None, usage: None, iface: Some(0) },
        0x1880 => Spec { proto: RivalPro, kind: Mouse, page: None, usage: None, iface: Some(2) },
        0x1830 | 0x1872 => Spec { proto: Rival3, kind: Mouse, page: None, usage: None, iface: Some(3) },
        0x1838 | 0x1878 | 0x1852 | 0x185c | 0x1860 | 0x1858 | 0x1874 | 0x1840 | 0x1848 => Spec { proto: AeroxBattery(0xd2), kind: Mouse, page: None, usage: None, iface: Some(3) },
        0x183a | 0x187a | 0x1854 | 0x185e | 0x1862 | 0x185a | 0x1876 | 0x1842 | 0x184a => Spec { proto: AeroxBattery(0x92), kind: Mouse, page: None, usage: None, iface: Some(3) },
        _ => return None,
    };
    Some(s)
}

pub fn matches(dev: &HidDevice) -> bool {
    spec(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    spec(dev).map(|s| s.kind).unwrap_or(DeviceKind::Other)
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    let s = spec(dev)?;
    use Proto::*;
    let wired = matches!(s.proto, Aerox3Gen2(0x92) | Rival650Cable | ApexProCable | AeroxBattery(0x92));
    let name = match s.proto {
        Arctis1 => "SteelSeries Arctis 1",
        Arctis7 => "SteelSeries Arctis 7",
        Arctis7Plus => "SteelSeries Arctis 7+",
        Arctis9 => "SteelSeries Arctis 9",
        NovaWireless => "SteelSeries Arctis Nova 3P/5",
        Nova7 => "SteelSeries Arctis Nova 7",
        NovaProWireless => "SteelSeries Arctis Nova Pro Wireless",
        NovaProOmni => "SteelSeries Arctis Nova Pro Omni, Nova Elite",
        GameBuds => "SteelSeries Arctis GameBuds",
        ApexPro | ApexProCable => "SteelSeries Apex Pro Wireless",
        Aerox3Gen2(_) => "SteelSeries Aerox 3 Wireless Gen 2",
        Rival650 | Rival650Cable => "SteelSeries Rival 650 Wireless",
        RivalPro => "SteelSeries Rival Pro",
        Rival3 => "SteelSeries Rival 3 Wireless",
        AeroxBattery(_) => "SteelSeries Aerox and Prime Wireless",
    };
    Some((name, wired))
}

/// Linear scale clamped to 0..=100, rounded (the table's `scale`).
pub fn scale(v: u8, min: u8, max: u8) -> u8 {
    if max == min {
        return v.min(100);
    }
    let pct = (v as f32 - min as f32) * 100.0 / (max as f32 - min as f32);
    pct.clamp(0.0, 100.0).round() as u8
}

fn clamp_percent(v: u8) -> u8 {
    v.min(100)
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

type Parse<'a> = &'a dyn Fn(&[u8]) -> Option<Result<Reading, ()>>; // Ok(reading) | Err(()) = offline

fn exchange(handle: &HidHandle, request: &[u8], parse: Parse) -> Result<Option<Result<Reading, ()>>, String> {
    handle.drain();
    handle.write(request, 400)?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(r) = parse(&f) {
                return Ok(Some(r));
            }
        }
    }
    Ok(None)
}

const OFFLINE_MSG: &str = "Устройство выключено или спит";

fn finish(res: Result<Option<Result<Reading, ()>>, String>) -> Result<Reading, String> {
    match res? {
        Some(Ok(r)) => Ok(r),
        Some(Err(())) => Err(OFFLINE_MSG.into()),
        None => Err("Устройство не отвечает".into()),
    }
}

fn parse_aerox_battery(f: &[u8]) -> Option<Result<Reading, ()>> {
    if f.len() < 2 {
        return None;
    }
    let level = ((f[1] & 0x7f) as i32 - 1) * 5;
    if !(0..=100).contains(&level) {
        return Some(Err(()));
    }
    Some(Ok(Reading::new(level as u8, Some(f[1] & 0x80 != 0))))
}

fn run(proto: Proto, pid: u16, handle: &HidHandle) -> Result<Reading, String> {
    match proto {
        Proto::Arctis1 => finish(exchange(handle, &[0x06, 0x12], &|f| {
            if f.len() < 4 {
                return None;
            }
            Some(if f[2] == 0x01 { Err(()) } else { Ok(Reading::new(clamp_percent(f[3]), None)) })
        })),
        Proto::Arctis7 => finish(exchange(handle, &[0x06, 0x18], &|f| {
            if f.len() < 3 {
                return None;
            }
            Some(Ok(Reading::new(clamp_percent(f[2]), None)))
        })),
        Proto::Arctis7Plus => finish(exchange(handle, &[0x00, 0xb0], &|f| {
            if f.len() < 4 {
                return None;
            }
            Some(if f[1] == 0x01 { Err(()) } else { Ok(Reading::new(scale(f[2], 0, 4), Some(f[3] == 0x01))) })
        })),
        Proto::Arctis9 => finish(exchange(handle, &[0x00, 0x20], &|f| {
            if f.len() < 5 {
                return None;
            }
            Some(if f[4] == 0xff { Err(()) } else { Ok(Reading::new(scale(f[3], 0x64, 0x9a), Some(f[4] == 0x01))) })
        })),
        Proto::NovaWireless => finish(exchange(handle, &[0x00, 0xb0], &|f| {
            if f.len() < 5 {
                return None;
            }
            Some(if f[1] == 0x02 { Err(()) } else { Ok(Reading::new(clamp_percent(f[3]), Some(f[4] == 0x01))) })
        })),
        Proto::Nova7 => finish(exchange(handle, &[0x00, 0xb0], &|f| {
            if f.len() < 4 {
                return None;
            }
            if f[3] == 0x00 {
                return Some(Err(()));
            }
            let capacity = if NOVA_DISCRETE_LEVELS.contains(&pid) { scale(f[2], 0, 4) } else { clamp_percent(f[2]) };
            Some(Ok(Reading::new(capacity, Some(f[3] == 0x01 || f[3] == 0x02))))
        })),
        Proto::NovaProWireless => finish(exchange(handle, &[0x06, 0xb0], &|f| {
            if f.len() < 16 || f[0] != 0x06 || f[1] != 0xb0 {
                return None;
            }
            if f[15] == 0x01 {
                return Some(Err(()));
            }
            if f[6] > 8 {
                return None;
            }
            Some(Ok(Reading::new(scale(f[6], 0, 8), Some(f[15] == 0x02))))
        })),
        Proto::NovaProOmni => finish(exchange(handle, &padded(&[0x01, 0xb0], 64), &|f| {
            if f.len() < 16 || f[0] != 0x01 || f[1] != 0xb0 {
                return None;
            }
            if f[6] > 100 {
                return None;
            }
            if f[15] == 0x01 || f[6] == 0 {
                return Some(Err(()));
            }
            Some(Ok(Reading::new(f[6], Some(f[15] == 0x02))))
        })),
        Proto::GameBuds => finish(exchange(handle, &[0x00, 0xb0], &|f| {
            if f.len() < 7 || f[0] != 0xb0 {
                return None;
            }
            let buds: Vec<u8> = [(f[3], f[5]), (f[4], f[6])]
                .iter()
                .filter(|(state, level)| *state == 3 && (1..=100).contains(level))
                .map(|(_, level)| *level)
                .collect();
            Some(match buds.iter().min() {
                Some(&min) => Ok(Reading::new(min, Some(false))),
                None => Err(()),
            })
        })),
        Proto::ApexPro => {
            // step 1: online check (00 bc → bc 01 = online, otherwise offline)
            let step1 = exchange(handle, &padded(&[0x00, 0xbc], 65), &|f| {
                if f.len() < 2 || f[0] != 0xbc {
                    return None;
                }
                Some(if f[1] == 0x01 { Ok(Reading::new(0, None)) } else { Err(()) })
            })?;
            match step1 {
                Some(Err(())) => return Err(OFFLINE_MSG.into()),
                Some(Ok(_)) => {}
                None => return Err("Устройство не отвечает".into()),
            }
            // step 2: battery (00 d2 → d2 .. aerox level byte)
            finish(exchange(handle, &padded(&[0x00, 0xd2], 65), &|f| {
                if f.len() < 2 || f[0] != 0xd2 {
                    return None;
                }
                parse_aerox_battery(f)
            }))
        }
        Proto::ApexProCable => finish(exchange(handle, &padded(&[0x00, 0x92], 65), &|f| {
            if f.len() < 2 || f[0] != 0x92 {
                return None;
            }
            parse_aerox_battery(f)
        })),
        Proto::Aerox3Gen2(opcode) => finish(exchange(handle, &[0x00, opcode], &|f| {
            if f.len() < 3 || f[0] != opcode || f[2] == 0xff || f[2] > 100 {
                return None;
            }
            Some(if f[2] == 0 { Err(()) } else { Ok(Reading::new(f[2], Some(f[1] == 1))) })
        })),
        Proto::Rival650 => finish(exchange(handle, &[0x00, 0xaa, 0x01], &|f| {
            if f.len() < 3 {
                return None;
            }
            Some(if f[0] == 0 || f[0] > 100 { Err(()) } else { Ok(Reading::new(f[0], Some(f[2] != 0))) })
        })),
        Proto::Rival650Cable => finish(exchange(handle, &[0x00, 0xaa, 0x01], &|f| {
            if f.len() < 3 || f[0] == 0 || f[0] > 100 {
                return None;
            }
            Some(Ok(Reading::new(f[0], Some(f[2] != 0))))
        })),
        Proto::RivalPro => finish(exchange(handle, &[0x00, 0x92], &|f| {
            if f.len() < 3 || f[0] != 0x92 || !(1..=100).contains(&f[2]) {
                return None;
            }
            Some(Ok(Reading::new(f[2], None)))
        })),
        Proto::Rival3 => finish(exchange(handle, &[0x00, 0xaa, 0x01], &|f| {
            if f.len() < 3 {
                return None;
            }
            Some(if f[0] > 100 { Err(()) } else { Ok(Reading::new(f[0], Some(f[2] != 0))) })
        })),
        Proto::AeroxBattery(opcode) => finish(exchange(handle, &[0x00, opcode], &|f| {
            if f.len() < 2 {
                return None;
            }
            parse_aerox_battery(f)
        })),
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(s) = spec(dev) else { return Err("Неподдерживаемое устройство SteelSeries".into()) };
    let mut channels: Vec<&HidChannel> = Vec::new();
    if let Some(page) = s.page {
        if let Some(c) = dev.channels.iter().find(|c| c.usage_page == page && s.usage.map(|u| c.usage == u).unwrap_or(true)) {
            channels.push(c);
        }
    }
    if channels.is_empty() {
        if let Some(n) = s.iface {
            let needle = format!("mi_{:02x}", n);
            channels = dev.channels.iter().filter(|c| c.path.to_lowercase().contains(&needle)).collect();
        }
    }
    if channels.is_empty() {
        channels = dev.channels.iter().filter(|c| c.usage_page >= 0xff00).collect();
    }
    if channels.is_empty() {
        channels = dev.channels.iter().collect();
    }
    if channels.is_empty() {
        return Err("У устройства нет HID-коллекций".into());
    }
    let mut last_error = "Устройство не отвечает".to_string();
    for ch in channels {
        let Ok(handle) = HidHandle::open(ch) else { continue };
        match run(s.proto, dev.product_id, &handle) {
            Ok(r) => return Ok(r),
            Err(e) => {
                if e.starts_with("Устройство выключено") {
                    return Err(e);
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
    fn steelseries_helpers() {
        assert_eq!(scale(0, 0, 4), 0);
        assert_eq!(scale(2, 0, 4), 50);
        assert_eq!(scale(4, 0, 4), 100);
        assert_eq!(scale(5, 0, 4), 100);
        assert_eq!(scale(0x64, 0x64, 0x9a), 0);
        assert_eq!(scale(0x7f, 0x64, 0x9a), 50);
        assert_eq!(scale(0x9a, 0x64, 0x9a), 100);
        assert_eq!(scale(3, 0, 8), 38);

        // aeroxBattery: (f[1] & 0x7f - 1) * 5, bit 7 = charging
        assert_eq!(parse_aerox_battery(&[0, 0x80 | 11]).map(|r| r.unwrap()), Some(Reading::new(50, Some(true))));
        assert_eq!(parse_aerox_battery(&[0, 21]).map(|r| r.unwrap()), Some(Reading::new(100, Some(false))));
        assert_eq!(parse_aerox_battery(&[0, 0]), Some(Err(())));
        assert_eq!(parse_aerox_battery(&[0]), None);
        assert!(NOVA_DISCRETE_LEVELS.contains(&0x2206));
        assert!(!NOVA_DISCRETE_LEVELS.contains(&0x2258));
    }
}
