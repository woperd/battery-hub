//! Next `table.js` block: gamepads and NearLink / 2.4G devices — GameSir Nova 2 Lite and Super Nova,
//! BEITONG BTP-KP70A, HECATE G5 Max / G3 Max headsets (with the ED 01 wake-up), ATK NearLink mice
//! (`evisionPower`), EWEADN DK87/DK68/DK75/T75 and Icefall PRO G375 (the I-CHIP report 6 framing),
//! AJAZZ AJ159 / AJ179 NL / AJ159 NL P NearLink mice and the Keychron / SKN / VGN 8K `b3 06` receiver.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const OFFLINE_MSG: &str = "Устройство выключено или спит";
const NO_ANSWER_MSG: &str = "Устройство не отвечает";
const NO_LEVEL_YET: &str = "Устройство не сообщило уровень заряда";

const EVISION_VGN_PIDS: [u16; 18] = [
    0x103c, 0x103d, 0x1045, 0x1023, 0x1024, 0x1042, 0x1043, 0x1025, 0x1026, 0x1a35, 0x1a36, 0x1a3e, 0x1a20, 0x1a21,
    0x1a3b, 0x1a3c, 0x1a22, 0x1a23,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    GameSirNova2Lite,
    GameSirSuperNova,
    BeitongKp70a,
    Hecate { report: u8 },
    Evision { primary: u8 },
    EweadnDk,
    IcefallPro,
    Aj159 { wired: bool },
    Keychron8k,
}

fn entry_of(dev: &HidDevice) -> Option<Entry> {
    let pid = dev.product_id;
    let e = match dev.vendor_id {
        0x3537 if matches!(pid, 0x1098 | 0x100f) => Entry::GameSirNova2Lite,
        0x3537 if pid == 0x103e => Entry::GameSirSuperNova,
        0x20bc if pid == 0x5130 => Entry::BeitongKp70a,
        0x35bb if matches!(pid, 0xa00b | 0xa228 | 0xa23f | 0xa22b | 0xa226) => Entry::Hecate { report: 0xd0 },
        0x35bb if matches!(pid, 0xa211 | 0xa229 | 0xa23e | 0xa22a | 0xa225) => Entry::Hecate { report: 0xe0 },
        0x373b if pid == 0x108c => Entry::Evision { primary: 0x05 },
        0x373b if matches!(pid, 0x108b | 0x1179 | 0x11b5 | 0x1156) => Entry::Evision { primary: 0x04 },
        0x056d if pid == 0xc077 => Entry::EweadnDk,
        0x379a if pid == 0x0921 => Entry::IcefallPro,
        0x7768 if matches!(pid, 0x6425 | 0x6426 | 0x642e) => Entry::Aj159 { wired: false },
        0x7768 if matches!(pid, 0x6d25 | 0x6d26 | 0x6d2e) => Entry::Aj159 { wired: true },
        0x3434 if pid == 0xd028 => Entry::Keychron8k,
        0x362d if matches!(pid, 0xd028 | 0xd107 | 0xd108) => Entry::Keychron8k,
        0x391d if EVISION_VGN_PIDS.contains(&pid) => Entry::Keychron8k,
        _ => return None,
    };
    Some(e)
}

