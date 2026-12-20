//! VXE / Kysona / ATK-family wireless mice (Compx receiver chip, e.g. ATK "8K dongle" 373b:11d9).
//! Protocol from Linux's hid-kysona.c / hid-pulsar.c:
//!   request  report 0x08, subcommand 0x04 (battery) with checksum 0x49 on collection 0xFF02:0x0002
//!   status   report 0x08, subcommand 0x03 with checksum 0x4a (byte 6: 1 = mouse reachable, 0 = asleep)
//!   answer   report 0x08: byte 6 = percent, byte 7 = charging flag, bytes 8-9 = millivolts (BE)
//!            report 0x09: byte 6 (bit 7 = charging) = percent

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const USAGE_PAGE_COMMAND: u16 = 0xFF02;
const FRAME_LENGTH: usize = 17;
const RESPONSE_TIMEOUT_MS: u64 = 4000;
const REPOKE_MS: u64 = 500;
const READ_SLICE_MS: u32 = 100;
const OFF_ANSWERS: u32 = 2;

pub const STATUS_REQUEST: [u8; FRAME_LENGTH] = [0x08, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x4a];
pub const BATTERY_REQUEST: [u8; FRAME_LENGTH] = [0x08, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49];

const VGN_COMPX_PIDS: [u16; 15] = [
    0x1005, 0x1a05, 0x101d, 0x1a1a, 0x1032, 0x102d, 0x1034, 0x1a2f, 0x1035, 0x1a30, 0x1036, 0x1a31, 0x1038, 0x1a32, 0x1033,
];
const OTHER_BRANDS: [(u16, u16); 11] = [
    (0x3710, 0x5406),
    (0x3710, 0x3414),
    (0x3710, 0x3510),
    (0x3710, 0x3527),
    (0x3710, 0x5504),
    (0x3710, 0x7507),
    (0x33e4, 0x3854),
    (0x3367, 0x1961),
    (0x14a5, 0xc009),
    (0x14a5, 0xc010),
    (0x35bb, 0xd3fb),
];

pub fn command_channel(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels
        .iter()
        .find(|c| c.usage_page == USAGE_PAGE_COMMAND && c.usage == 0x0002)
        .or_else(|| dev.channels.iter().find(|c| c.usage_page == USAGE_PAGE_COMMAND))
}

/// Whether this HID collection speaks the Kysona battery protocol.
pub fn matches(dev: &HidDevice) -> bool {
    let has = |page: u16, usage: u16| dev.channels.iter().any(|c| c.usage_page == page && c.usage == usage);
    let compx_layout = has(0xff02, 0x0002) && has(0xff04, 0x0002);
    let id = (dev.vendor_id, dev.product_id);
    match dev.vendor_id {
        // Logitech is handled by the HID++ driver.
        0x046d => false,
        // VXE
        0x3554 => dev.channels.iter().any(|c| c.usage_page == USAGE_PAGE_COMMAND),
        // ATK / MADLIONS and other Compx-chip receivers
        0x373b => compx_layout,
        0x260d | 0x379a => compx_layout,
        // Redragon / AJAZZ: the chip layout, or command + answer-only collections
        0x25a7 => compx_layout || (has(0xff02, 0x0002) && dev.channels.iter().any(|c| c.usage_page == 0xff01)),
        // VGN: only the product ids its web driver reads with this protocol
        0x391d => VGN_COMPX_PIDS.contains(&dev.product_id) && has(0xff02, 0x0002),
        _ => OTHER_BRANDS.contains(&id) && has(0xff02, 0x0002),
    }
}

/// Marketing model names for receivers whose own USB product string is just a generic dongle name
/// ("Wireless mouse 8k dongle-L"). The ATK entries come from the original Battery Hub's model
/// table; `373b:11d9` is the 8K dongle of the ATK A9 Air (as ATK HUB shows it).
pub fn model_name(vid: u16, pid: u16) -> Option<&'static str> {
    match (vid, pid) {
        (0x373b, 0x11d9) => Some("ATK A9 Air"),
        (0x373b, 0x1147) | (0x373b, 0x1148) | (0x373b, 0x1196) => Some("ATK A9 PRO MAX"),
        (0x373b, 0x1282) | (0x373b, 0x1283) => Some("ATK Duckbill ELITE"),
        (0x373b, 0x108c) => Some("ATK X1 NearLink"),
        (0x373b, 0x108b) | (0x373b, 0x1179) | (0x373b, 0x11b5) | (0x373b, 0x1156) => Some("ATK X1 NearLight / NearLink"),
        (0x373b, 0x11ff) => Some("ATK YOGO 75 PRO"),
        _ => None,
    }
}

