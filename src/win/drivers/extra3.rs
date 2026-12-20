//! Four more vendors ported from the original Battery Hub: Logitech F2 headsets, ASUS ROG OMNI
//! receiver, Turtle Beach Burst II Air / Pure Air and Sony / PDP Pulse 3D.

pub mod logitech_f2 {
    //! Logitech headsets on the "F2" report protocol (046d:0ad8, 9886:0062): writes 18+-byte
    //! report 0xF2 on 0xFF03:0x0001 and reads the reply from input reports: `f2 00 <16-byte
    //! header> <index> <fn<<4|0x0b> ...`. Feature 0x0001 fn 0 returns the battery feature index;
    //! that feature fn 0 returns `<percent> .. <charging 1|2>`. Ported from logitech-f2.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const REPORT: u8 = 0xf2;
    const SW: u8 = 0x0b;
    const HEADER: [u8; 16] = [0xf2, 0x01, 0x05, 0x1e, 0xfa, 0x82, 0x40, 0xce, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00];
    const BATTERY_FEATURE: [u8; 2] = [0x01, 0x04];

    fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff03 && c.usage == 0x01)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        let known = (dev.vendor_id == 0x046d && dev.product_id == 0x0ad8) || (dev.vendor_id == 0x9886 && dev.product_id == 0x0062);
        known && channel_of(dev).is_some()
    }

    pub fn request(index: u8, func: u8, params: &[u8]) -> Vec<u8> {
        let mut r = HEADER.to_vec();
        r.push(index);
        r.push((func << 4) | SW);
        r.extend_from_slice(params);
        r
    }

    /// Reply data, `Err(())` for an error reply, `None` if the frame belongs to another call.
    pub fn reply_to(r: &[u8], index: u8, func: u8) -> Option<Result<Vec<u8>, ()>> {
        if r.len() < HEADER.len() + 4 || r[0] != REPORT || r[1] != 0x00 {
            return None;
        }
        let m = &r[HEADER.len()..];
        let fnsw = (func << 4) | SW;
        if m[0] == index && m[1] == fnsw {
            return Some(Ok(m[2..].to_vec()));
        }
        if m[0] == 0xff && m.get(1) == Some(&index) && m.get(2) == Some(&fnsw) {
            return Some(Err(()));
        }
        None
    }

    pub fn parse_battery(data: &[u8]) -> Option<Reading> {
        let level = *data.first()?;
        if !(1..=100).contains(&level) {
            return None;
        }
        let charging = matches!(data.get(2), Some(1) | Some(2));
        Some(Reading::new(level, Some(charging)))
    }

    fn call(handle: &HidHandle, index: u8, func: u8, params: &[u8]) -> Option<Result<Vec<u8>, ()>> {
        handle.drain();
        let _ = handle.write(&request(index, func, params), 400);
        let deadline = Instant::now() + Duration::from_millis(1000);
        while Instant::now() < deadline {
            if let Some(f) = handle.read_timeout(100) {
                if let Some(reply) = reply_to(&f, index, func) {
                    return Some(reply);
                }
            }
        }
        None
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF03:0001".to_string())?;
        let handle = HidHandle::open(ch)?;
        let feature = call(&handle, 0x00, 0, &BATTERY_FEATURE).ok_or_else(|| "Гарнитура не отвечает".to_string())?;
        let feature = feature.map_err(|_| "У гарнитуры нет функции батареи".to_string())?;
        let idx = *feature.first().ok_or_else(|| "У гарнитуры нет функции батареи".to_string())?;
        if idx == 0 {
            return Err("У гарнитуры нет функции батареи".into());
        }
        let battery = call(&handle, idx, 0, &[]).ok_or_else(|| "Гарнитура выключена".to_string())?;
        let data = battery.map_err(|_| "Гарнитура выключена".to_string())?;
        parse_battery(&data).ok_or_else(|| "Гарнитура выключена".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_f2_reply_and_battery() {
            let mut r = vec![0xf2, 0x00];
            r.extend_from_slice(&HEADER[2..]);
            // index 0x05, function 0 with software id 0x0b → 0x0b
            r.extend_from_slice(&[0x05, 0x0b, 64, 0, 1, 0]);
            assert_eq!(reply_to(&r, 0x05, 0), Some(Ok(vec![64, 0, 1, 0])));
            assert_eq!(reply_to(&r, 0x04, 0), None);
            let mut err = vec![0xf2, 0x00];
            err.extend_from_slice(&HEADER[2..]);
            err.extend_from_slice(&[0xff, 0x05, 0x0b, 0]);
            assert_eq!(reply_to(&err, 0x05, 0), Some(Err(())));
            assert_eq!(parse_battery(&[55, 0, 1, 0]).map(|r| (r.capacity, r.charging)), Some((55, Some(true))));
            assert_eq!(parse_battery(&[55, 0, 0, 0]).map(|r| r.charging), Some(Some(false)));
            assert!(parse_battery(&[0, 0, 1]).is_none());
            assert!(parse_battery(&[]).is_none());
        }
    }
}