pub fn matches(dev: &HidDevice) -> bool {
    entry_of(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    match entry_of(dev) {
        Some(Entry::Hecate { .. }) => DeviceKind::Headset,
        Some(Entry::GameSirNova2Lite | Entry::GameSirSuperNova | Entry::BeitongKp70a) => DeviceKind::Controller,
        Some(Entry::EweadnDk | Entry::IcefallPro) => DeviceKind::Keyboard,
        Some(Entry::Evision { .. } | Entry::Aj159 { .. } | Entry::Keychron8k) => DeviceKind::Mouse,
        None => DeviceKind::Other,
    }
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    let pid = dev.product_id;
    Some(match entry_of(dev)? {
        Entry::GameSirNova2Lite => ("GameSir Nova 2 Lite", false),
        Entry::GameSirSuperNova => ("GameSir Super Nova", false),
        Entry::BeitongKp70a => ("BEITONG BTP-KP70A", false),
        Entry::Hecate { report } => {
            let wired = report == 0xe0;
            if matches!(pid, 0xa22b | 0xa226 | 0xa22a | 0xa225) {
                ("HECATE G3 Max", wired)
            } else {
                ("HECATE G5 Max", wired)
            }
        }
        Entry::Evision { .. } => ("ATK X1 NearLink", false),
        Entry::EweadnDk => ("EWEADN DK87 / DK68 / DK75 / T75 (2.4 GHz receiver)", false),
        Entry::IcefallPro => ("Icefall PRO G375 (I-CHIP)", false),
        Entry::Aj159 { wired } => ("AJAZZ AJ159 NearLink", wired),
        Entry::Keychron8k => match dev.vendor_id {
            0x3434 => ("Keychron Ultra-Link 8K", false),
            0x362d if pid == 0xd028 => ("SKN Ultra-Link 8K", false),
            0x362d => ("Keychron Link-KM", false),
            _ => ("VGN (Keychron platform)", false),
        },
    })
}

pub fn vendor_name(dev: &HidDevice) -> &'static str {
    match dev.vendor_id {
        0x3537 => "GameSir",
        0x20bc => "BEITONG",
        0x35bb => "Edifier HECATE",
        0x373b => "ATK",
        0x056d => "EWEADN",
        0x379a => "I-CHIP",
        0x7768 => "AJAZZ",
        0x3434 => "Keychron",
        0x362d => "Keychron",
        0x391d => "VGN",
        _ => "2.4G",
    }
}

// ---- channel rules ----

#[derive(Clone, Copy)]
struct Rule {
    page: Option<u16>,
    usage: Option<u16>,
    path: Option<&'static str>,
}

const fn page_rule(page: u16) -> Rule {
    Rule { page: Some(page), usage: None, path: None }
}

const fn page_usage(page: u16, usage: u16) -> Rule {
    Rule { page: Some(page), usage: Some(usage), path: None }
}

const fn path_rule(path: &'static str) -> Rule {
    Rule { page: None, usage: None, path: Some(path) }
}

/// HECATE device files: the request goes to `mi_XX&colNN` (query), the ED 01 wake-up to another one.
fn hecate_paths(pid: u16) -> (&'static str, &'static str) {
    match pid {
        0xa00b | 0xa22b | 0xa226 => ("mi_03&col03", "mi_03&col04"),
        0xa228 | 0xa23f => ("mi_04&col03", "mi_04&col04"),
        0xa211 | 0xa229 | 0xa23e | 0xa22a | 0xa225 => ("mi_03&col02", "mi_03&col03"),
        _ => ("mi_03&col03", "mi_03&col04"),
    }
}

fn rules(e: Entry, pid: u16) -> Vec<Rule> {
    match e {
        Entry::GameSirNova2Lite => vec![page_rule(0xff7a)],
        Entry::GameSirSuperNova => vec![page_usage(0xffa0, 0x01)],
        Entry::BeitongKp70a => vec![page_usage(0x00ff, 0x03)],
        Entry::Hecate { .. } => {
            let (query, _) = hecate_paths(pid);
            vec![path_rule(query), page_usage(0xff02, 0x02)]
        }
        Entry::Evision { .. } => vec![page_rule(0xffb2), page_rule(0xffb1)],
        Entry::EweadnDk => vec![page_rule(0xff87), page_rule(0xff88)],
        Entry::IcefallPro => vec![page_usage(0xff87, 0x20)],
        Entry::Aj159 { .. } => vec![page_rule(0xffb2)],
        Entry::Keychron8k => vec![page_usage(0xffc1, 0x01)],
    }
}

fn path_contains(path: &str, pat: &str) -> bool {
    path.to_lowercase().contains(pat)
}

