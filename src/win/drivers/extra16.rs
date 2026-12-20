//! Next `table.js` block: 2.4G keyboard dongles and a few mice — Lofree Flow Lite84, Alienware Pro
//! Wireless Keyboard, Red Square Alumix TKL, GANSS GS3075T / GS3104T-PRO, AULA F108 Pro / S75 Pro /
//! MINI60 HE and EWEADN (SONiX), AJAZZ AK820 Pro / AF82 / AJ200 / AJ179 V2, VGN V98Pro V4, NuPhy IO,
//! Keychron Nape Pro, HUAWEI CD28-S, MSI VERSA 300 Elite Wireless and Waizowl OGM 8K.
//!
//! Steps mirror the table's step runners: an output report followed by input reports (1.5 s window,
//! 2 s for the HUAWEI), `feature-input` for Alienware, and fallback steps run when the primary steps
//! got no answer at all (not when the device reported offline or the write was refused).

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

const OFFLINE_MSG: &str = "Устройство выключено или спит";
const NO_ANSWER_MSG: &str = "Устройство не отвечает";
const NUPHY_NO_LEVEL: &str = "Клавиатура не сообщает уровень заряда через 2.4 ГГц донгл";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Lofree,
    Alienware,
    RedSquare,
    GanssGs3075t,
    GanssGs3104tPro,
    AulaF108Pro,
    AulaS75Pro,
    AulaEweadn,
    AjazzAk820Pro,
    AjazzAf82,
    AulaMini60He,
    VgnV98ProV4,
    Nuphy,
    AjazzAj200,
    AjazzAj179,
    KeychronNapePro,
    HuaweiCd28s,
    MsiVersa300Elite,
    WaizowlOgm8k,
}

const AJ200_PIDS: [u16; 14] = [
    0xed00, 0xed05, 0xed08, 0xed0a, 0xed0c, 0xed1c, 0xed1e, 0xed26, 0xfc08, 0xfc0a, 0xfc0c, 0xfc1c, 0xfc1e, 0xfc26,
];
const NUPHY_PIDS: [u16; 15] = [
    0xa011, 0x8f01, 0x2620, 0x1030, 0x1031, 0x1032, 0x1033, 0x1034, 0x1035, 0x1036, 0x1037, 0x1038, 0x103a, 0x103b,
    0x103c,
];

fn exact_ci(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b)
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(needle)
}

/// `/F108\s*Pro/i`
fn is_f108_pro(p: &str) -> bool {
    let l = p.to_lowercase();
    let Some(i) = l.find("f108") else { return false };
    l[i + 4..].trim_start().starts_with("pro")
}

/// `/MINI\s*60\s*HE/i`
fn is_mini60_he(p: &str) -> bool {
    let l = p.to_lowercase();
    let Some(i) = l.find("mini") else { return false };
    let Some(rest) = l[i + 4..].trim_start().strip_prefix("60") else { return false };
    rest.trim_start().starts_with("he")
}

/// `/RSQ[ _]20055/i`
fn is_rsq(p: &str) -> bool {
    let l = p.to_lowercase();
    l.contains("rsq 20055") || l.contains("rsq_20055")
}

fn entry_of(dev: &HidDevice) -> Option<Entry> {
    let pid = dev.product_id;
    let p = dev.product.as_str();
    let e = match dev.vendor_id {
        0x3554 if pid == 0xfa0a && exact_ci(p, "2.4G Wireless Receiver") => Entry::Lofree,
        0x05ac if pid == 0x024f => {
            if is_f108_pro(p) {
                Entry::AulaF108Pro
            } else if exact_ci(p, "2.4G Dongle") {
                Entry::AulaS75Pro
            } else if contains_ci(p, "gs3104t") {
                Entry::GanssGs3104tPro
            } else if exact_ci(p, "2.4G Wireless Receiver") {
                Entry::Lofree
            } else if exact_ci(p, "2.4G") {
                Entry::AjazzAf82
            } else {
                return None;
            }
        }
        0x0c45 if pid == 0xfefe => {
            if contains_ci(p, "gs3075t") {
                Entry::GanssGs3075t
            } else {
                Entry::AulaEweadn
            }
        }
        0x0c45 if pid == 0xfdfd => Entry::AjazzAk820Pro,
        0x0c45 if pid == 0x8032 && is_mini60_he(p) => Entry::AulaMini60He,
        0x391d if matches!(pid, 0x2a03 | 0x2a04 | 0x2a0a) => Entry::VgnV98ProV4,
        0x19f5 if NUPHY_PIDS.contains(&pid) => Entry::Nuphy,
        0x363c if AJ200_PIDS.contains(&pid) => Entry::AjazzAj200,
        0x249a if pid == 0x5c2f => Entry::AjazzAj179,
        0x248a if matches!(pid, 0x5c2e | 0x5d2e | 0x5e2e) => Entry::AjazzAj179,
        0x3434 if matches!(pid, 0xd026 | 0xd027 | 0x0440) => Entry::KeychronNapePro,
        0x413c if pid == 0x211d => Entry::Alienware,
        0x342d if pid == 0xe411 && is_rsq(p) => Entry::RedSquare,
        0x12d1 if pid == 0x10db => Entry::HuaweiCd28s,
        0x0db0 if pid == 0x9e22 => Entry::MsiVersa300Elite,
        0x1915 if matches!(pid, 0x0728 | 0x0723 | 0x0725) => Entry::WaizowlOgm8k,
        _ => return None,
    };
    Some(e)
}

