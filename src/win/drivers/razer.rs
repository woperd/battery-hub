//! Razer wireless mice and keyboards (vendor 0x1532).
//!
//! Every Razer device speaks the same 90-byte feature report (documented by OpenRazer):
//!   0 status, 1 transaction id, 2-3 remaining packets, 4 protocol, 5 data size,
//!   6 command class, 7 command id, 8-87 arguments, 88 xor of bytes 2-87, 89 reserved
//! Battery level: class 0x07, command 0x80 (raw 0..255 → percent); charging: command 0x84.
//! Ported from the original Battery Hub's razer.js / razer-devices.js (OpenRazer data).

use crate::model::Reading;
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::Duration;

const RAZER: u16 = 0x1532;
const REPORT_SIZE: usize = 90;
const REPORT_ID: u8 = 0x00;
const CLASS_MISC: u8 = 0x07;
const CMD_BATTERY: u8 = 0x80;
const CMD_CHARGING: u8 = 0x84;
const STATUS_NEW: u8 = 0x00;
const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
const STATUS_FAILURE: u8 = 0x03;
const STATUS_TIMEOUT: u8 = 0x04;
const STATUS_NOT_SUPPORTED: u8 = 0x05;

const ANSWER_WAIT_MS: u64 = 40;
const MAX_SENDS: usize = 5;
const READS_PER_SEND: usize = 10;
const NEW_READS_BEFORE_RESEND: usize = 3;