fn rule_fits(r: &Rule, c: &HidChannel) -> bool {
    if let Some(page) = r.page {
        if c.usage_page != page {
            return false;
        }
    }
    if let Some(u) = r.usage {
        if c.usage != u {
            return false;
        }
    }
    if let Some(p) = r.path {
        if !path_contains(&c.path, p) {
            return false;
        }
    }
    true
}

// ---- step machinery ----

enum Out {
    Reading(Reading),
    Offline,
    Fail(String),
}

enum ReadFail {
    /// No accepted frame at all (the exchange timed out).
    Timeout,
    /// The device answered that it is off.
    Stop(String),
    /// Any other error.
    Error(String),
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

enum ExchangeErr {
    Timeout,
    Write(String),
}

fn exchange(handle: &HidHandle, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Out, ExchangeErr> {
    handle.drain();
    if let Err(e) = handle.write(request, 400) {
        return Err(ExchangeErr::Write(e));
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(o) = parse(&f) {
                return Ok(o);
            }
        }
    }
    Err(ExchangeErr::Timeout)
}

/// Run one request/parse pair and fold the outcome into a `Reading` or a classified failure.
fn one_step(handle: &HidHandle, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Reading, ReadFail> {
    match exchange(handle, request, timeout_ms, parse) {
        Ok(Out::Reading(r)) => Ok(r),
        Ok(Out::Offline) => Err(ReadFail::Stop(OFFLINE_MSG.into())),
        Ok(Out::Fail(m)) => Err(ReadFail::Error(m)),
        Err(ExchangeErr::Timeout) => Err(ReadFail::Timeout),
        Err(ExchangeErr::Write(e)) => Err(ReadFail::Error(e)),
    }
}

// ---- parsers ----

fn parse_gamesir_nova2(f: &[u8]) -> Option<Out> {
    if f.len() < 19 || f[0] == 0xf4 {
        return None;
    }
    if f[18] == 0xff {
        return Some(Out::Fail(NO_LEVEL_YET.into()));
    }
    if f[18] >= 1 {
        Some(Out::Reading(Reading::new(f[18].min(100), Some(false))))
    } else {
        None
    }
}

fn parse_gamesir_super(f: &[u8]) -> Option<Out> {
    if f.len() < 15 || f[0] != 0x06 || f[2] != 0x0a || f[3] != 0x01 {
        return None;
    }
    if f[13] == 0xff {
        return Some(Out::Fail(NO_LEVEL_YET.into()));
    }
    if f[13] >= 1 {
        Some(Out::Reading(Reading::new(f[13].min(100), Some(false))))
    } else {
        None
    }
}

fn parse_beitong(f: &[u8]) -> Option<Out> {
    if f.len() < 5 || f[0] != 0x02 || f[1] != 0x15 || !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[2], Some(f[4] & 0x0f == 1))))
}

fn parse_hecate(f: &[u8], report: u8) -> Option<Out> {
    if f.len() < 8 || f[0] != report || f[1] != 0x35 || f[2] != 0xbb || f[3] < 3 || f[4] != 0 {
        return None;
    }
    if report == 0xd0 && f[5] != 1 {
        return Some(Out::Offline);
    }
    let level = f[6] % 101;
    if level < 1 {
        return None;
    }
    if f[3] >= 4 {
        Some(Out::Reading(Reading::new(level, Some(f[7] % 3 == 1))))
    } else {
        Some(Out::Reading(Reading::new(level, None)))
    }
}

fn parse_evision(f: &[u8]) -> Option<Out> {
    if f.len() < 10 || f[1] != 0x01 || f[2] != 0x00 {
        return None;
    }
    if f[8] == 0 {
        return Some(Out::Offline);
    }
    Some(Out::Reading(Reading::new(f[8].min(100), Some(f[9] > 0))))
}

/// Report 6 framing shared by EWEADN and I-CHIP: `06 1F …` (the 06 report id may be dropped).
fn report6_offset(f: &[u8]) -> Option<usize> {
    if f.len() >= 2 && f[0] == 0x06 && f[1] == 0x1f {
        Some(1)
    } else if f.first() == Some(&0x1f) {
        Some(0)
    } else {
        None
    }
}

