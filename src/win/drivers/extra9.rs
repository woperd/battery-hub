//! Razer Barracuda X / BlackShark headsets (1532:0552 Macronix, 1532:0550 YSTECH, 1532:0555
//! BlackShark), ported from the original Battery Hub's barracuda-x.js.
//!
//! 64-byte reports on the 0xFF00 collection carry `"PA"` request frames (`50 41 <group> <seq>
//! <body…>`): Macronix uses `01 80 <len> <frame…>`, YSTECH/BlackShark `02 80 <len> 00 00
//! <frame…>` (YSTECH with a CRC-16/XMODEM at bytes 3-4; BlackShark has no sequence number).
//! Answers come in reports with `"PI"` frames (`50 49 …`, length at bytes 8-9): group commands
//! (0x0E remote/local mode, 0x06 battery voltage: frame[12]==0 → mV at 13-14) or custom commands
//! (0x08 group: `03 <cmd> 00 00` → frame[2]==0x08, frame[10]==cmd, frame[11]==1, value at 13).
//! Direct level: PERCENT 0x21, cable state 0x2A; otherwise 5 voltage samples 300 ms apart with
//! the Li-ion curve, "charging" = jitter >= 12 mV or min >= 4180 mV.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

const RAZER: u16 = 0x1532;
const MACRONIX: u16 = 0x0552;
const YSTECH: u16 = 0x0550;
const BLACKSHARK: u16 = 0x0555;
const REPORT_SIZE: usize = 64;
const PERCENT: u8 = 0x21;
const CABLE: u8 = 0x2a;
const SAMPLES: usize = 5;
const SAMPLE_GAP_MS: u64 = 300;
const REPLY_TIMEOUT_MS: u64 = 800;
const SENDS: usize = 3;
const CHARGE_JITTER_MV: u16 = 12;
const CHARGE_VOLTAGE_MV: u16 = 4180;
const CURVE: [i32; 11] = [3300, 3680, 3750, 3790, 3830, 3870, 3910, 3960, 4020, 4080, 4150];
static SEQUENCE: AtomicU8 = AtomicU8::new(0);

fn remote_mode() -> (u8, [u8; 3]) {
    (0x0e, [0x02, 0xe1, 0x01])
}
fn local_mode() -> (u8, [u8; 3]) {
    (0x0e, [0x02, 0xe1, 0x00])
}
fn get_battery() -> (u8, [u8; 3]) {
    (0x06, [0x01, 0x00, 0x31])
}
fn custom_get(cmd: u8) -> (u8, [u8; 4]) {
    (0x08, [0x03, cmd, 0x00, 0x00])
}

fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xff00)
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == RAZER && matches!(dev.product_id, MACRONIX | YSTECH | BLACKSHARK) && channel_of(dev).is_some()
}

pub fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

fn next_sequence() -> u8 {
    let mut cur = SEQUENCE.load(Ordering::Relaxed) as u32;
    let next = (cur % 127) + 1;
    let _ = &mut cur;
    SEQUENCE.store(next as u8, Ordering::Relaxed);
    next as u8
}

pub fn frame_for(product_id: u16, race: &[u8]) -> Vec<u8> {
    if product_id == MACRONIX {
        let mut v = vec![0x01, 0x80, race.len() as u8];
        v.extend_from_slice(race);
        return v;
    }
    let mut frame = vec![0u8; REPORT_SIZE];
    frame[0] = 0x02;
    frame[1] = 0x80;
    frame[2] = race.len() as u8;
    let n = race.len().min(REPORT_SIZE - 5);
    frame[5..5 + n].copy_from_slice(&race[..n]);
    if product_id == BLACKSHARK {
        return frame;
    }
    let crc = crc16_xmodem(&frame);
    frame[3] = (crc & 0xff) as u8;
    frame[4] = (crc >> 8) as u8;
    frame
}

#[derive(Clone, Copy)]
enum Matcher {
    Group(u8),
    Custom(u8),
}

impl Matcher {
    fn matches(&self, seq: u8, f: &[u8]) -> bool {
        match *self {
            Matcher::Group(g) => f.get(10) == Some(&g) && f.get(11) == Some(&(0x80 | seq)),
            Matcher::Custom(c) => f.get(2) == Some(&0x08) && f.get(10) == Some(&c) && f.get(11) == Some(&0x01),
        }
    }
}

fn find_frame(report: &[u8], offset: usize, length: usize, seq: u8, matcher: Matcher) -> Option<Vec<u8>> {
    let end = (offset + length).min(report.len());
    let mut pos = offset;
    while pos + 10 <= end {
        if report[pos] != 0x50 || report[pos + 1] != 0x49 {
            return None;
        }
        let frame_end = pos + 10 + (report[pos + 8] as usize | ((report[pos + 9] as usize) << 8));
        if frame_end > end {
            return None;
        }
        let frame = &report[pos..frame_end];
        if frame.len() >= 13 && matcher.matches(seq, frame) {
            return Some(frame.to_vec());
        }
        pos = frame_end;
    }
    None
}

