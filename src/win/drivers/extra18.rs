//! Next `table.js` block: Logitech headsets (G633/G933, G733, G533, G535, G PRO, PRO X Wireless — the
//! fixed-index HID++ voltage request; G321, G325, G522, G PRO X 2 on Logitech's 0xFFA0 Centurion
//! protocol), Astro A50 Gen 4 / Gen 5, EPOS BTD 800 and ASUS TUF Gaming H3 Wireless.
//!
//! The Logitech headsets live in the table in front of the general HID++ driver, so the poller checks
//! this module before `hidpp::channel_of`.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use super::tablerun::{self, padded, step, Out, Rule, RunError, Step, Via};
use std::cell::Cell;
use std::rc::Rc;

const LOGITECH: u16 = 0x046d;

// ---- voltage curves ([millivolts, percent], descending) ----

static G633_CURVE: [(u16, u8); 8] = [(4100, 100), (3950, 80), (3850, 60), (3750, 40), (3650, 20), (3500, 10), (3450, 5), (3300, 0)];
static G533_CURVE: [(u16, u8); 6] = [(4200, 100), (3850, 50), (3790, 30), (3750, 20), (3680, 5), (3330, 0)];
static G535_CURVE: [(u16, u8); 6] = [(4175, 100), (3817, 50), (3766, 30), (3730, 20), (3664, 5), (3310, 0)];
static GPRO_CURVE: [(u16, u8); 6] = [(4150, 100), (3830, 50), (3780, 30), (3740, 20), (3670, 5), (3320, 0)];
static PRO_X_WIRELESS_CURVE: [(u16, u8); 21] = [
    (4102, 100), (4046, 95), (3993, 90), (3950, 85), (3916, 80), (3877, 75), (3838, 70), (3809, 65), (3789, 60),
    (3772, 55), (3759, 50), (3747, 45), (3736, 40), (3722, 35), (3707, 30), (3687, 25), (3661, 20), (3644, 15),
    (3549, 10), (3427, 5), (3293, 0),
];
static G733_0AFE: [(u16, u8); 21] = [
    (3871, 100), (3850, 95), (3836, 90), (3825, 85), (3814, 80), (3805, 75), (3797, 70), (3790, 65), (3783, 60),
    (3777, 55), (3768, 50), (3755, 45), (3745, 40), (3736, 35), (3725, 30), (3709, 25), (3688, 20), (3683, 15),
    (3678, 10), (3626, 5), (3460, 0),
];
static G733_0AB5: [(u16, u8); 21] = [
    (4175, 100), (4127, 95), (4086, 90), (4054, 85), (4001, 80), (3968, 75), (3944, 70), (3914, 65), (3875, 60),
    (3840, 55), (3818, 50), (3800, 45), (3783, 40), (3771, 35), (3759, 30), (3744, 25), (3725, 20), (3695, 15),
    (3675, 10), (3630, 5), (3341, 0),
];
static G733_0B1F: [(u16, u8); 21] = [
    (4107, 100), (4063, 95), (4024, 90), (3978, 85), (3961, 80), (3934, 75), (3902, 70), (3860, 65), (3837, 60),
    (3819, 55), (3804, 50), (3791, 45), (3780, 40), (3769, 35), (3752, 30), (3734, 25), (3719, 20), (3693, 15),
    (3681, 10), (3640, 5), (3309, 0),
];
use super::tablerun::{from_voltage, LI_ION};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    G633,
    G733Afe,
    G733Ab5,
    G733B1f,
    G533,
    G535,
    GPro,
    ProXWireless,
    G321,
    G325,
    G522,
    GProX2,
    Astro4,
    Astro5,
    Epos,
    AsusTufH3,
}

