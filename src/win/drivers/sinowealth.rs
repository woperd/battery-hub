//! Mice on the SinoWealth-family receiver chip that answer the battery in feature report 0:
//!   send report 0: `00 | 00 00 02 02 00 83 00 …` (64 bytes after the report id)
//!   get  report 0: byte 1 status (A1 ready, A4 asleep, A2 ready on WLmouse), byte 4 = 02,
//!                  byte 6 = 0x83 echoed, byte 7 charging flag, byte 8 percent
//! Covers Glorious Model O/O-/D/D- Wireless and O2/D2 PRO (258a), LAMZU (373e, 37b0), MCHOSE A5 2.4G
//! (2023), WLmouse (36a7) and Attack Shark R5 Ultra (373e:0047). Ported from sinowealth.js.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::Duration;

const GLORIOUS: u16 = 0x258a;
const GLORIOUS_MODELS: [(u16, u16); 12] = [
    (0x2011, 0x2022),
    (0x2013, 0x2024),
    (0x2012, 0x2023),
    (0x2014, 0x2025),
    (0x201b, 0x2035),
    (0x201c, 0x2036),
    (0x2019, 0x2033),
    (0x201a, 0x2034),
    (0x201d, 0x2039),
    (0x2018, 0x2031),
    (0x2015, 0x2027),
    (0x2017, 0x2029),
];
const LAYOUT_VENDORS: [u16; 3] = [0x373e, 0x37b0, 0x2023]; // LAMZU ×2, MCHOSE A5 2.4G
const LENGTH: usize = 65;
const ANSWER_ATTEMPTS: usize = 6;
const ANSWER_WAIT_MS: u64 = 50;
const WLMOUSE: u16 = 0x36a7;
const MCHOSE_A5: u16 = 0x2023;
const FFFF_ONLY_PRODUCT: (u16, u16) = (0x373e, 0x0047); // Attack Shark R5 Ultra

/// Glorious wired/wireless pair index for `cable.js`: (pair index, is the wired id).
pub fn glorious_family(pid: u16) -> Option<(usize, bool)> {
    GLORIOUS_MODELS.iter().position(|(w, wl)| *w == pid || *wl == pid).map(|i| (i, GLORIOUS_MODELS[i].0 == pid))
}

fn is_glorious(dev: &HidDevice) -> bool {
    dev.vendor_id == GLORIOUS && GLORIOUS_MODELS.iter().any(|(w, wl)| *w == dev.product_id || *wl == dev.product_id)
}

fn is_wired(dev: &HidDevice) -> bool {
    dev.vendor_id == GLORIOUS && GLORIOUS_MODELS.iter().any(|(w, _)| *w == dev.product_id)
}

fn has_layout(dev: &HidDevice) -> bool {
    dev.channels.iter().any(|c| c.usage_page == 0xffa0) && dev.channels.iter().any(|c| c.usage_page == 0xffff)
}

fn ffff_only(dev: &HidDevice) -> bool {
    dev.vendor_id == WLMOUSE || (dev.vendor_id, dev.product_id) == FFFF_ONLY_PRODUCT
}

/// The feature report lives on a 0xFFFF collection; for the Attack Shark R5 Ultra the other vendor
/// collections are tried after it (usage 1 first).
fn channels_of(dev: &HidDevice) -> Vec<&HidChannel> {
    let main: Vec<&HidChannel> = dev.channels.iter().filter(|c| c.usage_page == 0xffff).collect();
    if (dev.vendor_id, dev.product_id) != FFFF_ONLY_PRODUCT {
        return main;
    }
    let mut others: Vec<&HidChannel> = dev
        .channels
        .iter()
        .filter(|c| c.usage_page >= 0xff00 && c.usage_page != 0xffff)
        .collect();
    others.sort_by_key(|c| if c.usage == 1 { 0u8 } else { 1u8 });
    let mut all = main;
    all.extend(others);
    all
}

pub fn matches(dev: &HidDevice) -> bool {
    if is_glorious(dev) {
        return !channels_of(dev).is_empty();
    }
    if ffff_only(dev) {
        return dev.channels.iter().any(|c| c.usage_page == 0xffff);
    }
    LAYOUT_VENDORS.contains(&dev.vendor_id) && has_layout(dev)
}

/// 65-byte feature report 0 request: `00 00 00 02 02 00 83 00 …`.
pub fn request() -> Vec<u8> {
    let mut r = vec![0u8; LENGTH];
    r[3] = 0x02;
    r[4] = 0x02;
    r[6] = 0x83;
    r
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Reading(Reading),
    Offline,
}

