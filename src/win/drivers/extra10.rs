//! Compx shared receiver keyboards (3554:fa09 — AULA F87 Pro / F99 Pro, Lingbao K98, MCHOSE G75;
//! MCHOSE K87/G98 Pro on 41e4:2001/2004; VGN "beiying" dongles and a few RK/BASIIKE/HATOR
//! keyboards), ported from the original Battery Hub's compx.js.
//!
//! 20-byte output frames on 0xFF02 (usage 2): `13 <command> <argument> … <sum of bytes 0-18>`:
//!   session  13 05 01   → ack `13 05 01 00 0A 03 …` (byte 4 low nibble > 0)
//!   battery  13 4A 00/01 → `13 4A 01 00 02 <level> <flags>` (charging when high nibble set and
//!            low nibble 0)
//!   push     13 0A 01 00 04 05 <level> <flags>; link status 13 0A 01 00 04 02 <1|0> (0 = off)
//! If the receiver never acknowledges the session, 3554:fa09 actually carries a mouse: the
//! Kysona read is tried next (same as the original's mouseReceivers fallback).

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x3554;
const PRODUCT: u16 = 0xfa09;
const MCHOSE_KB: u16 = 0x41e4;
const MCHOSE_KB_PRODUCTS: [u16; 2] = [0x2001, 0x2004];
const VGN_KB: [(u16, u16); 7] = [(0x391d, 0x2a01), (0x391d, 0x2a02), (0x258a, 0x027b), (0x258a, 0x024f), (0x258a, 0x027f), (0x379a, 0xa006), (0x258a, 0x0150)];
const LENGTH: usize = 20;
const PLAIN_MS: u64 = 1500;
const REPOKE_MS: u64 = 500;

fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xff02 && (c.usage == 0 || c.usage == 2))
}

pub fn matches(dev: &HidDevice) -> bool {
    let known = (dev.vendor_id == VENDOR && dev.product_id == PRODUCT)
        || (dev.vendor_id == MCHOSE_KB && MCHOSE_KB_PRODUCTS.contains(&dev.product_id))
        || VGN_KB.contains(&(dev.vendor_id, dev.product_id));
    known && channel_of(dev).is_some()
}

pub fn frame(command: u8, argument: u8) -> [u8; LENGTH] {
    let mut f = [0u8; LENGTH];
    f[0] = 0x13;
    f[1] = command;
    f[2] = argument;
    let sum = f[..LENGTH - 1].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f[LENGTH - 1] = sum;
    f
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cf {
    Reading(Reading),
    Offline,
    Ack,
}

pub fn parse_frame(f: &[u8]) -> Option<Cf> {
    if f.len() < LENGTH || f[0] != 0x13 {
        return None;
    }
    let sum = f[..LENGTH - 1].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    if sum != f[LENGTH - 1] {
        return None;
    }
    let mut level: Option<u8> = None;
    let mut flags: u8 = 0;
    if (f[1] & 0x7f) == 0x4a && f[2] == 0x01 && f[3] == 0x00 && f[4] == 0x02 {
        level = Some(f[5]);
        flags = f[6];
    } else if f[1] == 0x0a && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x05 {
        level = Some(f[6]);
        flags = f[7];
    } else if f[1] == 0x0a && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x02 && f[6] == 0x00 {
        return Some(Cf::Offline);
    } else if (f[1] & 0x7f) == 0x05 && f[2] == 0x01 && (f[4] & 0x0f) > 0 {
        return Some(Cf::Ack);
    }
    let level = level?;
    if !(1..=100).contains(&level) {
        return None;
    }
    let charging = (flags & 0xf0) != 0 && (flags & 0x0f) == 0;
    Some(Cf::Reading(Reading::new(level, Some(charging))))
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF02".to_string())?;
    let handle = HidHandle::open(ch)?;
    handle.drain();
    let requests = [frame(0x05, 0x01), frame(0x4a, 0x01), frame(0x4a, 0x00)];
    let mut answered = false;
    let mut write_error: Option<String> = None;
    let plain_until = Instant::now() + Duration::from_millis(PLAIN_MS);
    let mut next_poke = Instant::now();
    while Instant::now() < plain_until {
        if Instant::now() >= next_poke {
            for req in &requests {
                if let Err(e) = handle.write(req, 300) {
                    write_error = Some(e);
                }
            }
            next_poke = Instant::now() + Duration::from_millis(REPOKE_MS);
        }
        if let Some(f) = handle.read_timeout(100) {
            match parse_frame(&f) {
                Some(Cf::Reading(r)) => return Ok(r),
                Some(Cf::Offline) => return Err("Клавиатура выключена или спит".into()),
                Some(Cf::Ack) => answered = true,
                None => {}
            }
        }
    }
    // 3554:fa09 also carries mice (VXE and relatives), which never acknowledge the keyboard
    // session and speak the Kysona frame instead.
    if !answered && dev.vendor_id == VENDOR {
        if let Ok(r) = crate::win::drivers::kysona::read_battery(dev) {
            return Ok(r);
        }
    }
    if answered {
        return Err("Клавиатура не отвечает".into());
    }
    Err(write_error.map(|e| format!("Не удалось отправить запрос: {e}")).unwrap_or_else(|| "Клавиатура не отвечает".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_sum(mut f: [u8; LENGTH]) -> [u8; LENGTH] {
        f[LENGTH - 1] = f[..LENGTH - 1].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        f
    }

    #[test]
    fn builds_compx_frames() {
        let f = frame(0x05, 0x01);
        assert_eq!(&f[..3], &[0x13, 0x05, 0x01]);
        assert_eq!(f[19], 0x13 + 0x05 + 0x01);
        let q = frame(0x4a, 0x01);
        assert_eq!(q[19], 0x13 + 0x4a + 0x01);
    }

    #[test]
    fn parses_compx_frames() {
        // query answer: 13 4A 01 00 02 64 10 → level 0x64 = 100, flags 0x10 → charging
        let mut f = [0u8; LENGTH];
        f[..7].copy_from_slice(&[0x13, 0x4a, 0x01, 0x00, 0x02, 100, 0x10]);
        let f = with_sum(f);
        assert_eq!(parse_frame(&f), Some(Cf::Reading(Reading::new(100, Some(true)))));
        // push frame: 13 0A 01 00 04 05 <level> <flags> (flags 0x31 → not charging: low nibble != 0)
        let mut p = [0u8; LENGTH];
        p[..8].copy_from_slice(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 55, 0x31]);
        let mut p2 = with_sum(p);
        assert_eq!(parse_frame(&p2), Some(Cf::Reading(Reading::new(55, Some(false)))));
        p2[7] = 0x30;
        let p2 = with_sum(p2);
        assert_eq!(parse_frame(&p2), Some(Cf::Reading(Reading::new(55, Some(true)))));
        // link status 0 → offline
        let mut o = [0u8; LENGTH];
        o[..7].copy_from_slice(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x02, 0x00]);
        let o = with_sum(o);
        assert_eq!(parse_frame(&o), Some(Cf::Offline));
        // session ack: 13 05 01 00 0A 03 …
        let mut a = [0u8; LENGTH];
        a[..6].copy_from_slice(&[0x13, 0x05, 0x01, 0x00, 0x0a, 0x03]);
        let a = with_sum(a);
        assert_eq!(parse_frame(&a), Some(Cf::Ack));
        // bad checksum → ignored
        let mut bad = f;
        bad[19] ^= 1;
        assert_eq!(parse_frame(&bad), None);
    }
}