fn entry_of(dev: &HidDevice) -> Option<Entry> {
    let pid = dev.product_id;
    let e = match dev.vendor_id {
        LOGITECH => match pid {
            0x0a5c | 0x0a89 | 0x0a5b | 0x0a87 => Entry::G633,
            0x0afe => Entry::G733Afe,
            0x0ab5 => Entry::G733Ab5,
            0x0b1f => Entry::G733B1f,
            0x0a66 => Entry::G533,
            0x0ac4 => Entry::G535,
            0x0aa7 | 0x0aaa | 0x0afb | 0x0afc => Entry::GPro,
            0x0aba => Entry::ProXWireless,
            0x0b39 => Entry::G321,
            0x0b21 => Entry::G325,
            0x0b18 => Entry::G522,
            0x0af7 => Entry::GProX2,
            0x0b1c => Entry::Astro5,
            _ => return None,
        },
        0x9886 if pid == 0x002c => Entry::Astro4,
        0x1395 if pid == 0x0382 => Entry::Epos,
        0x0b05 if pid == 0x1963 => Entry::AsusTufH3,
        _ => return None,
    };
    Some(e)
}

pub fn matches(dev: &HidDevice) -> bool {
    entry_of(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    if entry_of(dev).is_some() {
        DeviceKind::Headset
    } else {
        DeviceKind::Other
    }
}

pub fn vendor_name(dev: &HidDevice) -> &'static str {
    match dev.vendor_id {
        LOGITECH => "Logitech",
        0x9886 => "Astro",
        0x1395 => "EPOS",
        0x0b05 => "ASUS",
        _ => "Аудио",
    }
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    Some(match entry_of(dev)? {
        Entry::G633 => ("Logitech G633, G933", false),
        Entry::G733Afe | Entry::G733Ab5 | Entry::G733B1f => ("Logitech G733", false),
        Entry::G533 => ("Logitech G533", false),
        Entry::G535 => ("Logitech G535", false),
        Entry::GPro => ("Logitech G PRO", false),
        Entry::ProXWireless => ("Logitech PRO X Wireless", false),
        Entry::G321 => ("Logitech G321", false),
        Entry::G325 => ("Logitech G325", false),
        Entry::G522 => ("Logitech G522", false),
        Entry::GProX2 => ("Logitech G PRO X 2", false),
        Entry::Astro4 => ("Astro A50 Gen 4", false),
        Entry::Astro5 => ("Astro A50 Gen 5", false),
        Entry::Epos => ("EPOS BTD 800", false),
        Entry::AsusTufH3 => ("ASUS TUF Gaming H3 Wireless", false),
    })
}

fn logitech_channel() -> Rule {
    tablerun::page_usage(0xff43, 0x0202)
}

fn logitech_centurion() -> Rule {
    Rule { page: Some(0xffa0), usage: Some(Some(0x01)), iface: Some(3), path: None }
}

fn rules(e: Entry) -> Vec<Rule> {
    match e {
        Entry::G633 | Entry::G733Afe | Entry::G733Ab5 | Entry::G733B1f | Entry::GPro | Entry::ProXWireless => vec![logitech_channel()],
        Entry::G533 => vec![Rule { page: Some(0xff43), usage: Some(Some(0x0202)), iface: Some(3), path: None }],
        Entry::G535 => vec![logitech_channel(), Rule { page: Some(0x0c), usage: Some(Some(0x01)), iface: Some(3), path: None }],
        Entry::G321 => vec![Rule { page: Some(0xff00), usage: Some(Some(0x0212)), iface: Some(3), path: None }],
        Entry::G325 | Entry::G522 | Entry::GProX2 => vec![logitech_centurion()],
        Entry::Astro4 => vec![tablerun::page_usage(0xff32, 0x74)],
        Entry::Astro5 => vec![tablerun::page_any(0xff32)],
        Entry::Epos => vec![tablerun::page_usage(0xffff, 0x01)],
        Entry::AsusTufH3 => Vec::new(), // every vendor collection (>= 0xFF00)
    }
}

// ---- parsers / steps ----