pub fn parse_reply(raw: &[u8], wired: bool, vendor_id: u16) -> Option<Reply> {
    if raw.len() < 9 || raw[6] != 0x83 {
        return None;
    }
    if raw[1] == 0xa4 {
        return Some(Reply::Offline);
    }
    let mchose = vendor_id == MCHOSE_A5 && (1..=100).contains(&raw[8]);
    let ready = raw[1] == 0xa1 || (raw[1] == 0xa2 && vendor_id == WLMOUSE) || mchose;
    if !ready {
        return None;
    }
    let capacity = raw[8].clamp(1, 100);
    let charging = raw[7] == 1 || (wired && raw[8] < 100);
    Some(Reply::Reading(Reading::new(capacity, Some(charging))))
}

fn read_from(ch: &HidChannel, wired: bool, vendor_id: u16) -> Result<Reading, String> {
    let handle = HidHandle::open(ch)?;
    handle.set_feature(&request())?;
    let len = LENGTH.max(ch.feature_len as usize);
    for _ in 0..ANSWER_ATTEMPTS {
        std::thread::sleep(Duration::from_millis(ANSWER_WAIT_MS));
        let Ok(raw) = handle.get_feature(0x00, len) else { continue };
        match parse_reply(&raw, wired, vendor_id) {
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
        return Err("Нет канала 0xFFFF".into());
    }
    let wired = is_wired(dev);
    let mut last_error = "Устройство не отвечает".to_string();
    for ch in channels {
        match read_from(ch, wired, dev.vendor_id) {
            Ok(r) => return Ok(r),
            Err(e) => {
                let offline = e.starts_with("Мышь выключена");
                last_error = e;
                if offline {
                    break;
                }
            }
        }
    }
    Err(last_error)
}

pub fn vendor_name(vid: u16) -> &'static str {
    match vid {
        GLORIOUS => "Glorious",
        0x373e | 0x37b0 => "LAMZU",
        0x2023 => "MCHOSE",
        WLMOUSE => "WLmouse",
        _ => "HID",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: u8, charging: u8, level: u8) -> Vec<u8> {
        let mut raw = vec![0u8; LENGTH];
        raw[1] = status;
        raw[4] = 0x02;
        raw[6] = 0x83;
        raw[7] = charging;
        raw[8] = level;
        raw
    }

    #[test]
    fn builds_request() {
        let r = request();
        assert_eq!(r.len(), 65);
        assert_eq!((r[0], r[3], r[4], r[6]), (0x00, 0x02, 0x02, 0x83));
        assert!(r[1] == 0 && r[2] == 0 && r[7] == 0);
    }

    #[test]
    fn parses_replies() {
        assert_eq!(parse_reply(&reply(0xa1, 1, 80), false, 0x258a), Some(Reply::Reading(Reading::new(80, Some(true)))));
        assert_eq!(parse_reply(&reply(0xa1, 0, 55), false, 0x258a), Some(Reply::Reading(Reading::new(55, Some(false)))));
        // wired Glorious: below 100 % counts as charging
        assert_eq!(parse_reply(&reply(0xa1, 0, 99), true, 0x258a), Some(Reply::Reading(Reading::new(99, Some(true)))));
        assert_eq!(parse_reply(&reply(0xa4, 0, 0), false, 0x258a), Some(Reply::Offline));
        // A2 counts only for WLmouse; MCHOSE ignores the status byte when a level is present
        assert!(parse_reply(&reply(0xa2, 0, 60), false, 0x258a).is_none());
        assert_eq!(parse_reply(&reply(0xa2, 0, 60), false, WLMOUSE), Some(Reply::Reading(Reading::new(60, Some(false)))));
        assert_eq!(parse_reply(&reply(0x00, 0, 40), false, MCHOSE_A5), Some(Reply::Reading(Reading::new(40, Some(false)))));
        // level is clamped to 1..=100, wrong echo is ignored
        assert_eq!(parse_reply(&reply(0xa1, 0, 0), false, 0x37b0), Some(Reply::Reading(Reading::new(1, Some(false)))));
        let mut bad = reply(0xa1, 0, 50);
        bad[6] = 0x00;
        assert!(parse_reply(&bad, false, 0x37b0).is_none());
        assert!(parse_reply(&[0u8; 5], false, 0x37b0).is_none());
    }
}
