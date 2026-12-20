//! Serial-port (COM) headset drivers ported from the original Battery Hub: ATK N9 PRO / N9 Ultra,
//! Razer Kraken (1532:052c) and Sony INZONE (054c:0e53). Each device exposes a USB CDC serial
//! port; the original spawns `serial-exchange.ps1`, here the `serialport` crate is used directly.

use std::time::{Duration, Instant};

fn find_port(vid: u16, pid: u16) -> Result<String, String> {
    use serialport::SerialPortType;
    let ports = serialport::available_ports().map_err(|e| format!("Не удалось перечислить COM-порты: {e}"))?;
    for p in ports {
        if let SerialPortType::UsbPort(info) = p.port_type {
            if info.vid == vid && info.pid == pid {
                return Ok(p.port_name);
            }
        }
    }
    Err("COM-порт устройства не найден".into())
}

fn open_port(name: &str, baud: u32, dtr: bool, timeout_ms: u64) -> Result<Box<dyn serialport::SerialPort>, String> {
    let mut port = serialport::new(name, baud)
        .timeout(Duration::from_millis(timeout_ms))
        .open()
        .map_err(|e| format!("Не удалось открыть {name} (возможно, порт занят другой программой): {e}"))?;
    if dtr {
        let _ = port.write_data_terminal_ready(true);
    }
    Ok(port)
}

fn read_window(port: &mut dyn serialport::SerialPort, ms: u64) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut out = Vec::new();
    let mut buf = [0u8; 256];
    while Instant::now() < deadline {
        match port.read(&mut buf) {
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
    }
    out
}

pub mod atk_serial {
    //! ATK N9 PRO (373b:11cb dongle, 11ca cable) and N9 Ultra (1204 / 1203) over their COM port:
    //! 64-byte frames `02 <cmd> <sub> <data…>`; LINK `00 04` (data[1] != 1 → headset off) and
    //! BATTERY `00 03` (data[1]: bits 0-6 level, bit 7 charging). Ported from atk-serial.js.
    use super::*;
    use crate::model::Reading;

    const VENDOR: u16 = 0x373b;
    const PRODUCTS: [u16; 4] = [0x11cb, 0x11ca, 0x1204, 0x1203];
    const LINK: [u8; 2] = [0x00, 0x04];
    const BATTERY: [u8; 2] = [0x00, 0x03];
    const FRAME: usize = 64;

    pub fn matches(dev: &crate::win::hid::HidDevice) -> bool {
        dev.vendor_id == VENDOR && PRODUCTS.contains(&dev.product_id)
    }