/// `11 ff <cmd0> <cmd1>` (20 bytes) on the HID++ long collection: reply `11 .. <cmd0> <cmd1> <mv hi> <mv lo> <status>`.
fn hidpp_voltage_parse(f: &[u8], cmd: [u8; 2], points: &[(u16, u8)]) -> Option<Out> {
    if f.len() < 7 || f[0] != 0x11 {
        return None;
    }
    // an error answer is the headset being offline (it repeats the request's index and function)
    if f[2] == 0xff {
        return if f[3] == cmd[0] && f[4] == cmd[1] { Some(Out::Offline) } else { None };
    }
    if f[2] != cmd[0] || f[3] != cmd[1] {
        return None;
    }
    let mv = ((f[4] as u16) << 8) | f[5] as u16;
    if mv < points[points.len() - 1].0 {
        return Some(Out::Offline);
    }
    Some(Out::fields(Some(from_voltage(mv, points)), Some(f[6] == 0x03), Some(mv)))
}

fn hidpp_voltage_step(cmd: [u8; 2], points: &'static [(u16, u8)]) -> Step {
    let mut req = vec![0u8; 20];
    req[0] = 0x11;
    req[1] = 0xff;
    req[2] = cmd[0];
    req[3] = cmd[1];
    step(Via::out(), req, move |f| hidpp_voltage_parse(f, cmd, points))
}

fn parse_g321(f: &[u8]) -> Option<Out> {
    if f.len() < 15 || f[0] != 0x27 || f[1] != 0x2b || f[2] != 0x00 || f[3] != 0x0b {
        return None;
    }
    if (1..=100).contains(&f[14]) {
        Some(Out::cap(f[14], None))
    } else {
        None
    }
}

fn parse_g325(f: &[u8]) -> Option<Out> {
    if f.len() < 14 || f[0] != 0x50 || f[1] != 0x23 || f[2] != 0x0b || f[5] != 0x10 || f[9] != 0x07 {
        return None;
    }
    if (1..=100).contains(&f[12]) {
        Some(Out::cap(f[12], Some(f[13] == 0x02)))
    } else {
        None
    }
}

fn parse_g522_battery(f: &[u8]) -> Option<Out> {
    if f.len() < 12 || f[0] != 0x50 || f[1] != 0x23 || f[4] != 0x03 || f[5] != 0x10 {
        return None;
    }
    if f[9] != 0x00 || f[10] != 0x0a || f[11] == 0 {
        return None;
    }
    Some(Out::cont())
}

fn parse_g522_level(f: &[u8], battery: u8) -> Option<Out> {
    if f.len() < 14 || f[0] != 0x50 || f[1] != 0x23 || f[4] != 0x03 || f[5] != 0x10 {
        return None;
    }
    if f[9] != battery || f[10] != 0x0a || !(1..=100).contains(&f[11]) {
        return None;
    }
    Some(Out::cap(f[11], Some(f[13] == 1 || f[13] == 2)))
}

fn parse_gprox2_first(f: &[u8]) -> Option<Out> {
    if f.len() < 11 || f[0] != 0x51 {
        return None;
    }
    if f[1] == 0x05 && f[4] == 0x00 && f[6] == 0x00 {
        return Some(Out::Offline);
    }
    if f[3] != 0x03 || f[4] != 0x10 || f[8] != 0x00 || f[9] != 0x0a || f[10] == 0 {
        return None;
    }
    Some(Out::cont())
}

fn parse_gprox2_level(f: &[u8], battery: u8) -> Option<Out> {
    if f.len() < 13 || f[0] != 0x51 {
        return None;
    }
    if f[1] == 0x05 && f[4] == 0x00 && f[6] == 0x00 {
        return Some(Out::Offline);
    }
    if f[3] != 0x03 || f[4] != 0x10 || f[8] != battery || f[9] != 0x0a || !(1..=100).contains(&f[10]) {
        return None;
    }
    Some(Out::cap(f[10], Some(f[12] == 1 || f[12] == 2)))
}

fn parse_gprox2_fallback(f: &[u8]) -> Option<Out> {
    if f.len() < 13 || f[0] != 0x51 {
        return None;
    }
    if f[1] == 0x05 && f[6] == 0x00 {
        return Some(Out::Offline);
    }
    if f[1] != 0x0b || f[8] != 0x04 || !(1..=100).contains(&f[10]) {
        return None;
    }
    Some(Out::cap(f[10], Some(f[12] == 0x02)))
}

