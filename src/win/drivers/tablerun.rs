//! Shared step runner for the `table.js` ports in `extra18`–`extra20`.
//!
//! Mirrors `tabled.js`: a step's request is sent as an output report (or as a feature report / via
//! `feature-input` / `noReply` / with report-id probing), the parser accepts input frames until one
//! returns a result, and the fields of each step's result are merged into the accumulated reading.
//! At the end the reading must have a capacity.

#![allow(dead_code)]

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

pub const OFFLINE_MSG: &str = "Устройство выключено или спит";
pub const NO_ANSWER_MSG: &str = "Устройство не отвечает";
pub const NO_LEVEL_YET: &str = "Устройство не сообщило уровень заряда";

/// Result of one step: any subset of the reading fields, or offline / a hard error.
pub enum Out {
    Reading { capacity: Option<u8>, charging: Option<bool>, voltage_mv: Option<u16> },
    Offline,
    Fail(String),
}

#[allow(dead_code)]
impl Out {
    pub fn cap(capacity: u8, charging: Option<bool>) -> Out {
        Out::Reading { capacity: Some(capacity), charging, voltage_mv: None }
    }
    pub fn charge(charging: bool) -> Out {
        Out::Reading { capacity: None, charging: Some(charging), voltage_mv: None }
    }
    pub fn fields(capacity: Option<u8>, charging: Option<bool>, voltage_mv: Option<u16>) -> Out {
        Out::Reading { capacity, charging, voltage_mv }
    }
    pub fn cont() -> Out {
        Out::Reading { capacity: None, charging: None, voltage_mv: None }
    }
}

#[derive(Clone, Debug)]
pub enum Via {
    /// Output report, answer read from input reports within `timeout_ms`.
    Output { timeout_ms: u64 },
    /// Feature report exchange: optional request written as a feature report, then feature report
    /// `report_id` (`length` bytes) read up to `tries` times, `wait_ms` apart.
    Feature { report_id: u8, length: usize, wait_ms: u64, tries: usize },
    /// Request written as a feature report, answer read from input reports.
    FeatureInput { timeout_ms: u64 },
    /// Write the request, sleep `wait_ms`, nothing read.
    NoReply { wait_ms: u64 },
    /// Output report with the first byte replaced by each report id while writes are refused.
    ReportIds { ids: Vec<u8>, timeout_ms: u64 },
}

impl Via {
    pub fn out() -> Via {
        Via::Output { timeout_ms: 1500 }
    }
    pub fn out_ms(timeout_ms: u64) -> Via {
        Via::Output { timeout_ms }
    }
    pub fn feat(report_id: u8, length: usize, wait_ms: u64, tries: usize) -> Via {
        Via::Feature { report_id, length, wait_ms, tries }
    }
    pub fn feat_in() -> Via {
        Via::FeatureInput { timeout_ms: 1500 }
    }
    pub fn feat_in_ms(timeout_ms: u64) -> Via {
        Via::FeatureInput { timeout_ms }
    }
    pub fn noreply(wait_ms: u64) -> Via {
        Via::NoReply { wait_ms }
    }
}

pub type ParseFn = Box<dyn Fn(&[u8]) -> Option<Out>>;

pub struct Step {
    pub via: Via,
    /// Empty = no request sent (for feature reads that only poll a report).
    pub request: Vec<u8>,
    pub parse: ParseFn,
}

pub fn step<F: Fn(&[u8]) -> Option<Out> + 'static>(via: Via, request: Vec<u8>, parse: F) -> Step {
    Step { via, request, parse: Box::new(parse) }
}

pub fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len.max(head.len())];
    v[..head.len()].copy_from_slice(head);
    v
}

/// Li-ion discharge curve shared by the Razer / ASUS Avnera headsets: [millivolts, percent], descending.
pub static LI_ION: [(u16, u8); 8] = [(4150, 100), (4000, 85), (3900, 70), (3800, 55), (3700, 35), (3600, 20), (3500, 8), (3320, 0)];

/// Interpolate the level from a cell voltage between `[millivolts, percent]` points (the table's
/// `fromVoltage`): the first point at or above the voltage, linear in between, 0 below the last.
pub fn from_voltage(mv: u16, points: &[(u16, u8)]) -> u8 {
    if mv >= points[0].0 {
        return points[0].1;
    }
    for i in 1..points.len() {
        let (v, p) = points[i];
        if mv >= v {
            let (hi_v, hi_p) = points[i - 1];
            let val = p as f32 + ((mv - v) as f32) * ((hi_p as f32) - (p as f32)) / ((hi_v - v) as f32);
            return val.round().clamp(0.0, 100.0) as u8;
        }
    }
    0
}

