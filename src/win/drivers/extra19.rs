//! Next `table.js` block: headsets and audio — Razer BlackShark V3 / V3 Pro / V3 X HyperSpeed,
//! BlackShark V2 HyperSpeed & Kraken V4 (MediaTek), Barracuda X Chroma, BlackShark V2 Pro (2020) /
//! Nari / Barracuda X (2021) / Nari Essential (Avnera), ENDORFY Viro Wireless, FIFINE HT6, AULA A700,
//! Misiom Aries Pro, Jabra (Link 390 / Link 380 / Evolve3 75 / Evolve2 65 Flex), Lenovo Wireless
//! VoIP Headset, Poly BT600, JBL Quantum 810/910 and 350/360X, Yealink BT51 and Maono PD100W.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use super::extra14;
use super::tablerun::{self, from_voltage, padded, step, Out, Rule, RunError, Via, LI_ION};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    RazerV3,
    RazerV3X,
    RazerMediaTek { domain: u8 },
    RazerBarracudaChroma,
    RazerAvnera { nari_essential: bool },
    EndorfyViro,
    FifineHt6,
    AulaA700,
    MisiomAries,
    Jabra { dst: u8 },
    LenovoVoip,
    PolyBt600,
    JblQuantum { low: bool },
    YealinkBt51,
    MaonoPd100w,
}

fn entry_of(dev: &HidDevice) -> Option<Entry> {
    let pid = dev.product_id;
    let p = dev.product.as_str();
    let e = match dev.vendor_id {
        0x1532 => match pid {
            0x0576 | 0x0577 | 0x0579 | 0x057a | 0x101e => Entry::RazerV3,
            0x057d | 0x057c => Entry::RazerV3X,
            0x0565 | 0x056c => Entry::RazerMediaTek { domain: 0x80 },
            0x056e | 0x056b | 0x0567 => Entry::RazerMediaTek { domain: 0x00 },
            0x0574 => Entry::RazerBarracudaChroma,
            0x0528 | 0x051c | 0x0536 => Entry::RazerAvnera { nari_essential: false },
            0x051e => Entry::RazerAvnera { nari_essential: true },
            _ => return None,
        },
        0x3738 if matches!(pid, 0x00ee | 0x0072 | 0x00f0) => Entry::EndorfyViro,
        0x3142 if pid == 0x00c3 => Entry::FifineHt6,
        0x38a6 if matches!(pid, 0x0001 | 0x001f) && p.to_lowercase().contains("a700") => Entry::AulaA700,
        0x39a5 if pid == 0x3d21 => Entry::MisiomAries,
        0x0b0e if matches!(pid, 0x2e50 | 0x2e51 | 0x2e56 | 0x2e57) => Entry::Jabra { dst: 0x04 },
        0x0b0e if matches!(pid, 0x24c7 | 0x24c8 | 0x24c9 | 0x24ca | 0x24e9) => Entry::Jabra { dst: 0x04 },
        0x0b0e if matches!(pid, 0x2546 | 0x2547 | 0x2548) => Entry::Jabra { dst: 0x08 },
        0x0b0e if matches!(pid, 0x2517 | 0x2518 | 0x2519) => Entry::Jabra { dst: 0x08 },
        0x17ef if pid == 0xa07d => Entry::LenovoVoip,
        0x047f if matches!(pid, 0x02ee | 0x02f7) => Entry::PolyBt600,
        0x0ecb if matches!(pid, 0x2069 | 0x2088) => Entry::JblQuantum { low: false },
        0x0ecb if matches!(pid, 0x206b | 0x20a5) => Entry::JblQuantum { low: true },
        0x6993 if pid == 0xb204 => Entry::YealinkBt51,
        0x352f if pid == 0x0414 => Entry::MaonoPd100w,
        _ => return None,
    };
    Some(e)
}

