//! The last two dedicated drivers of the original Battery Hub: ATK's "BitMouse" receivers (373b,
//! collection 0xFF05/0x0001: output report 8, command 7 = level, 15 = charging) and BY Tech's 8K
//! Wireless Receiver keyboards (372e:106c, ATK 373b:1242/1244/1255; 0xFF60/0x0061, 20-byte report 9
//! packets `09 66 <total> <index> <len> <payload> <sum>` with acknowledgement and sync counter).

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

// ---- BitMouse (ATK) ----

fn bitmouse_channel(dev: &HidDevice) -> Option<&HidChannel> {
    if dev.vendor_id != 0x373b {
        return None;
    }
    dev.channels.iter().find(|c| c.usage_page == 0xff05 && c.usage == 0x01)
}

/// 64-byte request: `08 <sum> 72 02 00 <target 01> <command> 01 00 …`.
pub fn bitmouse_request(command: u8) -> Vec<u8> {
    let mut data = vec![0u8; 63];
    data[1] = 0x72;
    data[2] = 0x02;
    data[4] = 0x01;
    data[5] = command;
    data[6] = 0x01;
    let sum: u32 = data[1..].iter().map(|&b| b as u32).sum();
    data[0] = (sum & 0xff) as u8;
    let mut v = Vec::with_capacity(64);
    v.push(0x08);
    v.extend_from_slice(&data);
    v
}

/// The value from a reply to this command, or `None` for any other frame. Status bytes 2 ("busy")
/// and 0xFF (error) are skipped.
pub fn bitmouse_parse_reply(frame: &[u8], command: u8) -> Option<u8> {
    if frame.len() < 8 || frame[5] != command || frame[2] == 0xff || frame[2] == 0x02 {
        return None;
    }
    Some(frame[7])
}

enum AskErr {
    Timeout,
    Write(String),
}

fn bitmouse_ask(handle: &HidHandle, command: u8) -> Result<u8, AskErr> {
    handle.drain();
    handle.write(&bitmouse_request(command), 400).map_err(AskErr::Write)?;
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(50) {
            if let Some(v) = bitmouse_parse_reply(&f, command) {
                return Ok(v);
            }
        }
    }
    Err(AskErr::Timeout)
}

fn read_bitmouse(dev: &HidDevice) -> Result<Reading, String> {
    let ch = bitmouse_channel(dev).ok_or_else(|| "Нет канала 0xFF05:0x0001".to_string())?;
    let handle = HidHandle::open(ch)?;
    let level = match bitmouse_ask(&handle, 7) {
        Ok(v) => v,
        Err(AskErr::Timeout) => return Err("Мышь не отвечает".into()),
        Err(AskErr::Write(e)) => return Err(e),
    };
    if level == 0 || level > 100 {
        return Err("Мышь выключена".into());
    }
    let charging = match bitmouse_ask(&handle, 15) {
        Ok(v) => Some(v == 1),
        Err(_) => None,
    };
    Ok(Reading::new(level, charging))
}

// ---- BY Tech 8K Wireless Receiver (and ATK's 8K keyboard receivers) ----

const REPORT: u8 = 0x09;
const SIZE: usize = 20;
const ACK_WAIT_MS: u64 = 150;
const REPLY_WAIT_MS: u64 = 1500;
const ATK_8K: [u16; 3] = [0x1242, 0x1244, 0x1255];

fn bytech8k_channel(dev: &HidDevice) -> Option<&HidChannel> {
    let known = (dev.vendor_id == 0x372e && dev.product_id == 0x106c)
        || (dev.vendor_id == 0x373b && ATK_8K.contains(&dev.product_id));
    if !known {
        return None;
    }
    dev.channels.iter().find(|c| c.usage_page == 0xff60 && c.usage == 0x61)
}

fn low(bytes: &[u8]) -> u8 {
    (bytes.iter().map(|&b| b as u32).sum::<u32>() & 0xff) as u8
}

fn pad20(head: &[u8]) -> Vec<u8> {
    let mut v = head.to_vec();
    if v.len() < SIZE {
        v.resize(SIZE, 0);
    }
    v
}

