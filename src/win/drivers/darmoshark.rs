//! Darmoshark mice (M3 248a:ff12 and relatives) and their receivers (248a:ff30/ff31): feature
//! report 0x51, 21 bytes, on the 0x008C:0x0001 collection.
//!   51 06   read battery; reply 51 06 01 … byte 11 = percent (0 = no reading yet)
//!   51 03   receivers want this first and echo it back
//! Ported from the original Battery Hub's darmoshark.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::Duration;

const VENDOR: u16 = 0x248a;
const PRODUCTS: [u16; 5] = [0xff10, 0xff12, 0xff18, 0xff30, 0xff31];
const RECEIVERS: [u16; 2] = [0xff30, 0xff31];
const LENGTH: usize = 21;
const REPORT_ID: u8 = 0x51;

pub fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0x008c && c.usage == 0x01)
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == VENDOR && PRODUCTS.contains(&dev.product_id) && channel_of(dev).is_some()
}

pub fn frame(command: u8) -> [u8; LENGTH] {
    let mut f = [0u8; LENGTH];
    f[0] = REPORT_ID;
    f[1] = command;
    f
}

/// `51 06 01 …` with the percent at byte 11 (1..=100).
pub fn parse_reply(f: &[u8]) -> Option<Reading> {
    if f.len() < 12 || f[0] != REPORT_ID || f[1] != 0x06 || f[2] != 1 {
        return None;
    }
    let level = f[11];
    if (1..=100).contains(&level) {
        Some(Reading { capacity: level, charging: None, voltage_mv: None })
    } else {
        None
    }
}

fn ask(handle: &HidHandle, ch: &HidChannel, command: u8) -> Result<Vec<u8>, String> {
    handle.set_feature(&frame(command))?;
    std::thread::sleep(Duration::from_millis(80));
    let len = LENGTH.max(ch.feature_len as usize);
    handle.get_feature(REPORT_ID, len)
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "Нет канала 0x008C:0001".to_string())?;
    let handle = HidHandle::open(ch)?;
    if RECEIVERS.contains(&dev.product_id) {
        let _ = ask(&handle, ch, 0x03);
    }
    for _ in 0..3 {
        if let Ok(frame) = ask(&handle, ch, 0x06) {
            if let Some(r) = parse_reply(&frame) {
                return Ok(r);
            }
        }
    }
    Err("Мышь не отвечает".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(ok: u8, level: u8) -> Vec<u8> {
        let mut f = vec![0u8; LENGTH];
        f[0] = 0x51;
        f[1] = 0x06;
        f[2] = ok;
        f[11] = level;
        f
    }

    #[test]
    fn builds_frames() {
        let f = frame(0x06);
        assert_eq!(f.len(), 21);
        assert_eq!((f[0], f[1]), (0x51, 0x06));
        assert!(f[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn parses_darmoshark_replies() {
        assert_eq!(parse_reply(&reply(1, 77)).map(|r| r.capacity), Some(77));
        assert!(parse_reply(&reply(0, 77)).is_none());
        assert!(parse_reply(&reply(1, 0)).is_none());
        assert!(parse_reply(&reply(1, 101)).is_none());
        let mut bad = reply(1, 50);
        bad[0] = 0x50;
        assert!(parse_reply(&bad).is_none());
        assert!(parse_reply(&reply(1, 50)[..11]).is_none());
    }
}
