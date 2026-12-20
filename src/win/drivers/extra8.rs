//! RAWM / "rawm" receiver (1915:232a) on 0xFF00:0x0001, ported from rawm.js.
//!
//! A stream protocol: output packets `00 <channel: c0|ch | 80|len> <frame>` (receiver channel
//! 0xFF, mouse channel 0). Input reports carry chunks; the stream is reassembled and searched
//! for frames `FF FF FF FF <len hi|cmd> <len lo> <payload…>` (length = 2 + payload). The app
//! queries the receiver with a unix-time frame `01 00 03 00 00 <time 8 bytes LE>` (command
//! 0x01|size nibble), gets a JSON payload with `"battery":N` / `"chr":N` in a query result
//! (command 0x02), then queries the mouse the same way. Notifications (command 0x0B) with
//! payload `17 <level> <charging>` are pushed by the mouse on its own.

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const VENDOR: u16 = 0x1915;
const RECEIVER: u16 = 0x232a;
const REPORT_LENGTH: usize = 64;
const RECEIVER_CHANNEL: u8 = 0xff;
const MOUSE_CHANNEL: u8 = 0;
const QUERY: u8 = 0x01;
const QUERY_RESULT: u8 = 0x02;
const NOTIFY: u8 = 0x0b;
const NOTIFY_MOUSE_BATTERY: u8 = 0x17;
const OS_PC: u8 = 0x03;
const MAGIC: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
const RECEIVER_MS: u64 = 1500;
const ALIVE_MS: u64 = 3000;

fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
    dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == VENDOR && dev.product_id == RECEIVER && channel_of(dev).is_some()
}

pub fn query_frame(seconds: u64) -> Vec<u8> {
    let mut time = [0u8; 8];
    let mut t = seconds;
    for b in time.iter_mut() {
        *b = (t & 0xff) as u8;
        t >>= 8;
    }
    let mut frame = vec![QUERY, 0, OS_PC, 0x00, 0x00];
    frame.extend_from_slice(&time);
    let len = frame.len();
    frame[0] |= (((len >> 4) & 0x0f) as u8) << 4;
    frame[1] = (len & 0xff) as u8;
    frame
}

pub fn packet(channel: u8, frame: &[u8]) -> [u8; REPORT_LENGTH] {
    let mut bytes = vec![(0x80u8 | frame.len() as u8)];
    bytes.extend_from_slice(frame);
    let body: Vec<u8> = if channel == RECEIVER_CHANNEL {
        bytes
    } else {
        let mut v = vec![0xc0 | channel];
        v.extend_from_slice(&bytes);
        v
    };
    let mut out = [0u8; REPORT_LENGTH];
    out[0] = 0x00;
    let n = body.len().min(REPORT_LENGTH - 1);
    out[1..1 + n].copy_from_slice(&body[..n]);
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub channel: u8,
    pub command: u8,
    pub payload: Vec<u8>,
}

pub struct Reader {
    streams: HashMap<u8, Vec<u8>>,
}

impl Reader {
    pub fn new() -> Self {
        Self { streams: HashMap::new() }
    }

    fn index_of_magic(bytes: &[u8]) -> Option<usize> {
        bytes.windows(4).position(|w| w == MAGIC)
    }

    pub fn feed(&mut self, report: &[u8]) -> Vec<Frame> {
        if report.is_empty() {
            return Vec::new();
        }
        let mut b: &[u8] = report;
        let mut channel = RECEIVER_CHANNEL;
        if b[0] & 0xc0 == 0xc0 {
            channel = b[0] & 0x3f;
            b = &b[1..];
        }
        if b.is_empty() || b[0] & 0xc0 == 0x40 {
            return Vec::new();
        }
        let n = (b[0] & 0x3f) as usize;
        let take = (1 + n).min(b.len());
        let mut rest = self.streams.get(&channel).cloned().unwrap_or_default();
        rest.extend_from_slice(&b[1..take]);

        let mut frames = Vec::new();
        loop {
            let Some(at) = Self::index_of_magic(&rest) else {
                let keep = rest.len().saturating_sub(3);
                rest = rest[keep..].to_vec();
                break;
            };
            let start = at + 4;
            if rest.len() < start + 2 {
                rest = rest[at..].to_vec();
                break;
            }
            let length = (((rest[start] & 0xf0) as usize) << 4) | rest[start + 1] as usize;
            if length < 2 {
                rest = rest[start..].to_vec();
                continue;
            }
            if rest.len() < start + length {
                rest = rest[at..].to_vec();
                break;
            }
            frames.push(Frame { channel, command: rest[start] & 0x0f, payload: rest[start + 2..start + length].to_vec() });
            rest = rest[start + length..].to_vec();
        }
        self.streams.insert(channel, rest);
        frames
    }
}