pub fn matches(dev: &HidDevice) -> bool {
    entry_of(dev).is_some()
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    match entry_of(dev) {
        Some(Entry::AjazzAj200 | Entry::AjazzAj179 | Entry::KeychronNapePro | Entry::HuaweiCd28s | Entry::MsiVersa300Elite | Entry::WaizowlOgm8k) => DeviceKind::Mouse,
        Some(_) => DeviceKind::Keyboard,
        None => DeviceKind::Other,
    }
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    Some(match entry_of(dev)? {
        Entry::Lofree => ("Lofree Flow Lite84", false),
        Entry::Alienware => ("Alienware Pro Wireless Keyboard", false),
        Entry::RedSquare => ("Red Square Alumix TKL", false),
        Entry::GanssGs3075t => ("GANSS GS3075T", false),
        Entry::GanssGs3104tPro => ("GANSS GS3104T-PRO (2.4G dongle)", false),
        Entry::AulaF108Pro => ("AULA F108 Pro (dongle)", false),
        Entry::AulaS75Pro => ("AULA S75 Pro (dongle)", false),
        Entry::AulaEweadn => ("AULA, EWEADN keyboards (SONiX 2.4G receiver)", false),
        Entry::AjazzAk820Pro => ("AJAZZ AK820 Pro (2.4G dongle)", false),
        Entry::AjazzAf82 => ("AJAZZ AF82 (2.4G dongle)", false),
        Entry::AulaMini60He => ("AULA MINI60 HE", false),
        Entry::VgnV98ProV4 => ("VGN V98Pro V4 (2.4G dongle)", false),
        Entry::Nuphy => ("NuPhy keyboards (NuPhy IO)", false),
        Entry::AjazzAj200 => ("AJAZZ AJ200 (NL AI)", false),
        Entry::AjazzAj179 => ("AJAZZ AJ179 V2", dev.vendor_id == 0x248a),
        Entry::KeychronNapePro => ("Keychron Nape Pro", false),
        Entry::HuaweiCd28s => ("HUAWEI CD28-S (NearLink receiver)", false),
        Entry::MsiVersa300Elite => ("MSI VERSA 300 Elite Wireless", false),
        Entry::WaizowlOgm8k => ("Waizowl OGM 8K", false),
    })
}

// ---- channel rules ----

#[derive(Clone, Copy)]
struct Rule {
    page: Option<u16>,
    /// `None` = any usage; `Some(None)` = the collection with no usage (0); `Some(Some(u))` = exact.
    usage: Option<Option<u16>>,
    iface: Option<u8>,
}

const fn page_usage(page: u16, usage: u16) -> Rule {
    Rule { page: Some(page), usage: Some(Some(usage)), iface: None }
}

const fn page_any(page: u16) -> Rule {
    Rule { page: Some(page), usage: None, iface: None }
}

fn rules(e: Entry) -> Vec<Rule> {
    match e {
        Entry::Lofree => vec![page_usage(0xff02, 0x02)],
        Entry::Alienware => vec![page_usage(0xff00, 0x01)],
        Entry::RedSquare | Entry::GanssGs3075t | Entry::GanssGs3104tPro | Entry::AulaF108Pro | Entry::AulaS75Pro | Entry::AulaEweadn
        | Entry::VgnV98ProV4 | Entry::KeychronNapePro => vec![page_usage(0xff60, 0x61)],
        Entry::AjazzAk820Pro => vec![
            Rule { page: Some(0xff60), usage: None, iface: Some(3) },
            Rule { page: None, usage: None, iface: Some(3) },
        ],
        Entry::AjazzAf82 => vec![page_usage(0xc0, 0x01), page_usage(0xff00, 0x0e)],
        Entry::AulaMini60He => vec![page_any(0xff68)],
        Entry::Nuphy => vec![Rule { page: Some(0x01), usage: Some(None), iface: None }],
        Entry::AjazzAj200 => vec![page_usage(0xffa0, 0x02)],
        Entry::AjazzAj179 => vec![Rule { page: None, usage: None, iface: Some(2) }],
        Entry::HuaweiCd28s => vec![page_usage(0xffb3, 0x01)],
        Entry::MsiVersa300Elite => vec![page_usage(0xff0d, 0xb0)],
        Entry::WaizowlOgm8k => vec![page_usage(0xff0a, 0x01)],
    }
}

/// Does the device path contain `&mi_NN` (the collection's USB interface)?
fn path_iface(path: &str, iface: u8) -> bool {
    let p = path.to_lowercase();
    let needle = format!("&mi_{:02x}", iface);
    let Some(mut i) = p.find(&needle) else { return false };
    loop {
        let next = p[i + needle.len()..].chars().next();
        if matches!(next, None | Some('&') | Some('#')) {
            return true;
        }
        match p[i + 1..].find(&needle) {
            Some(j) => i += 1 + j,
            None => return false,
        }
    }
}

fn rule_fits(r: &Rule, c: &HidChannel) -> bool {
    if let Some(page) = r.page {
        if c.usage_page != page {
            return false;
        }
    }
    match r.usage {
        None => {}
        Some(None) => {
            if c.usage != 0 {
                return false;
            }
        }
        Some(Some(u)) => {
            if c.usage != u {
                return false;
            }
        }
    }
    if let Some(n) = r.iface {
        if !path_iface(&c.path, n) {
            return false;
        }
    }
    true
}

