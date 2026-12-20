//! Two more vendors ported from the original Battery Hub: Audeze headsets (fragmented report
//! protocol) and Sony INZONE (headsets and the earbuds dongle).

pub mod audeze {
    //! Audeze headsets (3329:4b18/4b19/…, 34f0:3210/5310, 10f5:2280/…): 62-byte output report 6
    //! with a fragmented message envelope on the 0xFF13:0x01 collection (or any vendor collection):
    //!   `06 <len> 80 05 5a <body len> 00 d6 0c 00 …`  (request: command D6 0C)
    //!   input reports: `.. <len> 80 <fragments>`; the reassembled stream holds messages
    //!   `05 <type> <size lo> <size hi> <body…>`: type 0x5D result with body `d6 0c 00 xx <level>`
    //!   (level = body[4]), type 0x5B response with body[2] != 0 → headset is off.
    //! Ported from audeze.js (the PowerShell input-report reader is replaced by collecting input
    //! reports with HidD_GetInputReport plus queued input frames).

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::Duration;

    const REPORT_OUT: u8 = 0x06;
    const REPORT_SIZE: usize = 62;
    const ROUTE_HEADSET: u8 = 0x80;
    const FRAGMENT_OFFSET: usize = 3;
    const MARKER: u8 = 0x05;
    const TYPE_RESPONSE: u8 = 0x5b;
    const TYPE_RESULT: u8 = 0x5d;

    fn known(vid: u16, pid: u16) -> bool {
        match vid {
            0x3329 => matches!(pid, 0x4b19 | 0x4b18 | 0x4b29 | 0x4b28 | 0x4b1e | 0x4ba9),
            0x34f0 => matches!(pid, 0x3210 | 0x5310),
            0x10f5 => matches!(pid, 0x2280 | 0x223c | 0x2232 | 0x2275 | 0x224c | 0x225a | 0x2238 | 0x2242),
            _ => false,
        }
    }

    pub fn matches(dev: &HidDevice) -> bool {
        known(dev.vendor_id, dev.product_id)
    }

