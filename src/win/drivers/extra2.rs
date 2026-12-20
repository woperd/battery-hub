//! More vendor drivers ported from the original Battery Hub: ATK Holtek receivers, Elecom,
//! GearHub dongles, Zowie and CHERRY UWB keyboards.

pub mod atk_holtek {
    //! ATK mouse receivers on the Holtek platform (373b:10f0/10f1/1178/100f/1010): feature
    //! request `00 82 00 …` on 0xFF10:0x0001, answer is an input frame starting with 0x82:
    //! byte 8 bits 0-6 level, bit 7 charging; byte 9 = 0 (or level 0) means the mouse is away.
    //! Ported from atk-holtek.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const ATK: u16 = 0x373b;
    const PRODUCTS: [u16; 5] = [0x10f0, 0x10f1, 0x1178, 0x100f, 0x1010];
    const GET_CONFIG: u8 = 0x82;
    const REQUEST: [u8; 9] = [0x00, GET_CONFIG, 0, 0, 0, 0, 0, 0, 0];

    fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff10 && c.usage == 1)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == ATK && PRODUCTS.contains(&dev.product_id) && channel_of(dev).is_some()
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Ah {
        Reading(Reading),
        Offline,
    }

    pub fn parse_reply(f: &[u8]) -> Option<Ah> {
        if f.len() < 9 || f[0] != GET_CONFIG {
            return None;
        }
        if f.len() >= 10 && f[9] == 0 {
            return Some(Ah::Offline);
        }
        let level = f[8] & 0x7f;
        if level == 0 || level > 100 {
            return Some(Ah::Offline);
        }
        Some(Ah::Reading(Reading::new(level, Some(f[8] >= 0x80))))
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF10:0001".to_string())?;
        let handle = HidHandle::open(ch)?;
        handle.drain();
        let mut buf = REQUEST.to_vec();
        if buf.len() < ch.feature_len as usize {
            buf.resize(ch.feature_len as usize, 0);
        }
        handle.set_feature(&buf)?;
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(100) {
                match parse_reply(&f) {
                    Some(Ah::Reading(r)) => return Ok(r),
                    Some(Ah::Offline) => return Err("Мышь выключена или спит".into()),
                    None => {}
                }
            }
        }
        Err("Мышь не отвечает".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_atk_holtek_replies() {
            // byte 9 != 0: the report carries the mouse state; byte 8 bit 7 = charging
            let mut f = [0u8; 10];
            f[0] = 0x82;
            f[9] = 1;
            f[8] = 0x80 | 55;
            assert_eq!(parse_reply(&f), Some(Ah::Reading(Reading::new(55, Some(true)))));
            f[8] = 40;
            assert_eq!(parse_reply(&f), Some(Ah::Reading(Reading::new(40, Some(false)))));
            // level 0 or byte 9 == 0 → the mouse is away
            f[8] = 0;
            assert_eq!(parse_reply(&f), Some(Ah::Offline));
            f[9] = 0;
            f[8] = 55;
            assert_eq!(parse_reply(&f), Some(Ah::Offline));
            // a 9-byte frame without byte 9 is still a valid reading
            let mut short = [0u8; 9];
            short[0] = 0x82;
            short[8] = 0x80 | 55;
            assert_eq!(parse_reply(&short), Some(Ah::Reading(Reading::new(55, Some(true)))));
            assert!(parse_reply(&[0x81; 10]).is_none());
        }
    }
}

pub mod elecom {
    //! ELECOM 056e:00e5: battery in a HID input report 0x03 (8 bytes) on the consumer-control
    //! collection 0x0C:0x01; byte 1 is the level (1..=100). Read via HidD_GetInputReport.
    //! Ported from elecom.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};

    const VENDOR: u16 = 0x056e;
    const PRODUCT: u16 = 0x00e5;
    const REPORT_ID: u8 = 0x03;
    const REPORT_SIZE: usize = 8;

    fn battery_channel(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0x0c && c.usage == 0x01)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == VENDOR && dev.product_id == PRODUCT && battery_channel(dev).is_some()
    }

    pub fn parse_report(r: &[u8]) -> Option<Reading> {
        if r.len() < 2 || r[0] != REPORT_ID || r[1] == 0 || r[1] > 100 {
            return None;
        }
        Some(Reading { capacity: r[1], charging: None, voltage_mv: None })
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = battery_channel(dev).ok_or_else(|| "Нет коллекции батареи 0x0C:0x01".to_string())?;
        let handle = HidHandle::open(ch)?;
        let report = handle.get_input_report(REPORT_ID, REPORT_SIZE.max(ch.input_len as usize))?;
        parse_report(&report).ok_or_else(|| "Мышь не отвечает".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_elecom_report() {
            assert_eq!(parse_report(&[0x03, 77, 0, 0, 0, 0, 0, 0]).map(|r| r.capacity), Some(77));
            assert!(parse_report(&[0x03, 0, 0, 0]).is_none());
            assert!(parse_report(&[0x03, 101]).is_none());
            assert!(parse_report(&[0x04, 50]).is_none());
        }
    }
}