// ---- step machinery ----

enum Out {
    Continue,
    Offline,
    Reading(Reading),
    Fail(String),
}

enum RunError {
    NoAnswer,
    Offline,
    Fail(String),
}

impl RunError {
    fn message(self) -> String {
        match self {
            RunError::NoAnswer => NO_ANSWER_MSG.into(),
            RunError::Offline => OFFLINE_MSG.into(),
            RunError::Fail(m) => m,
        }
    }
}

type ParseFn = Box<dyn Fn(&[u8]) -> Option<Out>>;

struct Step {
    request: Vec<u8>,
    parse: ParseFn,
}

fn step_of<F: Fn(&[u8]) -> Option<Out> + 'static>(request: Vec<u8>, parse: F) -> Step {
    Step { request, parse: Box::new(parse) }
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

fn out_to_result(o: Out) -> Result<Reading, RunError> {
    match o {
        Out::Reading(r) => Ok(r),
        Out::Offline => Err(RunError::Offline),
        Out::Fail(m) => Err(RunError::Fail(m)),
        Out::Continue => Err(RunError::NoAnswer),
    }
}

fn exchange(handle: &HidHandle, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Option<Out>, RunError> {
    handle.drain();
    if let Err(e) = handle.write(request, 400) {
        return Err(RunError::Fail(e));
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(o) = parse(&f) {
                return Ok(Some(o));
            }
        }
    }
    Ok(None)
}

fn run_steps(handle: &HidHandle, steps: &[Step], timeout_ms: u64) -> Result<Reading, RunError> {
    for s in steps {
        match exchange(handle, &s.request, timeout_ms, s.parse.as_ref())? {
            None => return Err(RunError::NoAnswer),
            Some(Out::Offline) => return Err(RunError::Offline),
            Some(Out::Fail(m)) => return Err(RunError::Fail(m)),
            Some(Out::Continue) => {}
            Some(Out::Reading(r)) => return Ok(r),
        }
    }
    Err(RunError::Fail("Устройство не сообщило уровень заряда".into()))
}

fn run_with_fallback(handle: &HidHandle, primary: &[Step], fallback: &[Step]) -> Result<Reading, String> {
    match run_steps(handle, primary, 1500) {
        Ok(r) => Ok(r),
        Err(RunError::NoAnswer) => run_steps(handle, fallback, 1500).map_err(|e| e.message()),
        Err(e) => Err(e.message()),
    }
}

/// `via: 'feature-input'`: send the request as a feature report, then read input reports.
fn feature_then_input(handle: &HidHandle, ch: &HidChannel, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Option<Out>, RunError> {
    handle.drain();
    let mut req = request.to_vec();
    if ch.feature_len > 0 && req.len() != ch.feature_len as usize {
        req.resize(ch.feature_len as usize, 0);
    }
    if let Err(e) = handle.set_feature(&req) {
        return Err(RunError::Fail(e));
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(o) = parse(&f) {
                return Ok(Some(o));
            }
        }
    }
    Ok(None)
}

/// `reportIds`: put each id in the request's first byte while Windows refuses the write.
fn exchange_trying_ids(handle: &HidHandle, request: &[u8], ids: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Reading, RunError> {
    let mut last_err = String::new();
    for &id in ids {
        let mut frame = request.to_vec();
        frame[0] = id;
        handle.drain();
        match handle.write(&frame, 400) {
            Err(e) => last_err = e,
            Ok(()) => {
                let deadline = Instant::now() + Duration::from_millis(timeout_ms);
                while Instant::now() < deadline {
                    if let Some(f) = handle.read_timeout(100) {
                        if let Some(o) = parse(&f) {
                            return out_to_result(o);
                        }
                    }
                }
                return Err(RunError::NoAnswer);
            }
        }
    }
    Err(RunError::Fail(if last_err.is_empty() { "Не удалось отправить запрос".into() } else { last_err }))
}

// ---- parsers ----

/// Lofree framing: 17 bytes `08 <cmd> 00 00 00 80 00… <checksum>`, checksum = 0x55 - sum.
fn lofree_frame(command: u8) -> Vec<u8> {
    let mut f = vec![0u8; 17];
    f[0] = 0x08;
    f[1] = command;
    f[5] = 0x80;
    let sum: u32 = f.iter().map(|&b| b as u32).sum();
    f[16] = (0x55u32.wrapping_sub(sum) & 0xff) as u8;
    f
}

fn parse_lofree_online(f: &[u8]) -> Option<Out> {
    if f.len() < 7 || f[0] != 0x08 || f[1] != 0x03 {
        return None;
    }
    Some(if f[6] == 1 { Out::Continue } else { Out::Offline })
}

fn parse_lofree_level(f: &[u8]) -> Option<Out> {
    if f.len() < 8 || f[0] != 0x08 || f[1] != 0x04 || !(1..=100).contains(&f[6]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[6], Some(f[7] != 0))))
}

/// The 33-byte `00 20 01 … 21` request (byte 32 sums the previous bytes: 0x20 + 0x01 = 0x21).
fn request_20_01() -> Vec<u8> {
    let mut v = vec![0u8; 33];
    v[1] = 0x20;
    v[2] = 0x01;
    let sum: u32 = v[..32].iter().map(|&b| b as u32).sum();
    v[32] = (sum & 0xff) as u8;
    v
}