/// One 20-byte packet: `09 66 <total|sync2<<5> <index|sync1<<6> <len|sync0<<7> <payload> <sum>`.
pub fn packet(total: u8, index: u8, payload: &[u8], sync: u8) -> Vec<u8> {
    let body_head = [
        0x66,
        total | ((sync & 4) << 5),
        index | ((sync & 2) << 6),
        (payload.len() as u8) | ((sync & 1) << 7),
    ];
    let mut body = Vec::with_capacity(4 + payload.len() + 1);
    body.extend_from_slice(&body_head);
    body.extend_from_slice(payload);
    let sum = low(&body);
    body.push(sum);
    let mut frame = Vec::with_capacity(SIZE);
    frame.push(REPORT);
    frame.extend_from_slice(&body);
    pad20(&frame)
}

/// The 64-byte battery command (`09 87 00 00 01 … <255 - sum>`) as the 5 packets the SDK sends.
pub fn battery_request(sync: u8) -> Vec<Vec<u8>> {
    let mut command = vec![0u8; 63];
    command[0] = 0x87;
    command[3] = 0x01;
    let sum_before = low(&command[..62]) as u32;
    command[62] = (0xffu32.wrapping_sub((REPORT as u32 + sum_before) % 256) & 0xff) as u8;
    let mut data = Vec::with_capacity(64);
    data.push(REPORT);
    data.extend_from_slice(&command);
    let mut out = Vec::with_capacity(5);
    for i in 0..5usize {
        let start = i * 14;
        if start >= data.len() {
            break;
        }
        let end = (start + 14).min(data.len());
        out.push(packet(5, (i + 1) as u8, &data[start..end], (sync.wrapping_add(i as u8)) & 7));
    }
    out
}

fn payload_len(f: &[u8]) -> usize {
    if f.len() > 4 {
        (f[4] & 0x7f) as usize
    } else {
        0
    }
}

pub fn valid(f: &[u8]) -> bool {
    if f.len() < 6 || f[0] != REPORT || f[1] != 0x66 {
        return false;
    }
    let length = payload_len(f);
    length <= 14 && f.len() > 5 + length && f[5 + length] == low(&f[1..5 + length])
}

pub fn ack_for(f: &[u8]) -> Vec<u8> {
    let b4 = f[4] & 0x80;
    let sum = f[1].wrapping_add(f[2]).wrapping_add(f[3]).wrapping_add(b4);
    pad20(&[REPORT, f[1], f[2], f[3], b4, sum])
}

fn level_reading(value: u8, flags: u8) -> Option<Reading> {
    if !(1..=100).contains(&value) {
        return None;
    }
    if flags & 0x0f != 0 {
        return Some(Reading::new(100, Some(false)));
    }
    Some(Reading::new(value, Some(flags & 0xf0 != 0)))
}

/// A reading from one packet, or `None`. Only first packets (`index == 1`) carry the level.
pub fn parse_frame(f: &[u8]) -> Option<Reading> {
    if !valid(f) || payload_len(f) < 4 || (f[3] & 0x7f) != 1 {
        return None;
    }
    if f[5] == 0xfe && f[6] == 0x05 {
        return level_reading(f[7], f[8]);
    }
    let p: usize = if f[5] == REPORT && f[6] == 0x87 { 6 } else { 5 };
    if f[p] != 0x87 || f[p + 1] != 0x00 || payload_len(f) < p + 8 - 5 {
        return None;
    }
    level_reading(f[p + 6], f[p + 7])
}

fn remaining_ms(end: Instant) -> u32 {
    let rem = end.saturating_duration_since(Instant::now()).as_millis().max(1);
    rem.min(200) as u32
}

fn take_packet(handle: &HidHandle, f: &[u8], reading: &mut Option<Reading>) -> bool {
    if !valid(f) {
        return false;
    }
    let length = payload_len(f);
    if length > 0 {
        let _ = handle.write(&ack_for(f), 400);
    }
    if let Some(r) = parse_frame(f) {
        *reading = Some(r);
    }
    length == 0
}

