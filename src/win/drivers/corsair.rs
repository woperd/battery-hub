//! CORSAIR K63 Wireless on its USB receiver (1b1c:1b50): Corsair's older NXP protocol, as
//! ckb-next reads it (`CMD_GET 0x0e`, `FIELD_BATTERY 0x50`):
//!   request  0e 50                          report 0x0e, "get field: battery"
//!   answer   0e 50 00 00 <level> <status>   level 0-4 (15/30/50/100 %), status 1 on battery,
//!                                           2 charging, 3 charged
//! Answers to iCUE's own asking arrive too, so queued frames are read first. Ported from corsair-nxp.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x1b1c;
const PRODUCTS: [u16; 1] = [0x1b50];
const GET: u8 = 0x0e;
const BATTERY: u8 = 0x50;
const LEVELS: [u8; 5] = [0, 15, 30, 50, 100];
const ANSWER_WAIT_MS: u64 = 2000;

fn listen_channel(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xffc2 && c.usage == 0x03)
}

fn ask_channels(dev: &HidDevice) -> Vec<&HidChannel> {
    [0x04u16, 0x03].iter().filter_map(|u| dev.channels.iter().find(|c| c.usage_page == 0xffc2 && c.usage == *u)).collect()
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == VENDOR && PRODUCTS.contains(&dev.product_id) && listen_channel(dev).is_some()
}

/// `0e 50 00 00 <level> <status>` (report id included as byte 0).
pub fn parse_battery(f: &[u8]) -> Option<Reading> {
    if f.len() < 6 || f[0] != GET || f[1] != BATTERY {
        return None;
    }
    let level = f[4];
    let status = f[5];
    if !(1..=4).contains(&level) || !(1..=3).contains(&status) {
        return None;
    }
    Some(Reading::new(LEVELS[level as usize], Some(status == 2)))
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = listen_channel(dev).ok_or_else(|| "Нет канала 0xFFC2:0003".to_string())?;
    let handle = HidHandle::open(ch)?;

    // Frames that arrived since the last poll (iCUE or our own previous request).
    while let Some(f) = handle.read_timeout(5) {
        if let Some(r) = parse_battery(&f) {
            return Ok(r);
        }
    }

    // These collections have no report ids, so the frame goes out as `00 0e 50 …` (64 bytes);
    // the old 2-byte write is the second try.
    let mut full = vec![0u8; 64];
    full[0] = 0x00;
    full[1] = GET;
    full[2] = BATTERY;
    let short = vec![GET, BATTERY];
    let mut last_error: Option<String> = None;
    for request in [full, short] {
        let mut written = false;
        for target in ask_channels(dev) {
            let res = if target.path == ch.path {
                handle.write(&request, 500)
            } else {
                match HidHandle::open(target) {
                    Ok(h) => h.write(&request, 500),
                    Err(e) => Err(e),
                }
            };
            match res {
                Ok(()) => {
                    written = true;
                    break;
                }
                Err(e) => last_error = Some(e),
            }
        }
        if !written {
            continue;
        }
        let deadline = Instant::now() + Duration::from_millis(ANSWER_WAIT_MS);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(100) {
                if let Some(r) = parse_battery(&f) {
                    return Ok(r);
                }
            }
        }
        last_error = None;
    }
    Err(last_error.unwrap_or_else(|| "Клавиатура не отвечает".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_corsair_battery() {
        // captured frame: level 4 (High = 100 %), on battery
        assert_eq!(parse_battery(&[0x0e, 0x50, 0x00, 0x00, 0x04, 0x01]), Some(Reading::new(100, Some(false))));
        assert_eq!(parse_battery(&[0x0e, 0x50, 0x00, 0x00, 0x03, 0x02]), Some(Reading::new(50, Some(true))));
        assert_eq!(parse_battery(&[0x0e, 0x50, 0x00, 0x00, 0x01, 0x03]), Some(Reading::new(15, Some(false))));
        // invalid level/status or another report
        assert!(parse_battery(&[0x0e, 0x50, 0x00, 0x00, 0x00, 0x01]).is_none());
        assert!(parse_battery(&[0x0e, 0x50, 0x00, 0x00, 0x04, 0x04]).is_none());
        assert!(parse_battery(&[0x0f, 0x50, 0x00, 0x00, 0x04, 0x01]).is_none());
        assert!(parse_battery(&[0x0e, 0x50, 0x00]).is_none());
    }
}