fn parse_eweadn(f: &[u8]) -> Option<Out> {
    let o = report6_offset(f)?;
    if f.len() < o + 10 || f[o + 1] != 0x00 {
        return None;
    }
    let level = f[o + 7];
    let state = f[o + 8];
    if state == 2 {
        return Some(Out::Reading(Reading::new(100, Some(false))));
    }
    if (1..=100).contains(&level) {
        Some(Out::Reading(Reading::new(level, Some(state == 1))))
    } else {
        None
    }
}

fn parse_icefall(f: &[u8]) -> Option<Out> {
    let o = report6_offset(f)?;
    if f.len() < o + 9 || f[o + 6] != 0x55 {
        return None;
    }
    let level = f[o + 7];
    if (1..=100).contains(&level) {
        Some(Out::Reading(Reading::new(level, Some(f[o + 8] != 0 && level < 100))))
    } else {
        None
    }
}

fn parse_aj159(f: &[u8], wired: bool) -> Option<Out> {
    if f.len() >= 8 && f[0] == 0x06 && f[1] == 0xfa && f[2] == 0x03 && f[5] == 0x03 {
        return if (1..=100).contains(&f[6]) {
            Some(Out::Reading(Reading::new(f[6], Some(wired && f[7] == 1))))
        } else {
            None
        };
    }
    if f.len() < 14 || f[0] != 0x06 || f[1] != 0x05 {
        return None;
    }
    if f[7] == 0 && f[8] == 0 {
        return None;
    }
    if (1..=100).contains(&f[13]) {
        Some(Out::Reading(Reading::new(f[13], None)))
    } else {
        None
    }
}

fn parse_keychron_8k(f: &[u8]) -> Option<Out> {
    if f.len() >= 6 && f[0] == 0xb6 && f[1] == 0xe2 {
        if f[3] != 1 {
            return None;
        }
        return if (1..=100).contains(&f[5]) {
            Some(Out::Reading(Reading::new(f[5], Some(f[4] != 0))))
        } else {
            None
        };
    }
    if f.len() < 21 || f[0] != 0xb4 || f[1] != 0x06 {
        return None;
    }
    let lvl = f[20] & 0x7f;
    if lvl == 0 || lvl > 100 {
        return Some(Out::Offline);
    }
    Some(Out::Reading(Reading::new(lvl, Some(f[20] >= 0x80))))
}

// ---- HECATE wake-up ----

/// Send `ED 01` to the wake collection when nothing answered, at most once per 5 minutes per path;
/// sleep 200 ms afterwards.
fn wake_hecate(dev: &HidDevice, pat: &str) -> bool {
    static LAST_WAKE: Mutex<Option<(String, Instant)>> = Mutex::new(None);
    let Some(ch) = dev.channels.iter().find(|c| path_contains(&c.path, pat)) else {
        return false;
    };
    {
        let Ok(mut guard) = LAST_WAKE.lock() else { return false };
        if let Some((p, t)) = guard.as_ref() {
            if p == &ch.path && t.elapsed() < Duration::from_secs(5 * 60) {
                return false;
            }
        }
        *guard = Some((ch.path.clone(), Instant::now()));
    }
    let Ok(handle) = HidHandle::open(ch) else { return false };
    if handle.write(&[0xed, 0x01], 400).is_err() {
        return false;
    }
    std::thread::sleep(Duration::from_millis(200));
    true
}

// ---- per-entry reads ----