pub fn matches(dev: &HidDevice) -> bool {
    entry_of(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    if entry_of(dev).is_some() {
        DeviceKind::Headset
    } else {
        DeviceKind::Other
    }
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    let pid = dev.product_id;
    Some(match entry_of(dev)? {
        Entry::RazerV3 => if pid == 0x101e {
            ("Razer BlackShark V3 for PlayStation", false)
        } else {
            ("Razer BlackShark V3", false)
        },
        Entry::RazerV3X => ("Razer BlackShark V3 X HyperSpeed", false),
        Entry::RazerMediaTek { domain } => if domain == 0x80 {
            ("Razer BlackShark V2 HyperSpeed, Kraken V4 (dongle)", false)
        } else {
            ("Razer BlackShark V2 HyperSpeed, Kraken V4, Kraken V4 Pro", true)
        },
        Entry::RazerBarracudaChroma => ("Razer Barracuda X Chroma", false),
        Entry::RazerAvnera { nari_essential } => if nari_essential {
            ("Razer Nari Essential", false)
        } else {
            ("Razer BlackShark V2 Pro (2020), Nari, Barracuda X (2021)", false)
        },
        Entry::EndorfyViro => ("ENDORFY Viro Wireless", false),
        Entry::FifineHt6 => ("FIFINE HT6", false),
        Entry::AulaA700 => ("AULA A700", false),
        Entry::MisiomAries => ("Misiom Aries Pro", false),
        Entry::Jabra { .. } => match pid {
            0x2e50 | 0x2e51 | 0x2e56 | 0x2e57 => ("Jabra Link 390", false),
            0x24c7 | 0x24c8 | 0x24c9 | 0x24ca | 0x24e9 => ("Jabra Link 380", false),
            0x2546 | 0x2547 | 0x2548 => ("Jabra Evolve3 75", false),
            _ => ("Jabra Evolve2 65 Flex", false),
        },
        Entry::LenovoVoip => ("Lenovo Wireless VoIP Headset", false),
        Entry::PolyBt600 => ("Poly BT600 (Voyager headsets)", false),
        Entry::JblQuantum { low } => if low {
            ("JBL Quantum 350, 360X Wireless", false)
        } else {
            ("JBL Quantum 810, 910", false)
        },
        Entry::YealinkBt51 => ("Yealink BT51 (headset)", false),
        Entry::MaonoPd100w => ("Maono PD100W", false),
    })
}

pub fn vendor_name(dev: &HidDevice) -> &'static str {
    match dev.vendor_id {
        0x1532 => "Razer",
        0x3738 => "ENDORFY",
        0x3142 => "FIFINE",
        0x38a6 => "AULA",
        0x39a5 => "Misiom",
        0x0b0e => "Jabra",
        0x17ef => "Lenovo",
        0x047f => "Poly",
        0x0ecb => "JBL",
        0x6993 => "Yealink",
        0x352f => "Maono",
        _ => "Аудио",
    }
}

fn rules(dev: &HidDevice, e: Entry) -> Vec<Rule> {
    match e {
        Entry::RazerV3 | Entry::RazerMediaTek { .. } | Entry::RazerBarracudaChroma => vec![tablerun::page_usage(0xff14, 0x01)],
        Entry::RazerV3X => vec![tablerun::page_usage(0xff82, 0x01)],
        Entry::RazerAvnera { .. } => vec![tablerun::page_usage(0xff00, 0x01)],
        Entry::EndorfyViro => vec![tablerun::page_usage(0xff13, 0x01)],
        Entry::FifineHt6 | Entry::AulaA700 | Entry::MisiomAries => vec![tablerun::page_usage(0xff90, 0x01)],
        Entry::Jabra { .. } => {
            let usage = match dev.product_id {
                0x2e50 | 0x2e51 | 0x2e56 | 0x2e57 | 0x2546 | 0x2547 | 0x2548 => 0x05,
                _ => 0x01,
            };
            vec![tablerun::page_usage(0xff00, usage)]
        }
        Entry::LenovoVoip => vec![tablerun::page_usage(0xff07, 0x0222)],
        Entry::PolyBt600 => vec![tablerun::page_usage(0xffa2, 0x03)],
        Entry::JblQuantum { low: false } => vec![tablerun::page_any(0xff13)],
        Entry::JblQuantum { low: true } => vec![tablerun::page_no_usage(0x0001)],
        Entry::YealinkBt51 => vec![tablerun::page_any(0xff00)],
        Entry::MaonoPd100w => vec![Rule { page: None, usage: None, iface: Some(3), path: Some(maono_path) }],
    }
}

