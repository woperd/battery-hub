//! Three more vendor families ported from the original Battery Hub: AKKO / Telink / CHERRY UWB
//! (0xFF1C:0x92 exchange), YJX / MCHOSE G3 (0xFF01:0x10 exchange) and HS6209 receivers.

pub mod akko {
    //! AKKO/Telink/CHERRY UWB devices with the 0xFF1C:0x92 collection: 8-byte output frames
    //! `04 <id> 00 1a <cmd> …`, reply `04 .. .. 1a .. .. .. <status> <level> <charging>`:
    //! status FF/FE = refused, level 0 = offline, level > 100 = keep waiting.
    //! Keyboards (product contains "keyboard"/"kbd") are polled in bursts (12 tries over 150 ms,
    //! 2 rounds 2.6 s apart); mice try several request forms by vendor. Ported from akko.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const REQUEST: [u8; 8] = [0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0];
    const REQUEST_SUMMED: [u8; 8] = [0x04, 0x20, 0x00, 0x1a, 0x06, 0, 0, 0];
    const REQUEST_SHORT: [u8; 8] = [0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0];
    const REQUEST_CHERRY: [u8; 8] = [0x04, 0x72, 0x00, 0x1a, 0x03, 0x00, 0x00, 0x55];
    const TELINK: u16 = 0x320f;
    const CHERRY: u16 = 0x046a;
    const BURST: usize = 12;

    pub fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff1c && c.usage == 0x92)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        channel_of(dev).is_some()
    }

    pub fn is_keyboard(dev: &HidDevice) -> bool {
        let p = dev.product.to_lowercase();
        p.contains("keyboard") || p.contains("kbd")
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Ak {
        Reading(Reading),
        Offline,
        Refused,
    }

    pub fn parse_reply(f: &[u8]) -> Option<Ak> {
        if f.len() < 10 || f[0] != 0x04 || f[3] != 0x1a {
            return None;
        }
        if f[7] == 0xff || f[7] == 0xfe {
            return Some(Ak::Refused);
        }
        if f[8] > 100 {
            return None; // not a level: keep waiting
        }
        if f[8] == 0 {
            return Some(Ak::Offline);
        }
        Some(Ak::Reading(Reading::new(f[8], Some(f[9] == 1))))
    }

    fn exchange(handle: &HidHandle, request: &[u8], timeout_ms: u64) -> Option<Ak> {
        handle.drain();
        let _ = handle.write(request, 400);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(50) {
                if let Some(r) = parse_reply(&f) {
                    return Some(r);
                }
            }
        }
        None
    }

    fn keyboard_bursts(handle: &HidHandle) -> Option<Ak> {
        for round in 0..2 {
            if round > 0 {
                std::thread::sleep(Duration::from_millis(2600));
            }
            for _ in 0..BURST {
                if let Some(r) = exchange(handle, &REQUEST, 150) {
                    if r != Ak::Refused {
                        return Some(r);
                    }
                }
            }
        }
        None
    }

    fn mouse_read(handle: &HidHandle, dev: &HidDevice) -> Option<Ak> {
        let forms: Vec<&[u8; 8]> = if dev.vendor_id == CHERRY {
            vec![&REQUEST_CHERRY, &REQUEST_SUMMED]
        } else if dev.vendor_id == TELINK {
            vec![&REQUEST, &REQUEST_SUMMED, &REQUEST_SHORT]
        } else {
            vec![&REQUEST, &REQUEST_SUMMED]
        };
        let mut off: Option<Ak> = None;
        for request in forms {
            let Some(r) = exchange(handle, request, 2000) else { continue };
            match r {
                Ak::Reading(_) => return Some(r),
                Ak::Offline => {
                    off = Some(Ak::Offline);
                    if dev.vendor_id != TELINK {
                        break;
                    }
                }
                Ak::Refused => {}
            }
        }
        off
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF1C:0x92".to_string())?;
        let handle = HidHandle::open(ch)?;
        let keyboard = is_keyboard(dev);
        let result = if keyboard { keyboard_bursts(&handle) } else { mouse_read(&handle, dev) };
        match result {
            Some(Ak::Reading(r)) => Ok(r),
            Some(Ak::Offline) => Err(if keyboard { "Клавиатура выключена".into() } else { "Мышь выключена".into() }),
            _ => Err(if keyboard { "Клавиатура не отвечает".into() } else { "Мышь не отвечает".into() }),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn reply(status: u8, level: u8, charging: u8) -> Vec<u8> {
            let mut f = vec![0u8; 16];
            f[0] = 0x04;
            f[3] = 0x1a;
            f[7] = status;
            f[8] = level;
            f[9] = charging;
            f
        }

        #[test]
        fn parses_akko_replies() {
            assert_eq!(parse_reply(&reply(0x00, 64, 1)), Some(Ak::Reading(Reading::new(64, Some(true)))));
            assert_eq!(parse_reply(&reply(0x00, 40, 0)), Some(Ak::Reading(Reading::new(40, Some(false)))));
            assert_eq!(parse_reply(&reply(0xff, 0, 0)), Some(Ak::Refused));
            assert_eq!(parse_reply(&reply(0x00, 0, 0)), Some(Ak::Offline));
            assert_eq!(parse_reply(&reply(0x00, 101, 0)), None);
            assert_eq!(parse_reply(&[0x04, 0, 0, 0x1b]), None);
            assert_eq!(REQUEST[0], 0x04);
            assert_eq!(REQUEST_CHERRY[7], 0x55);
        }
    }
}