pub enum RunError {
    /// Nothing accepted before the timeout.
    NoAnswer,
    /// The device reported it is off.
    Offline,
    /// Windows refused the request / feature read failed.
    Refused(String),
    /// Parser-level error (or a finished chain without a capacity).
    Fail(String),
}

impl RunError {
    pub fn message(&self) -> String {
        match self {
            RunError::NoAnswer => NO_ANSWER_MSG.into(),
            RunError::Offline => OFFLINE_MSG.into(),
            RunError::Refused(e) | RunError::Fail(e) => e.clone(),
        }
    }
}

// ---- channel selection ----

#[derive(Clone, Copy)]
pub struct Rule {
    pub page: Option<u16>,
    /// `None` = any usage; `Some(None)` = the collection with no usage (0); `Some(Some(u))` = exact.
    pub usage: Option<Option<u16>>,
    pub iface: Option<u8>,
    /// Extra predicate on the lower-cased device path.
    pub path: Option<fn(&str) -> bool>,
}

pub const fn page_usage(page: u16, usage: u16) -> Rule {
    Rule { page: Some(page), usage: Some(Some(usage)), iface: None, path: None }
}

pub const fn page_any(page: u16) -> Rule {
    Rule { page: Some(page), usage: None, iface: None, path: None }
}

pub const fn page_no_usage(page: u16) -> Rule {
    Rule { page: Some(page), usage: Some(None), iface: None, path: None }
}

pub const fn iface_only(iface: u8) -> Rule {
    Rule { page: None, usage: None, iface: Some(iface), path: None }
}

pub const fn page_iface(page: u16, usage: Option<u16>, iface: u8) -> Rule {
    Rule {
        page: Some(page),
        usage: match usage {
            Some(u) => Some(Some(u)),
            None => None,
        },
        iface: Some(iface),
        path: None,
    }
}

pub fn path_contains(p: &str, needle: &str) -> bool {
    p.to_lowercase().contains(needle)
}

fn has_iface(path: &str, iface: u8) -> bool {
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
        if !has_iface(&c.path, n) {
            return false;
        }
    }
    if let Some(f) = r.path {
        let p = c.path.to_lowercase();
        if !f(&p) {
            return false;
        }
    }
    true
}

/// Channels matching the rules in order (deduplicated); with no rules, every vendor collection.
pub fn channels<'a>(dev: &'a HidDevice, rules: &[Rule]) -> Vec<&'a HidChannel> {
    let mut out: Vec<&HidChannel> = Vec::new();
    if rules.is_empty() {
        for c in dev.channels.iter().filter(|c| c.usage_page >= 0xff00) {
            out.push(c);
        }
        return out;
    }
    for rule in rules {
        for c in dev.channels.iter() {
            if rule_fits(rule, c) && !out.iter().any(|x| x.path == c.path) {
                out.push(c);
            }
        }
    }
    out
}

// ---- execution ----

fn set_feature_flex(handle: &HidHandle, ch: &HidChannel, request: &[u8]) -> Result<(), String> {
    match handle.set_feature(request) {
        Ok(()) => Ok(()),
        Err(e) => {
            let n = ch.feature_len as usize;
            if n > 0 && n != request.len() {
                let mut v = request.to_vec();
                v.resize(n, 0);
                handle.set_feature(&v).map_err(|_| e)
            } else {
                Err(e)
            }
        }
    }
}

fn exchange_out(handle: &HidHandle, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Out, RunError> {
    handle.drain();
    handle.write(request, 400).map_err(RunError::Refused)?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(o) = parse(&f) {
                return Ok(o);
            }
        }
    }
    Err(RunError::NoAnswer)
}

#[allow(clippy::too_many_arguments)]
fn feature_read(
    handle: &HidHandle,
    ch: &HidChannel,
    request: &[u8],
    report_id: u8,
    length: usize,
    wait_ms: u64,
    tries: usize,
    parse: &dyn Fn(&[u8]) -> Option<Out>,
) -> Result<Out, RunError> {
    handle.drain();
    if !request.is_empty() {
        set_feature_flex(handle, ch, request).map_err(RunError::Refused)?;
    }
    let mut read_len = length.max(65);
    for _ in 0..tries {
        if wait_ms > 0 {
            std::thread::sleep(Duration::from_millis(wait_ms));
        }
        let frame = match handle.get_feature(report_id, read_len) {
            Ok(f) => f,
            Err(e) => {
                if read_len == length {
                    return Err(RunError::Refused(e));
                }
                read_len = length;
                if !request.is_empty() {
                    let _ = set_feature_flex(handle, ch, request);
                    if wait_ms > 0 {
                        std::thread::sleep(Duration::from_millis(wait_ms));
                    }
                }
                handle.get_feature(report_id, read_len).map_err(RunError::Refused)?
            }
        };
        if let Some(o) = parse(&frame) {
            return Ok(o);
        }
    }
    Err(RunError::NoAnswer)
}