pub mod gearhub {
    //! GearHub-family receivers (3151:* with the 0xFFFF:1/2 layout, plus the listed third-party
    //! dongles): feature report 0 (65 bytes) on 0xFFFF:0x0002, request `00 f7 00 00 00 00 00 00 08`
    //! + zeros; reply bytes: 2/4 keyboard level/link, 3/5 mouse level/link, byte 7 pairing kind
    //! (1 keyboard, 2 mouse); link != 0 means the device is away. Ported from gearhub.js.

    use crate::model::{DeviceKind, Reading};
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::Duration;

    const VENDOR: u16 = 0x3151;
    const OTHER_DONGLES: [(u16, u16); 51] = [
        (0x0db0, 0x197e), (0x0db0, 0x8e9a), (0x145f, 0x0376), (0x145f, 0x038d), (0x25aa, 0x2008), (0x25aa, 0x4008), (0x25aa, 0x4018),
        (0x342d, 0xe3e0), (0x342d, 0xe3e1), (0x342d, 0xe3e2), (0x342d, 0xe3e6), (0x342d, 0xe3e7), (0x342d, 0xe3e8), (0x342d, 0xe3f5), (0x342d, 0xe3f6), (0x342d, 0xe3f7),
        (0x342d, 0xe3fb), (0x342d, 0xe3fc), (0x342d, 0xe3fd),
        (0x347a, 0xa302), (0x347a, 0xa305), (0x379a, 0x1804), (0x379a, 0x1807), (0x38a9, 0x0002),
        (0x374a, 0xa205), (0x374a, 0xa217), (0x374a, 0xa220), (0x374a, 0xa223), (0x374a, 0xa226), (0x374a, 0xa229), (0x374a, 0xa234), (0x374a, 0xa237),
        (0x374a, 0xa251), (0x374a, 0xa263), (0x374a, 0xa268), (0x374a, 0xa311), (0x374a, 0xa314), (0x374a, 0xa319), (0x374a, 0xa322), (0x374a, 0xa329),
        (0x391d, 0x1a04), (0x391d, 0x1a08), (0x391d, 0x1a0e), (0x391d, 0x1a13), (0x391d, 0x1a25), (0x391d, 0x1a2b), (0x391d, 0x1a41), (0x391d, 0x1a4e), (0x391d, 0x2a05),
        (0x391d, 0x2a07), (0x391d, 0x2a0f),
    ];

    fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xffff && c.usage == 0x02)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        if OTHER_DONGLES.contains(&(dev.vendor_id, dev.product_id)) {
            return channel_of(dev).is_some();
        }
        dev.vendor_id == VENDOR
            && dev.channels.iter().any(|c| c.usage_page == 0xffff && c.usage == 0x01)
            && channel_of(dev).is_some()
    }

    pub fn kind_of(dev: &HidDevice) -> DeviceKind {
        let p = dev.product.to_lowercase();
        if p.contains("keyboard") || p.contains(" kb") || p.ends_with("kb") {
            DeviceKind::Keyboard
        } else {
            DeviceKind::Mouse
        }
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Gh {
        Reading(Reading),
        Offline,
    }

    pub fn parse_reply(f: &[u8], kind: DeviceKind) -> Option<Gh> {
        if f.len() < 6 || f[1] == 0xf7 || f[1..6].iter().all(|&b| b == 0) {
            return None;
        }
        let paired = match f.get(7) {
            Some(1) => DeviceKind::Keyboard,
            Some(2) => DeviceKind::Mouse,
            _ => kind,
        };
        let (level, link) = if paired == DeviceKind::Keyboard { (f[2], f[4]) } else { (f[3], f[5]) };
        if link != 0 {
            return Some(Gh::Offline);
        }
        if !(1..=100).contains(&level) {
            return None;
        }
        Some(Gh::Reading(Reading::new(level, None)))
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFFFF:0002".to_string())?;
        let handle = HidHandle::open(ch)?;
        let mut request = vec![0u8; 64];
        request[..9].copy_from_slice(&[0x00, 0xf7, 0, 0, 0, 0, 0, 0, 0x08]);
        let key = kind_of(dev);
        let len = 65.max(ch.feature_len as usize);
        for _ in 0..5 {
            handle.set_feature(&request)?;
            std::thread::sleep(Duration::from_millis(15));
            if let Ok(frame) = handle.get_feature(0, len) {
                match parse_reply(&frame, key) {
                    Some(Gh::Reading(r)) => return Ok(r),
                    Some(Gh::Offline) => return Err("Устройство выключено или спит".into()),
                    None => {}
                }
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Err("Приёмник не отвечает".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn frame() -> Vec<u8> {
            vec![0u8; 65]
        }

        #[test]
        fn parses_gearhub_replies() {
            // mouse: f[3] level, f[5] link, f[7] kind = 2
            let mut f = frame();
            f[3] = 64;
            f[7] = 2;
            assert_eq!(parse_reply(&f, DeviceKind::Keyboard), Some(Gh::Reading(Reading::new(64, None))));
            // keyboard: f[2] level, f[4] link, paired kind = 1 overrides the product hint
            let mut k = frame();
            k[2] = 80;
            k[7] = 1;
            assert_eq!(parse_reply(&k, DeviceKind::Mouse), Some(Gh::Reading(Reading::new(80, None))));
            // link != 0 → device is away
            k[4] = 1;
            assert_eq!(parse_reply(&k, DeviceKind::Mouse), Some(Gh::Offline));
            // echo of the request or empty payload is ignored
            let mut echo = frame();
            echo[1] = 0xf7;
            assert!(parse_reply(&echo, DeviceKind::Mouse).is_none());
            assert!(parse_reply(&frame(), DeviceKind::Mouse).is_none());
            let mut bad = frame();
            bad[3] = 101;
            assert!(parse_reply(&bad, DeviceKind::Mouse).is_none());
        }
    }
}

pub mod zowie {
    //! ZOWIE (04a5:800a receiver / 04a5:800d cable): write `08 b4 15 00 …` (16 bytes) to the
    //! 0xFF03 collection, read voltage frames `09 <mv hi> <mv lo> … c8` on 0xFF04:
    //! millivolts = (hi * 256 + lo) * 10; percent from the Li-ion curve; on cable or >= 4.25 V
    //! counts as charging. Ported from zowie.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const VENDOR: u16 = 0x04a5;
    const RECEIVER: u16 = 0x800a;
    const CABLE: u16 = 0x800d;
    const CHARGING_MV: i32 = 4250;
    const CURVE: [(i32, i32); 6] = [(3500, 0), (3680, 10), (3760, 25), (3890, 50), (4000, 75), (4200, 100)];

    fn command_channel(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff03)
    }

    fn reply_channel(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff04)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == VENDOR
            && (dev.product_id == RECEIVER || dev.product_id == CABLE)
            && command_channel(dev).is_some()
            && reply_channel(dev).is_some()
    }

    pub fn percent_of(mv: i32) -> u8 {
        if mv <= CURVE[0].0 {
            return 0;
        }
        for i in 1..CURVE.len() {
            let (v1, p1) = CURVE[i];
            if mv <= v1 {
                let (v0, p0) = CURVE[i - 1];
                let pct = p0 as f32 + ((p1 - p0) as f32 * (mv - v0) as f32) / (v1 - v0) as f32;
                return pct.round().clamp(0.0, 100.0) as u8;
            }
        }
        100
    }

    pub fn millivolts_of(f: &[u8]) -> Option<i32> {
        if f.len() < 5 || f[0] != 0x09 || f[1] == 0xe6 || f[4] != 0xc8 {
            return None;
        }
        Some(((f[1] as i32) * 256 + (f[2] as i32)) * 10)
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let command = command_channel(dev).ok_or_else(|| "Нет канала 0xFF03".to_string())?;
        let reply = reply_channel(dev).ok_or_else(|| "Нет канала 0xFF04".to_string())?;
        let out = HidHandle::open(command)?;
        let inp = HidHandle::open(reply)?;
        inp.drain();
        let mut req = [0u8; 16];
        req[..3].copy_from_slice(&[0x08, 0xb4, 0x15]);
        out.write(&req, 500)?;

        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if let Some(frame) = inp.read_timeout(100) {
                if let Some(mv) = millivolts_of(&frame) {
                    if mv == 0 {
                        return Err("Мышь выключена или спит".into());
                    }
                    return Ok(Reading::new(percent_of(mv), Some(dev.product_id == CABLE || mv >= CHARGING_MV)));
                }
            }
        }
        Err("Мышь не отвечает".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn converts_zowie_curve_and_frames() {
            assert_eq!(percent_of(3000), 0);
            assert_eq!(percent_of(3680), 10);
            assert_eq!(percent_of(3890), 50);
            assert_eq!(percent_of(4200), 100);
            assert_eq!(percent_of(4500), 100);
            assert_eq!(percent_of(3720), 18); // between 3680 (10) and 3760 (25)
            // 3.85 V → (0x01 * 256 + 0x81) * 10 = 3850 mV
            assert_eq!(millivolts_of(&[0x09, 0x01, 0x81, 0x00, 0xc8, 0]), Some(3850));
            assert!(millivolts_of(&[0x09, 0xe6, 0x81, 0x00, 0xc8]).is_none());
            assert!(millivolts_of(&[0x08, 0x01, 0x81, 0x00, 0xc8]).is_none());
        }
    }
}

pub mod cherry {
    //! CHERRY XTRFY K63W Pro UWB dongle (046a:0144): 64-byte output reports on 0xFF1C:0x92.
    //!   online check `04 aa 00 aa …` → reply byte 7 = 00, byte 8 = FF
    //!   battery `04 a0 00 9a 06 …` → `04 .. .. 9a .. .. .. <status> <level> <charging>`
    //!      status 00 = ok (byte 8 level, byte 9 charging), FF/FE = unsupported (try 0x1a request),
    //!      anything else = keyboard is off. Ported from cherry.js.

    use crate::model::Reading;
    use crate::win::hid::{HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const CHERRY: u16 = 0x046a;
    const PRODUCT: u16 = 0x0144;

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == CHERRY && dev.product_id == PRODUCT && dev.channels.iter().any(|c| c.usage_page == 0xff1c && c.usage == 0x92)
    }

    pub fn parse_online(f: &[u8]) -> Option<bool> {
        if f.len() < 9 || f[0] != 0x04 || f[3] != 0xaa {
            return None;
        }
        Some(f[7] == 0x00 && f[8] == 0xff)
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Bat {
        Reading(Reading),
        Offline,
        Unsupported,
    }

    pub fn parse_battery(f: &[u8], cmd: u8) -> Option<Bat> {
        if f.len() < 10 || f[0] != 0x04 || f[3] != cmd {
            return None;
        }
        if f[7] == 0xff || f[7] == 0xfe {
            return Some(Bat::Unsupported);
        }
        if f[7] != 0x00 || f[8] == 0 || f[8] > 100 {
            return Some(Bat::Offline);
        }
        Some(Bat::Reading(Reading::new(f[8], Some(f[9] == 1))))
    }

    fn exchange_gen<T>(handle: &HidHandle, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<T>) -> Option<T> {
        handle.drain();
        let _ = handle.write(request, 500);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(100) {
                if let Some(v) = parse(&f) {
                    return Some(v);
                }
            }
        }
        None
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = dev.channels.iter().find(|c| c.usage_page == 0xff1c && c.usage == 0x92).ok_or_else(|| "Нет канала 0xFF1C:0x92".to_string())?;
        let handle = HidHandle::open(ch)?;

        let mut online = vec![0u8; 64];
        online[..4].copy_from_slice(&[0x04, 0xaa, 0x00, 0xaa]);
        if let Some(is_online) = exchange_gen(&handle, &online, 1500, &parse_online) {
            if !is_online {
                return Err("Клавиатура выключена".into());
            }
        }

        let mut req9a = vec![0u8; 64];
        req9a[..5].copy_from_slice(&[0x04, 0xa0, 0x00, 0x9a, 0x06]);
        let mut req1a = vec![0u8; 64];
        req1a[..5].copy_from_slice(&[0x04, 0x20, 0x00, 0x1a, 0x06]);

        let mut result = exchange_gen(&handle, &req9a, 2000, &|f| parse_battery(f, 0x9a));
        if matches!(result, Some(Bat::Unsupported)) {
            result = exchange_gen(&handle, &req1a, 2000, &|f| parse_battery(f, 0x1a));
        }
        match result {
            Some(Bat::Reading(r)) => Ok(r),
            Some(_) => Err("Клавиатура выключена".into()),
            None => Err("Клавиатура не отвечает".into()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn frame(cmd: u8) -> Vec<u8> {
            let mut f = vec![0u8; 64];
            f[0] = 0x04;
            f[3] = cmd;
            f
        }

        #[test]
        fn parses_cherry_frames() {
            let mut on = frame(0xaa);
            on[7] = 0x00;
            on[8] = 0xff;
            assert_eq!(parse_online(&on), Some(true));
            on[8] = 0x00;
            assert_eq!(parse_online(&on), Some(false));
            assert!(parse_online(&frame(0x9a)).is_none());

            let mut b = frame(0x9a);
            b[7] = 0x00;
            b[8] = 73;
            b[9] = 1;
            assert_eq!(parse_battery(&b, 0x9a), Some(Bat::Reading(Reading::new(73, Some(true)))));
            b[9] = 0;
            assert_eq!(parse_battery(&b, 0x9a), Some(Bat::Reading(Reading::new(73, Some(false)))));
            // wrong echo → ignored; unsupported status; zero level → offline
            assert!(parse_battery(&b, 0x1a).is_none());
            b[7] = 0xff;
            assert_eq!(parse_battery(&b, 0x9a), Some(Bat::Unsupported));
            b[7] = 0x00;
            b[8] = 0;
            assert_eq!(parse_battery(&b, 0x9a), Some(Bat::Offline));
        }
    }
}