fn reply_in(product_id: u16, r: &[u8], seq: u8, matcher: Matcher) -> Option<Vec<u8>> {
    if product_id == MACRONIX {
        if r.len() < 3 || r[0] != 0x01 || r[1] != 0x80 {
            return None;
        }
        return find_frame(r, 3, r[2] as usize, seq, matcher);
    }
    if r.len() < 2 || r[0] != 0x02 {
        return None;
    }
    find_frame(r, 2, r[1] as usize, seq, matcher)
}

fn race(handle: &HidHandle, product_id: u16, cmd: (u8, &[u8]), matcher: Matcher) -> Result<Option<Vec<u8>>, String> {
    let (group, body) = cmd;
    let seq = if product_id == BLACKSHARK { 0 } else { next_sequence() };
    let mut race_frame = vec![0x50, 0x41, group, seq];
    race_frame.extend_from_slice(body);
    let out = frame_for(product_id, &race_frame);
    for _ in 0..SENDS {
        handle.write(&out, 400)?;
        let deadline = Instant::now() + Duration::from_millis(REPLY_TIMEOUT_MS);
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let slice = (deadline - now).as_millis().max(1) as u32;
            let Some(frame) = handle.read_timeout(slice) else { break };
            if let Some(reply) = reply_in(product_id, &frame, seq, matcher) {
                return Ok(Some(reply));
            }
        }
    }
    Ok(None)
}

fn enter_app_mode(handle: &HidHandle) -> bool {
    if handle.write(&[0x01, 0x40], 400).is_err() {
        return false;
    }
    let deadline = Instant::now() + Duration::from_millis(REPLY_TIMEOUT_MS);
    while Instant::now() < deadline {
        let slice = (deadline - Instant::now()).as_millis().max(1) as u32;
        let Some(r) = handle.read_timeout(slice) else { return false };
        if r.len() >= 4 && r[0] == 0x01 && r[1] == 0x40 {
            return r[2] == 0x01 && r[3] == 0x01;
        }
    }
    false
}

pub fn millivolts(reply: &[u8]) -> Option<u16> {
    if reply.len() < 15 || reply[12] != 0x00 {
        return None;
    }
    let mv = reply[13] as u16 | ((reply[14] as u16) << 8);
    (2500..=4500).contains(&mv).then_some(mv)
}

pub fn custom_value(reply: &[u8]) -> Option<u8> {
    if reply.len() < 14 || reply[12] < 1 || reply.len() < 13 + reply[12] as usize {
        return None;
    }
    Some(reply[13])
}

pub fn to_percent(mv: i32) -> u8 {
    if mv <= CURVE[0] {
        return 0;
    }
    for i in 1..CURVE.len() {
        if mv < CURVE[i] {
            let pct = (i as i32 - 1) * 10 + ((mv - CURVE[i - 1]) * 10) / (CURVE[i] - CURVE[i - 1]);
            return pct.clamp(0, 100) as u8;
        }
    }
    100
}

pub fn from_samples(samples: &[u16]) -> Reading {
    let mv = *samples.iter().min().unwrap_or(&0);
    let max = *samples.iter().max().unwrap_or(&0);
    let charging = max - mv >= CHARGE_JITTER_MV || mv >= CHARGE_VOLTAGE_MV;
    Reading { capacity: to_percent(mv as i32).max(1), charging: Some(charging), voltage_mv: Some(mv) }
}