fn read_bytech8k(dev: &HidDevice) -> Result<Reading, String> {
    static SYNC: AtomicU32 = AtomicU32::new(1);
    let ch = bytech8k_channel(dev).ok_or_else(|| "Нет канала 0xFF60:0x61".to_string())?;
    let handle = HidHandle::open(ch)?;
    let mut reading: Option<Reading> = None;
    // frames that arrived since the last poll
    for _ in 0..64 {
        let Some(f) = handle.read_timeout(3) else { break };
        take_packet(&handle, &f, &mut reading);
    }
    if let Some(r) = reading {
        return Ok(r);
    }
    for _attempt in 0..2 {
        if reading.is_some() {
            break;
        }
        let sync = (SYNC.load(Ordering::Relaxed) & 7) as u8;
        let packets = battery_request(sync);
        SYNC.store(((sync as u32) + packets.len() as u32) & 7, Ordering::Relaxed);
        for p in &packets {
            for _try in 0..3 {
                handle.write(p, 400)?;
                let end = Instant::now() + Duration::from_millis(ACK_WAIT_MS);
                let mut acked = false;
                while !acked && Instant::now() < end {
                    if let Some(f) = handle.read_timeout(remaining_ms(end)) {
                        acked = take_packet(&handle, &f, &mut reading);
                    }
                }
                if acked {
                    break;
                }
            }
        }
        let end = Instant::now() + Duration::from_millis(REPLY_WAIT_MS);
        while reading.is_none() && Instant::now() < end {
            if let Some(f) = handle.read_timeout(remaining_ms(end)) {
                take_packet(&handle, &f, &mut reading);
            }
        }
        // Acknowledge the rest of the answer, so the receiver doesn't keep sending it.
        let rest = Instant::now() + Duration::from_millis(300);
        while reading.is_some() && Instant::now() < rest {
            let Some(f) = handle.read_timeout(remaining_ms(rest)) else { break };
            take_packet(&handle, &f, &mut reading);
        }
    }
    reading.ok_or_else(|| "Клавиатура не отвечает".into())
}

// ---- entry ----

pub fn matches(dev: &HidDevice) -> bool {
    bitmouse_channel(dev).is_some() || bytech8k_channel(dev).is_some()
}