/// [product id, transaction id, name] — from OpenRazer, as in the original application.
pub const DEVICES: &[(u16, u8, &str)] = &[
    (0x001f, 0xff, "naga epic"),
    (0x0024, 0xff, "mamba 2012 wired"),
    (0x0025, 0xff, "mamba 2012 wireless"),
    (0x0032, 0xff, "ouroboros"),
    (0x003e, 0xff, "naga epic chroma"),
    (0x003f, 0xff, "naga epic chroma dock"),
    (0x0044, 0xff, "mamba wired"),
    (0x0045, 0xff, "mamba wireless"),
    (0x0059, 0x3f, "lancehead wired"),
    (0x005a, 0x3f, "lancehead wireless"),
    (0x0062, 0x1f, "atheris receiver"),
    (0x006f, 0x3f, "lancehead wireless receiver"),
    (0x0070, 0x3f, "lancehead wireless wired"),
    (0x0072, 0x3f, "mamba wireless receiver"),
    (0x0073, 0x3f, "mamba wireless wired"),
    (0x0077, 0x1f, "pro click receiver"),
    (0x007a, 0xff, "viper ultimate wired"),
    (0x007b, 0xff, "viper ultimate wireless"),
    (0x007c, 0x3f, "deathadder v2 pro wired"),
    (0x007d, 0x3f, "deathadder v2 pro wireless"),
    (0x0080, 0x1f, "pro click wired"),
    (0x0083, 0xff, "basilisk x hyperspeed"),
    (0x0086, 0x1f, "basilisk ultimate wired"),
    (0x0088, 0x1f, "basilisk ultimate receiver"),
    (0x008f, 0x1f, "naga pro wired"),
    (0x0090, 0x1f, "naga pro wireless"),
    (0x0094, 0x1f, "orochi v2 receiver"),
    (0x0095, 0x1f, "orochi v2 bluetooth"),
    (0x009a, 0x1f, "pro click mini receiver"),
    (0x009c, 0x1f, "deathadder v2 x hyperspeed"),
    (0x009e, 0x1f, "viper mini se wired"),
    (0x009f, 0x1f, "viper mini se wireless"),
    (0x00a4, 0x1f, "mouse dock pro"),
    (0x00a5, 0x1f, "viper v2 pro wired"),
    (0x00a6, 0x1f, "viper v2 pro wireless"),
    (0x00a7, 0x1f, "naga v2 pro wired"),
    (0x00a8, 0x1f, "naga v2 pro wireless"),
    (0x00aa, 0x1f, "basilisk v3 pro wired"),
    (0x00ab, 0x1f, "basilisk v3 pro wireless"),
    (0x00af, 0x1f, "cobra pro wired"),
    (0x00b0, 0x1f, "cobra pro wireless"),
    (0x00b3, 0x1f, "hyperpolling wireless dongle"),
    (0x00b4, 0x1f, "naga v2 hyperspeed receiver"),
    (0x00b6, 0x1f, "deathadder v3 pro wired"),
    (0x00b7, 0x1f, "deathadder v3 pro wireless"),
    (0x00b8, 0x1f, "viper v3 hyperspeed"),
    (0x00b9, 0x1f, "basilisk v3 x hyperspeed"),
    (0x00be, 0x1f, "deathadder v4 pro wired"),
    (0x00bf, 0x1f, "deathadder v4 pro wireless"),
    (0x00c0, 0x1f, "viper v3 pro wired"),
    (0x00c1, 0x1f, "viper v3 pro wireless"),
    (0x00c2, 0x1f, "deathadder v3 pro wired alt"),
    (0x00c3, 0x1f, "deathadder v3 pro wireless alt"),
    (0x00c4, 0x1f, "deathadder v3 hyperspeed wired"),
    (0x00c5, 0x1f, "deathadder v3 hyperspeed wireless"),
    (0x00c7, 0x1f, "pro click v2 vertical edition wired"),
    (0x00c8, 0x1f, "pro click v2 vertical edition wireless"),
    (0x00cc, 0x1f, "basilisk v3 pro 35k wired"),
    (0x00cd, 0x1f, "basilisk v3 pro 35k wireless"),
    (0x00d0, 0x1f, "pro click v2 wired"),
    (0x00d1, 0x1f, "pro click v2 wireless"),
    (0x00d3, 0x1f, "basilisk mobile wired"),
    (0x00d4, 0x1f, "basilisk mobile receiver"),
    (0x00d6, 0x1f, "basilisk v3 pro 35k phantom green edition wired"),
    (0x00d7, 0x1f, "basilisk v3 pro 35k phantom green edition wireless"),
    (0x00da, 0x1f, "cobra hyperspeed wired"),
    (0x00db, 0x1f, "cobra hyperspeed wireless"),
    (0x00de, 0x1f, "viper v3 pro se wired"),
    (0x00df, 0x1f, "viper v3 pro se wireless"),
    (0x00e0, 0x1f, "orochi v2 (2026) receiver"),
    (0x00e2, 0x1f, "basilisk v4 pro wired"),
    (0x00e3, 0x1f, "basilisk v4 pro receiver"),
    (0x00e7, 0x1f, "naga v3 pro wired"),
    (0x00e8, 0x1f, "naga v3 pro hyperspeed"),
    (0x00ea, 0x1f, "basilisk v4 hyperspeed receiver"),
    (0x00eb, 0x1f, "basilisk v4 hyperspeed wired"),
    (0x00e5, 0x1f, "viper v4 pro wired"),
    (0x00e6, 0x1f, "viper v4 pro wireless"),
    (0x0258, 0x1f, "blackwidow v3 mini hyperspeed wired"),
    (0x025a, 0x3f, "blackwidow v3 pro wired"),
    (0x025c, 0x9f, "blackwidow v3 pro wireless"),
    (0x0271, 0x9f, "blackwidow v3 mini hyperspeed wireless"),
    (0x0290, 0x9f, "deathstalker v2 pro wireless"),
    (0x0292, 0x1f, "deathstalker v2 pro wired"),
    (0x0296, 0x9f, "deathstalker v2 pro tkl wireless"),
    (0x0298, 0x1f, "deathstalker v2 pro tkl wired"),
    (0x02b9, 0x1f, "blackwidow v4 mini hyperspeed wired"),
    (0x02ba, 0x9f, "blackwidow v4 mini hyperspeed wireless"),
    (0x02cd, 0x1f, "joro"),
    (0x02d2, 0x9f, "blackwidow v4 low profile tenkeyless hyperspeed wireless"),
    (0x02d4, 0x1f, "blackwidow v4 low profile tenkeyless hyperspeed wired"),
    (0x02d5, 0x9f, "blackwidow v4 tenkeyless hyperspeed wireless"),
    (0x02d7, 0x1f, "blackwidow v4 tenkeyless hyperspeed wired"),
];

fn entry(pid: u16) -> Option<(u8, &'static str)> {
    DEVICES.iter().find(|(p, _, _)| *p == pid).map(|(_, tid, name)| (*tid, *name))
}

