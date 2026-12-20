//! Next `table.js` block: keyboards, receivers and mice — GSKY keyboards (Dark Project ONIONITE 87),
//! SONiX receiver keyboards (AJAZZ AK820 MAX / AULA F87 Pro, Weikav), Redragon M690 PRO / M602-KS and
//! the 1919:1919 receiver, Genesis Zircon 660 Pro, SMX Bonobo V2 RGB, MelGeek, EVGA X20, ATK A9 PRO MAX
//! (Hechi), DAREU TG receivers, Akko 2.4G receiver, ATK YOGO 75 PRO, KRUX Drox / PMO keyboard, Keychron
//! Link mouse, ATK Duckbill ELITE, MCHOSE A5 V3 family, VGN Dragonfly / VGN (king), Pulsar Fusion2,
//! Zebronics receiver, Darmoshark N5 (cable), MSI VERSA PRO, NZXT Lift Elite, Cooler Master MM712/MM731,
//! VAXEE, CROCIRIS X7, DARKRIM SHADOW, Ninjutso Sora V3 / TEN, G-Wolves VUK / Fenrir / HSK / HTXU / HTM
//! and Delux M800 Pro.

use crate::model::{DeviceKind, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use super::tablerun::{self, padded, step, Out, Rule, RunError, Step, Via};
use std::sync::atomic::{AtomicU32, Ordering};

const MCHOSE_A5_PIDS: [u16; 23] = [
    0x1014, 0x1016, 0x1018, 0x101c, 0x101d, 0x4026, 0x4027, 0x4028, 0x4029, 0x402a, 0x4030, 0x4031, 0x4032, 0x4033,
    0x4034, 0x4035, 0x4037, 0x4038, 0x403a, 0x403b, 0x403d, 0x403e, 0x4041,
];
const VGN_DRAGONFLY_PIDS: [u16; 6] = [0x101b, 0x1a18, 0x102e, 0x1a2a, 0x1037, 0x1a29];
const G_WOLVES_FENRIR_PIDS: [u16; 8] = [0x3617, 0x3608, 0x6817, 0x6808, 0x5617, 0x5608, 0x3817, 0x3808];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Onionite87,
    Ak820Max,
    Weikav,
    Mouse1919,
    RedragonM690,
    RedragonM602,
    GenesisZircon,
    SmxBonobo { wired: bool },
    Melgeek,
    EvgaX20 { device: u8 },
    AtkHechi,
    DareuTg { report_id: u8 },
    AkkoReceiver,
    AtkYogo,
    Pmo,
    KeychronLinkMouse,
    AtkDuckbill,
    MchoseA5,
    VgnDragonfly,
    VgnKing,
    PulsarFusion2,
    Zebronics,
    DarmosharkN5,
    MsiVersaPro,
    NzxtLiftElite,
    CoolerMaster,
    Vaxee,
    CrocirisX7,
    DarkrimShadow,
    Ninjutso { online: bool },
    GWolvesVuk { link: u8 },
    GWolvesFenrir,
    DeluxM800Pro,
}

fn entry_of(dev: &HidDevice) -> Option<Entry> {
    let pid = dev.product_id;
    let p = dev.product.as_str();
    let e = match dev.vendor_id {
        0x342d if pid == 0xe411 && p.to_lowercase().contains("onionite") => Entry::Onionite87,
        0x0c45 if pid == 0xfefc => Entry::Ak820Max,
        0x0c45 if pid == 0xfef9 => Entry::Weikav,
        0x1919 if pid == 0x1919 => Entry::Mouse1919,
        0x258a if pid == 0x002f => {
            if p.to_lowercase().contains("m690") {
                Entry::RedragonM690
            } else {
                Entry::RedragonM602
            }
        }
        0x331a if pid == 0x502e => Entry::GenesisZircon,
        0x248a if pid == 0x8373 => Entry::SmxBonobo { wired: false },
        0x248a if pid == 0xfb01 => Entry::SmxBonobo { wired: true },
        0x0416 if pid == 0xe324 => Entry::Melgeek,
        0x3842 if pid == 0x2402 => Entry::EvgaX20 { device: 0x02 },
        0x3842 if pid == 0x2420 => Entry::EvgaX20 { device: 0x00 },
        0x373b if matches!(pid, 0x1147 | 0x1148 | 0x1196) => Entry::AtkHechi,
        0x260d if matches!(pid, 0x0042 | 0x0037) => Entry::DareuTg { report_id: 0x00 },
        0x260d if pid == 0x1131 => Entry::DareuTg { report_id: 0x0a },
        0x25a7 if pid == 0x2420 => Entry::AkkoReceiver,
        0x373b if pid == 0x11ff => Entry::AtkYogo,
        0x3299 if pid == 0x2736 => Entry::Pmo,
        0x36b0 if pid == 0x3002 => Entry::Pmo,
        0x3434 if pid == 0xd030 => Entry::KeychronLinkMouse,
        0x373b if matches!(pid, 0x1282 | 0x1283) => Entry::AtkDuckbill,
        0x3837 if MCHOSE_A5_PIDS.contains(&pid) => Entry::MchoseA5,
        0x391d if VGN_DRAGONFLY_PIDS.contains(&pid) => Entry::VgnDragonfly,
        0x372e if matches!(pid, 0x10ac | 0x10ad) => Entry::VgnKing,
        0x9981 if matches!(pid, 0x6002 | 0x7002) => Entry::VgnKing,
        0x3710 if matches!(pid, 0x5402 | 0x5403 | 0x5404 | 0x3401 | 0x3409 | 0x3410) => Entry::PulsarFusion2,
        0x3554 if pid == 0xfc0a => Entry::Zebronics,
        0x1915 if pid == 0x073c => Entry::DarmosharkN5,
        0x0db0 if pid == 0x1fc6 => Entry::MsiVersaPro,
        0x1e71 if matches!(pid, 0x2101 | 0x2129) => Entry::NzxtLiftElite,
        0x2516 if matches!(pid, 0x01b7 | 0x0169 | 0x0167) => Entry::CoolerMaster,
        0x3057 if matches!(pid, 0x1001 | 0x1002 | 0x2001 | 0x2002) => Entry::Vaxee,
        0x36f9 if pid == 0xaa20 => Entry::CrocirisX7,
        0x3654 if pid == 0x6901 => Entry::DarkrimShadow,
        0x093a if pid == 0xe010 => Entry::Ninjutso { online: false },
        0x093a if matches!(pid, 0xeb02 | 0xeb03 | 0xeb01) => Entry::Ninjutso { online: true },
        0x33e4 if pid == 0x3917 => Entry::GWolvesVuk { link: 1 },
        0x33e4 if pid == 0x3908 => Entry::GWolvesVuk { link: 0 },
        0x33e4 if G_WOLVES_FENRIR_PIDS.contains(&pid) => Entry::GWolvesFenrir,
        0x248a if matches!(pid, 0x5b2f | 0x5b2e) => Entry::DeluxM800Pro,
        _ => return None,
    };
    Some(e)
}

pub fn matches(dev: &HidDevice) -> bool {
    entry_of(dev).is_some()
}