/// `/mi_03&col0[2-9]/i`
fn maono_path(p: &str) -> bool {
    let needle = "mi_03&col0";
    let mut start = 0usize;
    while let Some(i) = p[start..].find(needle) {
        let idx = start + i + needle.len();
        if let Some(b) = p.as_bytes().get(idx) {
            if (b'2'..=b'9').contains(b) {
                return true;
            }
        }
        start = idx;
    }
    false
}

// ---- Razer ----

/// `02 00 60 00 00 00 04 00 00 <domain> <command>` (64 bytes), XOR of bytes 0-61 in byte 62.
fn razer_headset_request(command: u8, domain: u8) -> Vec<u8> {
    let mut r = padded(&[0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, domain, command], 64);
    let x = r[..62].iter().fold(0u8, |a, &b| a ^ b);
    r[62] = x;
    r
}

/// `02 02 60 .. 80 21 <01 reply|02 push> 01 <level>`, 0 / >100 = offline (radio link not up).
fn parse_razer_v3(f: &[u8]) -> Option<Out> {
    if f.len() < 14
        || f[0] != 0x02
        || f[1] != 0x02
        || f[2] != 0x60
        || f[9] != 0x80
        || f[10] != 0x21
        || (f[11] != 0x01 && f[11] != 0x02)
        || f[12] != 0x01
    {
        return None;
    }
    if f[13] == 0 || f[13] > 100 {
        return Some(Out::Offline);
    }
    Some(Out::cap(f[13], None))
}

/// The same frame for the MediaTek headsets: byte 1 isn't required, byte 2 masked with 0xE0, byte 9 may
/// answer as 0x80 even for the cable domain 0x00.
fn parse_razer_mediatek(f: &[u8], domain: u8) -> Option<Out> {
    if f.len() < 14
        || f[0] != 0x02
        || (f[2] & 0xe0) != 0x60
        || (f[9] != domain && f[9] != 0x80)
        || f[10] != 0x21
        || (f[11] != 0x01 && f[11] != 0x02)
        || f[12] != 0x01
    {
        return None;
    }
    if f[13] == 0 || f[13] > 100 {
        return Some(Out::Offline);
    }
    Some(Out::cap(f[13], None))
}

fn parse_razer_chroma_charge(f: &[u8]) -> Option<Out> {
    if f.len() < 14 || f[0] != 0x02 || f[10] != 0x2a || f[12] != 0x01 || f[13] > 1 {
        return None;
    }
    Some(Out::charge(f[13] == 1))
}

fn parse_razer_avnera(f: &[u8], nari_essential: bool) -> Option<Out> {
    let min = if nari_essential { 15 } else { 14 };
    if f.len() < min || f[0] != 0xff || f[1] != 0x0f || f[3] != 0xfe {
        return None;
    }
    let mv = ((f[12] as u16) << 8) | f[13] as u16;
    if mv == 0 {
        return Some(Out::Offline);
    }
    if f[11] == 0x06 {
        return Some(Out::fields(Some(100), Some(false), Some(mv)));
    }
    let capacity = if nari_essential && (1..=100).contains(&f[14]) {
        f[14]
    } else {
        from_voltage(mv, &LI_ION)
    };
    Some(Out::fields(Some(capacity), Some(f[11] == 0x09), Some(mv)))
}

/// Razer's AudioValkyrie 8K framing: `07 00 03 00 00 00 02 07 <cmd>` (64 bytes), XOR of bytes 3-60 in 62.
fn bs_v3x_request(cmd: u8) -> Vec<u8> {
    let mut r = padded(&[0x07, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x07, cmd], 64);
    let x = r[3..61].iter().fold(0u8, |a, &b| a ^ b);
    r[62] = x;
    r
}