/// "Wireless mouse 8k dongle-L", "… Receiver" — the receiver, not the mouse itself.
pub fn is_dongle_name(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("dongle") || n.contains("receiver")
}

/// Whether this product id is one of the known receivers/dongles from `model_name`.
pub fn is_receiver_pid(pid: u16) -> bool {
    matches!(pid, 0x11d9 | 0x1148 | 0x1196 | 0x1283 | 0x108c | 0x108b | 0x1179 | 0x11b5 | 0x1156 | 0x11ff)
}

/// Card ids look like `vendor:product:serial` with decimal numbers.
pub fn id_vid_pid(id: &str) -> Option<(u16, u16)> {
    let mut it = id.split(':');
    let vid = it.next()?.parse::<u16>().ok()?;
    let pid = it.next()?.parse::<u16>().ok()?;
    Some((vid, pid))
}

pub fn vendor_name(vid: u16) -> &'static str {
    match vid {
        0x3554 => "VXE / Scyrox",
        0x373b => "ATK / VXE",
        0x25a7 => "Redragon / AJAZZ",
        0x260d => "DAREU",
        0x379a => "HATOR",
        0x391d => "VGN",
        0x3710 => "Pulsar",
        _ => "HID",
    }
}

enum KyError {
    Asleep,
    Timeout,
    Io(String),
}

pub const MSG_ASLEEP: &str = "Мышь спит или выключена";
pub const MSG_TIMEOUT: &str = "Устройство не отвечает";

/// Errors that only mean the wireless mouse is asleep / did not wake up in time while its
/// receiver is still plugged in (as opposed to a real I/O failure or a missing device).
pub fn is_sleeping_message(msg: &str) -> bool {
    msg == MSG_ASLEEP || msg == MSG_TIMEOUT
}

impl KyError {
    fn message(&self) -> String {
        match self {
            KyError::Asleep => MSG_ASLEEP.into(),
            KyError::Timeout => MSG_TIMEOUT.into(),
            KyError::Io(s) => format!("Ошибка связи: {s}"),
        }
    }
}

/// Turn one raw frame into a reading, or `None` if it isn't a usable battery frame.
pub fn parse_frame(arr: &[u8]) -> Option<Reading> {
    if arr.len() < 8 || arr[1] != 0x04 {
        return None;
    }
    if arr[0] == 0x08 {
        if arr.len() < 10 {
            return None;
        }
        let capacity = arr[6];
        if !(1..=100).contains(&capacity) {
            return None;
        }
        let charging = capacity < 100 && arr[7] == 1;
        let voltage = ((arr[8] as u16) << 8) | arr[9] as u16;
        return Some(Reading { capacity, charging: Some(charging), voltage_mv: (voltage > 0).then_some(voltage) });
    }
    if arr[0] == 0x09 {
        let mut capacity = arr[6] & 0x7f;
        if capacity <= 10 && (arr[5] == 0x01 || arr[4] == 0x0a) {
            capacity *= 10;
        }
        if !(1..=100).contains(&capacity) {
            return None;
        }
        let charging = capacity < 100 && (arr[7] != 0 || (arr[6] & 0x80) != 0);
        return Some(Reading::new(capacity, Some(charging)));
    }
    None
}

/// Answer to the status request: `Some(true)` = mouse reachable, `Some(false)` = asleep/off.
pub fn parse_status(arr: &[u8]) -> Option<bool> {
    if arr.len() < FRAME_LENGTH || (arr[0] != 0x08 && arr[0] != 0x09) || arr[1] != 0x03 || arr[6] > 1 {
        return None;
    }
    let sum: u32 = arr[..FRAME_LENGTH - 1].iter().map(|&b| b as u32).sum();
    let check = (0x55u32.wrapping_sub(sum) & 0xff) as u8;
    if check != arr[FRAME_LENGTH - 1] {
        return None;
    }
    Some(arr[6] == 1)
}