fn feature_then_input(handle: &HidHandle, ch: &HidChannel, request: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Out, RunError> {
    handle.drain();
    set_feature_flex(handle, ch, request).map_err(RunError::Refused)?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if let Some(f) = handle.read_timeout(100) {
            if let Some(o) = parse(&f) {
                return Ok(o);
            }
        }
    }
    Err(RunError::NoAnswer)
}

fn exchange_trying_ids(handle: &HidHandle, request: &[u8], ids: &[u8], timeout_ms: u64, parse: &dyn Fn(&[u8]) -> Option<Out>) -> Result<Out, RunError> {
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
                            return Ok(o);
                        }
                    }
                }
                return Err(RunError::NoAnswer);
            }
        }
    }
    Err(RunError::Refused(if last_err.is_empty() { "Не удалось отправить запрос".into() } else { last_err }))
}

/// Execute one step.
pub fn exec_step(handle: &HidHandle, ch: &HidChannel, s: &Step) -> Result<Out, RunError> {
    match &s.via {
        Via::Output { timeout_ms } => exchange_out(handle, &s.request, *timeout_ms, s.parse.as_ref()),
        Via::Feature { report_id, length, wait_ms, tries } => {
            feature_read(handle, ch, &s.request, *report_id, *length, *wait_ms, *tries, s.parse.as_ref())
        }
        Via::FeatureInput { timeout_ms } => feature_then_input(handle, ch, &s.request, *timeout_ms, s.parse.as_ref()),
        Via::NoReply { wait_ms } => {
            handle.drain();
            handle.write(&s.request, 400).map_err(RunError::Refused)?;
            std::thread::sleep(Duration::from_millis(*wait_ms));
            Ok(Out::cont())
        }
        Via::ReportIds { ids, timeout_ms } => exchange_trying_ids(handle, &s.request, ids, *timeout_ms, s.parse.as_ref()),
    }
}

/// Run all steps in order, merging their fields into one reading.
pub fn run_steps(handle: &HidHandle, ch: &HidChannel, steps: &[Step]) -> Result<Reading, RunError> {
    let mut cap: Option<u8> = None;
    let mut charging: Option<bool> = None;
    let mut voltage: Option<u16> = None;
    for s in steps {
        match exec_step(handle, ch, s)? {
            Out::Offline => return Err(RunError::Offline),
            Out::Fail(m) => return Err(RunError::Fail(m)),
            Out::Reading { capacity, charging: c2, voltage_mv } => {
                if let Some(v) = capacity {
                    cap = Some(v);
                }
                if let Some(v) = c2 {
                    charging = Some(v);
                }
                if let Some(v) = voltage_mv {
                    voltage = Some(v);
                }
            }
        }
    }
    match cap {
        Some(c) => Ok(Reading { capacity: c, charging, voltage_mv: voltage }),
        None => Err(RunError::Fail(NO_LEVEL_YET.into())),
    }
}

/// Try the primary steps, then the fallback steps when the primary chain failed with the configured
/// causes (a timeout always; a refused write only with `on_refusal`).
pub fn run_with_fallback(
    handle: &HidHandle,
    ch: &HidChannel,
    primary: &[Step],
    fallback: &[Step],
    on_refusal: bool,
) -> Result<Reading, RunError> {
    match run_steps(handle, ch, primary) {
        Ok(r) => Ok(r),
        Err(RunError::NoAnswer) => run_steps(handle, ch, fallback),
        Err(RunError::Refused(_)) if on_refusal => run_steps(handle, ch, fallback),
        Err(e) => Err(e),
    }
}

/// The entry-level channel loop: first reading wins; offline (or a "no battery level" answer) stops
/// further channels, other errors move on to the next one.
pub fn read_channels(
    dev: &HidDevice,
    rules: &[Rule],
    read: &dyn Fn(&HidDevice, &HidChannel, &HidHandle) -> Result<Reading, RunError>,
) -> Result<Reading, String> {
    let chans = channels(dev, rules);
    if chans.is_empty() {
        return Err("Нет подходящей HID-коллекции".into());
    }
    let mut last = NO_ANSWER_MSG.to_string();
    for ch in chans {
        let Ok(handle) = HidHandle::open(ch) else { continue };
        match read(dev, ch, &handle) {
            Ok(r) => return Ok(r),
            Err(e) => {
                let stop = matches!(e, RunError::Offline) || e.message().contains("не сообщает уровень заряда");
                last = e.message();
                if stop {
                    break;
                }
            }
        }
    }
    Err(last)
}