fn bs_v3x_step(cmd: u8, inner: fn(u8) -> Option<Out>) -> tablerun::Step {
    step(Via::feat(0x07, 64, 50, 4), bs_v3x_request(cmd), move |f| {
        if f.len() < 63 || f[0] != 0x07 || f[1] != 0x02 || f[2] != 0x03 || f[7] != 0x07 || f[8] != cmd {
            return None;
        }
        let x = f[3..61].iter().fold(0u8, |a, &b| a ^ b);
        if f[62] != x {
            return None;
        }
        inner(f[10])
    })
}

fn bs_v3x_level(v: u8) -> Option<Out> {
    Some(if (1..=100).contains(&v) { Out::cap(v, None) } else { Out::Offline })
}

fn bs_v3x_charge(v: u8) -> Option<Out> {
    Some(Out::charge(v == 1))
}

// ---- MCHOSE-status headsets (ENDORFY, FIFINE, AULA A700) ----

fn mchose_out(f: &[u8], full_is_charging: bool) -> Option<Out> {
    match extra14::parse_mchose_status(f)? {
        Ok(r) => {
            let charging = if full_is_charging && f.len() >= 4 && f[3] == 4 {
                Some(true)
            } else {
                r.charging
            };
            Some(Out::fields(Some(r.capacity), charging, None))
        }
        Err(()) => Some(Out::Offline),
    }
}

// ---- other headsets ----

fn parse_misiom(f: &[u8]) -> Option<Out> {
    if f.len() < 3 || f[0] != 0x55 || f[1] != 0x70 || !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Out::cap(f[2], None))
}

/// Jabra GN protocol: reply `05 <dst> .. 5A <flags 11xxxxxx> <..> <charge bit 0> <level>`; FE + F3/F4/F5 = off.
fn parse_jabra(f: &[u8]) -> Option<Out> {
    if f.len() < 9 || f[0] != 0x05 || (f[4] >> 6) != 3 || f[3] != 0x5a {
        return None;
    }
    if f[5] == 0xfe {
        return if matches!(f[6], 0xf3 | 0xf4 | 0xf5) { Some(Out::Offline) } else { None };
    }
    if (1..=100).contains(&f[8]) {
        Some(Out::cap(f[8], Some(f[7] & 0x01 != 0)))
    } else {
        None
    }
}

fn parse_lenovo(f: &[u8]) -> Option<Out> {
    if f.len() < 8 || f[0] != 0x27 || f[1] != 0x01 {
        return None;
    }
    if f[2] != 0 {
        return Some(Out::Offline);
    }
    if (1..=100).contains(&f[7]) {
        Some(Out::cap(f[7], None))
    } else {
        None
    }
}

fn parse_poly(f: &[u8]) -> Option<Out> {
    if f.len() < 14 || f[0] != 0x07 || f[1] != 0x01 || f[2] != 0x01 || f[3] != 0x10 {
        return None;
    }
    if f[8] != 0x03 || f[9] != 0x0a || f[10] != 0x1a || f[12] < 2 {
        return None;
    }
    let pct = ((f[11] as f32 / (f[12] as f32 - 1.0)) * 100.0).round().clamp(0.0, 100.0) as u8;
    Some(Out::cap(pct, Some(f[13] != 0)))
}

fn parse_jbl_present(f: &[u8]) -> Option<Out> {
    if f[0] != 0x68 {
        return None;
    }
    Some(if f[1] == 1 { Out::cont() } else { Out::Offline })
}

fn parse_jbl_level(f: &[u8]) -> Option<Out> {
    if f[0] != 0x49 || !(1..=100).contains(&f[1]) {
        return None;
    }
    Some(Out::cap(f[1], None))
}

fn parse_yealink(f: &[u8]) -> Option<Out> {
    if f.len() < 15
        || f[0] != 0xc8
        || (f[1] >> 3) != 7
        || (f[1] & 1) == 0
        || (f[1] & 4) != 0
        || ((f[2] as u16 | ((f[3] as u16) << 8)) & 0x3ff) < 16
        || f[4] != 0x0a
        || f[5] != 0x00
        || f[8] != 0x02
        || !(1..=100).contains(&f[13])
    {
        return None;
    }
    Some(Out::cap(f[13], Some(f[14] == 1)))
}