    pub fn build_request() -> [u8; REPORT_SIZE] {
        let body = [0xd6u8, 0x0c, 0x00];
        let mut message = vec![MARKER, 0x5a, body.len() as u8, 0x00];
        message.extend_from_slice(&body);
        let mut report = [0u8; REPORT_SIZE];
        report[0] = REPORT_OUT;
        report[1] = message.len() as u8;
        report[2] = ROUTE_HEADSET;
        report[3..3 + message.len()].copy_from_slice(&message);
        report
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Aud {
        Reading(Reading),
        Off,
    }

    pub fn parse_reports(reports: &[Vec<u8>]) -> Option<Aud> {
        let mut stream: Vec<u8> = Vec::new();
        for report in reports {
            let length = *report.get(1)? as usize;
            if length > 0 && report.len() > FRAGMENT_OFFSET {
                let end = (FRAGMENT_OFFSET + length).min(report.len());
                stream.extend_from_slice(&report[FRAGMENT_OFFSET..end]);
            }
        }
        let mut i = 0usize;
        while i + 4 <= stream.len() {
            if stream[i] != MARKER {
                i += 1;
                continue;
            }
            let mtype = stream[i + 1];
            let size = stream[i + 2] as usize | ((stream[i + 3] as usize) << 8);
            let start = i + 4;
            let end = (start + size).min(stream.len());
            let body = &stream[start..end];
            if body.len() >= 2 && body[0] == 0xd6 && body[1] == 0x0c {
                if mtype == TYPE_RESULT && body.len() >= 5 && body[2] == 0x00 {
                    return Some(Aud::Reading(Reading::new(body[4].min(100), None)));
                }
                if mtype == TYPE_RESPONSE && body.get(2).map(|&b| b != 0).unwrap_or(false) {
                    return Some(Aud::Off);
                }
            }
            i = start + size;
        }
        None
    }

    fn preference(c: &HidChannel) -> u8 {
        if c.usage_page == 0xff13 && c.usage == 0x01 {
            2
        } else {
            u8::from(c.usage_page >= 0xff00)
        }
    }

    fn exchange(handle: &HidHandle) -> Vec<Vec<u8>> {
        handle.drain();
        let _ = handle.write(&build_request(), 400);
        let mut reports: Vec<Vec<u8>> = Vec::new();
        for _ in 0..7 {
            std::thread::sleep(Duration::from_millis(100));
            if let Ok(r) = handle.get_input_report(0, REPORT_SIZE) {
                if r.iter().skip(1).any(|&b| b != 0) {
                    reports.push(r);
                }
            }
        }
        // Frames that arrived as ordinary input reports.
        while let Some(f) = handle.read_timeout(20) {
            if f.iter().skip(1).any(|&b| b != 0) {
                reports.push(f);
            }
        }
        reports
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let mut channels: Vec<&HidChannel> = dev.channels.iter().collect();
        channels.sort_by_key(|c| std::cmp::Reverse(preference(c)));
        let last_error = "Нет командного канала";
        for ch in channels {
            let Ok(handle) = HidHandle::open(ch) else { continue };
            let reports = exchange(&handle);
            match parse_reports(&reports) {
                Some(Aud::Reading(r)) => return Ok(r),
                Some(Aud::Off) => return Err("Гарнитура выключена".into()),
                None => return Err("Гарнитура выключена".into()),
            }
        }
        Err(last_error.to_string())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_audeze_fragmented_result() {
            // result message: 05 5d 05 00 d6 0c 00 00 2a   (level 42) split over two input reports
            let msg = [0x05u8, 0x5d, 0x05, 0x00, 0xd6, 0x0c, 0x00, 0x00, 42];
            let r1 = vec![0x00, 4, 0x80, msg[0], msg[1], msg[2], msg[3], 0];
            let r2 = vec![0x00, 5, 0x80, msg[4], msg[5], msg[6], msg[7], msg[8]];
            assert_eq!(parse_reports(&[r1, r2]), Some(Aud::Reading(Reading::new(42, None))));
            // response `05 5b 03 00 d6 0c 01` (body d6 0c, status 1) → headset is off
            let off = vec![0x00, 7, 0x80, 0x05, 0x5b, 0x03, 0x00, 0xd6, 0x0c, 0x01];
            assert_eq!(parse_reports(&[off]), Some(Aud::Off));
            assert_eq!(parse_reports(&[]), None);
            let req = build_request();
            assert_eq!(&req[..10], &[0x06, 7, 0x80, 0x05, 0x5a, 3, 0, 0xd6, 0x0c, 0]);
        }
    }
}

pub mod inzone {
    //! Sony INZONE headsets (054c:0ebf/0fa8) and earbuds dongle (054c:0ec2): 64-byte output report
    //! `02 0c 01 00 fc 08 96 c3 41 04 01 <tid lo> <tid hi> <checksum> …` on 0xFF04:0x0001 (or 0x0002
    //! for headsets); replies are 20-byte (earbuds parts: left f[14], right f[16], case f[18]) or
    //! variable-length (headset: level f[14], charging f[13] != 0, 0xFF = off) with a checksum.
    //! Ported from inzone.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::sync::atomic::{AtomicU16, Ordering};
    use std::time::{Duration, Instant};

    const REPORT_ID: u8 = 0x02;
    const REQUEST_HEAD: [u8; 11] = [0x02, 0x0c, 0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01];
    const REQUEST_LENGTH: usize = 64;
    const BATTERY_EVENT: u8 = 0x04;
    const GET_ANSWER: u8 = 0x10;
    const REPLY_LENGTH: usize = 20;
    const SONY: u16 = 0x054c;
    const DONGLE: u16 = 0x0ec2;
    const REPLY_MS: u64 = 1000;
    const ATTEMPTS: usize = 2;
    static TID_NEXT: AtomicU16 = AtomicU16::new(0x4000);