fn parse_astro4_online(f: &[u8]) -> Option<Out> {
    if f.len() < 4 || f[0] != 0x02 || f[1] != 0x02 {
        return None;
    }
    Some(if f[3] & 0x02 != 0 { Out::cont() } else { Out::Offline })
}

fn parse_astro4_level(f: &[u8]) -> Option<Out> {
    if f.len() < 4 || f[0] != 0x02 || f[1] != 0x02 || (f[3] & 0x7f) <= 3 {
        return None;
    }
    Some(Out::cap((f[3] & 0x7f).min(100), Some(f[3] & 0x80 != 0)))
}

fn parse_astro5(f: &[u8]) -> Option<Out> {
    if f.len() < 9 || f[0] != 0x02 || f[1] != 0x0c || f[4] != 0x06 {
        return None;
    }
    Some(Out::cap(f[6].min(100), Some(f[8] != 0)))
}

/// CRC-8 (poly 0x07, init 0xFF) used by EPOS "Capricorn" datagrams.
fn epos_crc(bytes: &[u8]) -> u8 {
    let mut c: u8 = 0xff;
    for &b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

fn epos_request() -> Vec<u8> {
    let body = [0x12u8, 0x00, 0x03, 0x00];
    let crc = epos_crc(&body);
    let mut v = vec![0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x04, 0x00, crc, 0x00];
    v.extend_from_slice(&body);
    v
}

fn parse_epos(f: &[u8]) -> Option<Out> {
    if f.len() < 19 || f[0] != 0x01 || f[1] != 0xeb || f[2] != 0xfe {
        return None;
    }
    let length = f[9] as usize | ((f[10] as usize) << 8);
    if length < 4 || 13 + length > f.len() || f[13] != 0x12 || f[14] != 0 || f[15] != 0x03 || f[16] != 0 {
        return None;
    }
    if f[5] == 0x05 && f[6] == 0x30 {
        return Some(Out::Offline);
    }
    if length < 6 || f[7] != 4 || epos_crc(&f[13..13 + length]) != f[11] || f[17] > 100 {
        return None;
    }
    Some(Out::cap(f[17], None))
}

fn parse_asus_tuf_h3(f: &[u8]) -> Option<Out> {
    if f.len() < 13 || f[0] != 0xff || f[1] != 0x12 || f[3] != 0xfe || f[9] == 0x0a {
        return None;
    }
    let mv = f[11] as i32 | ((f[12] as i32) << 8);
    if !(2500..=4500).contains(&mv) {
        return if mv == 0 { Some(Out::Offline) } else { None };
    }
    let pct = from_voltage(mv as u16, &LI_ION) as i32;
    let cap = ((pct + 24) / 25 * 25).min(100) as u8;
    Some(Out::fields(Some(cap), Some(f[9] == 0x05), Some(mv as u16)))
}

fn read_entry(e: Entry, ch: &HidChannel, handle: &HidHandle) -> Result<Reading, RunError> {
    match e {
        Entry::G633 => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x08, 0x0a], &G633_CURVE)]),
        Entry::G733Afe => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x08, 0x0a], &G733_0AFE)]),
        Entry::G733Ab5 => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x08, 0x0a], &G733_0AB5)]),
        Entry::G733B1f => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x08, 0x0a], &G733_0B1F)]),
        Entry::G533 => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x07, 0x01], &G533_CURVE)]),
        Entry::G535 => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x05, 0x0d], &G535_CURVE)]),
        Entry::GPro => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x06, 0x0d], &GPRO_CURVE)]),
        Entry::ProXWireless => tablerun::run_steps(handle, ch, &[hidpp_voltage_step([0x06, 0x0d], &PRO_X_WIRELESS_CURVE)]),
        Entry::G321 => {
            let steps = [step(Via::feat_in_ms(800), padded(&[0x24, 0x2b, 0x00], 67), parse_g321)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::G325 => {
            let steps = [step(Via::out(), padded(&[0x50, 0x23, 0x0b, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x07, 0x0a], 64), parse_g325)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::G522 => {
            let battery = Rc::new(Cell::new(0u8));
            let bset = battery.clone();
            let first = step(Via::out(), padded(&[0x50, 0x23, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64), move |f| {
                let out = parse_g522_battery(f)?;
                bset.set(f[11]);
                Some(out)
            });
            match tablerun::exec_step(handle, ch, &first)? {
                Out::Offline => return Err(RunError::Offline),
                Out::Fail(m) => return Err(RunError::Fail(m)),
                Out::Reading { .. } => {}
            }
            let b = battery.get();
            if b == 0 {
                return Err(RunError::Fail(tablerun::NO_LEVEL_YET.into()));
            }
            let second = step(Via::out(), padded(&[0x50, 0x23, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, b, 0x0a], 64), move |f| parse_g522_level(f, b));
            tablerun::run_steps(handle, ch, &[second])
        }
        Entry::GProX2 => {
            let battery = Rc::new(Cell::new(0u8));
            let bset = battery.clone();
            let first = step(Via::out(), padded(&[0x51, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64), move |f| {
                let out = parse_gprox2_first(f)?;
                bset.set(f[10]);
                Some(out)
            });
            let primary = (|| -> Result<Reading, RunError> {
                match tablerun::exec_step(handle, ch, &first)? {
                    Out::Offline => return Err(RunError::Offline),
                    Out::Fail(m) => return Err(RunError::Fail(m)),
                    Out::Reading { .. } => {}
                }
                let b = battery.get();
                if b == 0 {
                    return Err(RunError::Fail(tablerun::NO_LEVEL_YET.into()));
                }
                let second = step(Via::out(), padded(&[0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, b, 0x0a], 64), move |f| parse_gprox2_level(f, b));
                tablerun::run_steps(handle, ch, &[second])
            })();
            match primary {
                Ok(r) => Ok(r),
                Err(RunError::NoAnswer) => {
                    let fallback = [step(Via::out(), padded(&[0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x04, 0x0a], 64), parse_gprox2_fallback)];
                    tablerun::run_steps(handle, ch, &fallback)
                }
                Err(e) => Err(e),
            }
        }
        Entry::Astro4 => {
            let steps = [
                step(Via::out(), padded(&[0x02, 0x54, 0x00], 64), parse_astro4_online),
                step(Via::out(), padded(&[0x02, 0x7c, 0x00], 64), parse_astro4_level),
            ];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Astro5 => {
            let steps = [step(Via::out(), padded(&[0x02, 0x0c, 0x03, 0x00, 0x06, 0x0c], 64), parse_astro5)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Epos => {
            let steps = [step(Via::out(), epos_request(), parse_epos)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::AsusTufH3 => {
            let steps = [step(Via::feat(0xff, 64, 50, 4), padded(&[0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01], 64), parse_asus_tuf_h3)];
            tablerun::run_steps(handle, ch, &steps)
        }
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(e) = entry_of(dev) else { return Err("Неподдерживаемое устройство".into()) };
    let rules = rules(e);
    tablerun::read_channels(dev, &rules, &|_, ch, handle| read_entry(e, ch, handle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(o: Option<Out>) -> Reading {
        match o {
            Some(Out::Reading { capacity, charging, voltage_mv }) => Reading {
                capacity: capacity.unwrap_or(0),
                charging,
                voltage_mv,
            },
            _ => panic!("expected a reading"),
        }
    }

    #[test]
    fn voltage_interpolation() {
        // exact points, between points, above the top and below the bottom
        assert_eq!(from_voltage(4150, &LI_ION), 100);
        assert_eq!(from_voltage(4200, &LI_ION), 100);
        assert_eq!(from_voltage(4000, &LI_ION), 85);
        assert_eq!(from_voltage(3950, &LI_ION), 78); // 70 + 50*(85-70)/100 = 77.5 → 78
        assert_eq!(from_voltage(3320, &LI_ION), 0);
        assert_eq!(from_voltage(3000, &LI_ION), 0);
        assert_eq!(from_voltage(3766, &PRO_X_WIRELESS_CURVE), 53);
        // G733 curves: own points
        assert_eq!(from_voltage(3850, &G733_0AFE), 95);
        assert_eq!(from_voltage(4000, &G733_0AB5), 80);
        // TUF H3 rounds up to 25 % steps: 3950 mV → 78 % → 100 %, 3720 → ~44 % → 50 %
        let cap = |mv: u16| {
            let pct = from_voltage(mv, &LI_ION) as i32;
            ((pct + 24) / 25 * 25).min(100) as u8
        };
        assert_eq!(cap(3950), 100);
        assert_eq!(cap(3720), 50);
        assert_eq!(cap(3400), 25);
    }

    #[test]
    fn hidpp_voltage_reply() {
        // 11 <dev> <cmd0> <cmd1> <mv hi> <mv lo> <status>
        let f = [0x11u8, 0xff, 0x08, 0x0a, 0x0f, 0x3a, 0x03]; // 3898 mV, charging
        let r = reading(hidpp_voltage_parse(&f, [0x08, 0x0a], &G633_CURVE));
        assert_eq!(r.voltage_mv, Some(3898));
        assert_eq!(r.charging, Some(true));
        assert_eq!(r.capacity, from_voltage(3898, &G633_CURVE));
        // HID++ error reply for the same feature/function → offline; for another one → ignored
        assert!(matches!(hidpp_voltage_parse(&[0x11, 0xff, 0xff, 0x08, 0x0a, 0, 0], [0x08, 0x0a], &G633_CURVE), Some(Out::Offline)));
        assert!(hidpp_voltage_parse(&[0x11, 0xff, 0xff, 0x07, 0x01, 0, 0], [0x08, 0x0a], &G633_CURVE).is_none());
        // another feature's traffic is ignored; voltage below the curve is offline
        assert!(hidpp_voltage_parse(&[0x11, 0xff, 0x07, 0x01, 0x0f, 0x3a, 0x03], [0x08, 0x0a], &G633_CURVE).is_none());
        assert!(matches!(hidpp_voltage_parse(&[0x11, 0xff, 0x08, 0x0a, 0x0c, 0x00, 0x00], [0x08, 0x0a], &G633_CURVE), Some(Out::Offline)));
    }

    #[test]
    fn centurion_and_other_parses() {
        // G321
        let mut g = vec![0u8; 16];
        g[..4].copy_from_slice(&[0x27, 0x2b, 0x00, 0x0b]);
        g[14] = 64;
        assert_eq!(reading(parse_g321(&g)).capacity, 64);
        g[14] = 0;
        assert!(parse_g321(&g).is_none());

        // G325
        let mut p = vec![0u8; 15];
        p[..3].copy_from_slice(&[0x50, 0x23, 0x0b]);
        p[5] = 0x10;
        p[9] = 0x07;
        p[12] = 55;
        p[13] = 0x02;
        let r = reading(parse_g325(&p));
        assert_eq!((r.capacity, r.charging), (55, Some(true)));

        // G522: first reply carries the battery index in byte 11
        let mut a = vec![0u8; 13];
        a[..3].copy_from_slice(&[0x50, 0x23, 0x0a]);
        a[4] = 0x03;
        a[5] = 0x10;
        a[9] = 0x00;
        a[10] = 0x0a;
        a[11] = 0x05;
        assert!(matches!(parse_g522_battery(&a), Some(Out::Reading { .. })));
        let mut b = vec![0u8; 14];
        b[..3].copy_from_slice(&[0x50, 0x23, 0x08]);
        b[4] = 0x03;
        b[5] = 0x10;
        b[9] = 0x05;
        b[10] = 0x0a;
        b[11] = 70;
        b[13] = 1;
        let r = reading(parse_g522_level(&b, 5));
        assert_eq!((r.capacity, r.charging), (70, Some(true)));
        assert!(parse_g522_level(&b, 4).is_none());

        // G PRO X 2: 51 0A first, 51 08 second, 51 08 04 fallback
        let mut x = vec![0u8; 11];
        x[0] = 0x51;
        x[1] = 0x0a;
        x[3] = 0x03;
        x[4] = 0x10;
        x[9] = 0x0a;
        x[10] = 0x04;
        assert!(matches!(parse_gprox2_first(&x), Some(Out::Reading { .. })));
        let off = [0x51u8, 0x05, 0, 0, 0x00, 0, 0x00, 0, 0, 0, 0];
        assert!(matches!(parse_gprox2_first(&off), Some(Out::Offline)));
        let mut y = vec![0u8; 13];
        y[0] = 0x51;
        y[3] = 0x03;
        y[4] = 0x10;
        y[8] = 0x04;
        y[9] = 0x0a;
        y[10] = 80;
        y[12] = 2;
        let r = reading(parse_gprox2_level(&y, 4));
        assert_eq!((r.capacity, r.charging), (80, Some(true)));
        let fb = [0x51, 0x0b, 0, 0, 0, 0, 0, 0, 0x04, 0, 60, 0, 0x02];
        let r = reading(parse_gprox2_fallback(&fb));
        assert_eq!((r.capacity, r.charging), (60, Some(true)));
    }

    #[test]
    fn astro_epos_tuf_frames() {
        // Astro A50 Gen 4
        assert!(matches!(parse_astro4_online(&[0x02, 0x02, 0, 0x02]), Some(Out::Reading { .. })));
        assert!(matches!(parse_astro4_online(&[0x02, 0x02, 0, 0x01]), Some(Out::Offline)));
        let r = reading(parse_astro4_level(&[0x02, 0x02, 0, 0x80 | 60]));
        assert_eq!((r.capacity, r.charging), (60, Some(true)));
        assert!(parse_astro4_level(&[0x02, 0x02, 0, 3]).is_none());

        // Astro A50 Gen 5
        let mut g = vec![0u8; 9];
        g[..2].copy_from_slice(&[0x02, 0x0c]);
        g[4] = 0x06;
        g[6] = 120;
        g[8] = 1;
        let r = reading(parse_astro5(&g));
        assert_eq!((r.capacity, r.charging), (100, Some(true)));

        // EPOS: reply 01 EB FE 01 .. 04 00 04 00 04 00 <crc> 00 12 00 03 00 <level>
        let body = [0x12u8, 0x00, 0x03, 0x00];
        let crc = epos_crc(&body);
        assert_eq!(crc, epos_crc(&epos_request()[13..17]));
        let mut e = vec![0u8; 20];
        e[..3].copy_from_slice(&[0x01, 0xeb, 0xfe]);
        e[7] = 4;
        e[9] = 6;
        e[10] = 0;
        e[13..17].copy_from_slice(&body);
        e[17] = 73;
        // the reply's CRC covers the whole 6-byte body (12 00 03 00 <level> <flags>)
        e[11] = epos_crc(&e[13..19]);
        let r = reading(parse_epos(&e));
        assert_eq!(r.capacity, 73);
        // bad CRC ignored; good CRC with 05 30 = offline
        e[11] ^= 1;
        assert!(parse_epos(&e).is_none());
        e[11] ^= 1;
        e[5] = 0x05;
        e[6] = 0x30;
        assert!(matches!(parse_epos(&e), Some(Out::Offline)));

        // ASUS TUF Gaming H3 Wireless: 12 .. FE, mv little-endian, 05 = charging
        let mut t = vec![0u8; 13];
        t[..2].copy_from_slice(&[0xff, 0x12]);
        t[3] = 0xfe;
        t[9] = 0x05;
        t[11] = 0x10;
        t[12] = 0x0e; // 3600 mV
        let r = reading(parse_asus_tuf_h3(&t));
        assert_eq!(r.capacity, 25); // 3600 mV → 20 % → rounded up to the next 25 % step
        assert_eq!(r.charging, Some(true));
        assert_eq!(r.voltage_mv, Some(3600));
        t[9] = 0x0a; // charging frames ignored by this parser
        assert!(parse_asus_tuf_h3(&t).is_none());
    }
}
