//! Glorious Model O/D 2 Wireless (093a:822d/824d/826d receivers and 822a/824a/826a cables).
//! The mouse pushes input report `06 FB <level> <charging>` on the FF00:FF00 collection on its own;
//! nothing is written. Ported from the original Battery Hub's glorious-v2.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x093a;
const PRODUCTS: [u16; 6] = [0x822d, 0x824d, 0x826d, 0x822a, 0x824a, 0x826a];
const LISTEN_MS: u64 = 1500;

pub fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0xff00)
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == VENDOR && PRODUCTS.contains(&dev.product_id) && channel_of(dev).is_some()
}

pub fn parse_push(f: &[u8]) -> Option<Reading> {
    if f.len() < 4 || f[0] != 0x06 || f[1] != 0xfb || f[2] > 100 {
        return None;
    }
    Some(Reading { capacity: f[2], charging: Some(f[3] != 0), voltage_mv: None })
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "У мыши нет канала 0xFF00:0xFF00".to_string())?;
    let handle = HidHandle::open(ch)?;

    // Use the newest frame that arrived since the last poll, if any.
    let mut queued: Option<Reading> = None;
    while let Some(frame) = handle.read_timeout(5) {
        if let Some(r) = parse_push(&frame) {
            queued = Some(r);
        }
    }
    if let Some(r) = queued {
        return Ok(r);
    }

    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    while Instant::now() < deadline {
        if let Some(frame) = handle.read_timeout(100) {
            if let Some(r) = parse_push(&frame) {
                return Ok(r);
            }
        }
    }
    // About once a minute: until the mouse sends a frame, the card waits instead of failing.
    Err("Ждём, пока мышь пришлёт уровень заряда".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_push_frame() {
        let r = parse_push(&[0x06, 0xfb, 65, 0x01, 0, 0]).unwrap();
        assert_eq!(r.capacity, 65);
        assert_eq!(r.charging, Some(true));
        assert!(parse_push(&[0x06, 0xfb, 101, 0]).is_none());
        assert!(parse_push(&[0x06, 0x00, 50, 0]).is_none());
        assert!(parse_push(&[0x06, 0xfb]).is_none());
    }
}