fn is_keyboard(e: Entry) -> bool {
    matches!(e, Entry::Onionite87 | Entry::Ak820Max | Entry::Weikav | Entry::DareuTg { .. } | Entry::AkkoReceiver | Entry::AtkYogo | Entry::Pmo | Entry::Melgeek)
}

pub fn kind_of(dev: &HidDevice) -> DeviceKind {
    match entry_of(dev) {
        Some(e) if is_keyboard(e) => DeviceKind::Keyboard,
        Some(_) => DeviceKind::Mouse,
        None => DeviceKind::Other,
    }
}

/// Table entry family name and whether this is a cable entry (for `cable.js` pairing).
pub fn family(dev: &HidDevice) -> Option<(&'static str, bool)> {
    let pid = dev.product_id;
    Some(match entry_of(dev)? {
        Entry::Onionite87 => ("Dark Project ONIONITE 87 (2.4G)", false),
        Entry::Ak820Max => ("AJAZZ AK820 MAX, AULA F87 Pro (SONiX 2.4G receiver)", false),
        Entry::Weikav => ("Weikav NUT75, NUT65 V2, MOX65 (SONiX 2.4G receiver)", false),
        Entry::Mouse1919 => ("Mouse on 1919:1919 receiver", false),
        Entry::RedragonM690 => ("Redragon M690 PRO", false),
        Entry::RedragonM602 => ("Redragon M602-KS", false),
        Entry::GenesisZircon => ("Genesis Zircon 660 Pro", false),
        Entry::SmxBonobo { wired } => ("SMX Bonobo V2 RGB", wired),
        Entry::Melgeek => ("MelGeek keyboard (MG-Dongle)", false),
        Entry::EvgaX20 { device } => ("EVGA X20", device == 0x00),
        Entry::AtkHechi => ("ATK A9 PRO MAX (Hechi)", false),
        Entry::DareuTg { report_id } => if report_id == 0x00 {
            ("DAREU 2.4G receiver (TG)", false)
        } else {
            ("DAREU 2.4G mouse receiver (TG)", false)
        },
        Entry::AkkoReceiver => ("Akko 2.4G receiver", false),
        Entry::AtkYogo => ("ATK YOGO 75 PRO (dongle)", false),
        Entry::Pmo => match dev.vendor_id {
            0x3299 => ("KRUX Drox (dongle)", false),
            _ => ("PMO keyboard (2.4G receiver)", false),
        },
        Entry::KeychronLinkMouse => ("Keychron mouse (Keychron Link)", false),
        Entry::AtkDuckbill => ("ATK Duckbill ELITE (Waizowl)", false),
        Entry::MchoseA5 => ("MCHOSE A5 V3, A7 V3, K7 V2, R7 Ultra, V7 Pro, G3 V3", false),
        Entry::VgnDragonfly => ("VGN Dragonfly F1 V2 Extreme, Falcon3 Extreme", false),
        Entry::VgnKing => ("VGN (king)", false),
        Entry::PulsarFusion2 => ("Pulsar Xlite V4, X3, Feinmann (Fusion2)", false),
        Entry::Zebronics => ("Zebronics receiver", false),
        Entry::DarmosharkN5 => ("Darmoshark", true),
        Entry::MsiVersaPro => ("MSI VERSA PRO Wireless", false),
        Entry::NzxtLiftElite => ("NZXT Lift Elite Wireless", false),
        Entry::CoolerMaster => ("Cooler Master MM712, MM731", false),
        Entry::Vaxee => ("VAXEE wireless", false),
        Entry::CrocirisX7 => ("CROCIRIS X7", false),
        Entry::DarkrimShadow => ("DARKRIM SHADOW", false),
        Entry::Ninjutso { .. } => if pid == 0xeb01 { ("Ninjutso TEN", false) } else { ("Ninjutso Sora V3", false) },
        Entry::GWolvesVuk { link } => ("G-Wolves VUK", link == 0),
        Entry::GWolvesFenrir => match pid {
            0x3617 | 0x3608 => ("G-Wolves Fenrir Pro", pid == 0x3608),
            0x6817 | 0x6808 => ("G-Wolves HSK Pro 2.0", pid == 0x6808),
            0x5617 | 0x5608 => ("G-Wolves HTXU", pid == 0x5608),
            _ => ("G-Wolves HTM Plus", pid == 0x3808),
        },
        Entry::DeluxM800Pro => ("Delux M800 Pro", false),
    })
}

pub fn vendor_name(dev: &HidDevice) -> &'static str {
    match dev.vendor_id {
        0x342d => "Dark Project",
        0x0c45 => "SONiX",
        0x1919 => "2.4G",
        0x258a => "Redragon",
        0x331a => "Genesis",
        0x248a => "SMX / Delux",
        0x0416 => "MelGeek",
        0x3842 => "EVGA",
        0x373b => "ATK",
        0x260d => "DAREU",
        0x25a7 => "Akko",
        0x3299 => "KRUX",
        0x36b0 => "PMO",
        0x3434 => "Keychron",
        0x3837 => "MCHOSE",
        0x391d => "VGN",
        0x372e => "VGN",
        0x9981 => "VGN",
        0x3710 => "Pulsar",
        0x3554 => "Zebronics",
        0x1915 => "Darmoshark",
        0x0db0 => "MSI",
        0x1e71 => "NZXT",
        0x2516 => "Cooler Master",
        0x3057 => "VAXEE",
        0x36f9 => "CROCIRIS",
        0x3654 => "DARKRIM",
        0x093a => "Ninjutso",
        0x33e4 => "G-Wolves",
        _ => "2.4G",
    }
}

fn rules(e: Entry) -> Vec<Rule> {
    match e {
        Entry::Onionite87 | Entry::AtkYogo | Entry::Pmo => vec![tablerun::page_usage(0xff60, 0x61)],
        Entry::Ak820Max => vec![tablerun::page_usage(0xff80, 0x01)],
        Entry::Weikav => vec![tablerun::page_usage(0xff80, 0x01), tablerun::page_any(0xff60)],
        Entry::Mouse1919 => vec![tablerun::page_usage(0xff00, 0x01)],
        Entry::RedragonM690 | Entry::RedragonM602 => vec![Rule { page: Some(0xff00), usage: Some(Some(0x01)), iface: Some(1), path: None }],
        Entry::GenesisZircon | Entry::SmxBonobo { .. } => vec![tablerun::page_no_usage(0x0001)],
        Entry::Melgeek => vec![tablerun::page_any(0xff01), tablerun::page_any(0xff00)],
        Entry::EvgaX20 { .. } => vec![tablerun::page_no_usage(0xffff), tablerun::page_any(0xffff)],
        Entry::AtkHechi | Entry::VgnDragonfly => vec![tablerun::page_usage(0xffa0, 0x02)],
        Entry::DareuTg { .. } => vec![tablerun::page_usage(0x000c, 0x01)],
        Entry::AkkoReceiver => vec![tablerun::page_usage(0x0001, 0x0006)],
        Entry::KeychronLinkMouse => vec![tablerun::page_usage(0x008c, 0x0001)],
        Entry::AtkDuckbill | Entry::Zebronics => vec![tablerun::page_usage(0xff02, 0x02)],
        Entry::MchoseA5 => vec![tablerun::page_any(0xff01), tablerun::page_any(0xff0b)],
        Entry::VgnKing => vec![tablerun::page_usage(0xff10, 0x10)],
        Entry::PulsarFusion2 => vec![tablerun::iface_only(3)],
        Entry::DarmosharkN5 | Entry::CrocirisX7 => vec![tablerun::page_usage(0xff0a, 0x01)],
        Entry::MsiVersaPro => vec![tablerun::page_usage(0x00ff, 0x01)],
        Entry::NzxtLiftElite => vec![tablerun::page_usage(0xffca, 0x01)],
        Entry::CoolerMaster => vec![Rule { page: Some(0xff0a), usage: None, iface: Some(3), path: None }],
        Entry::Vaxee => vec![tablerun::page_any(0xff05)],
        Entry::DarkrimShadow => vec![Rule { page: Some(0xff02), usage: Some(Some(0x02)), iface: Some(3), path: None }],
        Entry::Ninjutso { .. } => vec![tablerun::page_any(0xff01), tablerun::page_any(0xff00), tablerun::page_any(0xff02)],
        Entry::GWolvesVuk { .. } | Entry::GWolvesFenrir => vec![tablerun::page_any(0xffff)],
        Entry::DeluxM800Pro => vec![tablerun::page_usage(0xff00, 0x01)],
    }
}