pub fn matches(dev: &HidDevice) -> bool {
    dev.vendor_id == RAZER && entry(dev.product_id).is_some()
}

pub fn is_keyboard(pid: u16) -> bool {
    match entry(pid) {
        Some((_, name)) => name.contains("blackwidow") || name.contains("deathstalker") || name.contains("joro"),
        None => false,
    }
}

/// "deathadder v2 pro wireless" → "Razer DeathAdder V2 Pro Wireless".
pub fn display_name(pid: u16) -> String {
    let Some((_, name)) = entry(pid) else { return "Razer устройство".into() };
    let titled: Vec<String> = name
        .split(' ')
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    format!("Razer {}", titled.join(" "))
}

pub fn build_request(transaction_id: u8, command_id: u8, command_class: u8, data_size: u8) -> [u8; REPORT_SIZE] {
    let mut report = [0u8; REPORT_SIZE];
    report[1] = transaction_id;
    report[5] = data_size;
    report[6] = command_class;
    report[7] = command_id;
    let mut xor: u8 = 0;
    for &b in &report[2..88] {
        xor ^= b;
    }
    report[88] = xor;
    report
}

/// Arguments of a finished reply to this command (bytes 8..88), or `None` if not ready / not ours.
pub fn parse_reply(report: &[u8], command_id: u8, command_class: u8) -> Option<&[u8]> {
    if report.len() < REPORT_SIZE {
        return None;
    }
    if report[0] != STATUS_OK || report[6] != command_class || report[7] != command_id {
        return None;
    }
    Some(&report[8..88])
}

/// Raw battery level (0..255) → percent.
pub fn level_to_percent(raw: u8) -> u8 {
    ((raw as u32 * 100 + 127) / 255).min(100) as u8
}

struct RazerIo<'a> {
    handle: &'a HidHandle,
    feature_len: usize,
}

impl RazerIo<'_> {
    fn send(&self, report: &[u8; REPORT_SIZE]) -> Result<(), String> {
        let mut buf = vec![0u8; (REPORT_SIZE + 1).max(self.feature_len)];
        buf[0] = REPORT_ID;
        buf[1..1 + REPORT_SIZE].copy_from_slice(report);
        self.handle.set_feature(&buf)
    }

    /// Read the 90-byte report (report id byte stripped) via feature report 0.
    fn read(&self) -> Option<Vec<u8>> {
        let len = (REPORT_SIZE + 1).max(self.feature_len);
        let buf = self.handle.get_feature(REPORT_ID, len).ok()?;
        if buf.len() < REPORT_SIZE + 1 {
            return None;
        }
        Some(buf[1..1 + REPORT_SIZE].to_vec())
    }
}

const STATUS_FAILURE_MSG: &str = "Устройство отклонило запрос (статус 03)";

fn no_device(msg: &str) -> bool {
    msg == "Устройство выключено или спит" || msg == "Устройство не отвечает"
}

/// Send one command and wait for its finished reply (the same retry logic as Razer's own software).
fn ask(io: &RazerIo, transaction_id: u8, command_id: u8, command_class: u8, data_size: u8) -> Result<Vec<u8>, String> {
    let request = build_request(transaction_id, command_id, command_class, data_size);
    let mut foreign = 0u32;
    let mut ours = false;
    let mut refused = false;
    let mut timeouts = 0u32;

    for _send in 0..MAX_SENDS {
        io.send(&request).map_err(|e| format!("не удалось отправить запрос: {e}"))?;
        let mut fresh = 0usize;
        for _ in 0..READS_PER_SEND {
            std::thread::sleep(Duration::from_millis(ANSWER_WAIT_MS));
            let Some(report) = io.read() else { continue };
            let status = report[0];
            if status == STATUS_BUSY {
                continue;
            }
            if status == STATUS_NEW {
                fresh += 1;
                if fresh >= NEW_READS_BEFORE_RESEND {
                    break;
                }
                continue;
            }
            if report.len() < REPORT_SIZE || report[6] != command_class || report[7] != command_id {
                foreign += 1;
                break; // another program's answer (Synapse/Chroma): ask again
            }
            ours = true;
            if let Some(args) = parse_reply(&report, command_id, command_class) {
                return Ok(args.to_vec());
            }
            if status == STATUS_TIMEOUT {
                timeouts += 1;
                if timeouts >= 2 {
                    return Err("Устройство не отвечает".into());
                }
                break;
            }
            if status == STATUS_FAILURE {
                refused = true;
                break;
            }
            if status == STATUS_NOT_SUPPORTED {
                return Err("Устройство не поддерживает запрос заряда (статус 05)".into());
            }
            return Err(format!("Устройство не приняло запрос (статус {status:02x})"));
        }
    }
    if refused {
        return Err(STATUS_FAILURE_MSG.into());
    }
    if foreign > 0 && !ours {
        return Err("Устройство занято другой программой (Razer Synapse или Chroma)".into());
    }
    Err("Устройство не отвечает".into())
}

