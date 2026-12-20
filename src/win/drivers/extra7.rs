//! Rapoo wireless mice (vendor 0x24ae), ported from the original Battery Hub's rapoo.js.
//!
//! Status arrives as pushed input frames on 0xFF00:0x0002 (or 0x000E for 187b):
//!   `bb b0 .. .. .. <link 1> <level>`   level 1..100
//!   `bd .. .. .. .. .. .. <1|2> <level>` charging when the first byte is 2
//!   `07 .. .. .. .. .. .. <flags> <level>` link = f[1] & 0xF0 must be 0x10 or 0x20,
//!                                          charging = flags & 0x02, level 2..100
//! The mouse is nudged with the 33-byte UNLOCK frame `06 a5 a3 00 …` every second on
//! 0xFF00:0x000E. For 186a the battery is requested first: write `ba f7 f8` and read input
//! report 0xBA (32 or 33 bytes) via HidD_GetInputReport: `01 <1..3> <level>` (2+ = charging).

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x24ae;
const LISTEN_ONLY: [u16; 5] = [0x186a, 0x1205, 0x1905, 0x1906, 0x187b];
const PRODUCTS: [u16; 13] = [0x1413, 0x1414, 0x1417, 0x14a1, 0x14a9, 0x4613, 0x4614, 0x46a1, 0x186a, 0x1205, 0x1905, 0x1906, 0x187b];
const SLOW_PUSHERS: [u16; 6] = [0x1417, 0x1414, 0x186a, 0x1905, 0x1906, 0x187b];
const RARE_PUSHERS: [u16; 2] = [0x186a, 0x187b];
const STATUS_ON_CONTROL: [u16; 1] = [0x187b];
const TIMEOUT_MS: u64 = 4000;
const SLOW_TIMEOUT_MS: u64 = 10500;
const REPOKE_MS: u64 = 1000;
const ASK_BUDGET_MS: u64 = 5000;
const READ_LIMIT_MS: u64 = 17000;
const ASK_REPORT: u8 = 0xba;
const ASK_TRIES: usize = 4;
static ASK_SIZE: AtomicUsize = AtomicUsize::new(32);

fn status_channel(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x02).or_else(|| {
        if STATUS_ON_CONTROL.contains(&dev.product_id) {
            dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x0e)
        } else {
            None
        }
    })
}

fn command_channel(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x0e)
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == VENDOR && PRODUCTS.contains(&dev.product_id) && status_channel(dev).is_some()
}

pub fn parse_status(f: &[u8]) -> Option<Reading> {
    if f.len() >= 7 && f[0] == 0xbb && f[1] == 0xb0 {
        return (f[5] == 1 && (1..=100).contains(&f[6])).then(|| Reading::new(f[6], None));
    }
    if f.len() >= 9 && f[0] == 0xbd {
        return ((f[7] == 1 || f[7] == 2) && (1..=100).contains(&f[8])).then(|| Reading::new(f[8], Some(f[7] == 2)));
    }
    if f.len() < 9 || f[0] != 0x07 {
        return None;
    }
    let link = f[1] & 0xf0;
    if link != 0x10 && link != 0x20 {
        return None;
    }
    if !(2..=100).contains(&f[8]) {
        return None; // reads 0 or 1 for a moment after plugging in
    }
    Some(Reading::new(f[8], Some(f[7] & 0x02 != 0)))
}

/// Answer to the 0xBA ask: `[ba] 01 <1..3> <level>`; the leading ba is stripped when present.
pub fn parse_answer(r: &[u8]) -> Option<Reading> {
    let f = if r.first() == Some(&ASK_REPORT) { &r[1..] } else { r };
    if f.len() < 3 || f[0] != 1 {
        return None;
    }
    if !(1..=3).contains(&f[1]) || !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Reading::new(f[2], Some(f[1] >= 2)))
}

fn read_answer(handle: &HidHandle) -> Result<Vec<u8>, String> {
    let size = ASK_SIZE.load(Ordering::Relaxed);
    match handle.get_input_report(ASK_REPORT, size) {
        Ok(v) => Ok(v),
        Err(_) => {
            let other = if size == 32 { 33 } else { 32 };
            let v = handle.get_input_report(ASK_REPORT, other)?;
            ASK_SIZE.store(other, Ordering::Relaxed);
            Ok(v)
        }
    }
}