pub mod yjx {
    //! YJX-family mice (vendors a8a4/a8a5/a8a6/249a), MCHOSE G3 A / G3 V2 (3837:4245/418c, ...) and
    //! VGN YJX (391d:1001/1a01/... + 3837:4042): 65-byte output frames on 0xFF01:0x10:
    //!   `00 55 30 a5 0b 2e 01 01 01 …` (VGN: `00 55 30 …`, or `f0 30 01 …` 64 bytes when refused),
    //!   reply `aa 30 …` / `f0 30 …`: byte 8 = level (0 → offline), byte 9 = charging.
    //! G3 also has a status query `00 55 ed …` → `aa ed …` byte 8: 1 on battery / 2 charging.
    //! Ported from yjx.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff01 && c.usage == 0x10)
    }

    fn is_g3v2(dev: &HidDevice) -> bool {
        dev.vendor_id == 0x3837 && (dev.product_id == 0x4245 || dev.product_id == 0x418c)
    }

    fn is_g3a(dev: &HidDevice) -> bool {
        let mchose = matches!(dev.vendor_id, 0x3837 | 0xa8a4 | 0xa8a5) || format!("{} {}", dev.manufacturer, dev.product).to_lowercase().contains("mchose");
        let p = dev.product.to_lowercase();
        mchose && (p.contains("g3 a") || p.contains("g3a"))
    }

    fn is_vgn_yjx(dev: &HidDevice) -> bool {
        const VGN: [u16; 12] = [0x1001, 0x1a01, 0x1003, 0x1a03, 0x100a, 0x1a09, 0x100b, 0x1a0a, 0x1017, 0x1a14, 0x1019, 0x1a16];
        (dev.vendor_id == 0x391d && VGN.contains(&dev.product_id)) || (dev.vendor_id == 0x3837 && dev.product_id == 0x4042)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        (matches!(dev.vendor_id, 0xa8a4 | 0xa8a5 | 0xa8a6 | 0x249a) || is_g3a(dev) || is_g3v2(dev) || is_vgn_yjx(dev)) && channel_of(dev).is_some()
    }

    fn pad65(head: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; 65];
        v[..head.len()].copy_from_slice(head);
        v
    }

    /// Status frame `aa ed …`: byte 8 = 1 on battery, 2 charging. `Some(false)` = off.
    pub fn parse_status(f: &[u8]) -> Option<bool> {
        if f.len() < 9 || f[0] != 0xaa || f[1] != 0xed || (f[8] != 1 && f[8] != 2) {
            return None;
        }
        Some(f[8] == 2)
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Yj {
        Reading(Reading),
        Offline,
    }

    pub fn parse_reply(f: &[u8]) -> Option<Yj> {
        if f.len() < 10 || (f[0] != 0xaa && f[0] != 0xf0) || f[1] != 0x30 {
            return None;
        }
        if f[8] == 0 || f[8] > 100 {
            return Some(Yj::Offline);
        }
        Some(Yj::Reading(Reading::new(f[8], Some(f[9] == 1))))
    }

    /// Send one request: `Ok(None)` = timeout (no reply), `Err(())` = the write was refused.
    fn exchange<T>(handle: &HidHandle, request: &[u8], timeout_ms: u64, parse: fn(&[u8]) -> Option<T>) -> Result<Option<T>, ()> {
        handle.drain();
        handle.write(request, 400).map_err(|_| ())?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(50) {
                if let Some(v) = parse(&f) {
                    return Ok(Some(v));
                }
            }
        }
        Ok(None)
    }

    fn ask(handle: &HidHandle, request: &[u8]) -> Result<Option<Yj>, ()> {
        match exchange(handle, request, 1500, parse_reply) {
            Ok(v) => Ok(v),
            Err(()) => {
                let f0 = pad65(&[0xf0, 0x30, 0x01])[..64].to_vec();
                match exchange(handle, &f0, 1500, parse_reply) {
                    Ok(v) => Ok(v),
                    Err(()) => {
                        // last resort: the request without trailing zero padding
                        let end = request.iter().rposition(|&b| b != 0).map(|i| i + 1).unwrap_or(request.len());
                        exchange(handle, &request[..end], 1500, parse_reply)
                    }
                }
            }
        }
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF01:0x10".to_string())?;
        let handle = HidHandle::open(ch)?;
        let g3 = is_g3a(dev) || is_g3v2(dev);
        if g3 {
            let status = pad65(&[0x00, 0x55, 0xed]);
            if let Ok(Some(false)) = exchange(&handle, &status, 1500, parse_status) {
                return Err("Мышь выключена или спит".into());
            }
        }
        let request = pad65(&[0x00, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 0x01, 0x01, 0x01]);
        let mut result = ask(&handle, &request);
        if matches!(result, Ok(None)) && is_vgn_yjx(dev) {
            result = ask(&handle, &pad65(&[0x00, 0x55, 0x30]));
        }
        match result {
            Ok(Some(Yj::Reading(r))) => Ok(r),
            Ok(Some(Yj::Offline)) => Err("Мышь выключена или спит".into()),
            Ok(None) => Err("Мышь не отвечает".into()),
            Err(()) => Err("Мышь не отвечает".into()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_yjx_frames() {
            let mut r = vec![0u8; 12];
            r[0] = 0xaa;
            r[1] = 0x30;
            r[8] = 66;
            r[9] = 1;
            assert_eq!(parse_reply(&r), Some(Yj::Reading(Reading::new(66, Some(true)))));
            r[0] = 0xf0;
            r[9] = 0;
            assert_eq!(parse_reply(&r), Some(Yj::Reading(Reading::new(66, Some(false)))));
            r[8] = 0;
            assert_eq!(parse_reply(&r), Some(Yj::Offline));
            assert!(parse_reply(&[0xaa, 0x31, 0, 0, 0, 0, 0, 0, 50, 0]).is_none());
            let mut st = vec![0u8; 10];
            st[0] = 0xaa;
            st[1] = 0xed;
            st[8] = 1;
            assert_eq!(parse_status(&st), Some(false));
            st[8] = 2;
            assert_eq!(parse_status(&st), Some(true));
            assert_eq!(pad65(&[0, 0x55]).len(), 65);
        }
    }
}

pub mod hs6209 {
    //! HS6209-family receivers (1ea7:0064/0066/0169, 32c2:0012/0018/0064/0066, 145f:0326,
    //! 2b89:0043): output frames on 0xFFB5 (usage 1):
    //!   status  `b5 01 00 00 00 00 00 00` → `b5 01 .. <level & 7f>` (charging is not reported)
    //!   link    `b5 05 …` / `b5 67 …` → byte 6/7: 0 = device is off
    //! The status request is repeated every 500 ms for 1.5 s; an input frame `b5 01` carries the
    //! level. Ported from hs6209.js (the PowerShell control-transfer fallback is not needed here:
    //! plain writes go through WriteFile and fall back to HidD_SetOutputReport in `HidHandle`).

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const STATUS: [u8; 8] = [0xb5, 0x01, 0, 0, 0, 0, 0, 0];
    const REGISTERS: [u8; 8] = [0xb5, 0x05, 0, 0, 0, 0, 0, 0];

    fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xffb5 && (c.usage == 0 || c.usage == 0x01))
    }

    pub fn matches(dev: &HidDevice) -> bool {
        let known = match dev.vendor_id {
            0x1ea7 => matches!(dev.product_id, 0x0064 | 0x0066 | 0x0169),
            0x32c2 => matches!(dev.product_id, 0x0012 | 0x0018 | 0x0064 | 0x0066),
            0x145f => dev.product_id == 0x0326,
            0x2b89 => dev.product_id == 0x0043,
            _ => false,
        };
        known && channel_of(dev).is_some()
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Hs {
        Reading(u8),
        Link(u8),
    }

    pub fn parse_frame(f: &[u8]) -> Option<Hs> {
        if f.len() < 4 || f[0] != 0xb5 {
            return None;
        }
        if f[1] == 0x01 {
            let level = f[3] & 0x7f;
            return if (1..=100).contains(&level) { Some(Hs::Reading(level)) } else { None };
        }
        if f.len() >= 8 && f[1] == 0x67 {
            return Some(Hs::Link(f[7]));
        }
        if f.len() >= 7 && f[1] == 0x05 && f[2] == 0x94 {
            return Some(Hs::Link(f[6]));
        }
        None
    }

    /// Listen for up to `ms`, re-sending `request` every 500 ms; returns (reading, link, write_error).
    fn listen(handle: &HidHandle, ms: u64, request: &[u8], link: &mut Option<u8>) -> (Option<u8>, Option<String>) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        let mut next_poke = Instant::now();
        let mut write_error = None;
        while Instant::now() < deadline {
            if Instant::now() >= next_poke {
                if let Err(e) = handle.write(request, 300) {
                    write_error = Some(e);
                }
                next_poke = Instant::now() + Duration::from_millis(500);
            }
            if let Some(f) = handle.read_timeout(100) {
                match parse_frame(&f) {
                    Some(Hs::Reading(level)) => return (Some(level), write_error),
                    Some(Hs::Link(l)) => *link = Some(l),
                    None => {}
                }
            }
        }
        (None, write_error)
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFFB5".to_string())?;
        let handle = HidHandle::open(ch)?;
        handle.drain();
        let mut link: Option<u8> = None;
        let (mut level, mut write_error) = listen(&handle, 1500, &STATUS, &mut link);
        if level.is_none() && link.is_none() {
            let (l, e) = listen(&handle, 800, &REGISTERS, &mut link);
            level = l;
            if write_error.is_none() {
                write_error = e;
            }
        }
        if let Some(level) = level {
            return Ok(Reading::new(level, Some(false)));
        }
        if link == Some(0) {
            return Err("Мышь выключена или спит".into());
        }
        if link.is_none() {
            if let Some(e) = write_error {
                return Err(format!("Не удалось отправить запрос: {e}"));
            }
        }
        Err("Мышь не отвечает".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_hs6209_frames() {
            assert_eq!(parse_frame(&[0xb5, 0x01, 0x00, 64]), Some(Hs::Reading(64)));
            assert_eq!(parse_frame(&[0xb5, 0x01, 0x00, 0x80 | 55]), Some(Hs::Reading(55)));
            assert!(parse_frame(&[0xb5, 0x01, 0x00, 0x00]).is_none());
            assert!(parse_frame(&[0xb5, 0x01, 0x00, 101]).is_none());
            assert_eq!(parse_frame(&[0xb5, 0x67, 0, 0, 0, 0, 0, 1]), Some(Hs::Link(1)));
            assert_eq!(parse_frame(&[0xb5, 0x05, 0x94, 0, 0, 0, 0]), Some(Hs::Link(0)));
            assert!(parse_frame(&[0xb4, 0x01, 0, 50]).is_none());
        }
    }
}