fn parse_20_clamped(f: &[u8]) -> Option<Out> {
    if f.len() < 4 || f[0] != 0x20 || f[1] != 0x01 || f[2] != 0x00 || f[3] < 1 {
        return None;
    }
    Some(Out::Reading(Reading::new(f[3].min(100), None)))
}

fn parse_20_range(f: &[u8]) -> Option<Out> {
    if f.len() < 4 || f[0] != 0x20 || f[1] != 0x01 || f[2] != 0x00 || !(1..=100).contains(&f[3]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[3], None)))
}

/// AK820 Pro: a zero level means the dongle gives no reading at all.
fn parse_20_strict(f: &[u8]) -> Option<Out> {
    if f.len() < 4 || f[0] != 0x20 || f[1] != 0x01 || f[2] != 0x00 {
        return None;
    }
    if f[3] == 0 {
        return Some(Out::Fail(NUPHY_NO_LEVEL.into()));
    }
    Some(Out::Reading(Reading::new(f[3].min(100), None)))
}

/// Reply to `AA 10 18` on a SONiX receiver: `55 10 [18] <addr lo> <addr hi> … [25] level [26] charge`,
/// possibly with the zero report id kept in front.
fn parse_sonix_aa(f: &[u8], check_18: bool, require_addr0: bool, two_charge: bool) -> Option<Out> {
    let o: usize = if f.len() >= 2 && f[0] == 0x00 && f[1] == 0x55 { 1 } else { 0 };
    if f.len() < o + 27 || f[o] != 0x55 || f[o + 1] != 0x10 {
        return None;
    }
    if check_18 && f[o + 2] != 0x18 {
        return None;
    }
    if require_addr0 && (f[o + 3] != 0 || f[o + 4] != 0) {
        return None;
    }
    let level = f[o + 25];
    if !(1..=100).contains(&level) {
        return None;
    }
    let charging = if two_charge { f[o + 26] == 0x01 || f[o + 26] == 0x02 } else { f[o + 26] == 0x01 };
    Some(Out::Reading(Reading::new(level, Some(charging))))
}

fn parse_red_square(f: &[u8]) -> Option<Out> {
    if f.len() < 10 || f[0] != 0x07 || f[1] != 0x05 || f[2] != 0xa1 || f[6] != 0x8b || !(1..=100).contains(&f[9]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[9], None)))
}

fn parse_alienware(f: &[u8]) -> Option<Out> {
    let o: usize = if f.first() == Some(&0x00) { 1 } else { 0 };
    if f.len() < o + 4 || f[o] != 0x0e || f[o + 1] != 0xa1 || !(1..=100).contains(&f[o + 2]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[o + 2], Some(f[o + 3] == 0x04))))
}

/// VGN V98Pro V4: 64-byte frame `09 87 00 00 01 00 00 … <sum>`, last byte = 0xff - sum of the first 63.
fn vgn_frame() -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[..7].copy_from_slice(&[0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x00]);
    let sum: u32 = r[..63].iter().map(|&b| b as u32).sum();
    r[63] = 0xffu32.wrapping_sub(sum % 256) as u8;
    r
}

fn parse_vgn_v98(f: &[u8]) -> Option<Out> {
    let o: usize = if f.first() == Some(&0x09) { 1 } else { 0 };
    if f.len() < o + 8 || f[o] != 0x87 || f[o + 1] != 0 || f[o + 3] != 0x01 || f[o + 4] != 0 {
        return None;
    }
    if !(2..=56).contains(&f[o + 5]) || !(1..=100).contains(&f[o + 6]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[o + 6], Some(f[o + 7] & 0xf0 != 0))))
}

/// AJAZZ `55 AA 80`: answer `55 <AA|2.4G> 80 20 <flags> <percent>` (one byte later behind a report
/// id); `FF FF FF` means the keyboard wasn't reached; flags bit 7 = plugged, bit 6 = full.
fn ajazz_mkbms(f: &[u8]) -> Option<Out> {
    let o: usize = if f.len() > 3 && f[1] == 0x55 && f[3] == 0x80 {
        1
    } else if f.len() > 2 && f[0] == 0x55 && f[2] == 0x80 {
        0
    } else {
        return None;
    };
    if f.len() < o + 40 {
        return None;
    }
    if f[o + 3] == 0xff && f[o + 4] == 0xff && f[o + 5] == 0xff {
        return Some(Out::Offline);
    }
    if f[o + 3] != 0x20 {
        return None;
    }
    let flags = f[o + 4];
    let plugged = flags & 0x80 != 0;
    let full = plugged && (flags & 0x40 != 0);
    let level = if full { 100 } else { f[o + 5] };
    if (1..=100).contains(&level) {
        Some(Out::Reading(Reading::new(level, Some(plugged && !full))))
    } else {
        None
    }
}

/// Keychron Link-KM `B2` slot table: three slots at bytes 2/7/12 = vid (LE), pid (LE), linked.
fn nape_linked(f: &[u8]) -> bool {
    if f.len() < 17 || f[0] != 0xb2 {
        return false;
    }
    [2usize, 7, 12].iter().any(|&o| {
        let pid = ((f[o + 3] as u16) << 8) | f[o + 2] as u16;
        pid == 0x0440 && f[o + 4] == 1
    })
}

fn parse_aj179(f: &[u8]) -> Option<Out> {
    if f.len() < 15 || f[0] != 0x10 || !(1..=100).contains(&f[13]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[13], Some(f[12] & 1 == 1))))
}