// ---- parsers ----

/// GSKY keyboards: `05 A1 01 0A .. 8B .. .. <level>` (at offset 0 or 1 behind a report id).
fn parse_gsky(f: &[u8]) -> Option<Out> {
    let o: isize = if f.first() == Some(&0x05) {
        0
    } else if f.len() >= 2 && f[1] == 0x05 {
        1
    } else {
        -1
    };
    if o < 0 {
        return None;
    }
    let o = o as usize;
    if f.len() < o + 9 || f[o + 1] != 0xa1 || f[o + 2] != 0x01 || f[o + 3] != 0x0a || f[o + 5] != 0x8b {
        return None;
    }
    let level = f[o + 8];
    if (1..=100).contains(&level) {
        Some(Out::cap(level, None))
    } else {
        None
    }
}

fn sonix_info_steps() -> Vec<Step> {
    vec![
        step(Via::out(), vec![0x00, 0xaa, 0x10, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00], |f| {
            if f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 && (1..=100).contains(&f[25]) {
                Some(Out::cap(f[25], Some(f[26] == 1)))
            } else {
                None
            }
        }),
        // the second packet; nothing in it is needed
        step(Via::out(), vec![0x00, 0xaa, 0x10, 0x18, 24, 0x00, 0x00, 0x01, 0x00], |f| {
            if f.len() > 3 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 24 {
                Some(Out::cont())
            } else {
                None
            }
        }),
    ]
}

fn parse_redragon_present(f: &[u8]) -> Option<Out> {
    if f.len() < 3 || f[0] != 0x05 || f[1] != 0x80 {
        return None;
    }
    Some(if f[2] == 1 { Out::cont() } else { Out::Offline })
}

fn parse_redragon_power(f: &[u8]) -> Option<Out> {
    if f.len() < 4 || f[0] != 0x05 || f[1] != 0x90 || (f[2] != 0x10 && f[2] != 0x11) || !(1..=100).contains(&f[3]) {
        return None;
    }
    Some(Out::cap(f[3], Some(f[2] == 0x10 && f[3] < 100)))
}

fn redragon_present_step() -> Step {
    step(Via::feat(0x05, 8, 30, 3), padded(&[0x05, 0x80], 8), parse_redragon_present)
}

fn redragon_power_step() -> Step {
    step(Via::feat(0x05, 8, 30, 3), padded(&[0x05, 0x90], 8), parse_redragon_power)
}

fn parse_genesis_zircon(f: &[u8]) -> Option<Out> {
    if f.len() < 7 || f[3] != 0x48 {
        return None;
    }
    if f[4] == 0 && f[5] == 0 && f[6] == 0 {
        return Some(Out::Offline);
    }
    let mv = (((f[5] as u32) << 8) | f[4] as u32) * 990 / 240;
    const STEPS: [(u32, u8); 9] = [(4200, 100), (4100, 90), (4000, 80), (3900, 70), (3800, 60), (3700, 50), (3500, 40), (3400, 30), (3200, 20)];
    let capacity = STEPS.iter().find(|(v, _)| mv >= *v).map(|(_, p)| *p).unwrap_or(10);
    Some(Out::cap(capacity, Some(f[6] != 0)))
}

fn parse_smx_bonobo(f: &[u8], wired: bool) -> Option<Out> {
    if f.len() < 6 || f[2] != 0xfa || f[3] != 0x48 {
        return None;
    }
    let raw = ((f[5] as u32) << 8) | f[4] as u32;
    if raw == 0 {
        return None;
    }
    let pct = ((100.0 * (raw as f32 - 750.0)) / 235.0).round().clamp(0.0, 100.0) as u8;
    Some(Out::cap(pct, if wired { Some(true) } else { None }))
}

fn parse_melgeek(f: &[u8]) -> Option<Out> {
    let matches_at = |i: usize| -> bool {
        f.len() > i + 1 && ((f[i] == 0x10 && f[i + 1] == 0x60) || (f[i] == 0xf0 && f[i + 1] == 0xb0))
    };
    let o: usize = if matches_at(1) {
        1
    } else if matches_at(0) {
        0
    } else {
        return None;
    };
    if f.len() < o + 11 {
        return None;
    }
    let level = f[o + 10];
    if !(1..=100).contains(&level) {
        return None;
    }
    let long = f[o + 2] > 19 && f.len() >= o + 17;
    let current: u16 = if long { f[o + 15] as u16 | ((f[o + 16] as u16) << 8) } else { 0 };
    let charging = f[o + 9] == 8 || (current > 0 && current < 0x8000);
    Some(Out::cap(level, Some(charging)))
}

fn parse_evga_x20(f: &[u8]) -> Option<Out> {
    if f.len() < 9 {
        return None;
    }
    if f[1] == 0xa4 {
        return Some(Out::Offline);
    }
    if f[1] != 0xa1 || !(1..=100).contains(&f[8]) {
        return None;
    }
    Some(Out::cap(f[8], Some(f[7] == 1)))
}

fn parse_atk_hechi_online(f: &[u8]) -> Option<Out> {
    if f.len() < 5 || f[0] != 0x0b || f[1] != 0x14 {
        return None;
    }
    Some(if f[4] == 0 { Out::Offline } else { Out::cont() })
}

fn parse_atk_hechi_level(f: &[u8]) -> Option<Out> {
    if f.len() < 19 || f[0] != 0x0b || f[1] != 0x13 || f[18] < 1 {
        return None;
    }
    Some(Out::cap(f[18].min(100), Some(f[17] == 1)))
}

fn parse_dareu_tg(f: &[u8]) -> Option<Out> {
    let strip = f.len() == 65 || (!f.is_empty() && (f[0] == 0x0a || (f[0] & 0x0f) == 0));
    let g = if strip { &f[1..] } else { f };
    if g.len() < 9 || (g[0] & 0x0f) != 2 || g[2] != 0x07 || g[3] != 0x80 {
        return None;
    }
    if g[7] > 100 || g[8] > 100 {
        return None;
    }
    let charging = g[6] == 1 || g[6] == 2;
    if g[7] == 0 {
        return if charging { Some(Out::charge(true)) } else { Some(Out::Offline) };
    }
    Some(Out::cap(g[7], Some(charging)))
}

