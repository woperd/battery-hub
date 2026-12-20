//! Corsair block from the original Battery Hub's `table.js`: Void Wireless v2 / HS80 MAX /
//! Virtuoso MAX, Slipstream receivers, K65 PLUS Wireless, Corsair wireless mice/keyboards on
//! cable, NIGHTSWORD v2, Virtuoso SE/XT, classic Void/Virtuoso, Void Wireless v2 cable, HS80 RGB /
//! Virtuoso XT cable and SABRE v3 PRO (+ cable).
//!
//! Two framings: "Bragi" (`02 <target> 02 <property> 00` on 0xFF42, reply `01 <id> 02 …` with
//! `f[3]` = status: 0 ok, 5 offline; battery = f[4] | f[5]<<8 in tenths of a percent) and SLIPSTREAM
//! v2 (`00 <endpoint> 01 01 02 0f`, reply `<endpoint> .. 01 02 <status> <lo> <hi>`).

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const CORSAIR: u16 = 0x1b1c;
const BRAGI_RECEIVER: u8 = 0x08;
const BRAGI_HEADSET: u8 = 0x09;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plan {
    VoidV2Max,
    SlipstreamReceiver,
    K65Plus,
    MiceCable,
    Nightsword,
    KeyboardsCable,
    VirtuosoSeXt,
    VoidVirtuoso,
    VoidV2Cable,
    Hs80Cable,
    Sabre,
    SabreCable,
}

fn plan(dev: &HidDevice) -> Option<Plan> {
    if dev.vendor_id != CORSAIR {
        return None;
    }
    Some(match dev.product_id {
        0x2a08 | 0x0a97 | 0x2a02 | 0x2a03 | 0x2a0f | 0x2a0c | 0x2a05 | 0x2a12 => Plan::VoidV2Max,
        0x1bdc | 0x1b7f | 0x1ba6 | 0x1b81 | 0x1b66 | 0x1b65 | 0x2b00 | 0x1b94 => Plan::SlipstreamReceiver,
        0x2b07 => Plan::K65Plus,
        0x1bb5 | 0x1bd6 | 0x1b80 | 0x1b7e | 0x1b4c | 0x1b5e | 0x1bb8 | 0x1bdb | 0x2b22 | 0x1bf1 | 0x2b08 | 0x1bf2 | 0x1bb2 | 0x2b32 | 0x2b2e | 0x1b98 => Plan::MiceCable,
        0x2b1c => Plan::Nightsword,
        0x2b02 | 0x2b10 | 0x2b11 | 0x2b23 | 0x1bab | 0x1bb6 | 0x2b04 => Plan::KeyboardsCable,
        0x0a3e | 0x0a3d | 0x0a40 | 0x0a64 | 0x0a6b | 0x0a3f => Plan::VirtuosoSeXt,
        0x1b1c | 0x1b27 | 0x0a14 | 0x0a16 | 0x0a17 | 0x0a1d | 0x0a1a | 0x1b2a | 0x1b23 | 0x1b29 | 0x0a55 | 0x0a51 | 0x0a52 | 0x0a38 | 0x0a4f | 0x0a2b | 0x0a75 | 0x0a56 => Plan::VoidVirtuoso,
        0x2a09 => Plan::VoidV2Cable,
        0x0a69 | 0x0a62 => Plan::Hs80Cable,
        0x2b42 => Plan::Sabre,
        0x2b43 => Plan::SabreCable,
        _ => return None,
    })
}