fn read_channel(ch: &HidChannel, transaction_id: u8) -> Result<Reading, String> {
    let handle = HidHandle::open(ch)?;
    let io = RazerIo { handle: &handle, feature_len: ch.feature_len as usize };
    let level = ask(&io, transaction_id, CMD_BATTERY, CLASS_MISC, 0x02)?;
    if level.len() < 2 || level[1] == 0 {
        return Err("Устройство выключено или спит".into());
    }
    let capacity = level_to_percent(level[1]);
    let charging = ask(&io, transaction_id, CMD_CHARGING, CLASS_MISC, 0x02).ok().and_then(|a| a.get(1).map(|&v| v != 0));
    Ok(Reading { capacity, charging, voltage_mv: None })
}

fn error_weight(msg: &str) -> u8 {
    if no_device(msg) {
        3
    } else if msg.starts_with("Устройство не приняло") || msg.starts_with("Устройство отклонило") || msg.starts_with("Устройство занято") || msg.starts_with("Устройство не поддерживает") {
        2
    } else {
        1
    }
}

/// Try every HID collection (the mouse collection first): which one carries the 90-byte feature
/// report differs by model.
pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some((transaction_id, _)) = entry(dev.product_id) else {
        return Err("Неподдерживаемое устройство Razer".into());
    };
    let mut channels: Vec<&HidChannel> = dev.channels.iter().collect();
    channels.sort_by_key(|c| if c.usage_page == 0x01 && c.usage == 0x02 { 0u8 } else { 1u8 });
    let mut best: Option<String> = None;
    for ch in channels {
        match read_channel(ch, transaction_id) {
            Ok(r) => return Ok(r),
            Err(e) => {
                let better = best.as_ref().map(|b| error_weight(&e) > error_weight(b)).unwrap_or(true);
                if better {
                    best = Some(e);
                }
                if let Some(b) = &best {
                    if no_device(b) {
                        break; // the receiver answered for the device: other collections won't do better
                    }
                }
            }
        }
    }
    Err(best.unwrap_or_else(|| "Устройство Razer не отвечает".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_razer_request_with_checksum() {
        let r = build_request(0x1f, CMD_BATTERY, CLASS_MISC, 0x02);
        assert_eq!(r[1], 0x1f);
        assert_eq!(r[5], 0x02);
        assert_eq!(r[6], 0x07);
        assert_eq!(r[7], 0x80);
        let xor: u8 = r[2..88].iter().fold(0, |a, b| a ^ b);
        assert_eq!(r[88], xor);
    }

    #[test]
    fn parses_reply_and_level() {
        let mut report = [0u8; REPORT_SIZE];
        report[0] = STATUS_OK;
        report[6] = CLASS_MISC;
        report[7] = CMD_BATTERY;
        report[8 + 1] = 128; // half level
        let args = parse_reply(&report, CMD_BATTERY, CLASS_MISC).expect("reply must parse");
        assert_eq!(level_to_percent(args[1]), 50);
        assert_eq!(level_to_percent(255), 100);
        report[0] = STATUS_BUSY;
        assert!(parse_reply(&report, CMD_BATTERY, CLASS_MISC).is_none());
    }

    #[test]
    fn names_razers() {
        assert_eq!(display_name(0x00c1), "Razer Viper V3 Pro Wireless");
        assert_eq!(display_name(0x007d), "Razer Deathadder V2 Pro Wireless");
        assert!(is_keyboard(0x02d5));
        assert!(!is_keyboard(0x00c1));
    }
}