fn akko_data(f: &[u8]) -> &[u8] {
    if !f.is_empty() && f[0] == 0 {
        &f[1..]
    } else {
        f
    }
}

fn parse_akko_mode(f: &[u8]) -> Option<Out> {
    let g = akko_data(f);
    if g.len() >= 2 && g[0] == 0xaa && g[1] == 0x55 {
        Some(Out::cont())
    } else {
        None
    }
}

fn parse_akko_battery(f: &[u8]) -> Option<Out> {
    let g = akko_data(f);
    if g.len() < 3 || g[0] != 1 {
        return None;
    }
    if g[2] != 0 {
        return Some(Out::Offline);
    }
    if (1..=100).contains(&g[1]) {
        Some(Out::cap(g[1], Some(false)))
    } else {
        None
    }
}

fn atk_evision_reply(f: &[u8], code: u8) -> bool {
    f.len() >= 10 && f[0] == 0xaa && f[5] == code && f[6] == 0
}

fn parse_atk_evision_start(f: &[u8]) -> Option<Out> {
    if !atk_evision_reply(f, 0x01) {
        return None;
    }
    Some(if f[2] == 0xff { Out::Offline } else { Out::cont() })
}

fn parse_atk_evision_power(f: &[u8]) -> Option<Out> {
    if !atk_evision_reply(f, 0x02) {
        return None;
    }
    if f[2] == 0xff {
        return Some(Out::Offline);
    }
    let charging = f[9] == 2;
    if f[8] == 0 && !charging {
        return Some(Out::Offline);
    }
    if f[8] == 0 {
        return Some(Out::charge(true));
    }
    Some(Out::cap(f[8].min(100), Some(charging)))
}

fn pmo_reply(f: &[u8], cmd: u8) -> bool {
    f.len() >= 9 && f[0] == 0xaa && f[1] == cmd && f[7] == 0x55
}

fn pmo_steps() -> Vec<Step> {
    vec![
        step(Via::out(), padded(&[0x00, 0xaa, 0x10, 0, 0, 0], 33), |f| {
            if pmo_reply(f, 0x10) { Some(Out::cont()) } else { None }
        }),
        step(Via::out(), padded(&[0x00, 0xaa, 0x30, 0, 0, 0x18], 33), |f| {
            if !pmo_reply(f, 0x30) || f[8] < 1 {
                return None;
            }
            Some(Out::cap(f[8].min(100), Some(f.len() > 9 && f[9] > 0)))
        }),
        step(Via::noreply(30), padded(&[0x00, 0xaa, 0x11, 0, 0, 0], 33), |_| Some(Out::cont())),
    ]
}

fn parse_keychron_link_mouse(f: &[u8]) -> Option<Out> {
    if f.len() < 13 || f[0] != 0x51 || f[1] != 0x06 || !(1..=100).contains(&f[11]) {
        return None;
    }
    Some(Out::cap(f[11], Some(f[12] & 3 != 0)))
}

fn parse_atk_duckbill(f: &[u8]) -> Option<Out> {
    if f.len() < 7 || f[0] != 0x02 || f[3] != 0x01 {
        return None;
    }
    if f[6] == 2 {
        return Some(Out::Offline);
    }
    if !(1..=100).contains(&f[5]) {
        return None;
    }
    Some(Out::cap(f[5], Some(f[6] == 1)))
}

fn parse_mchose_a5(f: &[u8]) -> Option<Out> {
    if f.len() < 21 || f[0] != 0x4d || f[4] != 0x00 || f[5] != 0x09 || f[8] == 0xff {
        return None;
    }
    if f[20] == 0 || f[20] > 100 {
        return None;
    }
    Some(Out::cap(f[20], Some(f[19] == 1)))
}

fn parse_vgn_dragonfly(f: &[u8]) -> Option<Out> {
    if f.len() < 4 || f[0] != 0xa0 || f[1] != 0x02 || f[2] != 0x25 || !(1..=100).contains(&f[3]) {
        return None;
    }
    Some(Out::cap(f[3], None))
}

fn parse_vgn_king(f: &[u8]) -> Option<Out> {
    if f.len() < 18 || f[0] != 0x20 || f[8] != 0x08 || !(1..=100).contains(&f[17]) {
        return None;
    }
    Some(Out::cap(f[17], None))
}

fn pulsar_request(register: u8) -> Vec<u8> {
    let mut r = vec![0u8; 65];
    r[2] = 0x08;
    r[3] = register;
    r[4] = 0x01;
    let sum: u32 = r[1..63].iter().map(|&b| b as u32).sum();
    r[63] = (sum & 0xff) as u8;
    r[64] = ((sum >> 8) & 0xff) as u8;
    r
}

fn pulsar_parse(f: &[u8], register: u8) -> Option<Option<Out>> {
    if f.len() < 8 || f[2] != 0x08 || f[3] != register {
        return None;
    }
    if f[1] == 0x05 {
        return Some(Some(Out::Offline));
    }
    if f[1] != 0x01 {
        return None;
    }
    let v = f[7];
    let out = if register == 0x81 {
        if v == 0xff {
            Some(Out::Offline)
        } else if (1..=100).contains(&v) {
            Some(Out::cap(v, None))
        } else {
            None
        }
    } else {
        Some(Out::charge(v == 1))
    };
    Some(out)
}

fn parse_zebronics(f: &[u8]) -> Option<Out> {
    if f.len() < 6 || f[0] != 0x06 || !(1..=100).contains(&f[5]) {
        return None;
    }
    Some(Out::cap(f[5], None))
}

/// The Nordic framing (`05 01 00 81 01` + zeros, sum of the first 64 bytes = 0xA1).
fn parse_nordic(f: &[u8]) -> Option<Out> {
    if f.len() < 64 || (f[0] & 0x3f) != 0x01 || f[3] != 0x01 {
        return None;
    }
    let sum: u32 = f[..64].iter().map(|&b| b as u32).sum();
    if (sum & 0xff) as u8 != 0xa1 {
        return None;
    }
    let level = if f[6] == 0x15 && f[7] == 0x19 { f[11] } else { f[6] };
    if (1..=100).contains(&level) {
        Some(Out::cap(level, None))
    } else {
        None
    }
}

fn parse_msi_versa_pro(f: &[u8]) -> Option<Out> {
    if f.len() < 10 || f[6] != 0x05 || !(1..=100).contains(&f[8]) {
        return None;
    }
    Some(Out::cap(f[8], Some(f[9] == 0x01)))
}

fn parse_nzxt(f: &[u8]) -> Option<Out> {
    if f.len() < 27 || f[0] != 0x4e || f[1] != 0x02 || f[2] != 0x97 {
        return None;
    }
    let level = f[17] as u16 | ((f[18] as u16) << 8);
    if (1..=100).contains(&level) {
        Some(Out::cap(level as u8, Some(f[22] & 1 != 0)))
    } else {
        None
    }
}