pub mod rog_omni {
    //! ASUS ROG OMNI receiver (0b05:1ace): 64-byte reports on vendor collections.
    //!   mouse slot:    `03 12 07 …` (collection mi_02&col03) → `03 12 07 .. .. <level> ... <charging>`,
    //!                  `03 ff aa` = asleep
    //!   keyboard slot: `02 12 01 …` (collection mi_02&col02) → `02 12 01 … <level> .. <charging>`,
    //!                  `02 ff aa` = asleep. Ported from rog-omni.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::{Duration, Instant};

    const ASUS: u16 = 0x0b05;
    const OMNI: u16 = 0x1ace;

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == ASUS && dev.product_id == OMNI && dev.channels.iter().any(|c| c.usage_page >= 0xff00)
    }

    #[derive(Debug, Clone, PartialEq)]
    pub enum Omni {
        Reading(Reading),
        Asleep,
    }

    pub fn parse_mouse(f: &[u8]) -> Option<Omni> {
        if f.len() < 3 || f[0] != 0x03 {
            return None;
        }
        if f[1] == 0xff && f[2] == 0xaa {
            return Some(Omni::Asleep);
        }
        if f.len() < 11 || f[1] != 0x12 || f[2] != 0x07 {
            return None;
        }
        let charging = f[10] != 0;
        if f[5] > 100 || (f[5] == 0 && !charging) {
            return Some(Omni::Asleep);
        }
        Some(Omni::Reading(Reading::new(f[5], Some(charging))))
    }

    pub fn parse_keyboard(f: &[u8]) -> Option<Omni> {
        if f.len() < 3 || f[0] != 0x02 {
            return None;
        }
        if f[1] == 0xff && f[2] == 0xaa {
            return Some(Omni::Asleep);
        }
        if f.len() < 10 || f[1] != 0x12 || f[2] != 0x01 {
            return None;
        }
        if !(1..=100).contains(&f[6]) {
            return Some(Omni::Asleep);
        }
        Some(Omni::Reading(Reading::new(f[6], Some(f[9] == 1))))
    }

    fn candidates<'a>(dev: &'a HidDevice, path_part: &str) -> Vec<&'a HidChannel> {
        let vendor: Vec<&HidChannel> = dev.channels.iter().filter(|c| c.usage_page >= 0xff00).collect();
        let named: Vec<&HidChannel> = vendor.iter().copied().filter(|c| c.path.to_lowercase().contains(path_part)).collect();
        if named.is_empty() {
            vendor
        } else {
            named
        }
    }

    fn ask(dev: &HidDevice, path_part: &str, request: &[u8], parse: fn(&[u8]) -> Option<Omni>) -> Option<Omni> {
        for ch in candidates(dev, path_part) {
            let Ok(handle) = HidHandle::open(ch) else { continue };
            handle.drain();
            if handle.write(request, 400).is_err() {
                continue;
            }
            let deadline = Instant::now() + Duration::from_millis(1000);
            while Instant::now() < deadline {
                if let Some(f) = handle.read_timeout(100) {
                    if let Some(res) = parse(&f) {
                        return Some(res);
                    }
                }
            }
        }
        None
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let mut mouse_req = [0u8; 64];
        mouse_req[..3].copy_from_slice(&[0x03, 0x12, 0x07]);
        let mut kb_req = [0u8; 64];
        kb_req[..3].copy_from_slice(&[0x02, 0x12, 0x01]);
        let mut answered = false;
        if let Some(res) = ask(dev, "mi_02&col03", &mouse_req, parse_mouse) {
            answered = true;
            if let Omni::Reading(r) = res {
                return Ok(r);
            }
        }
        if let Some(res) = ask(dev, "mi_02&col02", &kb_req, parse_keyboard) {
            answered = true;
            if let Omni::Reading(r) = res {
                return Ok(r);
            }
        }
        if answered {
            Err("Устройство выключено или спит".into())
        } else {
            Err("Приёмник не отвечает".into())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_rog_omni_slots() {
            let mut m = [0u8; 16];
            m[0] = 0x03;
            m[1] = 0x12;
            m[2] = 0x07;
            m[5] = 70;
            m[10] = 1;
            assert_eq!(parse_mouse(&m), Some(Omni::Reading(Reading::new(70, Some(true)))));
            m[5] = 0;
            m[10] = 0;
            assert_eq!(parse_mouse(&m), Some(Omni::Asleep));
            assert_eq!(parse_mouse(&[0x03, 0xff, 0xaa]), Some(Omni::Asleep));

            let mut k = [0u8; 12];
            k[0] = 0x02;
            k[1] = 0x12;
            k[2] = 0x01;
            k[6] = 45;
            k[9] = 1;
            assert_eq!(parse_keyboard(&k), Some(Omni::Reading(Reading::new(45, Some(true)))));
            k[6] = 0;
            assert_eq!(parse_keyboard(&k), Some(Omni::Asleep));
            assert_eq!(parse_keyboard(&[0x02, 0xff, 0xaa]), Some(Omni::Asleep));
        }
    }
}