fn parse_aj200(f: &[u8]) -> Option<Out> {
    if f.len() < 21 || (f[0] != 0x0a && f[0] != 0x0b) || f[1] != 0x13 || f[2] < 18 || f[3] != 0 {
        return None;
    }
    if !(1..=100).contains(&f[18]) {
        return None;
    }
    Some(Out::Reading(Reading::new(f[18], Some(f[17] == 1 && f[20] != 1))))
}

fn parse_huawei(f: &[u8]) -> Option<Out> {
    if f.len() < 10 || f[0] != 0x05 || f[3] != 0x1a || f[7] == 0xff || f[7] == 0xfe {
        return None;
    }
    if f[8] == 0 {
        return Some(Out::Offline);
    }
    Some(Out::Reading(Reading::new(f[8].min(100), Some(f[9] > 0))))
}

fn parse_msi_versa(f: &[u8]) -> Option<Out> {
    if f.len() < 15 || f[0] != 0x0f || f[1] != 0x20 || (f[14] & 0x7f) > 100 {
        return None;
    }
    if f[14] == 0 {
        return Some(Out::Offline);
    }
    Some(Out::Reading(Reading::new(f[14] & 0x7f, Some(f[14] & 0x80 != 0))))
}

fn parse_waizowl(f: &[u8]) -> Option<Out> {
    if f.len() < 64 || (f[0] & 0x3f) != 0x01 || f[3] != 0x01 {
        return None;
    }
    let sum: u32 = f[..64].iter().map(|&b| b as u32).sum();
    if (sum & 0xff) as u8 != 0xa1 {
        return None;
    }
    let level = if f[6] == 0x15 && f[7] == 0x19 { f[11] } else { f[6] };
    if (1..=100).contains(&level) {
        Some(Out::Reading(Reading::new(level, None)))
    } else {
        None
    }
}

// ---- NuPhy IO ----

fn nuphy_refused(f: &[u8], cmd: u8, pid: u16) -> bool {
    pid == 0x2620 && f.len() >= 3 && f[0] == 0xaa && f[1] == cmd && f[2] == 0xff
}

fn nuphy_func_request(off: u16) -> Vec<u8> {
    let lo = (off & 0xff) as u8;
    let hi = (off >> 8) as u8;
    vec![0x00, 0x55, 0x05, 0x00, 1u8.wrapping_add(lo).wrapping_add(hi), 0x01, lo, hi, 0x00]
}

fn parse_nuphy_battery(f: &[u8], off: u16, pid: u16) -> Option<Out> {
    if nuphy_refused(f, 0x05, pid) {
        return Some(Out::Fail(NUPHY_NO_LEVEL.into()));
    }
    let lo = (off & 0xff) as u8;
    let hi = (off >> 8) as u8;
    if f.len() < 9 || f[0] != 0xaa || f[1] != 0x05 || f[2] != 0 || f[4] != 1 || f[5] != lo || f[6] != hi || f[7] != 0 {
        return None;
    }
    let sum: u32 = f[4..].iter().map(|&b| b as u32).sum();
    if (sum & 0xff) as u8 != f[3] {
        return None;
    }
    let level = f[8] & 0x7f;
    if (1..=100).contains(&level) {
        Some(Out::Reading(Reading::new(level, Some(f[8] & 0x80 != 0))))
    } else {
        None
    }
}

fn read_nuphy(handle: &HidHandle, pid: u16) -> Result<Reading, String> {
    let mode_req = [0x00, 0x55, 0x04, 0x00, 0x10, 0x10, 0x00, 0x00, 0x00];
    handle.drain();
    handle.write(&mode_req, 400)?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    let mut mode: Option<u8> = None;
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if nuphy_refused(&f, 0x04, pid) {
                return Err(NUPHY_NO_LEVEL.into());
            }
            if f.len() >= 9 && f[0] == 0xaa && f[1] == 0x04 && f[5] == 0 && f[6] == 0 {
                mode = Some(if f[8] <= 7 { f[8] } else { 0 });
                break;
            }
        }
    }
    // primary step 2 reads the current mode's byte (mode * 64 + 32)
    if let Some(m) = mode {
        let off = (m as u16) * 64 + 32;
        let req = nuphy_func_request(off);
        match exchange(handle, &req, 1500, &|f| parse_nuphy_battery(f, off, pid)) {
            Ok(Some(Out::Reading(r))) => return Ok(r),
            Ok(Some(Out::Fail(m))) => return Err(m),
            Ok(Some(Out::Offline)) => return Err(OFFLINE_MSG.into()),
            Ok(Some(Out::Continue)) | Ok(None) | Err(RunError::NoAnswer) => {}
            Err(e) => return Err(e.message()),
        }
    }
    // fallback: offset 0x20 (mode 0)
    let off = 0x20u16;
    let req = nuphy_func_request(off);
    match exchange(handle, &req, 1500, &|f| parse_nuphy_battery(f, off, pid)) {
        Ok(Some(Out::Reading(r))) => Ok(r),
        Ok(Some(Out::Fail(m))) => Err(m),
        Ok(Some(Out::Offline)) => Err(OFFLINE_MSG.into()),
        Ok(Some(Out::Continue)) | Ok(None) | Err(RunError::NoAnswer) => Err(NO_ANSWER_MSG.into()),
        Err(e) => Err(e.message()),
    }
}

// ---- per-entry reads ----