fn parse_coolermaster(f: &[u8]) -> Option<Out> {
    if f.len() < 12 || f[0] != 0x47 || f[1] != 0x81 || !(1..=100).contains(&f[10]) {
        return None;
    }
    Some(Out::cap(f[10], Some(f[11] != 0)))
}

fn vaxee_step(command: u8, inner: fn(u8) -> Option<Out>) -> Step {
    step(Via::feat(0x0e, 64, 100, 3), padded(&[0x0e, 0xa5, command, 0x01, 0x01], 64), move |f| {
        if f.len() < 6 || f[0] != 0x0e || f[1] != 0xa5 || f[2] != command {
            return None;
        }
        inner(f[5])
    })
}

fn vaxee_level(v: u8) -> Option<Out> {
    if (1..=20).contains(&v) {
        Some(Out::cap(v * 5, None))
    } else {
        None
    }
}

fn vaxee_charge(v: u8) -> Option<Out> {
    Some(Out::charge(v != 0))
}

fn parse_crociris(f: &[u8]) -> Option<Out> {
    if f.len() < 8 || f[0] != 0x55 || f[1] != 0x12 {
        return None;
    }
    if (f[7] & 0x0f) != 1 || f[5] == 0 {
        return Some(Out::Offline);
    }
    if f[5] > 100 {
        return None;
    }
    Some(Out::cap(f[5], Some(f[4] != 0)))
}

fn parse_darkrim(f: &[u8]) -> Option<Out> {
    if f.len() < 12 || f[0] != 0xfe || f[1] != 0x03 || f[2] != 0x10 || f[4] != 0x02 {
        return None;
    }
    let lvl = f[11] & 0x7f;
    if !(1..=100).contains(&lvl) {
        return None;
    }
    Some(Out::cap(lvl, Some(f[11] & 0x80 != 0)))
}

fn ninjutso_step(command: u8, inner: fn(u8) -> Option<Out>) -> Step {
    step(Via::feat(0x06, 16, 30, 4), padded(&[0x06, command, 0x00, 0x00, 0x01], 16), move |f| {
        if f.len() < 9 || f[0] != 0x06 || f[1] != command {
            return None;
        }
        inner(f[8])
    })
}

fn ninjutso_online(v: u8) -> Option<Out> {
    Some(if v == 1 { Out::cont() } else { Out::Offline })
}

fn ninjutso_level(v: u8) -> Option<Out> {
    if (1..=100).contains(&v) {
        Some(Out::cap(v, None))
    } else {
        None
    }
}

fn ninjutso_charge(v: u8) -> Option<Out> {
    Some(Out::charge(v != 0))
}

fn ninjutso_steps(online: bool) -> Vec<Step> {
    let mut steps = Vec::new();
    if online {
        steps.push(ninjutso_step(0x13, ninjutso_online));
    }
    steps.push(ninjutso_step(0x12, ninjutso_level));
    steps.push(ninjutso_step(0x11, ninjutso_charge));
    steps
}

fn parse_gwolves_vuk(f: &[u8]) -> Option<Out> {
    let i = [0usize, 1, 2]
        .into_iter()
        .find(|&o| f.len() > o + 2 && f[o] == 0xa1 && f[o + 1] == 0x02 && f[o + 2] == 0x8f)?;
    if f.len() < i + 6 {
        return None;
    }
    let level = f[i + 5];
    if (1..=100).contains(&level) {
        Some(Out::cap(level, Some(f[i + 4] == 1)))
    } else {
        None
    }
}

fn parse_gwolves_fenrir(f: &[u8]) -> Option<Out> {
    let i = [0usize, 1]
        .into_iter()
        .find(|&o| f.len() > o + 5 && f[o] == 0xa1 && f[o + 3] == 0x02 && f[o + 5] == 0x83)?;
    if f.len() < i + 8 {
        return None;
    }
    let level = f[i + 7];
    if (1..=100).contains(&level) {
        Some(Out::cap(level, Some(f[i + 6] == 1)))
    } else {
        None
    }
}

fn parse_delux(f: &[u8]) -> Option<Out> {
    if f.len() < 20 || f[0] != 0x0c || f[2] != 0x20 || !(1..=100).contains(&f[18]) {
        return None;
    }
    Some(Out::cap(f[18], Some(f[19] == 1)))
}

fn delux_request() -> Vec<u8> {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = (SEQ.fetch_add(1, Ordering::Relaxed) + 1) as u8;
    padded(&[0x0c, 0x01, 0x20, 0x00, seq], 33)
}

fn bytes_request() -> Vec<u8> {
    // 05 24 FA 48 + 29 zero bytes (Genesis Zircon 660 Pro and SMX Bonobo)
    padded(&[0x05, 0x24, 0xfa, 0x48], 33)
}

// ---- dispatch ----