pub mod turtle_beach {
    //! Turtle Beach Burst II Air (10f5:5004 receiver, 5002 cable) and Pure Air (5012 / 5010):
    //! 64-byte feature packets on 0xFF00:0x0001 with report id 3:
    //!   `03 <sum> <cmd> <len> 00 <target> <payload…>`; replies `03 <cmd> 00 <len> 00 <body…>`,
    //!   busy body C0 02 = no answer. Ask `0x82` with `40 00 00 00 00 00 00 0A 00 00` (answer
    //!   echoes it), then `0x82` with `81`+zeros → chunk: byte 6 level, byte 8 charging.
    //!   Receivers (target 1) need `0x80` first and `0x81` after. Ported from turtle-beach.js.

    use crate::model::Reading;
    use crate::win::hid::{HidChannel, HidDevice, HidHandle};
    use std::time::Duration;

    const VENDOR: u16 = 0x10f5;
    const RECEIVERS: [u16; 2] = [0x5004, 0x5012];
    const CABLES: [u16; 2] = [0x5002, 0x5010];
    const LENGTH: usize = 64;

    fn channel_of(dev: &HidDevice) -> Option<&HidChannel> {
        dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
    }

    pub fn matches(dev: &HidDevice) -> bool {
        dev.vendor_id == VENDOR && (RECEIVERS.contains(&dev.product_id) || CABLES.contains(&dev.product_id)) && channel_of(dev).is_some()
    }