fn read_entry(entry: Entry, dev: &HidDevice, ch: &HidChannel, handle: &HidHandle) -> Result<Reading, String> {
    match entry {
        Entry::Lofree => {
            let steps = [
                step_of(lofree_frame(0x03), parse_lofree_online),
                step_of(lofree_frame(0x04), parse_lofree_level),
            ];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::Alienware => {
            let req = padded(&[0x00, 0x0e, 0xa1], 65);
            match feature_then_input(handle, ch, &req, 1500, &|f| parse_alienware(f)) {
                Ok(Some(o)) => out_to_result(o).map_err(|e| e.message()),
                Ok(None) | Err(RunError::NoAnswer) => Err(NO_ANSWER_MSG.into()),
                Err(e) => Err(e.message()),
            }
        }
        Entry::RedSquare => {
            let steps = [step_of(padded(&[0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), |f| parse_red_square(f))];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::GanssGs3075t => {
            let steps = [step_of(padded(&[0x00, 0xaa, 0x10, 0x18], 33), |f| parse_sonix_aa(f, true, false, true))];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::GanssGs3104tPro => {
            let primary = [step_of(request_20_01(), parse_20_range)];
            let fallback = [step_of(padded(&[0x00, 0xaa, 0x10, 0x18], 33), |f| parse_sonix_aa(f, false, true, false))];
            run_with_fallback(handle, &primary, &fallback)
        }
        Entry::AulaF108Pro | Entry::AulaS75Pro => {
            let steps = [step_of(request_20_01(), parse_20_clamped)];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::AulaEweadn => {
            let primary = [step_of(request_20_01(), parse_20_range)];
            let fallback = [step_of(padded(&[0x00, 0xaa, 0x10, 0x18], 33), |f| parse_sonix_aa(f, false, true, true))];
            run_with_fallback(handle, &primary, &fallback)
        }
        Entry::AjazzAk820Pro => {
            let steps = [step_of(request_20_01(), parse_20_strict)];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::AjazzAf82 => {
            const IDS: [u8; 11] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
            exchange_trying_ids(handle, &[0x00, 0x55, 0xaa, 0x80], &IDS, 1500, &|f| ajazz_mkbms(f)).map_err(|e| e.message())
        }
        Entry::AulaMini60He => {
            let steps = [step_of(padded(&[0x00, 0xaa, 0x10, 0x30, 0x00, 0x00, 0x00, 0x01, 0x00], 65), |f| {
                if f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 && (1..=100).contains(&f[25]) {
                    Some(Out::Reading(Reading::new(f[25], Some(f[26] == 1))))
                } else {
                    None
                }
            })];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::VgnV98ProV4 => {
            let steps = [step_of(vgn_frame(), |f| parse_vgn_v98(f))];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::Nuphy => read_nuphy(handle, dev.product_id),
        Entry::AjazzAj200 => {
            let steps = [step_of(vec![0x0b, 0x13, 0x00], |f| parse_aj200(f))];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::AjazzAj179 => {
            let primary = [step_of(padded(&[0x00, 0x10], 33), |f| parse_aj179(f))];
            let fallback = [step_of(padded(&[0x10], 32), |f| parse_aj179(f))];
            run_with_fallback(handle, &primary, &fallback)
        }
        Entry::KeychronNapePro => {
            let pid = dev.product_id;
            let link_parse = move |f: &[u8]| -> Option<Out> {
                if pid == 0x0440 {
                    Some(Out::Continue)
                } else if nape_linked(f) {
                    Some(Out::Continue)
                } else {
                    None
                }
            };
            let steps = [
                step_of(vec![0x00, 0xb2], link_parse),
                step_of(vec![0x00, 0xa7, 0x31], |f| {
                    if f.len() < 4 || f[0] != 0xa7 || f[1] != 0x31 || !(1..=100).contains(&f[2]) {
                        return None;
                    }
                    Some(Out::Reading(Reading::new(f[2], Some(f[3] == 1))))
                }),
            ];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::HuaweiCd28s => {
            let steps = [step_of(padded(&[0x05, 0x20, 0x00, 0x1a, 0x06], 64), |f| parse_huawei(f))];
            run_steps(handle, &steps, 2000).map_err(|e| e.message())
        }
        Entry::MsiVersa300Elite => {
            let steps = [step_of(padded(&[0x00, 0x0f, 0x20], 65), |f| parse_msi_versa(f))];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
        Entry::WaizowlOgm8k => {
            let mut req = vec![0u8; 65];
            req[1] = 65;
            req[3] = 129;
            req[4] = 1;
            req[64] = 222;
            let steps = [step_of(req, |f| parse_waizowl(f))];
            run_steps(handle, &steps, 1500).map_err(|e| e.message())
        }
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(entry) = entry_of(dev) else { return Err("Неподдерживаемое устройство".into()) };
    let mut channels: Vec<&HidChannel> = Vec::new();
    for rule in rules(entry) {
        for c in dev.channels.iter() {
            if rule_fits(&rule, c) && !channels.iter().any(|x| x.path == c.path) {
                channels.push(c);
            }
        }
    }
    if channels.is_empty() {
        return Err("Нет подходящей HID-коллекции".into());
    }
    let mut last = NO_ANSWER_MSG.to_string();
    for ch in channels {
        let Ok(handle) = HidHandle::open(ch) else { continue };
        match read_entry(entry, dev, ch, &handle) {
            Ok(r) => return Ok(r),
            Err(e) => {
                if e.starts_with("Устройство выключено") {
                    return Err(e);
                }
                last = e;
            }
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unwrap_reading(o: Option<Out>) -> Reading {
        match o {
            Some(Out::Reading(r)) => r,
            _ => panic!("expected a reading"),
        }
    }

    #[test]
    fn lofree_20_and_vgn_frames() {
        let on = lofree_frame(0x03);
        assert_eq!(on.len(), 17);
        assert_eq!(&on[..6], &[0x08, 0x03, 0x00, 0x00, 0x00, 0x80]);
        assert_eq!(on[16], 0xca);
        assert_eq!(lofree_frame(0x04)[16], 0xc9);
        let mut on_frame = on.clone();
        on_frame[6] = 1;
        assert!(matches!(parse_lofree_online(&on_frame), Some(Out::Continue)));
        on_frame[6] = 0;
        assert!(matches!(parse_lofree_online(&on_frame), Some(Out::Offline)));
        let mut lvl = lofree_frame(0x04);
        lvl[6] = 77;
        lvl[7] = 1;
        let r = unwrap_reading(parse_lofree_level(&lvl));
        assert_eq!((r.capacity, r.charging), (77, Some(true)));

        let req = request_20_01();
        assert_eq!(req.len(), 33);
        assert_eq!(&req[..3], &[0x00, 0x20, 0x01]);
        assert_eq!(req[32], 0x21);

        let v = vgn_frame();
        assert_eq!(v.len(), 64);
        assert_eq!(&v[..7], &[0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x00]);
        assert_eq!(v[63], 0x6e);
        // reply with the 09 report id kept in front
        let mut f = vec![0u8; 12];
        f[..9].copy_from_slice(&[0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x05, 30, 0x10]);
        let r = unwrap_reading(parse_vgn_v98(&f));
        assert_eq!((r.capacity, r.charging), (30, Some(true)));
        // without the leading id
        let g = &f[1..];
        let r = unwrap_reading(parse_vgn_v98(g));
        assert_eq!((r.capacity, r.charging), (30, Some(true)));
        f[6] = 1; // length below 2
        assert!(parse_vgn_v98(&f).is_none());
    }

    #[test]
    fn sonix_and_twenty_parses() {
        // 20 01 00 replies
        assert_eq!(unwrap_reading(parse_20_clamped(&[0x20, 0x01, 0x00, 150])).capacity, 100);
        assert_eq!(unwrap_reading(parse_20_range(&[0x20, 0x01, 0x00, 42])).capacity, 42);
        assert!(parse_20_range(&[0x20, 0x01, 0x00, 101]).is_none());
        assert!(parse_20_clamped(&[0x20, 0x01, 0x00, 0]).is_none());
        assert!(matches!(parse_20_strict(&[0x20, 0x01, 0x00, 0]), Some(Out::Fail(_))));

        // 55 10 18 reply, level 25, charge byte 26
        let mut f = vec![0u8; 28];
        f[0] = 0x55;
        f[1] = 0x10;
        f[2] = 0x18;
        f[25] = 80;
        f[26] = 2;
        let r = unwrap_reading(parse_sonix_aa(&f, true, false, true));
        assert_eq!((r.capacity, r.charging), (80, Some(true)));
        // the zero report id may be kept in front
        let mut g = vec![0x00u8];
        g.extend_from_slice(&f);
        g[26] = 45;
        g[27] = 1;
        let r = unwrap_reading(parse_sonix_aa(&g, false, true, false));
        assert_eq!((r.capacity, r.charging), (45, Some(true)));
        // two_charge = false ignores the "2" state
        g[27] = 2;
        assert_eq!(unwrap_reading(parse_sonix_aa(&g, false, true, false)).charging, Some(false));
        // require_addr0 rejects a non-zero address
        g[4] = 1;
        assert!(parse_sonix_aa(&g, false, true, false).is_none());
        // check_18 rejects another length byte
        f[2] = 0x17;
        assert!(parse_sonix_aa(&f, true, false, true).is_none());
        // level bounds
        f[2] = 0x18;
        f[25] = 0;
        assert!(parse_sonix_aa(&f, true, false, true).is_none());
        f[25] = 101;
        assert!(parse_sonix_aa(&f, true, false, true).is_none());
    }

    #[test]
    fn parses_mice_frames() {
        // AJAZZ 55 AA 80 → 55 AA 80 20 <flags> <percent>
        let mut f = vec![0u8; 48];
        f[..6].copy_from_slice(&[0x55, 0xaa, 0x80, 0x20, 0x80, 55]);
        let r = unwrap_reading(ajazz_mkbms(&f));
        assert_eq!((r.capacity, r.charging), (55, Some(true)));
        f[4] = 0xc0; // plugged + full → 100 %, not charging
        let r = unwrap_reading(ajazz_mkbms(&f));
        assert_eq!((r.capacity, r.charging), (100, Some(false)));
        f[3] = 0xff;
        f[4] = 0xff;
        f[5] = 0xff;
        assert!(matches!(ajazz_mkbms(&f), Some(Out::Offline)));
        // behind a report id: [id, 55, .., 80]
        let mut g = vec![0x05u8];
        g.extend_from_slice(&[0x55, 0x00, 0x80, 0x20, 0x00, 64]);
        g.resize(45, 0);
        assert_eq!(unwrap_reading(ajazz_mkbms(&g)).capacity, 64);

        // AJAZZ AJ179 V2: 10 .. byte 12 bit 0 charging, byte 13 level
        let mut m = vec![0u8; 20];
        m[0] = 0x10;
        m[12] = 1;
        m[13] = 67;
        let r = unwrap_reading(parse_aj179(&m));
        assert_eq!((r.capacity, r.charging), (67, Some(true)));
        m[13] = 0;
        assert!(parse_aj179(&m).is_none());

        // Keychron Nape Pro B2 slot table: slot at 12 with pid 0x0440 (LE) and linked flag
        let mut n = vec![0u8; 20];
        n[0] = 0xb2;
        n[12 + 2] = 0x40;
        n[12 + 3] = 0x04;
        n[12 + 4] = 1;
        assert!(nape_linked(&n));
        n[12 + 4] = 0;
        assert!(!nape_linked(&n));
        n[2 + 2] = 0x40;
        n[2 + 3] = 0x04;
        n[2 + 4] = 1;
        assert!(nape_linked(&n));

        // AJAZZ AJ200
        let mut a = vec![0u8; 22];
        a[..4].copy_from_slice(&[0x0a, 0x13, 18, 0]);
        a[17] = 1;
        a[18] = 88;
        a[20] = 0;
        let r = unwrap_reading(parse_aj200(&a));
        assert_eq!((r.capacity, r.charging), (88, Some(true)));
        a[20] = 1; // on the receiver: not charging
        assert_eq!(unwrap_reading(parse_aj200(&a)).charging, Some(false));

        // HUAWEI CD28-S
        let mut h = vec![0u8; 12];
        h[..4].copy_from_slice(&[0x05, 0x00, 0x00, 0x1a]);
        h[8] = 150;
        h[9] = 1;
        let r = unwrap_reading(parse_huawei(&h));
        assert_eq!((r.capacity, r.charging), (100, Some(true)));
        h[8] = 0;
        assert!(matches!(parse_huawei(&h), Some(Out::Offline)));
        h[7] = 0xff;
        assert!(parse_huawei(&h).is_none());

        // MSI VERSA 300 Elite Wireless
        let mut v = vec![0u8; 15];
        v[0] = 0x0f;
        v[1] = 0x20;
        v[14] = 0x80 | 63;
        let r = unwrap_reading(parse_msi_versa(&v));
        assert_eq!((r.capacity, r.charging), (63, Some(true)));
        v[14] = 0;
        assert!(matches!(parse_msi_versa(&v), Some(Out::Offline)));

        // Waizowl OGM 8K: 64-byte frame summing to 0xA1
        let mut w = vec![0u8; 64];
        w[0] = 0x01;
        w[3] = 0x01;
        w[6] = 77;
        let sum: u32 = w.iter().map(|&b| b as u32).sum();
        w[63] = (0xa1u32.wrapping_sub(sum) & 0xff) as u8;
        let r = unwrap_reading(parse_waizowl(&w));
        assert_eq!(r.capacity, 77);
        w[63] = w[63].wrapping_add(1);
        assert!(parse_waizowl(&w).is_none());
    }

    #[test]
    fn keyboards_nuphy_alienware_redsquare() {
        // NuPhy request for the fallback offset 0x20 and an echoed power reply
        assert_eq!(nuphy_func_request(0x20), vec![0x00, 0x55, 0x05, 0x00, 0x21, 0x01, 0x20, 0x00, 0x00]);
        let off = 0x20u16;
        let mut f = vec![0u8; 10];
        f[..8].copy_from_slice(&[0xaa, 0x05, 0x00, 0x00, 0x01, 0x20, 0x00, 0x00]);
        f[8] = 0x80 | 60;
        f[9] = 1;
        let sum: u32 = f[4..].iter().map(|&b| b as u32).sum();
        f[3] = (sum & 0xff) as u8;
        let r = unwrap_reading(parse_nuphy_battery(&f, off, 0x8f01));
        assert_eq!((r.capacity, r.charging), (60, Some(true)));
        // refused for the U1 dongle 0x2620 (AA 05 FF)
        assert!(matches!(parse_nuphy_battery(&[0xaa, 0x05, 0xff], off, 0x2620), Some(Out::Fail(_))));
        // bad checksum is ignored
        f[9] = 2;
        assert!(parse_nuphy_battery(&f, off, 0x8f01).is_none());

        // Alienware Pro Wireless Keyboard: 0E A1 <level> <state> (optionally behind a 00 report id)
        let a = [0x00, 0x0e, 0xa1, 92, 0x04];
        let r = unwrap_reading(parse_alienware(&a));
        assert_eq!((r.capacity, r.charging), (92, Some(true)));
        let r = unwrap_reading(parse_alienware(&a[1..]));
        assert_eq!((r.capacity, r.charging), (92, Some(true)));
        assert!(parse_alienware(&[0x00, 0x0e, 0xa1, 0x00, 0x04]).is_none());

        // Red Square Alumix TKL: 07 05 A1 .. .. .. 8B .. .. <level>
        let mut rs = vec![0u8; 10];
        rs[..3].copy_from_slice(&[0x07, 0x05, 0xa1]);
        rs[6] = 0x8b;
        rs[9] = 55;
        let r = unwrap_reading(parse_red_square(&rs));
        assert_eq!(r.capacity, 55);
        rs[9] = 0;
        assert!(parse_red_square(&rs).is_none());
    }
}