fn ask(dev: &HidDevice, request: &[u8]) -> Option<Reading> {
    let command = command_channel(dev)?;
    let handle = HidHandle::open(command).ok()?;
    handle.write(request, 400).ok()?;
    let stop = Instant::now() + Duration::from_millis(ASK_BUDGET_MS);
    for _ in 0..ASK_TRIES {
        if Instant::now() >= stop {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        if let Ok(reply) = read_answer(&handle) {
            if let Some(r) = parse_answer(&reply) {
                return Some(r);
            }
        }
    }
    None
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let started = Instant::now();
    let status = status_channel(dev).ok_or_else(|| "Нет канала статуса 0xFF00:0x0002".to_string())?;
    let dev_handle = HidHandle::open(status)?;

    // Frames that arrived since the last poll.
    let mut queued: Option<Reading> = None;
    while let Some(f) = dev_handle.read_timeout(5) {
        if let Some(r) = parse_status(&f) {
            queued = Some(r);
        }
    }
    if let Some(r) = queued {
        return Ok(r);
    }

    // 186a: ask for the level directly (write `ba f7 f8`, read input report 0xBA).
    if dev.product_id == 0x186a {
        if let Some(r) = ask(dev, &[0xba, 0xf7, 0xf8]) {
            return Ok(r);
        }
    }

    let listen_only = LISTEN_ONLY.contains(&dev.product_id);
    let out = if listen_only {
        None
    } else {
        match command_channel(dev) {
            Some(ch) => Some(HidHandle::open(ch)?),
            None => None,
        }
    };
    let mut unlock = [0u8; 33];
    unlock[..3].copy_from_slice(&[0x06, 0xa5, 0xa3]);

    let budget = if SLOW_PUSHERS.contains(&dev.product_id) { SLOW_TIMEOUT_MS } else { TIMEOUT_MS };
    let deadline = (Instant::now() + Duration::from_millis(budget)).min(started + Duration::from_millis(READ_LIMIT_MS));
    let mut next_poke = Instant::now();
    while Instant::now() < deadline {
        if let Some(handle) = &out {
            if Instant::now() >= next_poke {
                let _ = handle.write(&unlock, 400);
                next_poke = Instant::now() + Duration::from_millis(REPOKE_MS);
            }
        }
        if let Some(f) = dev_handle.read_timeout(100) {
            if let Some(r) = parse_status(&f) {
                return Ok(r);
            }
        }
    }
    if RARE_PUSHERS.contains(&dev.product_id) {
        Err("Ждём, пока мышь пришлёт уровень заряда".into())
    } else {
        Err("Мышь не отвечает".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rapoo_status_frames() {
        // bb b0 .. .. .. link=1 level=64
        assert_eq!(parse_status(&[0xbb, 0xb0, 0, 0, 0, 1, 64]), Some(Reading::new(64, None)));
        assert!(parse_status(&[0xbb, 0xb0, 0, 0, 0, 0, 64]).is_none());
        // bd .. .. .. .. .. .. status level (2 = charging)
        assert_eq!(parse_status(&[0xbd, 0, 0, 0, 0, 0, 0, 2, 55]), Some(Reading::new(55, Some(true))));
        assert_eq!(parse_status(&[0xbd, 0, 0, 0, 0, 0, 0, 1, 55]), Some(Reading::new(55, Some(false))));
        // 07: link nibble 0x10/0x20, flags bit 1 charging, level 2..=100
        assert_eq!(parse_status(&[0x07, 0x12, 0, 0, 0, 0, 0, 0x02, 80]), Some(Reading::new(80, Some(true))));
        assert_eq!(parse_status(&[0x07, 0x20, 0, 0, 0, 0, 0, 0x00, 42]), Some(Reading::new(42, Some(false))));
        assert!(parse_status(&[0x07, 0x30, 0, 0, 0, 0, 0, 0, 42]).is_none());
        assert!(parse_status(&[0x07, 0x10, 0, 0, 0, 0, 0, 0, 1]).is_none());
    }

    #[test]
    fn parses_rapoo_answers() {
        assert_eq!(parse_answer(&[0xba, 0x01, 0x01, 66]), Some(Reading::new(66, Some(false))));
        assert_eq!(parse_answer(&[0xba, 0x01, 0x02, 66]), Some(Reading::new(66, Some(true))));
        assert_eq!(parse_answer(&[0x01, 0x03, 100]), Some(Reading::new(100, Some(true))));
        assert!(parse_answer(&[0xba, 0x02, 0x01, 66]).is_none()); // still asking the mouse
        assert!(parse_answer(&[0xba, 0x01, 0x01, 0]).is_none());
        assert!(parse_answer(&[0xba, 0x01]).is_none());
    }
}