/// Maono Link's C4 answer: `C4 <len lo hi> 00 <03|04>`, then 4-byte entries `<id lo hi> <value lo hi>`:
/// id 0x0042 carries the level, id 0x0049 the charging flag (only when a level was seen).
fn parse_maono(f: &[u8]) -> Option<Out> {
    let i: isize = if f.first() == Some(&0xc4) {
        0
    } else if f.len() >= 2 && (f[0] == 0x4b || f[0] == 0x00) && f[1] == 0xc4 {
        1
    } else {
        -1
    };
    if i < 0 {
        return None;
    }
    let i = i as usize;
    if f.len() < i + 9 {
        return None;
    }
    let length = f[i + 1] as usize | ((f[i + 2] as usize) << 8);
    if length < 11 || f[i + 3] != 0x00 || (f[i + 4] != 0x03 && f[i + 4] != 0x04) {
        return None;
    }
    let mut capacity: Option<u8> = None;
    let mut offline = false;
    let mut charging: Option<bool> = None;
    let end = f.len().min(i + length);
    let mut k = i + 5;
    while k + 3 < end {
        let id = f[k] as u16 | ((f[k + 1] as u16) << 8);
        if id == 0x0042 {
            if (1..=100).contains(&f[k + 2]) {
                capacity = Some(f[k + 2]);
                offline = false;
            } else {
                offline = true;
            }
        }
        if id == 0x0049 && !offline && capacity.is_some() {
            charging = Some(f[k + 2] == 1);
        }
        k += 4;
    }
    if offline {
        return Some(Out::Offline);
    }
    capacity.map(|c| Out::fields(Some(c), charging, None))
}