    pub fn name_for(pid: u16) -> &'static str {
        match pid {
            0x5004 | 0x5002 => "Turtle Beach Burst II Air",
            0x5012 | 0x5010 => "Turtle Beach Pure Air",
            _ => "Turtle Beach",
        }
    }

    pub fn packet(command: u8, payload: &[u8], target: u8) -> [u8; LENGTH] {
        let mut b = [0u8; LENGTH];
        b[0] = 3;
        b[2] = command;
        b[3] = payload.len() as u8;
        b[5] = target;
        let n = payload.len().min(LENGTH - 6);
        b[6..6 + n].copy_from_slice(&payload[..n]);
        let sum = b[2..].iter().fold(0u8, |a, &x| a.wrapping_add(x));
        b[1] = sum;
        b
    }

    fn body_of(reply: &[u8], command: u8) -> Result<Vec<u8>, String> {
        if reply.len() < 5 || reply[0] != 3 || reply[1] != command || reply[2] != 0 || reply.len() < 5 + reply[3] as usize {
            return Err("Мышь не отвечает".into());
        }
        let body = reply[5..5 + reply[3] as usize].to_vec();
        if body == [0xc0, 0x02] {
            return Err("Мышь не отвечает".into());
        }
        Ok(body)
    }

    pub fn parse_battery(chunk: &[u8]) -> Option<Reading> {
        if chunk.len() < 11 || chunk[0] != 0x81 {
            return None;
        }
        let level = chunk[6];
        if level > 100 {
            return None;
        }
        Some(Reading::new(level, Some(chunk[8] != 0)))
    }

    fn exchange(handle: &HidHandle, ch: &HidChannel, command: u8, payload: &[u8], target: u8) -> Result<Vec<u8>, String> {
        let mut pkt = packet(command, payload, target).to_vec();
        if pkt.len() < ch.feature_len as usize {
            pkt.resize(ch.feature_len as usize, 0);
        }
        handle.set_feature(&pkt)?;
        std::thread::sleep(Duration::from_millis(50)); // the receiver needs time to reach the mouse
        let len = LENGTH.max(ch.feature_len as usize);
        let reply = handle.get_feature(3, len)?;
        body_of(&reply, command)
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = channel_of(dev).ok_or_else(|| "Нет канала 0xFF00:0001".to_string())?;
        let handle = HidHandle::open(ch)?;
        let target: u8 = if CABLES.contains(&dev.product_id) { 0 } else { 1 };

        let work = || -> Result<Reading, String> {
            let header = [0x40u8, 0, 0, 0, 0, 0, 0, 10, 0, 0];
            let answer = exchange(&handle, ch, 0x82, &header, target)?;
            if answer.len() < 9 || answer[..9] != header {
                return Err("Мышь не отвечает".into());
            }
            let mut payload = vec![0u8; 58];
            payload[0] = 0x81;
            let chunk = exchange(&handle, ch, 0x82, &payload, target)?;
            parse_battery(&chunk).ok_or_else(|| "Мышь не отвечает".to_string())
        };

        if target == 0 {
            return work();
        }
        let _ = exchange(&handle, ch, 0x80, &[], target);
        let res = work();
        let _ = exchange(&handle, ch, 0x81, &[], target);
        res
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn builds_packet_and_parses_chunk() {
            let p = packet(0x82, &[0x40, 0, 0, 0, 0, 0, 0, 10, 0, 0], 1);
            assert_eq!(p[0], 3);
            assert_eq!(p[2], 0x82);
            assert_eq!(p[3], 10);
            assert_eq!(p[5], 1);
            assert_eq!(p[6], 0x40);
            assert_eq!(p[13], 10);
            assert_eq!(p[1], p[2..].iter().fold(0u8, |a, &x| a.wrapping_add(x)));
            // busy body
            assert!(body_of(&[3, 0x82, 0, 2, 0, 0xc0, 0x02], 0x82).is_err());
            assert_eq!(body_of(&[3, 0x82, 0, 2, 0, 0x81, 0x00], 0x82).unwrap(), vec![0x81, 0x00]);
            let mut chunk = [0u8; 12];
            chunk[0] = 0x81;
            chunk[6] = 55;
            chunk[8] = 1;
            assert_eq!(parse_battery(&chunk), Some(Reading::new(55, Some(true))));
            chunk[6] = 101;
            assert!(parse_battery(&chunk).is_none());
        }
    }
}