    pub fn display_name(pid: u16) -> &'static str {
        match pid {
            0x11cb | 0x11ca => "ATK N9 PRO",
            0x1204 | 0x1203 => "ATK N9 Ultra",
            _ => "ATK гарнитура",
        }
    }

    pub fn find_reply(bytes: &[u8], cmd: [u8; 2]) -> Option<&[u8]> {
        let mut at = 0;
        while at + FRAME <= bytes.len() {
            if bytes[at + 1] == cmd[0] && bytes[at + 2] == cmd[1] {
                return Some(&bytes[at + 3..at + FRAME]);
            }
            at += FRAME;
        }
        None
    }

    pub fn parse_battery(data: &[u8]) -> Option<Reading> {
        let raw = *data.get(1)?;
        let level = raw & 0x7f;
        (1..=100).contains(&level).then(|| Reading::new(level, Some(raw & 0x80 != 0)))
    }

    pub fn read_battery(dev: &crate::win::hid::HidDevice) -> Result<Reading, String> {
        let name = find_port(dev.vendor_id, dev.product_id)?;
        let mut port = open_port(&name, 115200, false, 100)?;
        let mut replies: Vec<Vec<u8>> = Vec::new();
        for req in [LINK, BATTERY] {
            let frame = [0x02, req[0], req[1]];
            port.write_all(&frame).map_err(|e| format!("Запись в {name}: {e}"))?;
            replies.push(read_window(port.as_mut(), 700));
        }
        if let Some(link) = find_reply(&replies[0], LINK) {
            if link.len() > 1 && link[1] != 1 {
                return Err("Гарнитура выключена".into());
            }
        }
        match find_reply(&replies[1], BATTERY).and_then(parse_battery) {
            Some(r) => Ok(r),
            None => Err("Гарнитура не отвечает".into()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_atk_serial_frames() {
            let mut bytes = vec![0u8; 128];
            // frame 0: link answer, data[1] = 1 (connected)
            bytes[1] = 0x00;
            bytes[2] = 0x04;
            bytes[3 + 1] = 1;
            // frame 1: battery answer, level 55 + charging
            bytes[64 + 1] = 0x00;
            bytes[64 + 2] = 0x03;
            bytes[64 + 3 + 1] = 0x80 | 55;
            let link = find_reply(&bytes, LINK).unwrap();
            assert_eq!(link[1], 1);
            let bat = find_reply(&bytes[64..], BATTERY).unwrap();
            assert_eq!(parse_battery(bat), Some(Reading::new(55, Some(true))));
            assert!(parse_battery(&[0, 0]).is_none());
            assert_eq!(display_name(0x11cb), "ATK N9 PRO");
        }
    }
}

pub mod kraken_serial {
    //! Razer Kraken for Console (1532:052c) over COM (DTR on): request `01 f3 ff 18 02 20 24`
    //! padded to 28 bytes; reply starts `04 0e 1c 01 f3 ff 00 02 20 24`, byte 10 = flags (bit 2
    //! charging), byte 13 = level (0..100), 31-byte packet. Ported from kraken-serial.js.
    use super::*;
    use crate::model::Reading;

    const VENDOR: u16 = 0x1532;
    const PRODUCT: u16 = 0x052c;
    const REQUEST: [u8; 7] = [0x01, 0xf3, 0xff, 0x18, 0x02, 0x20, 0x24];
    const REPLY: [u8; 8] = [0x04, 0x0e, 0x1c, 0x01, 0xf3, 0xff, 0x00, 0x02];
    const REPLY_LENGTH: usize = 31;

    pub fn matches(dev: &crate::win::hid::HidDevice) -> bool {
        dev.vendor_id == VENDOR && dev.product_id == PRODUCT
    }

    pub fn parse_status(bytes: &[u8]) -> Option<Reading> {
        if bytes.len() < REPLY_LENGTH {
            return None;
        }
        for at in 0..=bytes.len() - REPLY_LENGTH {
            if bytes[at..at + 8] != REPLY || bytes[at + 9] != 0x24 {
                continue;
            }
            let flags = bytes[at + 10];
            let level = bytes[at + 13];
            if level > 100 {
                continue;
            }
            return Some(Reading::new(level, Some(flags & 0x04 != 0)));
        }
        None
    }

    pub fn read_battery(dev: &crate::win::hid::HidDevice) -> Result<Reading, String> {
        let name = find_port(dev.vendor_id, dev.product_id)?;
        let mut port = open_port(&name, 115200, true, 100)?;
        let mut frame = [0u8; 28];
        frame[..REQUEST.len()].copy_from_slice(&REQUEST);
        port.write_all(&frame).map_err(|e| format!("Запись в {name}: {e}"))?;
        let reply = read_window(port.as_mut(), 700);
        parse_status(&reply).ok_or_else(|| "Гарнитура выключена или не отвечает".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_kraken_status() {
            let mut b = vec![0u8; 40];
            let at = 5;
            b[at..at + 8].copy_from_slice(&REPLY);
            b[at + 8] = 0x20;
            b[at + 9] = 0x24;
            b[at + 10] = 0x04;
            b[at + 13] = 62;
            assert_eq!(parse_status(&b), Some(Reading::new(62, Some(true))));
            b[at + 10] = 0;
            assert_eq!(parse_status(&b), Some(Reading::new(62, Some(false))));
            b[at + 13] = 101;
            assert!(parse_status(&b).is_none());
            assert!(parse_status(&b[..20]).is_none());
        }
    }
}

pub mod inzone_serial {
    //! Sony INZONE (054c:0e53) over COM at 460800 baud with DTR: request
    //! `01 00 fc 08 96 c3 41 04 01 01 00 <sum of bytes 4..>`; reply `04 ff 0b <packet 14 bytes>`,
    //! checksum = sum of packet bytes 3..13 at index 13; byte 11 status, byte 12 level
    //! (0xFF = off, >100 = charging at level-100). Ported from inzone-serial.js.
    use super::*;
    use crate::model::Reading;

    const VENDOR: u16 = 0x054c;
    const PRODUCT: u16 = 0x0e53;
    const REPLY_LENGTH: usize = 14;

    pub fn matches(dev: &crate::win::hid::HidDevice) -> bool {
        dev.vendor_id == VENDOR && dev.product_id == PRODUCT
    }

    fn low_byte(bytes: &[u8]) -> u8 {
        bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b))
    }

    pub fn request(tid: u16) -> [u8; 12] {
        let body: [u8; 11] = [0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01, (tid & 0xff) as u8, (tid >> 8) as u8];
        let mut req = [0u8; 12];
        req[..11].copy_from_slice(&body);
        req[11] = low_byte(&body[4..]);
        req
    }

    /// Returns (status, level) from the first valid `04 ff 0b …` packet.
    pub fn parse_frame(bytes: &[u8]) -> Option<(u8, u8)> {
        if bytes.len() < REPLY_LENGTH {
            return None;
        }
        for at in 0..=bytes.len() - REPLY_LENGTH {
            if bytes[at] != 0x04 || bytes[at + 1] != 0xff || bytes[at + 2] != 0x0b {
                continue;
            }
            let packet = &bytes[at..at + REPLY_LENGTH];
            if low_byte(&packet[3..13]) != packet[13] {
                continue;
            }
            return Some((packet[11], packet[12]));
        }
        None
    }

    pub enum InzSerial {
        Reading(Reading),
        Off,
        Invalid,
    }

    pub fn to_reading(status: u8, level: u8) -> InzSerial {
        if level == 0xff {
            return InzSerial::Off;
        }
        if level > 100 {
            let capacity = level - 100;
            return if capacity <= 100 { InzSerial::Reading(Reading::new(capacity, Some(true))) } else { InzSerial::Invalid };
        }
        InzSerial::Reading(Reading::new(level, Some(status != 0)))
    }

    pub fn read_battery(dev: &crate::win::hid::HidDevice) -> Result<Reading, String> {
        let name = find_port(dev.vendor_id, dev.product_id)?;
        let req = request(0x0001);
        for _ in 0..2 {
            let mut port = open_port(&name, 460800, true, 100)?;
            port.write_all(&req).map_err(|e| format!("Запись в {name}: {e}"))?;
            let reply = read_window(port.as_mut(), 1500);
            let Some((status, level)) = parse_frame(&reply) else { continue };
            return match to_reading(status, level) {
                InzSerial::Reading(r) => Ok(r),
                InzSerial::Off => Err("Гарнитура выключена".into()),
                InzSerial::Invalid => Err("Гарнитура не отвечает".into()),
            };
        }
        Err("Гарнитура выключена или не отвечает".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_inzone_serial_frames() {
            let req = request(1);
            assert_eq!(req.len(), 12);
            assert_eq!(&req[..11], &[0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01, 0x01, 0x00]);
            assert_eq!(req[11], low_byte(&req[4..11]));

            let mut b = vec![0u8; 20];
            let at = 2;
            b[at] = 0x04;
            b[at + 1] = 0xff;
            b[at + 2] = 0x0b;
            b[at + 11] = 1; // status
            b[at + 12] = 64; // level
            b[at + 13] = low_byte(&b[at + 3..at + 13]);
            assert_eq!(parse_frame(&b), Some((1, 64)));
            assert!(matches!(to_reading(1, 64), InzSerial::Reading(r) if r.capacity == 64 && r.charging == Some(true)));
            assert!(matches!(to_reading(0, 55), InzSerial::Reading(r) if r.capacity == 55 && r.charging == Some(false)));
            assert!(matches!(to_reading(0, 0xff), InzSerial::Off));
            assert!(matches!(to_reading(0, 100 + 44), InzSerial::Reading(r) if r.capacity == 44 && r.charging == Some(true)));
            b[at + 13] ^= 1;
            assert!(parse_frame(&b).is_none());
        }
    }
}