fn read_by_input(ch: &HidChannel) -> Result<Reading, KyError> {
    let handle = HidHandle::open(ch).map_err(KyError::Io)?;
    handle.drain();

    let deadline = Instant::now() + Duration::from_millis(RESPONSE_TIMEOUT_MS);
    let mut next_poke = Instant::now();
    let mut pokes: u32 = 0;
    let mut connected: Option<bool> = None;
    let mut off_in_a_row: u32 = 0;

    while Instant::now() < deadline {
        if Instant::now() >= next_poke {
            let _ = handle.write(&STATUS_REQUEST, 300);
            if connected == Some(true) || (connected.is_none() && pokes > 0) {
                let _ = handle.write(&BATTERY_REQUEST, 300);
            }
            pokes += 1;
            next_poke = Instant::now() + Duration::from_millis(REPOKE_MS);
        }
        if let Some(frame) = handle.read_timeout(READ_SLICE_MS) {
            if let Some(reading) = parse_frame(&frame) {
                return Ok(reading);
            }
            if let Some(status) = parse_status(&frame) {
                if status {
                    if connected != Some(true) {
                        next_poke = Instant::now(); // ask for the battery straight away
                    }
                    connected = Some(true);
                    off_in_a_row = 0;
                } else {
                    connected = Some(false);
                    off_in_a_row += 1;
                    if off_in_a_row >= OFF_ANSWERS {
                        return Err(KyError::Asleep);
                    }
                }
            }
        }
    }
    Err(KyError::Timeout)
}

fn ask_by_feature(handle: &HidHandle, ch: &HidChannel, request: &[u8]) -> Vec<u8> {
    if handle.set_feature(request).is_err() {
        return Vec::new();
    }
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(150));
        let len = FRAME_LENGTH.max(ch.feature_len as usize);
        let Ok(answer) = handle.get_feature(request[0], len) else { continue };
        let own_request = answer.len() >= request.len() && answer[..request.len()] == *request;
        if !answer.is_empty() && !own_request {
            return answer;
        }
    }
    Vec::new()
}

/// Some receivers expose report 8 as a feature report only (SetFeature → GetFeature).
fn read_by_feature(ch: &HidChannel) -> Result<Reading, KyError> {
    let handle = HidHandle::open(ch).map_err(KyError::Io)?;
    let deadline = Instant::now() + Duration::from_millis(RESPONSE_TIMEOUT_MS);
    let mut off_in_a_row: u32 = 0;
    while Instant::now() < deadline {
        let status = ask_by_feature(&handle, ch, &STATUS_REQUEST);
        if parse_status(&status) == Some(false) {
            off_in_a_row += 1;
            if off_in_a_row >= OFF_ANSWERS {
                return Err(KyError::Asleep);
            }
        } else {
            off_in_a_row = 0;
            let answer = ask_by_feature(&handle, ch, &BATTERY_REQUEST);
            if let Some(reading) = parse_frame(&answer) {
                return Ok(reading);
            }
        }
        std::thread::sleep(Duration::from_millis(REPOKE_MS));
    }
    Err(KyError::Timeout)
}

/// Read the battery of a Kysona-family mouse / receiver.
pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(ch) = command_channel(dev) else {
        return Err("У устройства нет командного HID-канала".into());
    };
    match read_by_input(ch) {
        Ok(r) => Ok(r),
        Err(KyError::Timeout) => match read_by_feature(ch) {
            Ok(r) => Ok(r),
            Err(e) => Err(e.message()),
        },
        Err(e) => Err(e.message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_known_receivers() {
        assert_eq!(model_name(0x373b, 0x11d9), Some("ATK A9 Air"));
        assert_eq!(model_name(0x373b, 0x1196), Some("ATK A9 PRO MAX"));
        assert_eq!(model_name(0x1234, 0x0001), None);
    }

    #[test]
    fn sleeping_errors_are_not_offline_errors() {
        assert!(is_sleeping_message(MSG_ASLEEP));
        assert!(is_sleeping_message(MSG_TIMEOUT));
        assert!(is_sleeping_message(&KyError::Asleep.message()));
        assert!(is_sleeping_message(&KyError::Timeout.message()));
        assert!(!is_sleeping_message(&KyError::Io("pipe".into()).message()));
        assert!(!is_sleeping_message("У устройства нет командного HID-канала"));
    }
}
