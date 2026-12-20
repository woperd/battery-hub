//! Compact vendor drivers ported from the original Battery Hub: MCHOSE V9 Turbo+ headset,
//! MSI GM41 Lightweight Wireless and Bloody (A4Tech) wireless mice.

pub mod mchose {
    //! MCHOSE V9 Turbo+ headset (3837:600a). It pushes `55 65 <level> <state>` (state 2 battery,
    //! 3 charging, 4 full, 0x1A asleep/off) and answers the same frame to output report 0x55,
    //! `65 01` on the 0xFF90 collection. Ported from mchose.js / M HUB parseBatteryReport.

    use crate::model::Reading;
    use crate::win::hid::{HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == 0x3837 && dev.product_id == 0x600a
    }

    pub fn parse_frame(f: &[u8]) -> Option<Reading> {
        if f.len() < 4 || f[0] != 0x55 || f[1] != 0x65 {
            return None;
        }
        let (level, status) = (f[2], f[3]);
        if level == 0 || status == 0x1a || !(2..=4).contains(&status) || level > 100 {
            return None;
        }
        Some(Reading::new(level, Some(status == 3)))
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = dev
            .channels
            .iter()
            .filter(|c| c.usage_page == 0xff90)
            .max_by_key(|c| c.input_len)
            .ok_or_else(|| "Нет канала 0xFF90".to_string())?;
        let handle = HidHandle::open(ch)?;
        while let Some(f) = handle.read_timeout(5) {
            if let Some(r) = parse_frame(&f) {
                return Ok(r);
            }
        }
        let _ = handle.write(&[0x55, 0x65, 0x01], 400);
        let deadline = Instant::now() + Duration::from_millis(3000);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(100) {
                if let Some(r) = parse_frame(&f) {
                    return Ok(r);
                }
            }
        }
        Err("Гарнитура не отвечает (выключена или спит)".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_mchose_headset_frames() {
            assert_eq!(parse_frame(&[0x55, 0x65, 80, 2]), Some(Reading::new(80, Some(false))));
            assert_eq!(parse_frame(&[0x55, 0x65, 45, 3]), Some(Reading::new(45, Some(true))));
            assert_eq!(parse_frame(&[0x55, 0x65, 100, 4]), Some(Reading::new(100, Some(false))));
            assert!(parse_frame(&[0x55, 0x65, 0, 0x1a]).is_none()); // asleep / off
            assert!(parse_frame(&[0x55, 0x65, 101, 2]).is_none());
            assert!(parse_frame(&[0x55, 0x66, 50, 2]).is_none());
        }
    }
}

pub mod msi {
    //! MSI GM41 Lightweight Wireless (0db0:0d4c receiver, 0db0:0d4b cable). The mouse sends
    //! `A0 <raw lo> <raw hi> <charging>` by itself on 0xFF10:0x0006; level = (raw - 1693) / 3.14,
    //! clamped to 1..100. On the cable it always counts as charging. Ported from msi-gm41.js.

    use crate::model::Reading;
    use crate::win::hid::{HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == 0x0db0
            && (dev.product_id == 0x0d4c || dev.product_id == 0x0d4b)
            && dev.channels.iter().any(|c| c.usage_page == 0xff10 && c.usage == 0x06)
    }

    pub fn parse_frame(f: &[u8], product_id: u16) -> Option<Reading> {
        let o = if f.first() == Some(&0xa0) {
            0usize
        } else if f.get(1) == Some(&0xa0) {
            1usize
        } else {
            return None;
        };
        if f.len() < o + 4 {
            return None;
        }
        let raw = (f[o + 1] as i32) | ((f[o + 2] as i32) << 8);
        let capacity = (((raw - 1693) as f32 / 3.14).trunc() as i32).clamp(1, 100) as u8;
        Some(Reading::new(capacity, Some(product_id == 0x0d4b || f[o + 3] > 0)))
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = dev
            .channels
            .iter()
            .find(|c| c.usage_page == 0xff10 && c.usage == 0x06)
            .ok_or_else(|| "Нет канала 0xFF10:0006".to_string())?;
        let handle = HidHandle::open(ch)?;
        while let Some(f) = handle.read_timeout(5) {
            if let Some(r) = parse_frame(&f, dev.product_id) {
                return Ok(r);
            }
        }
        let deadline = Instant::now() + Duration::from_millis(4000);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(100) {
                if let Some(r) = parse_frame(&f, dev.product_id) {
                    return Ok(r);
                }
            }
        }
        // It sends its level while it is used; until it does, the card waits instead of failing.
        Err("Ждём, пока мышь пришлёт уровень заряда".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_msi_frames() {
            // raw = 1693 + 50 * 3.14 = 1850 → 50 %
            let raw: u16 = 1850;
            let f = [0xa0, (raw & 0xff) as u8, (raw >> 8) as u8, 0];
            assert_eq!(parse_frame(&f, 0x0d4c), Some(Reading::new(50, Some(false))));
            // with a report id byte in front; on the cable always charging
            let g = [0x01, 0xa0, (raw & 0xff) as u8, (raw >> 8) as u8, 1];
            assert_eq!(parse_frame(&g, 0x0d4b), Some(Reading::new(50, Some(true))));
            // out of range raw values clamp to 1..100
            assert_eq!(parse_frame(&[0xa0, 0, 0, 0], 0x0d4c).map(|r| r.capacity), Some(1));
            assert_eq!(parse_frame(&[0xa0, 0xff, 0xff, 0], 0x0d4c).map(|r| r.capacity), Some(100));
            assert!(parse_frame(&[0x55, 1, 2, 3], 0x0d4c).is_none());
            assert!(parse_frame(&[0xa0, 1, 2], 0x0d4c).is_none());
        }
    }
}