pub fn matches(dev: &HidDevice) -> bool {
    plan(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    match plan(dev) {
        Some(Plan::VoidV2Max | Plan::VirtuosoSeXt | Plan::VoidVirtuoso | Plan::VoidV2Cable | Plan::Hs80Cable) => DeviceKind::Headset,
        Some(Plan::K65Plus | Plan::KeyboardsCable) => DeviceKind::Keyboard,
        Some(_) => DeviceKind::Mouse,
        None => DeviceKind::Other,
    }
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    Some(match plan(dev)? {
        Plan::VoidV2Max => ("Corsair Void Wireless v2", false),
        Plan::SlipstreamReceiver => ("Corsair wireless mice", false),
        Plan::K65Plus => ("Corsair K65 PLUS Wireless (dongle)", false),
        Plan::MiceCable => ("Corsair wireless mice", true),
        Plan::Nightsword => ("Corsair wireless mice", true),
        Plan::KeyboardsCable => ("Corsair wireless keyboards", true),
        Plan::VirtuosoSeXt => ("Corsair HS80 RGB, Virtuoso XT", false),
        Plan::VoidVirtuoso => ("Corsair Void and Virtuoso", false),
        Plan::VoidV2Cable => ("Corsair Void Wireless v2", true),
        Plan::Hs80Cable => ("Corsair HS80 RGB, Virtuoso XT", true),
        Plan::Sabre => ("Corsair SABRE v3 PRO", false),
        Plan::SabreCable => ("Corsair SABRE v3 PRO", true),
    })
}

#[derive(Debug, Clone, PartialEq)]
enum StepOut {
    Continue,
    Offline,
    Reading(Reading),
}

fn bragi_battery(value: u16) -> Option<StepOut> {
    if (1..=1000).contains(&value) {
        let pct = (((value as f32) / 10.0).round() as u32).min(100) as u8;
        Some(StepOut::Reading(Reading::new(pct, None)))
    } else {
        None
    }
}

/// Bragi frame: `[prefix 00] 02 <target> 02 <property> 00` padded to 65 (with the 00 report id)
/// or 64 bytes; reply `01 <target-ish> 02 <status> <lo> <hi>`.
fn bragi_request(prefix_zero: bool, target: u8, property: u8) -> Vec<u8> {
    let mut v = Vec::new();
    if prefix_zero {
        v.push(0x00);
    }
    v.extend_from_slice(&[0x02, target, 0x02, property, 0x00]);
    let len = if prefix_zero { 65 } else { 64 };
    v.resize(len, 0);
    v
}

fn bragi_parse(f: &[u8], target: u8, battery: bool) -> Option<StepOut> {
    if f.len() < 6 || f[0] != 0x01 || f[2] != 0x02 {
        return None;
    }
    let expect_id = if target == BRAGI_HEADSET { 0x01 } else { 0x00 };
    if f[1] != expect_id {
        return if f[3] == 0x05 { Some(StepOut::Offline) } else { None };
    }
    if f[3] == 0x05 {
        return Some(StepOut::Offline);
    }
    if f[3] != 0x00 {
        return None;
    }
    if battery {
        bragi_battery(f[4] as u16 | ((f[5] as u16) << 8))
    } else {
        Some(StepOut::Continue)
    }
}

/// OLH frame: `[00, target, 02, property]` padded to 65 bytes; reply `<target-8> 02 <status>
/// <lo> <hi>` (status 0 ok with battery in bytes 3-4, 5 = offline).
fn olh_request(target: u8, property: u8) -> Vec<u8> {
    let mut v = vec![0x00, target, 0x02, property];
    v.resize(65, 0);
    v
}

fn olh_parse(f: &[u8], target: u8) -> Option<StepOut> {
    let source = target - 0x08;
    if f.len() < 5 || f[0] != source || f[1] != 0x02 {
        return None;
    }
    if f[2] == 0x05 {
        return Some(StepOut::Offline);
    }
    if f[2] == 0x00 {
        return bragi_battery(f[3] as u16 | ((f[4] as u16) << 8));
    }
    None
}

/// SLIPSTREAM v2 answer: `<endpoint> .. 01 02 <status> <lo> <hi>`.
fn slipstream_v2(f: &[u8], endpoint: u8) -> Option<StepOut> {
    if f.len() < 7 || f[0] != endpoint || f[2] != 0x01 || f[3] != 0x02 {
        return None;
    }
    if f[4] != 0x00 {
        return Some(StepOut::Offline);
    }
    bragi_battery(f[5] as u16 | ((f[6] as u16) << 8))
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

enum Outcome {
    Reading(Reading),
    Offline,
    NoAnswer,
}

fn run_step(handle: &HidHandle, request: &[u8], parse: &dyn Fn(&[u8]) -> Option<StepOut>) -> Result<Option<StepOut>, String> {
    handle.drain();
    handle.write(request, 400)?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(s) = parse(&f) {
                return Ok(Some(s));
            }
        }
    }
    Ok(None)
}