    fn low_byte(bytes: &[u8]) -> u8 {
        bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b))
    }

    fn next_tid() -> u16 {
        let mut cur = TID_NEXT.load(Ordering::Relaxed);
        loop {
            let next = if cur >= 0xffff { 1 } else { cur + 1 };
            match TID_NEXT.compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => return cur,
                Err(c) => cur = c,
            }
        }
    }

    pub fn request(tid: u16) -> [u8; REQUEST_LENGTH] {
        let mut body = Vec::with_capacity(13);
        body.extend_from_slice(&REQUEST_HEAD);
        body.push((tid & 0xff) as u8);
        body.push(((tid >> 8) & 0xff) as u8);
        let csum = low_byte(&body[6..]);
        let mut req = [0u8; REQUEST_LENGTH];
        req[..body.len()].copy_from_slice(&body);
        req[body.len()] = csum;
        req
    }

    fn level(v: u8) -> Option<u8> {
        (v <= 100).then_some(v)
    }

    #[derive(Debug, Clone, PartialEq)]
    pub struct Parts {
        pub left: Option<u8>,
        pub right: Option<u8>,
        pub case: Option<u8>,
    }

    pub fn parse_reply(frame: &[u8], tid: u16) -> Option<Parts> {
        if frame.len() < REPLY_LENGTH || frame[0] != REPORT_ID {
            return None;
        }
        if frame[9] != BATTERY_EVENT || frame[10] != GET_ANSWER {
            return None;
        }
        if frame[11] != (tid & 0xff) as u8 || frame[12] != ((tid >> 8) & 0xff) as u8 {
            return None;
        }
        if frame[19] != low_byte(&frame[5..19]) {
            return None;
        }
        Some(Parts { left: level(frame[14]), right: level(frame[16]), case: level(frame[18]) })
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Inz {
        Reading(Reading),
        Off,
    }

    pub fn parse_headset(frame: &[u8], tid: u16) -> Option<Inz> {
        if frame.len() < 16 || frame[0] != REPORT_ID {
            return None;
        }
        let len = frame[1] as usize;
        if len + 1 >= frame.len() {
            return None;
        }
        if frame[9] != BATTERY_EVENT || frame[10] != GET_ANSWER {
            return None;
        }
        if frame[11] != (tid & 0xff) as u8 || frame[12] != ((tid >> 8) & 0xff) as u8 {
            return None;
        }
        // checksum covers bytes 5..len+1 and sits at frame[len+1]
        if frame[len + 1] != low_byte(&frame[5..len + 1]) {
            return None;
        }
        if frame[14] == 0xff {
            return Some(Inz::Off);
        }
        if frame[14] <= 100 {
            return Some(Inz::Reading(Reading::new(frame[14], Some(frame[13] != 0))));
        }
        None
    }

    fn command_channel(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff04 && c.usage == 0x0001)
    }

    fn headset_channels(dev: &HidDevice) -> Vec<&HidChannel> {
        [0x0001u16, 0x0002]
            .iter()
            .filter_map(|u| dev.channels.iter().find(|c| c.usage_page == 0xff04 && c.usage == *u))
            .collect()
    }

    fn is_headset(dev: &HidDevice) -> bool {
        dev.vendor_id == SONY && (dev.product_id == 0x0ebf || dev.product_id == 0x0fa8)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        if is_headset(dev) {
            return !headset_channels(dev).is_empty();
        }
        dev.vendor_id == SONY && dev.product_id == DONGLE && command_channel(dev).is_some()
    }

    /// `Ok(Some(v))` = parsed reply, `Ok(None)` = timeout (silent), `Err(e)` = write refused.
    fn exchange<T>(handle: &HidHandle, req: &[u8], parse: &dyn Fn(&[u8]) -> Option<T>) -> Result<Option<T>, String> {
        handle.drain();
        handle.write(req, 400)?;
        let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(100) {
                if let Some(v) = parse(&f) {
                    return Ok(Some(v));
                }
            }
        }
        Ok(None)
    }

    fn read_headset(dev: &HidDevice) -> Result<Reading, String> {
        let mut silent = false;
        let mut refused: Option<String> = None;
        for ch in headset_channels(dev) {
            let Ok(handle) = HidHandle::open(ch) else {
                refused = Some("Не удалось открыть канал гарнитуры".into());
                break;
            };
            for _ in 0..ATTEMPTS {
                let tid = next_tid();
                let req = request(tid);
                let parse = |f: &[u8]| parse_headset(f, tid);
                match exchange(&handle, &req, &parse) {
                    Ok(Some(Inz::Reading(r))) => return Ok(r),
                    Ok(Some(Inz::Off)) => return Err("Гарнитура выключена".into()),
                    Ok(None) => {
                        silent = true;
                    }
                    Err(e) => {
                        refused = Some(e);
                        break;
                    }
                }
            }
        }
        if silent || refused.is_none() {
            Err("Гарнитура выключена".into())
        } else {
            Err(refused.unwrap_or_else(|| "Гарнитура не отвечает".into()))
        }
    }

    fn read_dongle(dev: &HidDevice) -> Result<Reading, String> {
        let ch = command_channel(dev).ok_or_else(|| "Нет командного канала 0xFF04:0001".to_string())?;
        let handle = HidHandle::open(ch)?;
        for _ in 0..ATTEMPTS {
            let tid = next_tid();
            let req = request(tid);
            let parse = |f: &[u8]| parse_reply(f, tid);
            match exchange(&handle, &req, &parse) {
                Ok(Some(parts)) => {
                    let buds: Vec<u8> = [parts.left, parts.right].into_iter().flatten().collect();
                    let Some(min) = buds.iter().min().copied() else {
                        return Err("Наушники выключены или в кейсе".into());
                    };
                    return Ok(Reading::new(min, Some(false)));
                }
                Ok(None) => continue,
                Err(e) => return Err(e),
            }
        }
        Err("Наушники не отвечают".into())
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        if is_headset(dev) {
            read_headset(dev)
        } else {
            read_dongle(dev)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn reply_frame(tid: u16, left: u8, right: u8, case: u8) -> Vec<u8> {
            let mut f = vec![0u8; 20];
            f[0] = REPORT_ID;
            f[9] = BATTERY_EVENT;
            f[10] = GET_ANSWER;
            f[11] = (tid & 0xff) as u8;
            f[12] = (tid >> 8) as u8;
            f[14] = left;
            f[16] = right;
            f[18] = case;
            f[19] = low_byte(&f[5..19]);
            f
        }

        #[test]
        fn parses_inzone_earbuds_and_headset() {
            let tid = 0x4001;
            let f = reply_frame(tid, 80, 64, 0xff);
            assert_eq!(parse_reply(&f, tid), Some(Parts { left: Some(80), right: Some(64), case: None }));
            assert!(parse_reply(&f, 0x4002).is_none());
            let mut bad = f.clone();
            bad[19] ^= 1;
            assert!(parse_reply(&bad, tid).is_none());

            // headset frame: len byte at [1], checksum at [len+1]; level f[14], charging f[13]
            let mut h = vec![0u8; 24];
            h[0] = REPORT_ID;
            h[1] = 21;
            h[9] = BATTERY_EVENT;
            h[10] = GET_ANSWER;
            h[11] = (tid & 0xff) as u8;
            h[12] = (tid >> 8) as u8;
            h[13] = 1;
            h[14] = 70;
            h[22] = low_byte(&h[5..22]);
            assert_eq!(parse_headset(&h, tid), Some(Inz::Reading(Reading::new(70, Some(true)))));
            h[14] = 0xff;
            h[22] = low_byte(&h[5..22]);
            assert_eq!(parse_headset(&h, tid), Some(Inz::Off));

            let req = request(tid);
            assert_eq!(req.len(), 64);
            assert_eq!(&req[..11], &REQUEST_HEAD);
            assert_eq!(req[11], 0x01);
            assert_eq!(req[12], 0x40);
            assert_eq!(req[13], low_byte(&req[6..13]));
            let t1 = next_tid();
            let t2 = next_tid();
            assert_eq!(t2, if t1 >= 0xffff { 1 } else { t1 + 1 });
            assert!(t1 >= 0x4000);
        }
    }
}
