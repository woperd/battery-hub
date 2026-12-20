//! BY Tech mice (372e:*, e.g. PIAO 372e:1014, EWEADN S9 372e:1026) and MCHOSE G7 Max on its
//! receiver (41e4:1001/1003, cable 1204): feature report 3, 64 bytes, on 0xFF00:0x0001.
//!   request  03 22 50 00 02 4F 81 00 … (basic info / battery)
//!   reply    03 .. .. .. 02 .. <level>  byte 6: bits 0-6 level, bit 7 charging
//! Ported from the original Battery Hub's bytech.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::Duration;

const VENDOR: u16 = 0x372e;
const MCHOSE_PIX: u16 = 0x41e4;
const MCHOSE_PIDS: [u16; 3] = [0x1001, 0x1003, 0x1204];
const LENGTH: usize = 64;

pub fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
}

pub fn matches(dev: &HidDevice) -> bool {
    if channel_of(dev).is_none() {
        return false;
    }
    if dev.vendor_id == MCHOSE_PIX {
        return MCHOSE_PIDS.contains(&dev.product_id);
    }
    dev.vendor_id == VENDOR && dev.channels.iter().any(|c| c.usage_page == 0xff06)
}

pub fn vendor_name(vid: u16) -> &'static str {
    if vid == MCHOSE_PIX {
        "MCHOSE"
    } else {
        "BY Tech"
    }
}

/// 64-byte feature request: `03 22 50 00 02 4F 81` + zero padding.
pub fn request() -> [u8; LENGTH] {
    let mut r = [0u8; LENGTH];
    let head = [0x03, 0x22, 0x50, 0x00, 0x02, 0x4f, 0x81];
    r[..head.len()].copy_from_slice(&head);
    r
}

/// Byte 0 is the report id, byte 4 = 0x02 marks the battery answer, byte 6 holds the level.
pub fn parse_reply(f: &[u8]) -> Option<Reading> {
    if f.len() < 7 || f[0] != 0x03 || f[4] != 0x02 {
        return None;
    }
    let level = f[6] & 0x7f;
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Reading::new(level, Some((f[6] & 0x80) != 0 && level < 100)))
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF00:0001".to_string())?;
    let handle = HidHandle::open(ch)?;
    handle.set_feature(&request())?;
    let len = LENGTH.max(ch.feature_len as usize);
    for wait in [20u64, 40, 40, 40, 40, 300, 300, 300] {
        std::thread::sleep(Duration::from_millis(wait));
        let Ok(frame) = handle.get_feature(0x03, len) else { continue };
        if let Some(r) = parse_reply(&frame) {
            return Ok(r);
        }
    }
    Err("Мышь не отвечает".into())
}

/// Manufacturer id used by the `scan_simple` helper.
pub fn display_vendor(dev: &HidDevice) -> &'static str {
    vendor_name(dev.vendor_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(level_byte: u8) -> Vec<u8> {
        let mut f = vec![0u8; LENGTH];
        f[0] = 0x03;
        f[4] = 0x02;
        f[6] = level_byte;
        f
    }

    #[test]
    fn builds_request() {
        let r = request();
        assert_eq!(r.len(), 64);
        assert_eq!(&r[..7], &[0x03, 0x22, 0x50, 0x00, 0x02, 0x4f, 0x81]);
        assert!(r[7..].iter().all(|&b| b == 0));
    }

    #[test]
    fn parses_bytech_replies() {
        // 0xE4 = charging bit + 100 → full, so not "charging"
        assert_eq!(parse_reply(&reply(0xe4)), Some(Reading::new(100, Some(false))));
        // 0xC8 → 72 %, charging
        assert_eq!(parse_reply(&reply(0xc8)), Some(Reading::new(72, Some(true))));
        // 0x2A → 42 %, on battery
        assert_eq!(parse_reply(&reply(0x2a)), Some(Reading::new(42, Some(false))));
        assert!(parse_reply(&reply(0x00)).is_none());
        let mut bad = reply(0x2a);
        bad[4] = 0x03;
        assert!(parse_reply(&bad).is_none());
        assert!(parse_reply(&reply(0x2a)[..6]).is_none());
    }
}