pub fn is_bitmouse(dev: &HidDevice) -> bool {
    bitmouse_channel(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    if bitmouse_channel(dev).is_some() {
        DeviceKind::Mouse
    } else if bytech8k_channel(dev).is_some() {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Other
    }
}

pub fn vendor_name(dev: &HidDevice) -> &'static str {
    if dev.vendor_id == 0x373b {
        "ATK"
    } else {
        "BY Tech"
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    if bitmouse_channel(dev).is_some() {
        read_bitmouse(dev)
    } else if bytech8k_channel(dev).is_some() {
        read_bytech8k(dev)
    } else {
        Err("Неподдерживаемое устройство".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmouse_frames() {
        let req = bitmouse_request(7);
        assert_eq!(req.len(), 64);
        assert_eq!(req[0], 0x08);
        assert_eq!(&req[2..8], &[0x72, 0x02, 0x00, 0x01, 0x07, 0x01]);
        let sum: u32 = req[2..].iter().map(|&b| b as u32).sum();
        assert_eq!(req[1] as u32, sum & 0xff);
        let req15 = bitmouse_request(15);
        assert_eq!(req15[6], 15);

        // reply: command echoed at byte 5, value at byte 7; status 02 / FF are skipped
        let mut f = vec![0u8; 10];
        f[5] = 7;
        f[7] = 66;
        assert_eq!(bitmouse_parse_reply(&f, 7), Some(66));
        assert_eq!(bitmouse_parse_reply(&f, 15), None);
        f[2] = 0x02;
        assert_eq!(bitmouse_parse_reply(&f, 7), None);
        f[2] = 0xff;
        assert_eq!(bitmouse_parse_reply(&f, 7), None);
        f[2] = 0x00;
        assert_eq!(bitmouse_parse_reply(&f[..7], 7), None);
        assert_eq!(bitmouse_parse_reply(&f, 7), Some(66));
    }

    fn make_packet_from_payload(payload: &[u8], total: u8, index: u8, sync: u8) -> Vec<u8> {
        packet(total, index, payload, sync)
    }

    #[test]
    fn bytech8k_packets() {
        let packets = battery_request(1);
        assert_eq!(packets.len(), 5);
        for p in &packets {
            assert_eq!(p.len(), 20);
            assert_eq!(p[0], 0x09);
            assert_eq!(p[1], 0x66);
            assert!(valid(p));
        }
        // first packet: total 5, index 1, 9 | sync0 << 7, payload begins 09 87 00 00 01
        let p0 = &packets[0];
        assert_eq!(p0[2], 5);
        assert_eq!(p0[3], 1);
        assert_eq!(p0[4], 14 | 0x80);
        assert_eq!(&p0[5..10], &[0x09, 0x87, 0x00, 0x00, 0x01]);
        // the last packet's payload is only 8 bytes: 64 bytes split 14+14+14+14+8
        let p4 = &packets[4];
        assert_eq!(p4[4] & 0x7f, 8);
        assert_eq!(p4[5 + 8], low(&p4[1..13]));
        // the 64-byte command ends with 0x6E = 255 - (9 + 0x87 + 0x01) % 256
        let mut data = [0u8; 64];
        let mut idx = 0;
        for p in &packets {
            let len = (p[4] & 0x7f) as usize;
            data[idx..idx + len].copy_from_slice(&p[5..5 + len]);
            idx += len;
        }
        assert_eq!(idx, 64);
        assert_eq!(data[0], 0x09);
        assert_eq!(data[1], 0x87);
        assert_eq!(data[4], 0x01);
        assert_eq!(data[63], 0x6e);

        // ack: same header, length byte keeps only the sync bit, sum over the five bytes
        let ack = ack_for(p0);
        assert_eq!(ack.len(), 20);
        assert_eq!(&ack[..5], &[0x09, 0x66, 5, 1, 0x80]);
        assert_eq!(ack[5], 0x66u8.wrapping_add(5).wrapping_add(1).wrapping_add(0x80));
    }

    #[test]
    fn bytech8k_parse_frames() {
        // pushed notice FE 05 <level> <flags>: 39 %, flags 0x10 = charging
        let payload = [0xfe, 0x05, 39, 0x10];
        let f = make_packet_from_payload(&payload, 5, 1, 0);
        let r = parse_frame(&f).unwrap();
        assert_eq!((r.capacity, r.charging), (39, Some(true)));

        // full: low nibble of flags set → 100 %, not charging
        let payload = [0xfe, 0x05, 80, 0x01];
        let f = make_packet_from_payload(&payload, 5, 1, 2);
        let r = parse_frame(&f).unwrap();
        assert_eq!((r.capacity, r.charging), (100, Some(false)));

        // reply 87 00 00 01 00 <length> <level> <flags> at offset 5, or at 6 when 09 87 starts the payload
        let mut payload = [0u8; 8];
        payload[0] = 0x87;
        payload[1] = 0x00;
        payload[6] = 55;
        payload[7] = 0x20;
        let f = make_packet_from_payload(&payload, 5, 1, 0);
        let r = parse_frame(&f).unwrap();
        assert_eq!((r.capacity, r.charging), (55, Some(true)));

        let mut payload = [0u8; 9];
        payload[0] = 0x09;
        payload[1] = 0x87;
        payload[2] = 0x00;
        payload[7] = 70;
        payload[8] = 0x00;
        let f = make_packet_from_payload(&payload, 5, 1, 0);
        let r = parse_frame(&f).unwrap();
        assert_eq!((r.capacity, r.charging), (70, Some(false)));

        // non-first packets never carry a reading
        let payload = [0xfe, 0x05, 39, 0x10];
        let f = make_packet_from_payload(&payload, 5, 2, 0);
        assert!(parse_frame(&f).is_none());
        // corrupt sum is invalid
        let mut f = make_packet_from_payload(&payload, 5, 1, 0);
        f[9] ^= 1;
        assert!(!valid(&f));
    }
}