fn read_entry(e: Entry, ch: &HidChannel, handle: &HidHandle) -> Result<Reading, RunError> {
    match e {
        Entry::Onionite87 => {
            let primary = [step(Via::out_ms(2500), padded(&[0x00, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), parse_gsky)];
            let fallback = [step(Via::out_ms(2500), padded(&[0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), parse_gsky)];
            tablerun::run_with_fallback(handle, ch, &primary, &fallback, true)
        }
        Entry::Ak820Max | Entry::Weikav => {
            let steps = sonix_info_steps();
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Mouse1919 | Entry::RedragonM690 => {
            let steps = [redragon_present_step(), redragon_power_step()];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::RedragonM602 => {
            let steps = [redragon_power_step()];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::GenesisZircon => {
            let steps = [step(Via::out(), bytes_request(), parse_genesis_zircon)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::SmxBonobo { wired } => {
            let steps = [step(Via::out(), bytes_request(), move |f| parse_smx_bonobo(f, wired))];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Melgeek => {
            let steps = [step(
                Via::ReportIds { ids: vec![0xf0, 0, 1, 2, 3, 4, 5, 6, 7, 8], timeout_ms: 1700 },
                vec![0x00, 0x10, 0x60],
                parse_melgeek,
            )];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::EvgaX20 { device } => {
            let steps = [step(
                Via::feat(0x00, 65, 20, 10),
                padded(&[0x00, 0x00, 0x00, device, 0x02, 0x00, 0x83], 65),
                parse_evga_x20,
            )];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::AtkHechi => {
            let steps = [
                step(Via::out(), padded(&[0x0b, 0x14], 64), parse_atk_hechi_online),
                step(Via::out(), padded(&[0x0b, 0x13], 64), parse_atk_hechi_level),
            ];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::DareuTg { report_id } => {
            let head = if report_id == 0x0a { 0x0a } else { 0x00 };
            let steps = [step(
                Via::feat(report_id, 65, 50, 6),
                padded(&[head, 0x10, 0x04, 0x07, 0x80], 65),
                parse_dareu_tg,
            )];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::AkkoReceiver => {
            let steps = [
                step(Via::feat(0x00, 65, 20, 4), padded(&[0x00, 0xfd], 65), parse_akko_mode),
                step(Via::feat(0x00, 65, 20, 4), padded(&[0x00, 0xfb], 65), parse_akko_battery),
            ];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::AtkYogo => {
            let primary = [
                step(Via::out(), padded(&[0x00, 0xaa, 0x10, 0, 0, 0, 0x01, 0x00], 33), parse_atk_evision_start),
                step(Via::out(), padded(&[0x00, 0xaa, 0x30, 0, 0, 0, 0x02, 0x00], 33), parse_atk_evision_power),
            ];
            let fallback = [
                step(Via::out(), padded(&[0x00, 0xaa, 0x10, 0, 0, 0, 0x01, 0x00], 65), parse_atk_evision_start),
                step(Via::out(), padded(&[0x00, 0xaa, 0x30, 0, 0, 0, 0x02, 0x00], 65), parse_atk_evision_power),
            ];
            tablerun::run_with_fallback(handle, ch, &primary, &fallback, false)
        }
        Entry::Pmo => {
            let steps = pmo_steps();
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::KeychronLinkMouse => {
            let steps = [step(Via::feat(0x51, 21, 200, 4), padded(&[0x51, 0x06], 21), parse_keychron_link_mouse)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::AtkDuckbill => {
            let steps = [step(Via::feat(0x02, 64, 20, 5), padded(&[0x02, 0x0e, 0x81, 0x01], 64), parse_atk_duckbill)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::MchoseA5 => {
            let steps = [step(Via::out(), padded(&[0x4d, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08], 64), parse_mchose_a5)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::VgnDragonfly => {
            let steps = [step(Via::out(), padded(&[0xa0, 0x02, 0x25], 33), parse_vgn_dragonfly)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::VgnKing => {
            let steps = [step(Via::out(), padded(&[0x20, 0x11, 0x00, 0x28, 0x01, 0x00, 0x01, 0x00, 0x08], 64), parse_vgn_king)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::PulsarFusion2 => {
            let steps = [
                step(Via::feat(0x00, 65, 20, 50), pulsar_request(0x81), |f| pulsar_parse(f, 0x81).flatten()),
                step(Via::feat(0x00, 65, 20, 50), pulsar_request(0x83), |f| pulsar_parse(f, 0x83).flatten()),
            ];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Zebronics => {
            let steps = [step(Via::feat(0x06, 8, 0, 2), Vec::new(), parse_zebronics)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::DarmosharkN5 => {
            let mut req = padded(&[0x00, 0x01, 0x00, 0x81, 0x01], 64);
            req.push(0x1e);
            let steps = [step(Via::out(), req, parse_nordic)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::MsiVersaPro => {
            let steps = [step(Via::out(), padded(&[0x00, 0x0d, 0xb0, 0x01, 0x00, 0x00, 0x00, 0x05], 65), parse_msi_versa_pro)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::NzxtLiftElite => {
            let steps = [step(Via::out(), padded(&[0x4e, 0x02, 0x81, 0x00, 0xb0], 64), parse_nzxt)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::CoolerMaster => {
            let steps = [step(Via::out(), vec![0x00, 0x46, 0x81, 0x00], parse_coolermaster)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Vaxee => {
            let steps = [vaxee_step(0x0b, vaxee_level), vaxee_step(0x10, vaxee_charge)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::CrocirisX7 => {
            let steps = [step(Via::out(), padded(&[0x00, 0xaa, 0x12, 0x00, 0x00], 65), parse_crociris)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::DarkrimShadow => {
            let steps = [step(
                Via::out(),
                padded(&[0x00, 0xfe, 0x03, 0x10, 0x00, 0x01, 0x00, 0x01, 0x02, 0x00, 0x01, 0x00, 0x9b, 0x15], 65),
                parse_darkrim,
            )];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::Ninjutso { online } => {
            let steps = ninjutso_steps(online);
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::GWolvesVuk { link } => {
            let steps = [step(Via::feat(0x00, 65, 50, 4), padded(&[0x00, 0x00, 0x02, 0x8f, link], 65), parse_gwolves_vuk)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::GWolvesFenrir => {
            let steps = [step(Via::feat(0x00, 65, 100, 4), padded(&[0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83], 65), parse_gwolves_fenrir)];
            tablerun::run_steps(handle, ch, &steps)
        }
        Entry::DeluxM800Pro => {
            let steps = [step(Via::feat(0x0c, 33, 50, 4), delux_request(), parse_delux)];
            tablerun::run_steps(handle, ch, &steps)
        }
    }
}

pub fn read_battery(dev: &HidDevice) -> Result<Reading, String> {
    let Some(e) = entry_of(dev) else { return Err("Неподдерживаемое устройство".into()) };
    let rules = rules(e);
    tablerun::read_channels(dev, &rules, &|_, ch, handle| read_entry(e, ch, handle))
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
    fn gsky_sonix_gstore_frames() {
        // GSKY: 05 A1 01 0A .. 8B .. .. <level> (also at offset 1)
        let g = [0x05, 0xa1, 0x01, 0x0a, 0, 0x8b, 0, 0, 55];
        assert_eq!(reading(parse_gsky(&g)).capacity, 55);
        let g1 = [0x07, 0x05, 0xa1, 0x01, 0x0a, 0, 0x8b, 0, 0, 60];
        assert_eq!(reading(parse_gsky(&g1)).capacity, 60);
        assert!(parse_gsky(&g[..8]).is_none());
        let mut bad = g;
        bad[8] = 0;
        assert!(parse_gsky(&bad).is_none());

        // SONiX info step 1: 55 10 .. 00 00 .. [25] level, [26] charging
        let steps = sonix_info_steps();
        let mut info = vec![0u8; 28];
        info[0] = 0x55;
        info[1] = 0x10;
        info[25] = 77;
        info[26] = 1;
        let r = reading((steps[0].parse)(&info));
        assert_eq!((r.capacity, r.charging), (77, Some(true)));
        info[3] = 24; // not the first packet
        assert!((steps[0].parse)(&info).is_none());
        let ack = [0x55u8, 0x10, 0x18, 24];
        assert!(matches!((steps[1].parse)(&ack), Some(Out::Reading { capacity: None, .. })));
    }

    #[test]
    fn redragon_genesis_smx_melgeek_evga() {
        assert!(matches!(parse_redragon_present(&[0x05, 0x80, 0x01]), Some(Out::Reading { .. })));
        assert!(matches!(parse_redragon_present(&[0x05, 0x80, 0x00]), Some(Out::Offline)));
        let r = reading(parse_redragon_power(&[0x05, 0x90, 0x10, 100]));
        assert_eq!((r.capacity, r.charging), (100, Some(false))); // full = not charging
        let r = reading(parse_redragon_power(&[0x05, 0x90, 0x10, 60]));
        assert_eq!((r.capacity, r.charging), (60, Some(true)));
        let r = reading(parse_redragon_power(&[0x05, 0x90, 0x11, 60]));
        assert_eq!((r.capacity, r.charging), (60, Some(false)));
        assert!(parse_redragon_power(&[0x05, 0x90, 0x11, 0]).is_none());

        // Genesis: 05 24 FA 48 <raw lo hi> <charging>, raw*990/240 = mV
        // raw 0x03fa = 1018 → 1018*990/240 = 4199.25 → 4199 mV ≥ 4100 → 90 %
        let g = [0x05, 0x24, 0xfa, 0x48, 0xfa, 0x03, 0x01];
        let r = reading(parse_genesis_zircon(&g));
        assert_eq!((r.capacity, r.charging), (90, Some(true)));
        let g2 = [0x05, 0x24, 0xfa, 0x48, 0x00, 0x00, 0x00];
        assert!(matches!(parse_genesis_zircon(&g2), Some(Out::Offline)));
        let g3 = [0x05, 0x24, 0xfa, 0x48, 0x10, 0x03, 0x00]; // 0x0310 = 784 → 3234 mV → 20 %
        let r = reading(parse_genesis_zircon(&g3));
        assert_eq!((r.capacity, r.charging), (20, Some(false)));

        // SMX: raw 0x03fa = 1018 → 100*(1018-750)/235 = 114 → 100 %
        let s = [0x01, 0x00, 0xfa, 0x48, 0xfa, 0x03];
        let r = reading(parse_smx_bonobo(&s, false));
        assert_eq!((r.capacity, r.charging), (100, None));
        let r = reading(parse_smx_bonobo(&s, true));
        assert_eq!(r.charging, Some(true));
        let s2 = [0x01, 0x00, 0xfa, 0x48, 0x34, 0x03]; // raw 820 → 30 %
        assert_eq!(reading(parse_smx_bonobo(&s2, false)).capacity, 30);
        let s0 = [0x01, 0x00, 0xfa, 0x48, 0, 0];
        assert!(parse_smx_bonobo(&s0, false).is_none());

        // MelGeek: 10 60 .. <level at 10>, charging byte 9 == 8; F0 B0 push also accepted
        let mut m = vec![0u8; 12];
        m[0] = 0x10;
        m[1] = 0x60;
        m[9] = 8;
        m[10] = 64;
        let r = reading(parse_melgeek(&m));
        assert_eq!((r.capacity, r.charging), (64, Some(true)));
        m[0] = 0x07;
        m[1] = 0xf0;
        m[2] = 0xb0;
        m[9] = 0;
        m[10] = 0;
        m[11] = 33;
        let r = reading(parse_melgeek(&m));
        assert_eq!((r.capacity, r.charging), (33, Some(false)));
        // long frame: current at 15-16 (below 0x8000 = charging)
        let mut l = vec![0u8; 20];
        l[0] = 0x10;
        l[1] = 0x60;
        l[2] = 25;
        l[10] = 50;
        l[15] = 0x00;
        l[16] = 0x04;
        assert_eq!(reading(parse_melgeek(&l)).charging, Some(true));

        // EVGA: A1 ready, A4 asleep, charging byte 7
        let mut e = vec![0u8; 10];
        e[1] = 0xa1;
        e[7] = 1;
        e[8] = 45;
        let r = reading(parse_evga_x20(&e));
        assert_eq!((r.capacity, r.charging), (45, Some(true)));
        e[1] = 0xa4;
        assert!(matches!(parse_evga_x20(&e), Some(Out::Offline)));
        e[1] = 0xa2;
        assert!(parse_evga_x20(&e).is_none());
    }

    #[test]
    fn keyboards_atk_dareu_akko_pmo() {
        // ATK Hechi
        assert!(matches!(parse_atk_hechi_online(&[0x0b, 0x14, 0, 0, 1]), Some(Out::Reading { .. })));
        assert!(matches!(parse_atk_hechi_online(&[0x0b, 0x14, 0, 0, 0]), Some(Out::Offline)));
        let mut h = vec![0u8; 19];
        h[0] = 0x0b;
        h[1] = 0x13;
        h[17] = 1;
        h[18] = 150;
        let r = reading(parse_atk_hechi_level(&h));
        assert_eq!((r.capacity, r.charging), (100, Some(true)));

        // DAREU TG: 65-byte read drops the leading report id; low nibble 2 ok, echo 07 80
        let mut d = vec![0u8; 65];
        d[0] = 0x0a; // report id stripped
        d[1] = 0x02; // g[0]
        d[3] = 0x07; // g[2]
        d[4] = 0x80; // g[3]
        d[7] = 1; // g[6] charging
        d[8] = 64; // g[7] level
        d[9] = 100; // g[8] max
        let r = reading(parse_dareu_tg(&d));
        assert_eq!((r.capacity, r.charging), (64, Some(true)));
        d[8] = 0; // level 0 while charging = charging only
        let o = parse_dareu_tg(&d).unwrap();
        assert!(matches!(o, Out::Reading { capacity: None, charging: Some(true), .. }));
        d[7] = 0;
        assert!(matches!(parse_dareu_tg(&d), Some(Out::Offline)));
        // shorter frame without a leading report id
        let short = [0x02u8, 0, 0x07, 0x80, 0, 0, 0x02, 80, 100];
        let r = reading(parse_dareu_tg(&short));
        assert_eq!((r.capacity, r.charging), (80, Some(true)));

        // Akko: 00 AA 55 = mode acknowledge; 00 01 60 00 -> 1 % not charging; state 2 = offline
        assert!(matches!(parse_akko_mode(&[0x00, 0xaa, 0x55]), Some(Out::Reading { .. })));
        assert!(parse_akko_mode(&[0x00, 0xaa, 0x54]).is_none());
        let r = reading(parse_akko_battery(&[0x00, 0x01, 60, 0]));
        assert_eq!((r.capacity, r.charging), (60, Some(false)));
        assert!(matches!(parse_akko_battery(&[0x00, 0x01, 60, 1]), Some(Out::Offline)));
        assert!(parse_akko_battery(&[0x00, 0x01, 0, 0]).is_none());

        // ATK YOGO: AA .. .. .. .. <code> 00 ...
        let mut y = vec![0u8; 12];
        y[0] = 0xaa;
        y[5] = 0x01;
        assert!(matches!(parse_atk_evision_start(&y), Some(Out::Reading { .. })));
        y[5] = 0x02;
        y[8] = 55;
        y[9] = 2; // charging
        let r = reading(parse_atk_evision_power(&y));
        assert_eq!((r.capacity, r.charging), (55, Some(true)));
        y[8] = 0;
        y[9] = 1;
        assert!(matches!(parse_atk_evision_power(&y), Some(Out::Offline)));
        y[9] = 2;
        assert!(matches!(parse_atk_evision_power(&y), Some(Out::Reading { capacity: None, .. })));
        y[2] = 0xff;
        assert!(matches!(parse_atk_evision_power(&y), Some(Out::Offline)));
        y[6] = 1; // status must be 0
        assert!(parse_atk_evision_power(&y).is_none());

        // PMO: AA <cmd> .. 55 at byte 7
        let steps = pmo_steps();
        let mut a = vec![0u8; 12];
        a[0] = 0xaa;
        a[1] = 0x10;
        a[7] = 0x55;
        assert!(matches!((steps[0].parse)(&a), Some(Out::Reading { .. })));
        a[1] = 0x30;
        a[8] = 64;
        let r = reading((steps[1].parse)(&a));
        assert_eq!((r.capacity, r.charging), (64, Some(false)));
        a[9] = 1;
        a[8] = 0;
        assert!((steps[1].parse)(&a).is_none());
    }

    #[test]
    fn mice_frames() {
        // Keychron Link mouse: 51 06 .. [11] level, [12] & 3 charging
        let f = [0x51u8, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 70, 0x02];
        let r = reading(parse_keychron_link_mouse(&f));
        assert_eq!((r.capacity, r.charging), (70, Some(true)));

        // ATK Duckbill: 02 .. .. 01 .. <level> <2 offline | 1 charging | 0 battery>
        let mut d = vec![0u8; 8];
        d[0] = 0x02;
        d[3] = 0x01;
        d[5] = 80;
        let r = reading(parse_atk_duckbill(&d));
        assert_eq!((r.capacity, r.charging), (80, Some(false)));
        d[6] = 1;
        assert_eq!(reading(parse_atk_duckbill(&d)).charging, Some(true));
        d[6] = 2;
        assert!(matches!(parse_atk_duckbill(&d), Some(Out::Offline)));

        // MCHOSE A5 family: 4D .. .. .. 00 09 .. .. .. [19] charging [20] level
        let mut m = vec![0u8; 21];
        m[0] = 0x4d;
        m[5] = 0x09;
        m[19] = 1;
        m[20] = 66;
        let r = reading(parse_mchose_a5(&m));
        assert_eq!((r.capacity, r.charging), (66, Some(true)));
        m[20] = 0;
        assert!(parse_mchose_a5(&m).is_none());

        // VGN Dragonfly, VGN king
        let r = reading(parse_vgn_dragonfly(&[0xa0, 0x02, 0x25, 55]));
        assert_eq!(r.capacity, 55);
        let mut k = vec![0u8; 18];
        k[0] = 0x20;
        k[8] = 0x08;
        k[17] = 42;
        assert_eq!(reading(parse_vgn_king(&k)).capacity, 42);
        k[8] = 0x07;
        assert!(parse_vgn_king(&k).is_none());

        // Pulsar Fusion2 request and replies
        let req = pulsar_request(0x81);
        assert_eq!(req.len(), 65);
        assert_eq!((req[2], req[3], req[4]), (0x08, 0x81, 0x01));
        let sum: u32 = req[1..63].iter().map(|&b| b as u32).sum();
        assert_eq!(req[63] as u32, sum & 0xff);
        assert_eq!(req[64] as u32, sum >> 8);
        let mut p = vec![0u8; 10];
        p[1] = 0x01;
        p[2] = 0x08;
        p[3] = 0x81;
        p[7] = 60;
        let r = reading(pulsar_parse(&p, 0x81).flatten());
        assert_eq!(r.capacity, 60);
        p[3] = 0x83;
        p[1] = 0x01;
        p[7] = 1;
        assert!(matches!(pulsar_parse(&p, 0x83).flatten(), Some(Out::Reading { capacity: None, charging: Some(true), .. })));
        p[1] = 0x05; // no mouse behind the dongle
        assert!(matches!(pulsar_parse(&p, 0x83).flatten(), Some(Out::Offline)));

        // Zebronics
        let r = reading(parse_zebronics(&[0x06, 0, 0, 0, 0, 33]));
        assert_eq!(r.capacity, 33);

        // Darmoshark N5 Nordic frame
        let mut n = vec![0u8; 64];
        n[0] = 0x01;
        n[3] = 0x01;
        n[6] = 70;
        let sum: u32 = n.iter().map(|&b| b as u32).sum();
        n[63] = (0xa1u32.wrapping_sub(sum) & 0xff) as u8;
        assert_eq!(reading(parse_nordic(&n)).capacity, 70);

        // MSI VERSA PRO
        let mut v = vec![0u8; 10];
        v[6] = 0x05;
        v[8] = 55;
        v[9] = 1;
        assert_eq!(reading(parse_msi_versa_pro(&v)).capacity, 55);

        // NZXT Lift Elite
        let mut z = vec![0u8; 27];
        z[..3].copy_from_slice(&[0x4e, 0x02, 0x97]);
        z[17] = 80;
        z[18] = 0;
        z[22] = 1;
        let r = reading(parse_nzxt(&z));
        assert_eq!((r.capacity, r.charging), (80, Some(true)));

        // Cooler Master
        let mut c = vec![0u8; 12];
        c[0] = 0x47;
        c[1] = 0x81;
        c[10] = 44;
        c[11] = 1;
        assert_eq!(reading(parse_coolermaster(&c)).charging, Some(true));
    }

    #[test]
    fn remaining_mice_frames() {
        // VAXEE: 0E A5 <cmd> .. <value>
        let b = [0x0e, 0xa5, 0x0b, 0, 0, 14];
        let v = vaxee_level(b[5]).unwrap();
        assert!(matches!(v, Out::Reading { capacity: Some(70), .. }));
        assert!(vaxee_level(21).is_none());
        assert!(matches!(vaxee_charge(0), Some(Out::Reading { capacity: None, charging: Some(false), .. })));

        // CROCIRIS X7
        let cr = [0x55, 0x12, 0, 0, 1, 64, 0, 0x01];
        let r = reading(parse_crociris(&cr));
        assert_eq!((r.capacity, r.charging), (64, Some(true)));
        assert!(matches!(parse_crociris(&[0x55, 0x12, 0, 0, 1, 0, 0, 1]), Some(Out::Offline)));
        assert!(matches!(parse_crociris(&[0x55, 0x12, 0, 0, 1, 64, 0, 2]), Some(Out::Offline)));

        // DARKRIM SHADOW
        let mut d = vec![0u8; 12];
        d[..3].copy_from_slice(&[0xfe, 0x03, 0x10]);
        d[4] = 0x02;
        d[11] = 0x80 | 55;
        let r = reading(parse_darkrim(&d));
        assert_eq!((r.capacity, r.charging), (55, Some(true)));

        // Ninjutso: 06 <cmd> .. [8] value
        let mut n = vec![0u8; 16];
        n[0] = 0x06;
        n[1] = 0x12;
        n[8] = 55;
        assert_eq!(reading(ninjutso_level(n[8])).capacity, 55);
        assert!(matches!(ninjutso_online(1), Some(Out::Reading { .. })));
        assert!(matches!(ninjutso_online(0), Some(Out::Offline)));
        assert!(matches!(ninjutso_charge(5), Some(Out::Reading { capacity: None, charging: Some(true), .. })));

        // G-Wolves VUK: A1 02 8F at 0/1/2; charging at +4, level at +5
        let gv = [0x00, 0xa1, 0x02, 0x8f, 0x00, 0x01, 0x50];
        let r = reading(parse_gwolves_vuk(&gv));
        assert_eq!((r.capacity, r.charging), (80, Some(true)));
        // G-Wolves Fenrir: A1 at o, 02 at o+3, 83 at o+5; charging +6, level +7
        let gf = [0xa1, 0x00, 0x00, 0x02, 0x00, 0x83, 0x00, 0x40];
        let r = reading(parse_gwolves_fenrir(&gf));
        assert_eq!((r.capacity, r.charging), (64, Some(false)));

        // Delux M800 Pro: 0C .. 20 .. [18] level, [19] charging
        let mut dx = vec![0u8; 20];
        dx[0] = 0x0c;
        dx[2] = 0x20;
        dx[18] = 61;
        dx[19] = 1;
        let r = reading(parse_delux(&dx));
        assert_eq!((r.capacity, r.charging), (61, Some(true)));
        assert!(parse_delux(&dx[..19]).is_none());
    }
}