pub mod pulse3d {
    //! Sony / PDP Pulse 3D headsets (054c:0d5e, 12ba:0035/0050): input report 0xB0 (8 bytes) on
    //! 0xFF01:0x20: byte 3 = level (0x80 = charging, keep the last level), byte 4 bit 3 =
    //! connected. The state seen so far is remembered per channel between polls (a charging
    //! report carries no level). Ported from pulse3d.js.

    use crate::model::Reading;
    use crate::win::hid::{HidDevice, HidHandle};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    const STATUS: u8 = 0xb0;
    const CHARGING: u8 = 0x80;
    const CONNECTED: u8 = 0x08;
    const REPORT_SIZE: usize = 8;

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct State {
        pub capacity: Option<u8>,
        pub charging: bool,
        pub connected: bool,
    }

    fn states() -> &'static Mutex<HashMap<String, State>> {
        static STATES: OnceLock<Mutex<HashMap<String, State>>> = OnceLock::new();
        STATES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn matches(dev: &HidDevice) -> bool {
        let known = (dev.vendor_id == 0x054c && dev.product_id == 0x0d5e) || (dev.vendor_id == 0x12ba && (dev.product_id == 0x0035 || dev.product_id == 0x0050));
        known && dev.channels.iter().any(|c| c.usage_page == 0xff01 && c.usage == 0x20)
    }

    pub fn display_name(pid: u16) -> &'static str {
        match pid {
            0x0d5e => "Sony Pulse 3D",
            0x0035 | 0x0050 => "Pulse 3D",
            _ => "Pulse 3D",
        }
    }

    /// Apply one status frame (`b0 .. .. <level> <flags> ..`) to the remembered state.
    pub fn remember(last: Option<State>, f: &[u8]) -> Option<State> {
        if f.len() < REPORT_SIZE || f[0] != STATUS {
            return last;
        }
        let level = f[3];
        let connected = (f[4] & CONNECTED) != 0;
        if level == CHARGING {
            return Some(State { capacity: last.and_then(|s| s.capacity), charging: true, connected });
        }
        if level > 100 {
            return last;
        }
        Some(State { capacity: Some(level), charging: false, connected })
    }

    pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
        let ch = dev
            .channels
            .iter()
            .find(|c| c.usage_page == 0xff01 && c.usage == 0x20)
            .ok_or_else(|| "Нет канала статуса 0xFF01:0x20".to_string())?;
        let key = ch.path.clone();
        let handle = HidHandle::open(ch)?;

        let mut state: Option<State> = states().lock().ok().and_then(|m| m.get(&key).copied());
        while let Some(f) = handle.read_timeout(5) {
            state = remember(state, &f);
        }
        if let Ok(frame) = handle.get_input_report(STATUS, REPORT_SIZE) {
            state = remember(state, &frame);
        }
        if let Some(s) = state {
            if let Ok(mut m) = states().lock() {
                m.insert(key, s);
            }
        }
        let Some(s) = state else {
            return Err("Ждём обновления гарнитуры".into());
        };
        if !s.connected {
            return Err("Гарнитура выключена".into());
        }
        match s.capacity {
            Some(c) if c >= 1 => Ok(Reading::new(c, Some(s.charging))),
            _ => Err("Ждём обновления гарнитуры".into()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn remembers_pulse3d_state() {
            // level 44, connected
            let mut f = [0u8; 8];
            f[0] = STATUS;
            f[3] = 44;
            f[4] = CONNECTED;
            let s = remember(None, &f).unwrap();
            assert_eq!((s.capacity, s.charging, s.connected), (Some(44), false, true));
            // charging report keeps the level, flags charging
            f[3] = CHARGING;
            let s = remember(Some(s), &f).unwrap();
            assert_eq!((s.capacity, s.charging), (Some(44), true));
            // link lost
            f[3] = 44;
            f[4] = 0;
            let s = remember(Some(s), &f).unwrap();
            assert!(!s.connected);
            // other reports are ignored
            assert_eq!(remember(Some(s), &[0x00; 8]).map(|x| x.capacity), Some(Some(44)));
            assert_eq!(remember(None, &[0xb0, 0]).and_then(|x| x.capacity), None);
        }
    }
}