fn json_number(text: &str, key: &str) -> Option<u32> {
    let needle = format!("\"{key}\"");
    let pos = text.find(&needle)? + needle.len();
    let rest = &text[pos..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

pub fn reading_of(frame: &Frame) -> Option<Reading> {
    if frame.command == NOTIFY && frame.payload.first() == Some(&NOTIFY_MOUSE_BATTERY) && frame.payload.len() >= 3 {
        let level = frame.payload[1];
        return (1..=100).contains(&level).then(|| Reading::new(level, Some(frame.payload[2] == 1)));
    }
    if frame.command != QUERY_RESULT {
        return None;
    }
    let end = frame.payload.iter().position(|&b| b == 0).unwrap_or(frame.payload.len());
    let text = String::from_utf8_lossy(&frame.payload[..end]);
    let level = json_number(&text, "battery")?;
    if !(1..=100).contains(&level) {
        return None;
    }
    let charging = json_number(&text, "chr") == Some(1);
    Some(Reading::new(level as u8, Some(charging)))
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF00:0001".to_string())?;
    let handle = HidHandle::open(ch)?;
    let mut reader = Reader::new();
    let mut pushed: Option<Reading> = None;

    // The newest level the mouse sent on its own since the last read.
    while let Some(report) = handle.read_timeout(5) {
        for f in reader.feed(&report) {
            if f.channel == MOUSE_CHANNEL {
                if let Some(r) = reading_of(&f) {
                    pushed = Some(r);
                }
            }
        }
    }

    handle.write(&packet(RECEIVER_CHANNEL, &query_frame(now_seconds())), 400)?;

    // Wait for the receiver's query result (up to 1.5 s); pick up mouse notifications meanwhile.
    let deadline = Instant::now() + Duration::from_millis(RECEIVER_MS);
    let mut receiver_answered = false;
    let mut last_read_error = false;
    while Instant::now() < deadline {
        let Some(report) = handle.read_timeout(100) else {
            last_read_error = true;
            continue;
        };
        for f in reader.feed(&report) {
            if f.channel == MOUSE_CHANNEL {
                if let Some(r) = reading_of(&f) {
                    pushed = Some(r);
                }
            } else if f.channel == RECEIVER_CHANNEL && f.command == QUERY_RESULT {
                receiver_answered = true;
                break;
            }
        }
        if receiver_answered {
            break;
        }
    }
    let _ = last_read_error;
    if !receiver_answered {
        return pushed.ok_or_else(|| "Приёмник не отвечает".to_string());
    }

    handle.write(&packet(MOUSE_CHANNEL, &query_frame(now_seconds())), 400)?;
    let deadline = Instant::now() + Duration::from_millis(ALIVE_MS);
    while Instant::now() < deadline {
        if let Some(report) = handle.read_timeout(100) {
            for f in reader.feed(&report) {
                if f.channel == MOUSE_CHANNEL {
                    if let Some(r) = reading_of(&f) {
                        return Ok(r);
                    }
                }
            }
        }
    }
    pushed.ok_or_else(|| "Мышь выключена или спит".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream_report(channel: u8, inner: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LENGTH];
        let n = inner.len() as u8;
        let mut idx = 0;
        if channel != RECEIVER_CHANNEL {
            r[0] = 0xc0 | channel;
            idx = 1;
        }
        r[idx] = 0x80 | n;
        r[idx + 1..idx + 1 + inner.len()].copy_from_slice(inner);
        r
    }

    fn inner_frame(command: u8, payload: &[u8]) -> Vec<u8> {
        let length = 2 + payload.len();
        // header byte: bits 4-7 = length bits 8-11, bits 0-3 = command; next byte = length bits 0-7
        let mut v = vec![0xff, 0xff, 0xff, 0xff, (((length >> 8) & 0x0f) as u8) << 4 | (command & 0x0f), (length & 0xff) as u8];
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn builds_and_parses_rawm_frames() {
        // query frame: 13 bytes, LE unix time in bytes 5..13
        let q = query_frame(0x0102030405);
        assert_eq!(q.len(), 13);
        assert_eq!(&q[..5], &[0x01, 13, 0x03, 0x00, 0x00]);
        assert_eq!(&q[5..13], &[0x05, 0x04, 0x03, 0x02, 0x01, 0, 0, 0]);
        let pk = packet(RECEIVER_CHANNEL, &q);
        assert_eq!(pk[0], 0x00);
        assert_eq!(pk[1], 0x80 | 13);
        assert_eq!(&pk[2..15], &q[..]);
        let pk_mouse = packet(MOUSE_CHANNEL, &q);
        assert_eq!(pk_mouse[1], 0xc0);
        assert_eq!(pk_mouse[2], 0x80 | 13);

        // notify frame from the mouse channel: 0B 17 <level 70> <charging 1>
        let notify = inner_frame(NOTIFY, &[NOTIFY_MOUSE_BATTERY, 70, 1]);
        let mut reader = Reader::new();
        let frames = reader.feed(&stream_report(MOUSE_CHANNEL, &notify));
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].channel, MOUSE_CHANNEL);
        assert_eq!(frames[0].command, NOTIFY);
        assert_eq!(reading_of(&frames[0]), Some(Reading::new(70, Some(true))));

        // JSON query result: 02 <{"battery":64,"chr":1}>
        let json = br#"{"battery":64,"chr":1}"#;
        let res = inner_frame(QUERY_RESULT, json);
        let mut reader = Reader::new();
        // split across two reports to exercise reassembly
        let half = res.len() / 2;
        assert!(reader.feed(&stream_report(MOUSE_CHANNEL, &res[..half])).is_empty());
        let frames = reader.feed(&stream_report(MOUSE_CHANNEL, &res[half..]));
        assert_eq!(frames.len(), 1);
        assert_eq!(reading_of(&frames[0]), Some(Reading::new(64, Some(true))));
        assert_eq!(json_number("{\"battery\": 55 }", "battery"), Some(55));
        assert_eq!(json_number("{\"battery\": 55 }", "chr"), None);
    }
}