fn read_channel(entry: Entry, handle: &HidHandle) -> Result<Reading, ReadFail> {
    match entry {
        Entry::GameSirNova2Lite => one_step(handle, &[0x00, 0x01, 0x01], 1500, &|f| parse_gamesir_nova2(f)),
        Entry::GameSirSuperNova => one_step(handle, &padded(&[0x07, 0x03, 0x0a, 0x01], 32), 1500, &|f| parse_gamesir_super(f)),
        Entry::BeitongKp70a => one_step(handle, &padded(&[0x02, 0x15], 64), 2000, &|f| parse_beitong(f)),
        Entry::Hecate { report } => one_step(handle, &[report, 0x35, 0xbb, 0x01, 0x00], 1500, &|f| parse_hecate(f, report)),
        Entry::Evision { primary } => {
            let other = if primary == 0x05 { 0x04 } else { 0x05 };
            let run = |rid: u8| -> Result<Reading, ReadFail> {
                one_step(handle, &padded(&[rid, 0x01, 0x00, 0x1a], 64), 1500, &|f| parse_evision(f))
            };
            match run(primary) {
                Ok(r) => Ok(r),
                // fallbackOnRefusal: also retry on a refused write, not just on a timeout
                Err(ReadFail::Timeout) | Err(ReadFail::Error(_)) => run(other),
                Err(e) => Err(e),
            }
        }
        Entry::EweadnDk => one_step(handle, &padded(&[0x06, 0x1f, 0x00, 0x00, 0x19, 0x38, 0x00, 0x00], 33), 1500, &|f| parse_eweadn(f)),
        Entry::IcefallPro => one_step(handle, &padded(&[0x06, 0x1f, 0x00, 0x00, 0x02, 0x21, 0x00, 0x00], 64), 1500, &|f| parse_icefall(f)),
        Entry::Aj159 { wired } => one_step(handle, &padded(&[0x06, 0x05, 0x01, 0x00, 0x00, 0x00], 64), 1500, &|f| parse_aj159(f, wired)),
        Entry::Keychron8k => one_step(handle, &padded(&[0xb3, 0x06], 64), 1500, &|f| parse_keychron_8k(f)),
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(entry) = entry_of(dev) else { return Err("Неподдерживаемое устройство".into()) };
    let mut channels: Vec<&HidChannel> = Vec::new();
    for rule in rules(entry, dev.product_id) {
        for c in dev.channels.iter() {
            if rule_fits(&rule, c) && !channels.iter().any(|x| x.path == c.path) {
                channels.push(c);
            }
        }
    }
    if channels.is_empty() {
        return Err("Нет подходящей HID-коллекции".into());
    }
    let wake_pat: Option<&'static str> = match entry {
        Entry::Hecate { .. } => Some(hecate_paths(dev.product_id).1),
        _ => None,
    };
    let mut last_err = NO_ANSWER_MSG.to_string();
    let mut last_stop = false;
    let mut silent = false;
    for attempt in 0..2 {
        for ch in channels.iter() {
            let Ok(handle) = HidHandle::open(ch) else { continue };
            match read_channel(entry, &handle) {
                Ok(r) => return Ok(r),
                Err(ReadFail::Timeout) => {
                    silent = true;
                    last_err = NO_ANSWER_MSG.to_string();
                    last_stop = false;
                }
                Err(ReadFail::Stop(m)) => {
                    last_err = m;
                    last_stop = true;
                    break;
                }
                Err(ReadFail::Error(m)) => {
                    last_err = m;
                    last_stop = false;
                }
            }
        }
        if attempt > 0 || !silent || last_stop {
            break;
        }
        let Some(pat) = wake_pat else { break };
        if !wake_hecate(dev, pat) {
            break;
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(o: Option<Out>) -> Reading {
        match o {
            Some(Out::Reading(r)) => r,
            _ => panic!("expected a reading"),
        }
    }

    #[test]
    fn gamesir_and_beitong_frames() {
        // Nova 2 Lite: byte 18 = level, FF = charging (no level then), F4 frames ignored
        let mut f = vec![0u8; 19];
        f[18] = 84;
        let r = reading(parse_gamesir_nova2(&f));
        assert_eq!((r.capacity, r.charging), (84, Some(false)));
        f[0] = 0xf4;
        assert!(parse_gamesir_nova2(&f).is_none());
        f[0] = 0x00;
        f[18] = 0xff;
        assert!(matches!(parse_gamesir_nova2(&f), Some(Out::Fail(_))));
        f[18] = 0;
        assert!(parse_gamesir_nova2(&f).is_none());
        f[18] = 150;
        assert_eq!(reading(parse_gamesir_nova2(&f)).capacity, 100);

        // Super Nova: 06 <len> 0A 01 ... byte 13
        let mut s = vec![0u8; 15];
        s[..4].copy_from_slice(&[0x06, 0x00, 0x0a, 0x01]);
        s[13] = 55;
        let r = reading(parse_gamesir_super(&s));
        assert_eq!((r.capacity, r.charging), (55, Some(false)));
        s[13] = 0xff;
        assert!(matches!(parse_gamesir_super(&s), Some(Out::Fail(_))));
        s[3] = 0x02; // not the 0A 01 echo
        s[13] = 55;
        assert!(parse_gamesir_super(&s).is_none());

        // BEITONG: 02 15 <level> .. <charge low nibble>
        let r = reading(parse_beitong(&[0x02, 0x15, 84, 0x00, 0x11]));
        assert_eq!((r.capacity, r.charging), (84, Some(true)));
        assert_eq!(reading(parse_beitong(&[0x02, 0x15, 84, 0x00, 0x10])).charging, Some(false));
        assert!(parse_beitong(&[0x02, 0x15, 0, 0, 1]).is_none());
        assert!(parse_beitong(&[0x02, 0x15, 101, 0, 1]).is_none());
    }

    #[test]
    fn hecate_frames() {
        // D0 35 BB 03 00 01 50 01 → 80 %, no charge byte when f[3] < 4
        let mut f = vec![0u8; 8];
        f[..8].copy_from_slice(&[0xd0, 0x35, 0xbb, 0x03, 0x00, 0x01, 50, 0x01]);
        let r = reading(parse_hecate(&f, 0xd0));
        assert_eq!((r.capacity, r.charging), (50, None));
        // f[3] >= 4 carries charging: f[7] % 3 == 1
        f[3] = 4;
        f[7] = 4; // 4 % 3 == 1 → charging
        assert_eq!(reading(parse_hecate(&f, 0xd0)).charging, Some(true));
        f[7] = 2;
        assert_eq!(reading(parse_hecate(&f, 0xd0)).charging, Some(false));
        // level = f[6] % 101
        f[6] = 150;
        assert_eq!(reading(parse_hecate(&f, 0xd0)).capacity, 49);
        f[6] = 101;
        assert!(parse_hecate(&f, 0xd0).is_none());
        // D0 requires f[5] == 1, E0 doesn't
        f[6] = 60;
        f[5] = 0;
        assert!(matches!(parse_hecate(&f, 0xd0), Some(Out::Offline)));
        f[0] = 0xe0;
        assert_eq!(reading(parse_hecate(&f, 0xe0)).capacity, 60);
        // frame for another report id / short frame
        assert!(parse_hecate(&f, 0xd0).is_none());
        assert!(parse_hecate(&f[..7], 0xe0).is_none());
    }

    #[test]
    fn evision_eweadn_icefall_frames() {
        // ATK NearLink: f[1] == 1, f[2] == 0, level f[8], charging f[9] > 0
        let mut e = vec![0u8; 10];
        e[1] = 0x01;
        e[8] = 65;
        e[9] = 1;
        let r = reading(parse_evision(&e));
        assert_eq!((r.capacity, r.charging), (65, Some(true)));
        e[8] = 0;
        assert!(matches!(parse_evision(&e), Some(Out::Offline)));
        e[8] = 200;
        assert_eq!(reading(parse_evision(&e)).capacity, 100);
        e[2] = 1;
        assert!(parse_evision(&e).is_none());

        // EWEADN: 06 1F 00 00 19 38 00 00 … reply 1F 00 … [7] level, [8] state
        let mut w = vec![0u8; 12];
        w[..10].copy_from_slice(&[0x06, 0x1f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x01]);
        let r = reading(parse_eweadn(&w));
        assert_eq!((r.capacity, r.charging), (64, Some(true)));
        w[9] = 0; // state 0: on battery
        assert_eq!(reading(parse_eweadn(&w)).charging, Some(false));
        w[9] = 2; // full
        let r = reading(parse_eweadn(&w));
        assert_eq!((r.capacity, r.charging), (100, Some(false)));
        // without the kept 06 id: 1F 00 <..> level at 7, state at 8
        let g = [0x1f, 0x00, 0, 0, 0, 0, 0, 33, 0, 0];
        assert_eq!(reading(parse_eweadn(&g)).capacity, 33);
        assert!(parse_eweadn(&[0x1f, 0x01, 0, 0, 0, 0, 0, 33, 0, 0]).is_none());

        // Icefall: 06 1F 00 00 0A E3 00 55 64 01 (100 %, charging byte ignored at 100)
        let ice = [0x06, 0x1f, 0x00, 0x00, 0x0a, 0xe3, 0x00, 0x55, 100, 0x01];
        let r = reading(parse_icefall(&ice));
        assert_eq!((r.capacity, r.charging), (100, Some(false)));
        let ice50 = [0x06, 0x1f, 0x00, 0x00, 0x0a, 0xe3, 0x00, 0x55, 50, 0x01];
        assert_eq!(reading(parse_icefall(&ice50)).charging, Some(true));
        let ice50c = [0x06, 0x1f, 0x00, 0x00, 0x0a, 0xe3, 0x00, 0x55, 50, 0x00];
        assert_eq!(reading(parse_icefall(&ice50c)).charging, Some(false));
        let bad = [0x06, 0x1f, 0x00, 0x00, 0x0a, 0xe3, 0x00, 0x54, 50, 0x01];
        assert!(parse_icefall(&bad).is_none());
    }

    #[test]
    fn aj159_and_keychron_8k_frames() {
        // AJAZZ AJ159 info block: 06 05 .., bytes 7-8 zero while asleep, level at 13
        let mut a = vec![0u8; 16];
        a[..2].copy_from_slice(&[0x06, 0x05]);
        a[7] = 0x12;
        a[8] = 0x34;
        a[13] = 77;
        let r = reading(parse_aj159(&a, false));
        assert_eq!((r.capacity, r.charging), (77, None));
        a[7] = 0;
        a[8] = 0;
        assert!(parse_aj159(&a, false).is_none());

        // pushed frame 06 FA 03 00 00 03 <level> <charge>
        let push = [0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 80, 0x01];
        let r = reading(parse_aj159(&push, true));
        assert_eq!((r.capacity, r.charging), (80, Some(true)));
        let r = reading(parse_aj159(&push, false));
        assert_eq!((r.capacity, r.charging), (80, Some(false)));
        let wake = [0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 0x00, 0x01];
        assert!(parse_aj159(&wake, true).is_none());

        // Keychron 8K: b4 06 reply, level | 0x80 at byte 20
        let mut k = vec![0u8; 21];
        k[0] = 0xb4;
        k[1] = 0x06;
        k[20] = 0x80 | 85;
        let r = reading(parse_keychron_8k(&k));
        assert_eq!((r.capacity, r.charging), (85, Some(true)));
        k[20] = 0;
        assert!(matches!(parse_keychron_8k(&k), Some(Out::Offline)));
        k[20] = 0x7f; // 127 > 100
        assert!(matches!(parse_keychron_8k(&k), Some(Out::Offline)));

        // pushed b6 e2 <mode> <linked> <charging> <level>
        let p = [0xb6, 0xe2, 0x01, 0x01, 0x00, 85];
        let r = reading(parse_keychron_8k(&p));
        assert_eq!((r.capacity, r.charging), (85, Some(false)));
        let p2 = [0xb6, 0xe2, 0x01, 0x00, 0x01, 85];
        assert!(parse_keychron_8k(&p2).is_none());
    }
}
