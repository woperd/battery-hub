//! Logitech HID++ 2.0 battery reading for mice and keyboards, through a receiver (Bolt, Unifying,
//! Lightspeed) or a direct connection. Feature numbers follow Linux's hid-logitech-hidpp.c.
//!
//! Long report: `11 <slot> <feature index> <function << 4 | software id> <params...>`
#![allow(dead_code)]

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidHandle};
use std::time::{Duration, Instant};

const LONG: u8 = 0x11;
const LONG_LENGTH: usize = 20;
pub const SOFTWARE_ID: u8 = 0x0b;
pub const ROOT_INDEX: u8 = 0x00;
const ERROR_INDEX: u8 = 0xff;
const OLD_ERROR_INDEX: u8 = 0x8f;
const DIRECT: u8 = 0xff;
pub const RECEIVER_SLOTS: [u8; 6] = [1, 2, 3, 4, 5, 6];

pub const DEVICE_INFO: u16 = 0x0003;
pub const UNIFIED_BATTERY: u16 = 0x1004;
pub const BATTERY_STATUS: u16 = 0x1000;
pub const BATTERY_VOLTAGE: u16 = 0x1001;

const REPLY_MS: u64 = 400;
const PROBE_MS: u64 = 260;

const UNIFIED_LEVELS: [(u8, u8); 4] = [(8, 100), (4, 50), (2, 20), (1, 5)];
const CELL_CURVE: [(u16, u8); 11] = [
    (4190, 100),
    (4060, 90),
    (3980, 80),
    (3920, 70),
    (3870, 60),
    (3830, 50),
    (3790, 40),
    (3760, 30),
    (3730, 20),
    (3690, 10),
    (3500, 0),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureKind {
    Unified,
    Status,
    Voltage,
}

#[derive(Clone, Debug)]
pub struct Route {
    pub slot: u8,
    pub feature_index: u8,
    pub fn_index: u8,
    pub kind: FeatureKind,
}

#[derive(Debug, Clone)]
pub enum HidppError {
    /// The device said it cannot be reached (off / asleep / other slot).
    Off,
    /// The device answered but refused this request.
    Refused(u8),
    /// No reply at all: empty slot, asleep device without error, or IR interference.
    Timeout,
    /// The device has not reported its level yet.
    Waiting,
    Io(String),
}

impl HidppError {
    /// How much a failure tells us: a refusal proves a device is there, silence proves the least.
    pub fn weight(&self) -> u8 {
        match self {
            HidppError::Refused(_) => 3,
            HidppError::Off => 2,
            HidppError::Timeout | HidppError::Waiting | HidppError::Io(_) => 1,
        }
    }

    pub fn message(&self) -> String {
        match self {
            HidppError::Off => "Устройство выключено или спит".into(),
            HidppError::Refused(code) => format!("Устройство отклонило запрос (код {code})"),
            HidppError::Timeout => "Устройство не отвечает".into(),
            HidppError::Waiting => "Устройство ещё не сообщило заряд".into(),
            HidppError::Io(s) => s.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum SlotProbe {
    Found(Route),
    Silent,
    Off,
    Refused(u8),
}

impl SlotProbe {
    pub fn into_error(self) -> HidppError {
        match self {
            SlotProbe::Found(_) => HidppError::Timeout,
            SlotProbe::Silent => HidppError::Timeout,
            SlotProbe::Off => HidppError::Off,
            SlotProbe::Refused(c) => HidppError::Refused(c),
        }
    }
}

pub fn channel_of(dev: &crate::win::hid::HidDevice) -> Option<&HidChannel> {
    if dev.vendor_id != 0x046d {
        return None;
    }
    let on = |page: u16, usage: u16| dev.channels.iter().find(|c| c.usage_page == page && c.usage == usage);
    on(0xff00, 0x02).or_else(|| on(0xff43, 0x0202)).or_else(|| on(0xff43, 0x0302))
}

pub fn is_receiver_name(name: &str) -> bool {
    name.to_lowercase().contains("receiver")
}

pub fn request(slot: u8, index: u8, func: u8, params: &[u8], sw: u8) -> [u8; LONG_LENGTH] {
    let mut buf = [0u8; LONG_LENGTH];
    buf[0] = LONG;
    buf[1] = slot;
    buf[2] = index;
    buf[3] = (func << 4) | (sw & 0x0f);
    let n = params.len().min(LONG_LENGTH - 4);
    buf[4..4 + n].copy_from_slice(&params[..n]);
    buf
}

/// Send one request and wait for the reply that matches exactly this call.
pub fn call(
    handle: &HidHandle,
    slot: u8,
    index: u8,
    func: u8,
    params: &[u8],
    sw: u8,
    timeout_ms: u64,
) -> Result<Vec<u8>, HidppError> {
    let req = request(slot, index, func, params, sw);
    let want = (func << 4) | (sw & 0x0f);

    handle.drain();
    handle.write(&req, 500).map_err(HidppError::Io)?;

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(HidppError::Timeout);
        }
        let slice = (deadline - now).min(Duration::from_millis(100)).as_millis().max(1) as u32;
        let Some(frame) = handle.read_timeout(slice) else { continue };
        if frame.len() < 6 || frame[1] != slot {
            continue;
        }
        if frame[2] == ERROR_INDEX || frame[2] == OLD_ERROR_INDEX {
            if frame[3] != index || frame[4] != want {
                continue; // an error or reply belonging to another call
            }
            if frame[2] == OLD_ERROR_INDEX && matches!(frame[5], 0x04 | 0x08 | 0x09) {
                return Err(HidppError::Off);
            }
            return Err(HidppError::Refused(frame[5]));
        }
        if frame[2] != index || frame[3] != want {
            continue;
        }
        return Ok(frame[4..].to_vec());
    }
}

/// 0x00 getFeature(feature id) → feature index (0 when the device doesn't have it).
fn feature_index(handle: &HidHandle, slot: u8, feature: u16, timeout_ms: u64) -> Result<u8, HidppError> {
    let p = call(handle, slot, ROOT_INDEX, 0, &[(feature >> 8) as u8, feature as u8], SOFTWARE_ID, timeout_ms)?;
    Ok(p.first().copied().unwrap_or(0))
}

fn features() -> [(u16, u8, FeatureKind); 3] {
    [
        (UNIFIED_BATTERY, 1, FeatureKind::Unified),
        (BATTERY_STATUS, 0, FeatureKind::Status),
        (BATTERY_VOLTAGE, 0, FeatureKind::Voltage),
    ]
}

/// Look for a battery feature on one slot.
pub fn probe_slot(handle: &HidHandle, slot: u8, timeout_ms: u64) -> SlotProbe {
    for (feature, fn_index, kind) in features() {
        match feature_index(handle, slot, feature, timeout_ms) {
            Ok(0) => continue, // feature not present on this device
            Ok(idx) => {
                return SlotProbe::Found(Route { slot, feature_index: idx, fn_index, kind });
            }
            Err(HidppError::Timeout) => return SlotProbe::Silent,
            Err(HidppError::Off) => return SlotProbe::Off,
            Err(HidppError::Refused(c)) => return SlotProbe::Refused(c),
            Err(HidppError::Waiting | HidppError::Io(_)) => return SlotProbe::Silent,
        }
    }
    SlotProbe::Silent
}

/// Quick probe used when listing a receiver's slots for discovery.
pub fn probe_slot_quick(handle: &HidHandle, slot: u8) -> SlotProbe {
    probe_slot(handle, slot, PROBE_MS)
}

/// Read the battery using a previously discovered route.
pub fn read_route(handle: &HidHandle, route: &Route) -> Result<Reading, HidppError> {
    let p = call(handle, route.slot, route.feature_index, route.fn_index, &[], SOFTWARE_ID, REPLY_MS)?;
    let reading = match route.kind {
        FeatureKind::Unified => parse_unified(&p),
        FeatureKind::Status => parse_status(&p),
        FeatureKind::Voltage => parse_voltage(&p),
    };
    if reading.capacity == 0 && route.kind != FeatureKind::Voltage {
        // Many devices report 0% until they have a fresh measurement (or while charging).
        if !reading.is_charging() {
            return Err(HidppError::Waiting);
        }
    }
    Ok(reading)
}

/// 0x1004: `<percent> <level flags> <charging> <external power>`. Some devices only report levels.
pub fn parse_unified(p: &[u8]) -> Reading {
    let get = |i: usize| p.get(i).copied().unwrap_or(0);
    let mut capacity = get(0);
    if capacity == 0 {
        let flags = get(1);
        capacity = UNIFIED_LEVELS.iter().find(|(bit, _)| flags & bit != 0).map(|(_, pct)| *pct).unwrap_or(0);
    }
    let status = get(2);
    let full = status == 3;
    Reading::new(if full { 100 } else { capacity }, Some(status == 1 || status == 2 || full))
}

/// 0x1000: `<percent> <next level> <status>`. Devices report 0% while charging.
pub fn parse_status(p: &[u8]) -> Reading {
    let get = |i: usize| p.get(i).copied().unwrap_or(0);
    let status = get(2);
    let full = status == 3;
    Reading::new(if full { 100 } else { get(0) }, Some(matches!(status, 1 | 2 | 4) || full))
}

/// 0x1001: `<millivolts, big endian> <flags>`.
pub fn parse_voltage(p: &[u8]) -> Reading {
    let get = |i: usize| p.get(i).copied().unwrap_or(0);
    let voltage_mv = ((get(0) as u16) << 8) | get(1) as u16;
    let flags = get(2);
    let charging = (flags & 0x80) != 0 && (flags & 0x07) < 2;
    let capacity = if charging && (flags & 0x07) == 1 { 100 } else { from_voltage(voltage_mv, &CELL_CURVE) };
    Reading { capacity, charging: Some(charging), voltage_mv: Some(voltage_mv) }
}

/// Interpolate a percentage between [millivolts, percent] points.
pub fn from_voltage(mv: u16, points: &[(u16, u8)]) -> u8 {
    if points.is_empty() {
        return 0;
    }
    if mv >= points[0].0 {
        return points[0].1;
    }
    for i in 1..points.len() {
        let (v, p) = points[i];
        if mv >= v {
            let (hi_v, hi_p) = points[i - 1];
            let span = (hi_v - v) as f32;
            if span <= 0.0 {
                return p;
            }
            let pct = p as f32 + ((mv - v) as f32) * (hi_p as f32 - p as f32) / span;
            return pct.round().clamp(0.0, 100.0) as u8;
        }
    }
    0
}

// ---- HID++ 1.0 receiver registers (pairing info + device names) ----

const SHORT: u8 = 0x10;
const RECEIVER_INDEX: u8 = 0xff;
const GET_LONG_REGISTER: u8 = 0x83;
const PAIRING_REGISTER: u8 = 0xb5;
pub const PAIRING_SUB: u8 = 0x20;
pub const NAME_SUB: u8 = 0x40;

#[derive(Debug, Clone)]
pub enum RegisterError {
    Refused(u8),
    Timeout,
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingInfo {
    pub slot: u8,
    pub wpid: u16,
    /// 1 = keyboard, 2 = mouse (0 or other = unknown).
    pub kind: u8,
}

/// 0xB5 0x20+slot: `<sub> <?> <?> <wpid hi> <wpid lo> <?> <?> <kind>`.
pub fn parse_pairing(slot: u8, params: &[u8]) -> Option<PairingInfo> {
    if params.len() < 8 {
        return None;
    }
    let wpid = ((params[3] as u16) << 8) | params[4] as u16;
    if wpid == 0 {
        return None;
    }
    Some(PairingInfo { slot, wpid, kind: params[7] })
}

/// 0xB5 0x40+slot: `<sub> <length> <ASCII name...>`.
pub fn parse_pairing_name(params: &[u8]) -> Option<String> {
    if params.len() < 3 {
        return None;
    }
    let len = params[1] as usize;
    if len == 0 || params.len() < 2 + len {
        return None;
    }
    let bytes = &params[2..2 + len];
    if bytes.iter().any(|&b| !(0x20..=0x7e).contains(&b)) {
        return None;
    }
    let name = String::from_utf8_lossy(bytes).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// HID++ 1.0 long register read: the request goes out as a short report (0x10) on the short
/// collection and the answer arrives as a long report (0x11) on the long collection; errors come
/// back as short report 0x8F. Used to list the devices paired with a receiver (register 0xB5).
pub fn read_receiver_register(
    short: &HidChannel,
    long: &HidChannel,
    sub: u8,
    timeout_ms: u64,
) -> Result<Vec<u8>, RegisterError> {
    let hs = HidHandle::open(short).map_err(RegisterError::Io)?;
    let hl = HidHandle::open(long).map_err(RegisterError::Io)?;
    hs.drain();
    hl.drain();

    let mut req = [0u8; 7];
    req[0] = SHORT;
    req[1] = RECEIVER_INDEX;
    req[2] = GET_LONG_REGISTER;
    req[3] = PAIRING_REGISTER;
    req[4] = sub;
    hs.write(&req, 500).map_err(RegisterError::Io)?;

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(f) = hs.read_timeout(40) {
            if f.len() >= 6 && f[1] == RECEIVER_INDEX && f[0] == SHORT && f[2] == OLD_ERROR_INDEX && f[3] == GET_LONG_REGISTER && f[4] == PAIRING_REGISTER {
                return Err(RegisterError::Refused(f[5]));
            }
        }
        if let Some(f) = hl.read_timeout(40) {
            if f.len() >= 6 && f[1] == RECEIVER_INDEX && f[0] == LONG && f[2] == GET_LONG_REGISTER && f[3] == PAIRING_REGISTER && f[4] == sub {
                return Ok(f[4..].to_vec());
            }
        }
    }
    Err(RegisterError::Timeout)
}

/// The slots to try for a device: a receiver has slots 1..6, anything else is tried directly first.
pub fn slots_for(product: &str) -> Vec<u8> {
    if is_receiver_name(product) {
        RECEIVER_SLOTS.to_vec()
    } else {
        let mut v = vec![DIRECT];
        v.extend_from_slice(&RECEIVER_SLOTS);
        v
    }
}

pub const DIRECT_SLOT: u8 = DIRECT;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pairing_and_name() {
        // 0xB5 0x20 reply: sub, ?, ?, wpid hi, wpid lo, ?, ?, kind
        let p = [0x20, 0x00, 0x00, 0x40, 0x7a, 0x00, 0x00, 0x02];
        let info = parse_pairing(1, &p).unwrap();
        assert_eq!(info.wpid, 0x407a);
        assert_eq!(info.kind, 2);
        assert!(parse_pairing(1, &[0x20, 0, 0, 0, 0, 0, 0, 2]).is_none());

        let name = b"\x40\x08MX Keys ";
        assert_eq!(parse_pairing_name(name).as_deref(), Some("MX Keys"));
        assert!(parse_pairing_name(&[0x40, 0x00]).is_none());
    }

    #[test]
    fn parses_battery_features() {
        // 0x1004 Unified Battery: 55 %, discharging
        let r = parse_unified(&[55, 0x04, 0x00, 0x00]);
        assert_eq!(r.capacity, 55);
        assert_eq!(r.charging, Some(false));
        // only level flags: "good" = 50 %
        let r = parse_unified(&[0, 0x04, 0x00, 0x00]);
        assert_eq!(r.capacity, 50);
        // 0x1000 Battery Status: charging, full
        let r = parse_status(&[0, 0, 3]);
        assert_eq!(r.capacity, 100);
        assert_eq!(r.charging, Some(true));
        // 0x1001 Voltage: 3.85 V ~ 55 %
        let r = parse_voltage(&[0x0f, 0x0a, 0x00]);
        assert_eq!(r.voltage_mv, Some(3850));
        assert!(r.capacity >= 50 && r.capacity <= 60, "got {}", r.capacity);
    }
}