pub mod bloody {
    //! Bloody (A4Tech, vendor 0x1956) wireless mice. Two feature reports go out on 0xFF02:0x0001
    //! and the answer arrives as input report 6 on 0xFF01:0x0001:
    //!   `80 00 00 00 00 00 00 7F`, then `80 FF 00 00 00 00 00 80` (unnumbered, 8 bytes)
    //!   `06 56 <percent> <cable>`   percent FF = no radio link to the mouse.
    //! Ported from bloody.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const REQUESTS: [[u8; 9]; 2] = [[0x00, 0x80, 0, 0, 0, 0, 0, 0, 0x7f], [0x00, 0x80, 0xff, 0, 0, 0, 0, 0, 0x80]];

    fn command_channel(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff02 && c.usage == 0x01)
    }

    fn status_channel(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff01 && c.usage == 0x01)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == 0x1956 && command_channel(dev).is_some() && status_channel(dev).is_some()
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Status {
        Reading(Reading),
        Offline,
    }

    pub fn parse_status(f: &[u8]) -> Option<Status> {
        if f.len() < 4 || f[0] != 0x06 || f[1] != 0x56 {
            return None;
        }
        if f[2] == 0xff {
            return Some(Status::Offline);
        }
        if !(1..=100).contains(&f[2]) {
            return None;
        }
        Some(Status::Reading(Reading::new(f[2], Some(f[3] == 1 && f[2] < 100))))
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let command = command_channel(dev).ok_or_else(|| "Нет командного канала 0xFF02:0001".to_string())?;
        let status = status_channel(dev).ok_or_else(|| "Нет канала статуса 0xFF01:0001".to_string())?;
        let out = HidHandle::open(command)?;
        let status_handle = HidHandle::open(status)?; // opened first: Windows keeps reports for open handles
        status_handle.drain();

        let deadline = Instant::now() + Duration::from_millis(3000);
        let mut next_poke = Instant::now();
        while Instant::now() < deadline {
            if Instant::now() >= next_poke {
                for req in &REQUESTS {
                    let mut buf = req.to_vec();
                    let fl = command.feature_len as usize;
                    if buf.len() < fl {
                        buf.resize(fl, 0);
                    }
                    out.set_feature(&buf)?;
                }
                next_poke = Instant::now() + Duration::from_millis(700);
            }
            if let Some(f) = status_handle.read_timeout(100) {
                match parse_status(&f) {
                    Some(Status::Offline) => return Err("Мышь выключена или спит".into()),
                    Some(Status::Reading(r)) => return Ok(r),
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
        fn parses_bloody_status() {
            assert_eq!(parse_status(&[0x06, 0x56, 62, 0]), Some(Status::Reading(Reading::new(62, Some(false)))));
            assert_eq!(parse_status(&[0x06, 0x56, 40, 1]), Some(Status::Reading(Reading::new(40, Some(true)))));
            // on the cable at 100 % it is full, not charging
            assert_eq!(parse_status(&[0x06, 0x56, 100, 1]), Some(Status::Reading(Reading::new(100, Some(false)))));
            assert_eq!(parse_status(&[0x06, 0x56, 0xff, 0]), Some(Status::Offline));
            assert!(parse_status(&[0x06, 0x56, 0, 0]).is_none());
            assert!(parse_status(&[0x06, 0x57, 50, 0]).is_none());
        }
    }
}