type Step = (Vec<u8>, Box<dyn Fn(&[u8]) -> Option<StepOut>>);

fn bragi(prefix_zero: bool, target: u8, property: u8, battery: bool) -> Step {
    (bragi_request(prefix_zero, target, property), Box::new(move |f: &[u8]| bragi_parse(f, target, battery)))
}

fn olh(target: u8, property: u8) -> Step {
    (olh_request(target, property), Box::new(move |f: &[u8]| olh_parse(f, target)))
}

fn run_steps(handle: &HidHandle, steps: &[Step]) -> Result<Outcome, String> {
    for (req, parse) in steps {
        match run_step(handle, req, parse.as_ref())? {
            None => return Ok(Outcome::NoAnswer),
            Some(StepOut::Offline) => return Ok(Outcome::Offline),
            Some(StepOut::Reading(r)) => return Ok(Outcome::Reading(r)),
            Some(StepOut::Continue) => continue,
        }
    }
    Ok(Outcome::NoAnswer)
}

fn to_result(o: Outcome) -> Result<Reading, String> {
    match o {
        Outcome::Reading(r) => Ok(r),
        Outcome::Offline => Err("Устройство выключено или спит".into()),
        Outcome::NoAnswer => Err("Устройство не отвечает".into()),
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(p) = plan(dev) else { return Err("Неподдерживаемое устройство Corsair".into()) };
    let channel = if p == Plan::VoidVirtuoso {
        dev.channels.iter().find(|c| c.usage_page == 0xffc5 && c.usage == 0x01)
    } else if p == Plan::SlipstreamReceiver {
        dev.channels.iter().find(|c| c.usage_page == 0xff42)
    } else {
        dev.channels.iter().find(|c| c.usage_page == 0xff42 && c.usage == 0x01)
    };
    let ch: &HidChannel = channel.ok_or_else(|| "Нет подходящей HID-коллекции Corsair".to_string())?;
    let handle = HidHandle::open(ch)?;

    match p {
        Plan::VoidV2Max => {
            let steps = [
                bragi(false, BRAGI_RECEIVER, 0x13, false),
                bragi(false, BRAGI_RECEIVER, 0x12, false),
                bragi(false, BRAGI_HEADSET, 0x12, false),
                bragi(false, BRAGI_HEADSET, 0x0f, true),
            ];
            to_result(run_steps(&handle, &steps)?)
        }
        Plan::SlipstreamReceiver => {
            let primary = [olh(BRAGI_HEADSET, 0x0f)];
            match run_steps(&handle, &primary)? {
                Outcome::NoAnswer => {
                    let fallback = [bragi(true, BRAGI_RECEIVER, 0x12, false), bragi(true, BRAGI_HEADSET, 0x0f, true)];
                    to_result(run_steps(&handle, &fallback)?)
                }
                other => to_result(other),
            }
        }
        Plan::K65Plus => to_result(run_steps(&handle, &[olh(BRAGI_HEADSET, 0x0f)])?),
        Plan::MiceCable | Plan::KeyboardsCable => {
            let primary = [olh(BRAGI_RECEIVER, 0x0f)];
            match run_steps(&handle, &primary)? {
                Outcome::NoAnswer => to_result(run_steps(&handle, &[bragi(true, BRAGI_RECEIVER, 0x0f, true)])?),
                other => to_result(other),
            }
        }
        Plan::Nightsword | Plan::SabreCable => {
            let req = padded(&[0x00, 0x00, 0x01, 0x01, 0x02, 0x0f], 65);
            match run_step(&handle, &req, &|f| slipstream_v2(f, 0x00))? {
                Some(o) => to_result(match o {
                    StepOut::Reading(r) => Outcome::Reading(r),
                    StepOut::Offline => Outcome::Offline,
                    StepOut::Continue => Outcome::NoAnswer,
                }),
                None => Err("Устройство не отвечает".into()),
            }
        }
        Plan::Sabre => {
            let req = padded(&[0x00, 0x01, 0x01, 0x01, 0x02, 0x0f], 513);
            match run_step(&handle, &req, &|f| slipstream_v2(f, 0x01))? {
                Some(StepOut::Reading(r)) => Ok(r),
                Some(StepOut::Offline) => Err("Устройство выключено или спит".into()),
                _ => Err("Устройство не отвечает".into()),
            }
        }
        Plan::VirtuosoSeXt => to_result(run_steps(&handle, &[bragi(false, BRAGI_HEADSET, 0x0f, true)])?),
        Plan::VoidV2Cable | Plan::Hs80Cable => to_result(run_steps(&handle, &[bragi(false, BRAGI_RECEIVER, 0x0f, true)])?),
        Plan::VoidVirtuoso => {
            let parse = |f: &[u8]| -> Option<StepOut> {
                if f.len() < 5 || f[0] != 100 {
                    return None;
                }
                if f[4] == 0 {
                    return Some(StepOut::Offline);
                }
                Some(StepOut::Reading(Reading {
                    capacity: (f[2] & 0x7f).min(100),
                    charging: Some(f[4] == 4 || f[4] == 5),
                    voltage_mv: None,
                }))
            };
            match run_step(&handle, &[0xc9, 0x64], &parse)? {
                Some(StepOut::Reading(r)) => Ok(r),
                Some(StepOut::Offline) => Err("Гарнитура выключена или спит".into()),
                _ => Err("Гарнитура не отвечает".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corsair_frames() {
        // bragi battery in tenths of a percent
        assert_eq!(bragi_battery(555), Some(StepOut::Reading(Reading::new(56, None))));
        assert_eq!(bragi_battery(999), Some(StepOut::Reading(Reading::new(100, None))));
        assert_eq!(bragi_battery(1), Some(StepOut::Reading(Reading::new(0, None))));
        assert_eq!(bragi_battery(0), None);
        assert_eq!(bragi_battery(1001), None);

        // bragi reply for the headset target: 01 01 02 00 <lo> <hi>
        let mut f = vec![0u8; 64];
        f[..6].copy_from_slice(&[0x01, 0x01, 0x02, 0x00, 0x2b, 0x02]); // 0x022b = 555 → 56 %
        assert_eq!(bragi_parse(&f, BRAGI_HEADSET, true), Some(StepOut::Reading(Reading::new(56, None))));
        f[3] = 0x05;
        assert_eq!(bragi_parse(&f, BRAGI_HEADSET, true), Some(StepOut::Offline));
        // non-battery step succeeds with "continue"
        f[3] = 0x00;
        assert_eq!(bragi_parse(&f, BRAGI_HEADSET, false), Some(StepOut::Continue));
        // wrong target id: ignored unless the status says offline
        let mut g = f.clone();
        g[1] = 0x00;
        assert_eq!(bragi_parse(&g, BRAGI_HEADSET, true), None);

        // OLH reply: source = target - 8, 02 <status> <lo> <hi>
        let mut o = vec![0u8; 8];
        o[..5].copy_from_slice(&[0x01, 0x02, 0x00, 0xf4, 0x01]); // 500 → 50 %
        assert_eq!(olh_parse(&o, BRAGI_HEADSET), Some(StepOut::Reading(Reading::new(50, None))));
        // SLIPSTREAM v2
        let s = [0x01, 0, 0x01, 0x02, 0x00, 0xc8, 0x00]; // 200 → 20 %
        assert_eq!(slipstream_v2(&s, 0x01), Some(StepOut::Reading(Reading::new(20, None))));
        let off = [0x00, 0, 0x01, 0x02, 0x01, 0, 0];
        assert_eq!(slipstream_v2(&off, 0x00), Some(StepOut::Offline));

        assert_eq!(bragi_request(false, BRAGI_HEADSET, 0x0f).len(), 64);
        assert_eq!(&bragi_request(true, BRAGI_RECEIVER, 0x12)[..6], &[0x00, 0x02, 0x08, 0x02, 0x12, 0x00]);
        assert_eq!(&olh_request(BRAGI_HEADSET, 0x0f)[..4], &[0x00, 0x09, 0x02, 0x0f]);
    }
}
