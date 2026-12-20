//! Xenta/Beken 2.4G receivers (1d57:fa60, fa61, fa55, fa65) and the IO Nova SE cable (1d57:2015),
//! used by Attack Shark, Delux, Inphic, IO and other mice. The receiver broadcasts the battery on
//! its own vendor collection about every 2 seconds:
//!   `03 <model> <event 40|41> <state> <level>`  state 01 battery, 02 power, 03 charging, level 0..100
//! Nothing is sent to the device. Ported from the original Battery Hub's beken.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x1d57;
const RECEIVER: u16 = 0xfa60;
const RECEIVER_R1: u16 = 0xfa61;
const RECEIVER_8K: u16 = 0xfa65;
const PRODUCTS: [u16; 5] = [RECEIVER, RECEIVER_R1, 0xfa55, RECEIVER_8K, 0x2015];
const LISTEN_MS: u64 = 4500;
const TENS_MODEL: u8 = 0x10;
const FURY_MODEL: u8 = 0x00;
const FURY_TIERS: [u8; 8] = [0x13, 0x33, 0x73, 0xf3, 0x17, 0x37, 0x77, 0xf7];

/// The broadcast comes on the receiver's own interface, not on its mouse, keyboard or media keys.
fn is_vendor_channel(c: &&HidChannel) -> bool {
    c.usage_page != 0x01 && c.usage_page != 0x0c
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == VENDOR && PRODUCTS.contains(&dev.product_id) && dev.channels.iter().any(|c| is_vendor_channel(&c))
}

pub fn parse_frame(f: &[u8], product_id: u16) -> Option<Reading> {
    if f.len() < 5 || f[0] != 0x03 {
        return None;
    }
    if f[1] == FURY_MODEL && f[2] == 0x40 && FURY_TIERS.contains(&f[3]) {
        let capacity = match f[3] >> 4 {
            0x1 => 25,
            0x3 => 50,
            0x7 => 75,
            _ => 100,
        };
        return Some(Reading::new(capacity, Some(false)));
    }
    if (f[2] != 0x40 && f[2] != 0x41) || f[4] > 100 {
        return None;
    }
    let mut level = f[4];
    if (product_id == RECEIVER || product_id == RECEIVER_R1) && f[1] == TENS_MODEL && level <= 10 {
        level *= 10;
    }
    if product_id == RECEIVER_8K && f[3] == 0x02 {
        return Some(Reading::new(100, Some(false)));
    }
    if level < 1 {
        return None;
    }
    Some(Reading::new(level, Some(f[3] == 0x03)))
}

/// The reading from one listen's frames: the first one confirmed by an equal frame right after it,
/// else the last one, unless that is the lone 100 % a mouse may send as its link comes up.
pub fn pick(frames: &[Reading]) -> Option<Reading> {
    for i in 1..frames.len() {
        if frames[i].capacity == frames[i - 1].capacity && frames[i].charging == frames[i - 1].charging {
            return Some(frames[i]);
        }
    }
    let last = *frames.last()?;
    if frames.len() == 1 && last.capacity == 100 && !last.is_charging() {
        return None;
    }
    Some(last)
}

fn listen(ch: &HidChannel, product_id: u16) -> Option<Reading> {
    let handle = HidHandle::open(ch).ok()?;
    // Frames that arrived between polls: the mouse is up.
    let mut queued: Option<Reading> = None;
    while let Some(f) = handle.read_timeout(5) {
        if let Some(r) = parse_frame(&f, product_id) {
            queued = Some(r);
        }
    }
    if queued.is_some() {
        return queued;
    }

    let mut frames: Vec<Reading> = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(r) = parse_frame(&f, product_id) {
                frames.push(r);
                if frames.len() > 1 {
                    if let Some(confirmed) = pick(&frames) {
                        return Some(confirmed);
                    }
                }
            }
        }
    }
    pick(&frames)
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    // The status collection (page 0x000A) first; the others are listened to only if it says nothing.
    let mut channels: Vec<&HidChannel> = dev.channels.iter().filter(is_vendor_channel).collect();
    channels.sort_by_key(|c| if c.usage_page == 0x0a { 0u8 } else { 1u8 });
    if channels.is_empty() {
        return Err("У приёмника нет vendor-коллекций".into());
    }
    for ch in channels {
        if let Some(r) = listen(ch, dev.product_id) {
            return Ok(r);
        }
    }
    Err("Мышь не отвечает (выключена или спит)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_beken_frames() {
        // 03 <model> 40 <state 03 charging> <level 55>
        let r = parse_frame(&[0x03, 0x55, 0x40, 0x03, 55], RECEIVER).unwrap();
        assert_eq!(r.capacity, 55);
        assert_eq!(r.charging, Some(true));
        // model 0x10 counts in tens on the 1K receiver: 03 10 40 01 09 → 90 %
        let r = parse_frame(&[0x03, TENS_MODEL, 0x40, 0x01, 0x09], RECEIVER).unwrap();
        assert_eq!(r.capacity, 90);
        // 8K receiver, state 02 → 100 %
        let r = parse_frame(&[0x03, 0x10, 0x40, 0x02, 0x05], RECEIVER_8K).unwrap();
        assert_eq!(r.capacity, 100);
        // Ardor Fury V2 tiers
        let r = parse_frame(&[0x03, FURY_MODEL, 0x40, 0x73, 0x00], RECEIVER).unwrap();
        assert_eq!(r.capacity, 75);
        assert!(parse_frame(&[0x03, 0x10, 0x01, 0x00, 0x00], RECEIVER).is_none());
        assert!(parse_frame(&[0x03, 0x55, 0x40, 0x01, 0], RECEIVER).is_none());
    }

    #[test]
    fn picks_confirmed_reading() {
        let a = Reading::new(100, Some(false));
        assert!(pick(&[a]).is_none()); // lone 100 % right after link-up is ignored
        let b = Reading::new(64, Some(false));
        let c = Reading::new(64, Some(false));
        assert_eq!(pick(&[b, c]), Some(c));
        let d = Reading::new(55, Some(false));
        assert_eq!(pick(&[b, d]), Some(d));
        assert_eq!(pick(&[]), None);
    }
}