fn read_entry(_dev: &HidDevice, e: Entry, ch: &HidChannel, handle: &HidHandle) -> Result<Reading, RunError> {
    match e {
        Entry::RazerV3 => {
            let steps = [step(Via::out(), razer_headset_request(0x21, 0x80), parse_razer_v3)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::RazerV3X => {
            let steps = [bs_v3x_step(0x80, bs_v3x_level), bs_v3x_step(0x84, bs_v3x_charge)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::RazerMediaTek { domain } => {
            let steps = [step(Via::out(), razer_headset_request(0x21, domain), move |f| parse_razer_mediatek(f, domain))];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::RazerBarracudaChroma => {
            let steps = [
                step(Via::out(), razer_headset_request(0x21, 0x80), move |f| parse_razer_mediatek(f, 0x80)),
                step(Via::out(), razer_headset_request(0x2a, 0x80), parse_razer_chroma_charge),
            ];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::RazerAvnera { nari_essential } => {
            let steps = [step(
                Via::feat(0xff, 64, 100, 5),
                padded(&[0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05], 64),
                move |f| parse_razer_avnera(f, nari_essential),
            )];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::EndorfyViro => {
            let steps = [step(Via::out(), padded(&[0x55, 0x65, 0x01], 64), |f| mchose_out(f, false))];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::FifineHt6 => {
            let steps = [step(Via::out(), padded(&[0x55, 0x65, 0x01, 0x00], 64), |f| mchose_out(f, false))];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::AulaA700 => {
            let steps = [step(Via::out(), padded(&[0x55, 0x65, 0x01], 64), |f| mchose_out(f, true))];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::MisiomAries => {
            let steps = [step(Via::out(), padded(&[0x55, 0x70], 64), parse_misiom)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Jabra { dst } => {
            let steps = [step(Via::out(), padded(&[0x05, dst, 0x00, 0x5a, 0x46, 0x12, 0x02], 64), parse_jabra)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::LenovoVoip => {
            let steps = [step(Via::feat_in(), padded(&[0x24, 0x01], 61), parse_lenovo)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::PolyBt600 => {
            let steps = [
                step(Via::noreply(100), vec![0x06, 0x01], |_| Some(Out::cont())),
                step(Via::noreply(150), padded(&[0x07, 0x01, 0x01, 0x10, 0x07, 0x00, 0x00, 0x00, 0x01, 0x01, 0x02], 64), |_| Some(Out::cont())),
                step(Via::noreply(150), padded(&[0x07, 0x01, 0x01, 0x10, 0x07, 0x20, 0x00, 0x00, 0x01, 0x01, 0x02], 64), |_| Some(Out::cont())),
                step(Via::out(), padded(&[0x07, 0x01, 0x01, 0x10, 0x06, 0x20, 0x00, 0x00, 0x02, 0x0a, 0x1a], 64), parse_poly),
            ];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::JblQuantum { .. } => {
            let steps = [
                step(Via::feat(0x68, 2, 0, 1), Vec::new(), parse_jbl_present),
                step(Via::feat(0x49, 2, 0, 1), Vec::new(), parse_jbl_level),
            ];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::YealinkBt51 => {
            let steps = [step(
                Via::out_ms(2000),
                padded(&[0xc8, 0x13, 0x10, 0x00, 0x31, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02], 64),
                parse_yealink,
            )];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::MaonoPd100w => {
            let primary = [step(Via::out(), padded(&[0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 64), parse_maono)];
            let fallback = [step(Via::out(), padded(&[0x00, 0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 65), parse_maono)];
            tablerun::run_with_fallback(handle, ch, &primary, &fallback, true)
        }
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(e) = entry_of(dev) else { return Err("Неподдерживаемое устройство".into()) };
    let rules = rules(dev, e);
    tablerun::read_channels(dev, &rules, &|d, ch, handle| read_entry(d, e, ch, handle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(o: Option<Out>) -> Reading {
        match o {
            Some(Out::Reading { capacity, charging, voltage_mv }) => Reading {
                capacity: capacity.unwrap_or(0),
                charging,
                voltage_mv,
            },
            _ => panic!("expected a reading"),
        }
    }

    #[test]
    fn razer_frames() {
        // V3 reply: 02 02 60 .. 80 21 01 01 <level>
        let mut f = vec![0u8; 16];
        f[..5].copy_from_slice(&[0x02, 0x02, 0x60, 0x00, 0x00]);
        f[9] = 0x80;
        f[10] = 0x21;
        f[11] = 0x01;
        f[12] = 0x01;
        f[13] = 72;
        let r = reading(parse_razer_v3(&f));
        assert_eq!(r.capacity, 72);
        f[13] = 0xff; // link down
        assert!(matches!(parse_razer_v3(&f), Some(Out::Offline)));
        f[13] = 0;
        assert!(matches!(parse_razer_v3(&f), Some(Out::Offline)));
        f[13] = 50;
        f[1] = 0x03; // V3 requires byte 1 == 02
        assert!(parse_razer_v3(&f).is_none());
        // MediaTek: byte 1 free, byte 2 masked, byte 9 = domain or 0x80
        f[2] = 0x61;
        let r = reading(parse_razer_mediatek(&f, 0x80));
        assert_eq!(r.capacity, 50);
        let r = reading(parse_razer_mediatek(&f, 0x00));
        assert_eq!(r.capacity, 50);
        f[9] = 0x00;
        assert!(parse_razer_mediatek(&f, 0x00).is_some());
        assert!(parse_razer_mediatek(&f, 0x80).is_none());
        f[12] = 0x02;
        assert!(parse_razer_mediatek(&f, 0x00).is_none());

        // Barracuda X Chroma charge step: 02 .. 2A .. 01 <0|1>
        let mut c = vec![0u8; 14];
        c[0] = 0x02;
        c[10] = 0x2a;
        c[12] = 0x01;
        c[13] = 1;
        let o = parse_razer_chroma_charge(&c).unwrap();
        assert!(matches!(o, Out::Reading { capacity: None, charging: Some(true), .. }));

        // Avnera: FF 0F .. FE .. byte 11 status (06 full, 09 charging), mv big-endian at 12-13
        let mut a = vec![0u8; 15];
        a[0] = 0xff;
        a[1] = 0x0f;
        a[3] = 0xfe;
        a[11] = 0x09;
        a[12] = 0x0e;
        a[13] = 0x10; // 3600 mV → 20 %
        let r = reading(parse_razer_avnera(&a, false));
        assert_eq!((r.capacity, r.charging, r.voltage_mv), (20, Some(true), Some(3600)));
        a[11] = 0x06;
        let r = reading(parse_razer_avnera(&a, false));
        assert_eq!((r.capacity, r.charging), (100, Some(false)));
        a[11] = 0x00;
        a[14] = 77; // Nari Essential takes byte 14 as the level when in range
        let r = reading(parse_razer_avnera(&a, true));
        assert_eq!(r.capacity, 77);
        assert!(parse_razer_avnera(&a[..14], true).is_none());
        let r = reading(parse_razer_avnera(&a[..14], false));
        assert_eq!(r.capacity, 20);
        a[12] = 0;
        a[13] = 0;
        assert!(matches!(parse_razer_avnera(&a, false), Some(Out::Offline)));
    }

    #[test]
    fn razer_v3x_frames() {
        let req = bs_v3x_request(0x80);
        assert_eq!(req.len(), 64);
        let x = req[3..61].iter().fold(0u8, |a, &b| a ^ b);
        assert_eq!(req[62], x);
        // reply: 07 02 03 .. .. .. .. 07 80 .. <v> .. XOR
        let mut f = vec![0u8; 64];
        f[..3].copy_from_slice(&[0x07, 0x02, 0x03]);
        f[7] = 0x07;
        f[8] = 0x80;
        f[10] = 64;
        let x = f[3..61].iter().fold(0u8, |a, &b| a ^ b);
        f[62] = x;
        let r = reading(bs_v3x_level_check(&f, 0x80));
        assert_eq!(r.capacity, 64);
        f[62] ^= 1;
        assert!(bs_v3x_level_check(&f, 0x80).is_none());
        f[10] = 0;
        let x2 = f[3..61].iter().fold(0u8, |a, &b| a ^ b);
        f[62] = x2;
        assert!(matches!(bs_v3x_level_check(&f, 0x80), Some(Out::Offline)));
    }

    /// Test-only copy of the bs_v3x reply check around `inner`.
    fn bs_v3x_level_check(f: &[u8], cmd: u8) -> Option<Out> {
        if f.len() < 63 || f[0] != 0x07 || f[1] != 0x02 || f[2] != 0x03 || f[7] != 0x07 || f[8] != cmd {
            return None;
        }
        let x = f[3..61].iter().fold(0u8, |a, &b| a ^ b);
        if f[62] != x {
            return None;
        }
        bs_v3x_level(f[10])
    }

    #[test]
    fn mchose_misiom_jabra_frames() {
        // ENDORFY / FIFINE: 55 65 <level> <state>
        let r = reading(mchose_out(&[0x55, 0x65, 55, 2], false));
        assert_eq!((r.capacity, r.charging), (55, Some(false)));
        assert!(matches!(mchose_out(&[0x55, 0x0a, 0, 0], false), Some(Out::Offline)));
        // AULA A700: state 4 (full) counts as charging
        let r = reading(mchose_out(&[0x55, 0x65, 100, 4], true));
        assert_eq!((r.capacity, r.charging), (100, Some(true)));
        let r = reading(mchose_out(&[0x55, 0x65, 100, 4], false));
        assert_eq!(r.charging, Some(false));

        // Misiom Aries Pro: 55 70 <level>
        let r = reading(parse_misiom(&[0x55, 0x70, 42]));
        assert_eq!(r.capacity, 42);
        assert!(parse_misiom(&[0x55, 0x70, 101]).is_none());
        assert!(parse_misiom(&[0x55, 0x71, 42]).is_none());

        // Jabra: 05 <dst> 00 5A <flags> .. .. <charge> <level>
        let mut j = vec![0u8; 10];
        j[0] = 0x05;
        j[3] = 0x5a;
        j[4] = 0xc0;
        j[7] = 0x01;
        j[8] = 66;
        let r = reading(parse_jabra(&j));
        assert_eq!((r.capacity, r.charging), (66, Some(true)));
        j[5] = 0xfe;
        j[6] = 0xf3;
        assert!(matches!(parse_jabra(&j), Some(Out::Offline)));
        j[6] = 0x01;
        assert!(parse_jabra(&j).is_none());
        j[5] = 0x00;
        j[3] = 0x5b;
        assert!(parse_jabra(&j).is_none());
    }

    #[test]
    fn lenovo_poly_jbl_yealink_maono() {
        // Lenovo: 27 01 <status> .. .. .. <level>
        let mut l = vec![0u8; 8];
        l[..2].copy_from_slice(&[0x27, 0x01]);
        l[7] = 48;
        assert_eq!(reading(parse_lenovo(&l)).capacity, 48);
        l[2] = 1;
        assert!(matches!(parse_lenovo(&l), Some(Out::Offline)));

        // Poly: 07 01 01 10 .. 03 0A 1A <cur> <max> <charging>
        let mut p = vec![0u8; 14];
        p[..4].copy_from_slice(&[0x07, 0x01, 0x01, 0x10]);
        p[8] = 0x03;
        p[9] = 0x0a;
        p[10] = 0x1a;
        p[11] = 3;
        p[12] = 5; // 3 of 4 steps = 75 %
        p[13] = 1;
        let r = reading(parse_poly(&p));
        assert_eq!((r.capacity, r.charging), (75, Some(true)));
        p[12] = 1;
        assert!(parse_poly(&p).is_none());

        // JBL: present 68 01, level 49 <1..100>
        assert!(matches!(parse_jbl_present(&[0x68, 0x01]), Some(Out::Reading { .. })));
        assert!(matches!(parse_jbl_present(&[0x68, 0x00]), Some(Out::Offline)));
        assert!(parse_jbl_present(&[0x67, 0x01]).is_none());
        assert_eq!(reading(parse_jbl_level(&[0x49, 60])).capacity, 60);
        assert!(parse_jbl_level(&[0x49, 0]).is_none());

        // Yealink: C8 <len 0x3B> 10 00 31 02 01 00 00 00 00 00 02 .. <level> <charging>
        let mut y = vec![0u8; 16];
        y[0] = 0xc8;
        y[1] = (7 << 3) | 1;
        y[2] = 0x21; // length 33 & 0x3ff >= 16
        y[4] = 0x0a;
        y[8] = 0x02;
        y[13] = 64;
        y[14] = 1;
        let r = reading(parse_yealink(&y));
        assert_eq!((r.capacity, r.charging), (64, Some(true)));
        y[1] = (7 << 3) | 5; // error bit set
        assert!(parse_yealink(&y).is_none());
        y[4] = 0x0b;
        y[1] = (7 << 3) | 1;
        assert!(parse_yealink(&y).is_none());

        // Maono: C4 <len lo hi> 00 03 then 42 00 <level> .. 49 00 <charging> ..
        let with_prefix = [0x00u8, 0xc4, 0x0f, 0x00, 0x00, 0x03, 0x42, 0x00, 55, 0x00, 0x49, 0x00, 0x01, 0x00, 0x00];
        let r = reading(parse_maono(&with_prefix));
        assert_eq!((r.capacity, r.charging), (55, Some(true)));
        // 4B C4 prefix also accepted; 0x0042 with an out-of-range level = offline
        let off = [0x4bu8, 0xc4, 0x0f, 0x00, 0x00, 0x04, 0x42, 0x00, 0, 0x00, 0x49, 0x00, 0x01, 0x00, 0x00];
        assert!(matches!(parse_maono(&off), Some(Out::Offline)));
        // 0x0049 before 0x0042 is ignored
        let rev = [0xc4u8, 0x0f, 0x00, 0x00, 0x03, 0x49, 0x00, 0x01, 0x00, 0x42, 0x00, 70, 0x00, 0x00, 0x00];
        let r = reading(parse_maono(&rev));
        assert_eq!((r.capacity, r.charging), (70, None));
    }
}
