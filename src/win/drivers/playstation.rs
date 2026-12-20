//! Sony DualSense / DualShock 4 controllers. They stream input reports with the battery inside
//! (offsets follow Linux's hid-playstation.c). Ported from the original Battery Hub's
//! playstation.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const SONY: u16 = 0x054c;
const DUALSENSE: [u16; 2] = [0x0ce6, 0x0df2]; // DualSense, DualSense Edge
const DUALSHOCK4: [u16; 3] = [0x05c4, 0x09cc, 0x0ba0]; // v1, v2, wireless adapter
const ADAPTER: u16 = 0x0ba0;
const LISTEN_MS: u64 = 1500;
const FULL_REPORT_ID: u8 = 0x05;
const FULL_REPORT_SIZE: usize = 41;
const BLUETOOTH_HID: &str = "00001124-0000-1000-8000-00805f9b34fb";

pub fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0x01 && c.usage == 0x05)
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == SONY
        && (DUALSENSE.contains(&dev.product_id) || DUALSHOCK4.contains(&dev.product_id))
        && channel_of(dev).is_some()
}

pub fn model_name(pid: u16) -> &'static str {
    match pid {
        0x0ce6 => "DualSense",
        0x0df2 => "DualSense Edge",
        0x0ba0 => "DualShock 4 (адаптер)",
        0x05c4 | 0x09cc => "DualShock 4",
        _ => "PlayStation контроллер",
    }
}

fn is_bluetooth(ch: &HidChannel) -> bool {
    ch.path.to_lowercase().contains(BLUETOOTH_HID)
}

/// Each unit is 10 %, and the value means "at least that much".
pub fn level(units: u8) -> u8 {
    (units.saturating_mul(10) + 5).min(100)
}

#[derive(Debug, Clone, PartialEq)]
pub enum PsParse {
    Reading(Reading),
    Off,
}

pub fn parse_dual_sense(frame: &[u8], bluetooth: bool) -> Option<PsParse> {
    if frame.first().copied()? != if bluetooth { 0x31 } else { 0x01 } {
        return None;
    }
    let status = *frame.get(if bluetooth { 54 } else { 53 })?;
    let units = status & 0x0f;
    let state = status >> 4;
    match state {
        0x0 => Some(PsParse::Reading(Reading::new(level(units), Some(false)))),
        0x1 => Some(PsParse::Reading(Reading::new(level(units), Some(true)))),
        0x2 => Some(PsParse::Reading(Reading::new(100, Some(true)))),
        _ => None, // temperature or charging fault: no trustworthy level
    }
}

/// Sony's wireless adapter keeps sending mostly empty reports while no controller is connected
/// (bit 2 of byte 31 is set then).
pub fn parse_dual_shock4(frame: &[u8], bluetooth: bool, adapter: bool) -> Option<PsParse> {
    if frame.first().copied()? != if bluetooth { 0x11 } else { 0x01 } {
        return None;
    }
    if adapter && !bluetooth && frame.get(31).map(|b| b & 0x04 != 0).unwrap_or(false) {
        return Some(PsParse::Off);
    }
    let status = *frame.get(if bluetooth { 32 } else { 30 })?;
    let units = status & 0x0f;
    let cable = status & 0x10 != 0;
    if !cable {
        return Some(PsParse::Reading(Reading::new(level(units.min(10)), Some(false))));
    }
    if units <= 10 {
        return Some(PsParse::Reading(Reading::new(level(units), Some(true))));
    }
    if units == 11 {
        return Some(PsParse::Reading(Reading::new(100, Some(true))));
    }
    None
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "У контроллера нет HID-канала 0x01:0x05".to_string())?;
    let handle = HidHandle::open(ch)?;
    handle.drain();
    let bluetooth = is_bluetooth(ch);
    let dualsense = DUALSENSE.contains(&dev.product_id);
    let adapter = dev.product_id == ADAPTER;

    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    let mut asked_for_full_report = false;
    while Instant::now() < deadline {
        let Some(frame) = handle.read_timeout(100) else { continue };
        let parsed = if dualsense { parse_dual_sense(&frame, bluetooth) } else { parse_dual_shock4(&frame, bluetooth, adapter) };
        match parsed {
            Some(PsParse::Reading(r)) => return Ok(r),
            Some(PsParse::Off) => return Err("Контроллер выключен".into()),
            None => {}
        }
        // Over Bluetooth a controller starts with a short report (0x01) that has no battery in it;
        // reading the calibration feature report moves it to the full report (0x31 / 0x11).
        if bluetooth && frame.first() == Some(&0x01) && !asked_for_full_report {
            asked_for_full_report = true;
            let _ = handle.get_feature(FULL_REPORT_ID, FULL_REPORT_SIZE);
        }
    }
    Err("Контроллер выключен или не отвечает".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dualsense_usb_and_bt() {
        let mut f = vec![0u8; 64];
        f[0] = 0x01;
        f[53] = 0x12; // state 1 (charging), units 2 → 25 %
        assert_eq!(parse_dual_sense(&f, false), Some(PsParse::Reading(Reading::new(25, Some(true)))));
        f[53] = 0x2A; // full
        assert_eq!(parse_dual_sense(&f, false), Some(PsParse::Reading(Reading::new(100, Some(true)))));
        f[53] = 0x03; // discharging, units 3 → 35 %
        assert_eq!(parse_dual_sense(&f, false), Some(PsParse::Reading(Reading::new(35, Some(false)))));
        f[53] = 0x30; // temperature/fault state → ignored
        assert_eq!(parse_dual_sense(&f, false), None);

        let mut bt = vec![0u8; 78];
        bt[0] = 0x31;
        bt[54] = 0x05;
        assert_eq!(parse_dual_sense(&bt, true), Some(PsParse::Reading(Reading::new(55, Some(false)))));
        assert_eq!(parse_dual_sense(&f, true), None);
    }

    #[test]
    fn parses_dualshock4_and_adapter_off() {
        let mut f = vec![0u8; 64];
        f[0] = 0x01;
        f[30] = 0x02; // battery only → 25 %
        assert_eq!(parse_dual_shock4(&f, false, false), Some(PsParse::Reading(Reading::new(25, Some(false)))));
        f[30] = 0x15; // cable, units 5 → 55 % charging
        assert_eq!(parse_dual_shock4(&f, false, false), Some(PsParse::Reading(Reading::new(55, Some(true)))));
        f[30] = 0x1B; // full
        assert_eq!(parse_dual_shock4(&f, false, false), Some(PsParse::Reading(Reading::new(100, Some(true)))));
        f[31] = 0x04; // adapter says: no controller
        assert_eq!(parse_dual_shock4(&f, false, true), Some(PsParse::Off));

        let mut bt = vec![0u8; 78];
        bt[0] = 0x11;
        bt[32] = 0x0A;
        assert_eq!(parse_dual_shock4(&bt, true, false), Some(PsParse::Reading(Reading::new(100, Some(false)))));
    }
}
