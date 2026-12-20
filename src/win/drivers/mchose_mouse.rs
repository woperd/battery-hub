//! MCHOSE mice on RealTek receivers (A7 V2 Ultra, A5 Ultra, K7 Ultra, A7 Ultra...): feature reports
//! on 0xFF01 / 0xFF0B whose bytes after the report id are inverted (xor 0xff):
//!   request  report 0x11: 06 00 ... (20 bytes)  "read device"
//!   reply    report 0x11: <~06> then inverted: vid(2) pid(2) fw(4) mode, battery, charge
//! Byte 9 of the inverted data is the level, byte 10 the charge state (1 charging, 2 full);
//! a level of 0 means the receiver answers without its mouse. Ported from mchose-mouse.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::Duration;

const MCHOSE: u16 = 0x3837;
const MCHOSE_ALT: u16 = 0x5253;
const PRODUCT_IDS: [u16; 7] = [0x1001, 0x4150, 0x4022, 0x100a, 0x100b, 0x100c, 0x1009];
const OTHER_IDS: [(u16, u16); 3] = [(0x41e4, 0x1101), (0x41e4, 0x1102), (0x0bda, 0x4762)];
const PAGES: [u16; 2] = [0xff01, 0xff0b];
const REPORT_ID: u8 = 0x11;
const READ_DEVICE: u8 = 0x06;
const DATA_LENGTH: usize = 20;
const ANSWER_ATTEMPTS: usize = 6;
const ANSWER_WAIT_MS: u64 = 30;

fn channels_of(dev: &HidDevice) -> Vec<&HidChannel> {
    dev.channels.iter().filter(|c| PAGES.contains(&c.usage_page)).collect()
}

pub fn matches(dev: &HidDevice) -> bool {
    let known = (dev.vendor_id == MCHOSE && PRODUCT_IDS.contains(&dev.product_id))
        || dev.vendor_id == MCHOSE_ALT
        || OTHER_IDS.contains(&(dev.vendor_id, dev.product_id));
    known && !channels_of(dev).is_empty()
}

/// 21-byte feature request: report id 0x11 followed by 20 inverted data bytes (first = ~0x06).
pub fn request() -> Vec<u8> {
    let mut req = vec![REPORT_ID];
    req.extend(std::iter::repeat_n(0xffu8, DATA_LENGTH));
    req[1] = READ_DEVICE ^ 0xff;
    req
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Reading(Reading),
    Offline,
}

/// A reading from the raw feature report (report id first), `None` if it isn't the answer to 11 06.
pub fn parse_reply(raw: &[u8]) -> Option<Reply> {
    if raw.len() < 13 || raw[0] != REPORT_ID || (raw[1] ^ 0xff) != READ_DEVICE {
        return None;
    }
    let data = |i: usize| raw[2 + i] ^ 0xff;
    let level = data(9);
    if level == 0 {
        return Some(Reply::Offline);
    }
    if level > 100 {
        return None;
    }
    let charging = match data(10) {
        1 => Some(true),
        2 => Some(true), // full
        _ => Some(false),
    };
    Some(Reply::Reading(Reading { capacity: level, charging, voltage_mv: None }))
}

fn read_from(ch: &HidChannel) -> Result<Reading, String> {
    let handle = HidHandle::open(ch)?;
    handle.set_feature(&request())?;
    let len = (DATA_LENGTH + 1).max(ch.feature_len as usize);
    for _ in 0..ANSWER_ATTEMPTS {
        std::thread::sleep(Duration::from_millis(ANSWER_WAIT_MS));
        let Ok(raw) = handle.get_feature(REPORT_ID, len) else { continue };
        match parse_reply(&raw) {
            Some(Reply::Offline) => return Err("Мышь выключена или спит".into()),
            Some(Reply::Reading(r)) => return Ok(r),
            None => {}
        }
    }
    Err("Устройство не отвечает".into())
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let channels = channels_of(dev);
    if channels.is_empty() {
        return Err("Нет командного канала 0xFF01/0xFF0B".into());
    }
    let mut last_error = "Нет командного канала".to_string();
    for ch in channels {
        match read_from(ch) {
            Ok(r) => return Ok(r),
            Err(e) => {
                let offline = e.starts_with("Мышь выключена");
                last_error = e;
                if offline {
                    break; // the receiver answered: no other collection will do better
                }
            }
        }
    }
    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply_with(level: u8, charge: u8) -> Vec<u8> {
        // build inverted data block: data[9] = level, data[10] = charge
        let mut raw = vec![0x11u8, READ_DEVICE ^ 0xff];
        let mut data = [0u8; DATA_LENGTH];
        data[9] = level;
        data[10] = charge;
        raw.extend(data.iter().map(|b| b ^ 0xff));
        raw
    }

    #[test]
    fn builds_request() {
        let r = request();
        assert_eq!(r.len(), 21);
        assert_eq!(r[0], 0x11);
        assert_eq!(r[1], 0xf9);
        assert!(r[2..].iter().all(|&b| b == 0xff));
    }

    #[test]
    fn parses_reply() {
        assert_eq!(parse_reply(&reply_with(64, 1)), Some(Reply::Reading(Reading::new(64, Some(true)))));
        assert_eq!(parse_reply(&reply_with(100, 2)), Some(Reply::Reading(Reading::new(100, Some(true)))));
        assert_eq!(parse_reply(&reply_with(35, 0)), Some(Reply::Reading(Reading::new(35, Some(false)))));
        assert_eq!(parse_reply(&reply_with(0, 0)), Some(Reply::Offline));
        assert_eq!(parse_reply(&reply_with(200, 0)), None);
        assert!(parse_reply(&[0x11, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert!(parse_reply(&[0x11; 8]).is_none());
    }
}
