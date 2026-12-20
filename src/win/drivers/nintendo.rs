//! Nintendo Switch Pro Controller (057e:2009) and clones, Joy-Con (L/R) (057e:2006/2007).
//! In its default mode the controller sends report 0x3F without battery; answers to read-only
//! subcommands (report 0x21) and full reports (0x30, also over USB) carry it in byte 2: bits 7-5
//! are the level 0..4 (10/25/50/75/100 %), bit 4 is set while charging. We ask for device info
//! (subcommand 0x02) via output report 0x01: `01 <counter> 00 01 40 40 00 01 40 40 02`.
//! Ported from the original Battery Hub's nintendo.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x057e;
const PRODUCTS: [u16; 3] = [0x2009, 0x2006, 0x2007]; // Pro Controller, Joy-Con (L), Joy-Con (R)
const LEVELS: [u8; 5] = [10, 25, 50, 75, 100];
const DEVICE_INFO: u8 = 0x02;
static COUNTER: AtomicU8 = AtomicU8::new(0);

pub fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0x01 && (c.usage == 0x05 || c.usage == 0x04))
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == VENDOR && PRODUCTS.contains(&dev.product_id) && channel_of(dev).is_some()
}

pub fn display_name(pid: u16) -> &'static str {
    match pid {
        0x2009 => "Nintendo Switch Pro Controller",
        0x2006 => "Joy-Con (L)",
        0x2007 => "Joy-Con (R)",
        _ => "Nintendo контроллер",
    }
}

pub fn request(counter: u8) -> [u8; 11] {
    [0x01, counter & 0x0f, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, DEVICE_INFO]
}

/// A reading from report 0x21 or 0x30, or `None` for any other report.
pub fn parse_report(f: &[u8]) -> Option<Reading> {
    if f.len() < 3 || (f[0] != 0x21 && f[0] != 0x30) {
        return None;
    }
    let level = (f[2] >> 5) as usize;
    if level > 4 {
        return None;
    }
    Some(Reading::new(LEVELS[level], Some(f[2] & 0x10 != 0)))
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "Нет канала геймпада 01:04/05".to_string())?;
    let handle = HidHandle::open(ch)?;
    handle.drain();
    let counter = (COUNTER.fetch_add(1, Ordering::Relaxed) + 1) & 0x0f;
    handle.write(&request(counter), 500)?;
    let deadline = Instant::now() + Duration::from_millis(2000);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(r) = parse_report(&f) {
                return Ok(r);
            }
        }
    }
    Err("Контроллер не отвечает (выключен или спит)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nintendo_reports() {
        // level 4 (full), not charging
        assert_eq!(parse_report(&[0x21, 0x00, 0x80]), Some(Reading::new(100, Some(false))));
        // level 2 (50 %), charging (bit 4)
        assert_eq!(parse_report(&[0x30, 0x00, 0x50]), Some(Reading::new(50, Some(true))));
        // level 0 (critical)
        assert_eq!(parse_report(&[0x21, 0x00, 0x00]), Some(Reading::new(10, Some(false))));
        // level 5..7 invalid, other reports ignored
        assert!(parse_report(&[0x21, 0x00, 0xE0]).is_none());
        assert!(parse_report(&[0x3F, 0x00, 0x80]).is_none());
        assert!(parse_report(&[0x21, 0x00]).is_none());
    }

    #[test]
    fn builds_nintendo_request() {
        let r = request(0x13);
        assert_eq!(r, [0x01, 0x03, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, 0x02]);
    }
}