fn read_blackshark(handle: &HidHandle) -> Result<Reading, String> {
    let send = |cmd: (u8, &[u8])| -> Result<(), String> {
        let mut race_frame = vec![0x50, 0x41, cmd.0, 0x00];
        race_frame.extend_from_slice(cmd.1);
        handle.write(&frame_for(BLACKSHARK, &race_frame), 400)
    };
    let result = (|| -> Result<Reading, String> {
        for _ in 0..2 {
            send((remote_mode().0, &remote_mode().1))?;
            std::thread::sleep(Duration::from_millis(35));
        }
        let percent = custom_value(&race(handle, BLACKSHARK, (custom_get(PERCENT).0, &custom_get(PERCENT).1), Matcher::Custom(PERCENT))?.ok_or_else(|| "Гарнитура выключена".to_string())?);
        let percent = match percent {
            Some(p) if p <= 100 => p,
            _ => return Err("Гарнитура выключена".into()),
        };
        let cable = custom_value(&race(handle, BLACKSHARK, (custom_get(CABLE).0, &custom_get(CABLE).1), Matcher::Custom(CABLE))?.unwrap_or_default());
        Ok(Reading::new(percent.max(1), Some(cable == Some(1))))
    })();
    let local = local_mode();
    let _ = send((local.0, &local.1));
    result
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF00".to_string())?;
    let pid = dev.product_id;
    let handle = HidHandle::open(ch)?;
    handle.drain();
    if pid == BLACKSHARK {
        return read_blackshark(&handle);
    }
    if pid == MACRONIX && !enter_app_mode(&handle) {
        return Err("Гарнитура не отвечает".into());
    }

    let work = (|| -> Result<Reading, String> {
        let remote = race(&handle, pid, (remote_mode().0, &remote_mode().1), Matcher::Group(0x0e))?.ok_or_else(|| "Гарнитура не отвечает".to_string())?;
        if remote.get(12) != Some(&0x00) {
            return Err("Гарнитура выключена".into());
        }
        let pg = custom_get(PERCENT);
        if let Some(p) = race(&handle, pid, (pg.0, &pg.1), Matcher::Custom(PERCENT))?.and_then(|r| custom_value(&r)) {
            if p <= 100 {
                let cg = custom_get(CABLE);
                let cable = race(&handle, pid, (cg.0, &cg.1), Matcher::Custom(CABLE))?.and_then(|r| custom_value(&r));
                return Ok(Reading::new(p.max(1), Some(cable == Some(1))));
            }
        }
        let mut samples: Vec<u16> = Vec::new();
        for i in 0..SAMPLES {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(SAMPLE_GAP_MS));
            }
            if let Some(mv) = race(&handle, pid, (get_battery().0, &get_battery().1), Matcher::Group(0x06))?.and_then(|r| millivolts(&r)) {
                samples.push(mv);
            }
        }
        if samples.is_empty() {
            return Err("Гарнитура выключена".into());
        }
        Ok(from_samples(&samples))
    })();
    let local = local_mode();
    let _ = race(&handle, pid, (local.0, &local.1), Matcher::Group(0x0e));
    work
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_percent() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31c3);
        assert_eq!(to_percent(3300), 0);
        assert_eq!(to_percent(3680), 10);
        assert_eq!(to_percent(3715), 15);
        // 3900 mV lies between 3870 (50 %) and 3910 (60 %): 50 + 30*10/40 = 57
        assert_eq!(to_percent(3900), 57);
        assert_eq!(to_percent(4150), 100);
        let stable = from_samples(&[3900, 3901]);
        assert_eq!((stable.capacity, stable.charging, stable.voltage_mv), (57, Some(false), Some(3900)));
        let charging = from_samples(&[4100, 4115]);
        assert_eq!(charging.charging, Some(true));
        assert_eq!(from_samples(&[4180, 4180]).charging, Some(true));
    }

    #[test]
    fn frames_and_replies() {
        let mac = frame_for(MACRONIX, &[0x50, 0x41, 0x0e, 1]);
        assert_eq!(&mac[..3], &[0x01, 0x80, 4]);
        let ys = frame_for(YSTECH, &[0x50, 0x41, 0x0e, 1]);
        assert_eq!(ys.len(), 64);
        assert_eq!(&ys[..3], &[0x02, 0x80, 4]);
        // the CRC is computed over the frame with its own bytes 3-4 still zero
        let mut zeroed = ys.clone();
        zeroed[3] = 0;
        zeroed[4] = 0;
        let crc = crc16_xmodem(&zeroed);
        assert_eq!(ys[3], (crc & 0xff) as u8);
        assert_eq!(ys[4], (crc >> 8) as u8);
        let bs = frame_for(BLACKSHARK, &[0x50, 0x41, 0x0e, 0]);
        assert!(bs[3] == 0 && bs[4] == 0);

        // A YSTECH answer report: 02 <len> "PI" frame with group 0x0e echoed, seq 0x80|5
        let mut report = vec![0u8; 24];
        report[0] = 0x02;
        report[1] = 22;
        report[2] = 0x50;
        report[3] = 0x49;
        // frame[8..10] = payload length → report[10..12]; frame[10] = group, frame[11] = 0x80|seq
        report[10] = 6;
        report[11] = 0;
        report[12] = 0x0e; // frame[10]
        report[13] = 0x80 | 5; // frame[11]
        report[14] = 0x00; // frame[12]: 0 means millivolts follow
        report[15] = 0x3c; // frame[13] low
        report[16] = 0x0f; // frame[14] high → 3900 mV
        let reply = reply_in(YSTECH, &report, 5, Matcher::Group(0x0e)).expect("reply");
        assert_eq!(reply.len(), 16);
        assert_eq!(millivolts(&reply), Some(3900));

        // custom answer: frame[2] (report[4]) = 0x08, frame[10] (report[12]) = cmd, frame[11] = 1,
        // custom_value: frame[12] (report[14]) = length, frame[13] (report[15]) = value
        let mut crep = vec![0u8; 24];
        crep[0] = 0x02;
        crep[1] = 22;
        crep[2] = 0x50;
        crep[3] = 0x49;
        crep[4] = 0x08;
        crep[10] = 6;
        crep[12] = 0x21;
        crep[13] = 0x01;
        crep[14] = 1;
        crep[15] = 64;
        let creply = reply_in(YSTECH, &crep, 5, Matcher::Custom(0x21)).expect("custom reply");
        assert_eq!(custom_value(&creply), Some(64));
    }
}
