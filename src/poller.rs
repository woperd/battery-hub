//! Background polling thread: enumerates devices, reads batteries, reports results to the UI.

use crate::model::*;
use crate::win::drivers::hidpp::{self, HidppError, Route, SlotProbe};
use crate::win::drivers::{
    beken, bytech, cable, controllers, corsair, darmoshark, extra, extra10, extra11, extra12, extra13, extra14, extra15, extra16, extra17, extra18, extra19, extra2, extra20, extra21, extra3, extra4, extra5, extra6, extra7, extra8, extra9, generic, glorious, kysona,
    mchose_mouse, nintendo, playstation, razer, sinowealth,
};
use crate::win::drivers::cable::Family;
use crate::win::hid::{self, HidChannel, HidDevice, HidHandle};
use crate::win::system;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// A device the UI wants polled. `profile` is set for manually calibrated ("generic") devices.
#[derive(Clone, Debug)]
pub struct WantedDevice {
    pub id: String,
    pub profile: Option<GenericProfile>,
}

pub enum PollCommand {
    RefreshNow,
    SetWanted(Vec<WantedDevice>),
    SetInterval(u64),
    /// Capture raw reports of one HID device for the setup wizard.
    Probe(String),
}

pub enum PollEvent {
    Scan(Vec<ScanEntry>),
    Probed {
        device_id: String,
        frames: Vec<ProbedFrame>,
    },
}

const TRACKED_PROBE_MS: u64 = 350;

#[derive(Clone)]
struct LogiSlot {
    slot: u8,
    route: Option<Route>,
    /// Card id suffix: the wireless PID ("a1b2", from pairing register 0xB5) or the slot number
    /// ("3") when the receiver only supports the feature-probing fallback.
    suffix: String,
    /// Name reported by the receiver's pairing register (Lightspeed c547 and similar).
    name: Option<String>,
    kind: Option<DeviceKind>,
}

/// List the devices paired with a Logitech receiver, once, when it is first seen.
fn discover_receiver(dev: &HidDevice, long: &HidChannel) -> Vec<LogiSlot> {
    // Preferred: HID++ 1.0 register 0xB5 lists paired devices by wireless PID, with their names;
    // the receiver answers even while the devices themselves are asleep.
    if let Some(short) = dev.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01) {
        let mut found: Vec<LogiSlot> = Vec::new();
        for slot in hidpp::RECEIVER_SLOTS {
            let Ok(params) = hidpp::read_receiver_register(short, long, hidpp::PAIRING_SUB + slot - 1, 350) else {
                continue;
            };
            let Some(info) = hidpp::parse_pairing(slot, &params) else { continue };
            let name = hidpp::read_receiver_register(short, long, hidpp::NAME_SUB + slot - 1, 350)
                .ok()
                .and_then(|p| hidpp::parse_pairing_name(&p));
            let kind = match info.kind {
                1 => Some(DeviceKind::Keyboard),
                2 => Some(DeviceKind::Mouse),
                _ => None,
            };
            found.push(LogiSlot { slot, route: None, suffix: format!("{:04x}", info.wpid), name, kind });
        }
        if !found.is_empty() {
            return found;
        }
    }

    // Fallback: ask every slot for HID++ 2.0 battery features.
    let mut found = Vec::new();
    if let Ok(handle) = HidHandle::open(long) {
        for slot in hidpp::RECEIVER_SLOTS {
            if let SlotProbe::Found(route) = hidpp::probe_slot_quick(&handle, slot) {
                found.push(LogiSlot { slot, route: Some(route), suffix: slot.to_string(), name: None, kind: None });
            }
        }
    }
    found
}

struct Hub {
    /// Logitech receivers currently present: receiver HID id -> slots that answered.
    receivers: HashMap<String, Vec<LogiSlot>>,
    /// Cached HID++ routes for direct (non-receiver) Logitech devices.
    routes: HashMap<String, Route>,
    /// Last level seen on a Flydigi charging dock (shown while the pad charges there).
    dock_levels: HashMap<String, u8>,
}

impl Hub {
    fn new() -> Self {
        Self { receivers: HashMap::new(), routes: HashMap::new(), dock_levels: HashMap::new() }
    }

    fn scan(&mut self, wanted: &HashMap<String, Option<GenericProfile>>) -> Vec<ScanEntry> {
        let ids: HashSet<String> = wanted.keys().cloned().collect();
        let mut entries = Vec::new();
        let devices = hid::enumerate();
        let present: HashSet<&str> = devices.iter().map(|d| d.id.as_str()).collect();
        self.receivers.retain(|id, _| present.contains(id.as_str()));
        self.routes.retain(|id, _| present.contains(id.as_str()));

        for dev in &devices {
            let mut handled = true;
            if extra18::matches(dev) {
                // Logitech's table headsets (G633/G733/G533/G535/G PRO/PRO X Wireless) sit in front of the
                // general HID++ driver, like `tabled` before `hidpp` in the original.
                self.scan_simple(dev, "table-logitech-hs", extra18::vendor_name(dev), extra18::kind_of(dev), None, extra18::read_battery, &ids, &mut entries);
            } else if let Some(ch) = hidpp::channel_of(dev) {
                let product = clean_product(&dev.product);
                if hidpp::is_receiver_name(&dev.product) {
                    self.scan_receiver(dev, ch, &product, &ids, &mut entries);
                } else {
                    self.scan_direct(dev, ch, &product, &ids, &mut entries);
                }
            } else if extra6::atk_serial::matches(dev) {
                self.scan_simple(dev, "atk-serial", "ATK", DeviceKind::Headset, Some(extra6::atk_serial::display_name(dev.product_id).into()), extra6::atk_serial::read_battery, &ids, &mut entries);
            } else if extra6::kraken_serial::matches(dev) {
                self.scan_simple(dev, "kraken-serial", "Razer", DeviceKind::Headset, None, extra6::kraken_serial::read_battery, &ids, &mut entries);
            } else if extra6::inzone_serial::matches(dev) {
                self.scan_simple(dev, "inzone-serial", "Sony", DeviceKind::Headset, None, extra6::inzone_serial::read_battery, &ids, &mut entries);
            } else if razer::matches(dev) {
                self.scan_razer(dev, &ids, &mut entries);
            } else if playstation::matches(dev) {
                self.scan_playstation(dev, &ids, &mut entries);
            } else if glorious::matches(dev) {
                self.scan_glorious(dev, &ids, &mut entries);
            } else if controllers::matches(dev) {
                self.scan_controllers(dev, &ids, &mut entries);
            } else if nintendo::matches(dev) {
                self.scan_simple(dev, "nintendo", "Nintendo", DeviceKind::Controller, Some(nintendo::display_name(dev.product_id).to_string()), nintendo::read_battery, &ids, &mut entries);
            } else if corsair::matches(dev) {
                self.scan_simple(dev, "corsair-nxp", "Corsair", DeviceKind::Keyboard, None, corsair::read_battery, &ids, &mut entries);
            } else if bytech::matches(dev) {
                self.scan_simple(dev, "bytech", bytech::display_vendor(dev), DeviceKind::Mouse, None, bytech::read_battery, &ids, &mut entries);
            } else if darmoshark::matches(dev) {
                self.scan_simple(dev, "darmoshark", "Darmoshark", DeviceKind::Mouse, None, darmoshark::read_battery, &ids, &mut entries);
            } else if sinowealth::matches(dev) {
                self.scan_simple(dev, "sinowealth", sinowealth::vendor_name(dev.vendor_id), DeviceKind::Mouse, None, sinowealth::read_battery, &ids, &mut entries);
            } else if extra::mchose::matches(dev) {
                self.scan_simple(dev, "mchose", "MCHOSE", DeviceKind::Headset, Some("MCHOSE V9 Turbo+".into()), extra::mchose::read_battery, &ids, &mut entries);
            } else if extra::msi::matches(dev) {
                self.scan_simple(dev, "msi-gm41", "MSI", DeviceKind::Mouse, Some("MSI GM41 Lightweight Wireless".into()), extra::msi::read_battery, &ids, &mut entries);
            } else if extra::bloody::matches(dev) {
                self.scan_simple(dev, "bloody", "Bloody (A4Tech)", DeviceKind::Mouse, None, extra::bloody::read_battery, &ids, &mut entries);
            } else if extra2::atk_holtek::matches(dev) {
                self.scan_simple(dev, "atk-holtek", "ATK", DeviceKind::Mouse, None, extra2::atk_holtek::read_battery, &ids, &mut entries);
            } else if extra2::elecom::matches(dev) {
                self.scan_simple(dev, "elecom", "ELECOM", DeviceKind::Mouse, None, extra2::elecom::read_battery, &ids, &mut entries);
            } else if extra2::gearhub::matches(dev) {
                self.scan_simple(dev, "gearhub", "GearHub", extra2::gearhub::kind_of(dev), None, extra2::gearhub::read_battery, &ids, &mut entries);
            } else if extra2::zowie::matches(dev) {
                self.scan_simple(dev, "zowie", "ZOWIE", DeviceKind::Mouse, None, extra2::zowie::read_battery, &ids, &mut entries);
            } else if extra2::cherry::matches(dev) {
                self.scan_simple(dev, "cherry", "CHERRY", DeviceKind::Keyboard, None, extra2::cherry::read_battery, &ids, &mut entries);
            } else if extra3::logitech_f2::matches(dev) {
                self.scan_simple(dev, "logitech-f2", "Logitech", DeviceKind::Headset, None, extra3::logitech_f2::read_battery, &ids, &mut entries);
            } else if extra3::rog_omni::matches(dev) {
                self.scan_simple(dev, "rog-omni", "ASUS", DeviceKind::Other, Some("ASUS ROG OMNI".into()), extra3::rog_omni::read_battery, &ids, &mut entries);
            } else if extra3::turtle_beach::matches(dev) {
                self.scan_simple(dev, "turtle-beach", "Turtle Beach", DeviceKind::Mouse, Some(extra3::turtle_beach::name_for(dev.product_id).into()), extra3::turtle_beach::read_battery, &ids, &mut entries);
            } else if extra3::pulse3d::matches(dev) {
                self.scan_simple(dev, "pulse3d", "Sony / PDP", DeviceKind::Headset, Some(extra3::pulse3d::display_name(dev.product_id).into()), extra3::pulse3d::read_battery, &ids, &mut entries);
            } else if extra4::akko::matches(dev) {
                let kind = if extra4::akko::is_keyboard(dev) { DeviceKind::Keyboard } else { DeviceKind::Mouse };
                self.scan_simple(dev, "akko", "AKKO / Telink / CHERRY", kind, None, extra4::akko::read_battery, &ids, &mut entries);
            } else if extra4::yjx::matches(dev) {
                self.scan_simple(dev, "yjx", "YJX / MCHOSE / VGN", DeviceKind::Mouse, None, extra4::yjx::read_battery, &ids, &mut entries);
            } else if extra4::hs6209::matches(dev) {
                self.scan_simple(dev, "hs6209", "HS6209", DeviceKind::Mouse, None, extra4::hs6209::read_battery, &ids, &mut entries);
            } else if extra5::audeze::matches(dev) {
                self.scan_simple(dev, "audeze", "Audeze", DeviceKind::Headset, None, extra5::audeze::read_battery, &ids, &mut entries);
            } else if extra5::inzone::matches(dev) {
                self.scan_simple(dev, "inzone", "Sony", DeviceKind::Headset, None, extra5::inzone::read_battery, &ids, &mut entries);
            } else if extra7::matches(dev) {
                self.scan_simple(dev, "rapoo", "Rapoo", DeviceKind::guess(&dev.product), None, extra7::read_battery, &ids, &mut entries);
            } else if extra8::matches(dev) {
                self.scan_simple(dev, "rawm", "RAWM", DeviceKind::Mouse, None, extra8::read_battery, &ids, &mut entries);
            } else if extra9::matches(dev) {
                self.scan_simple(dev, "barracuda-x", "Razer", DeviceKind::Headset, None, extra9::read_battery, &ids, &mut entries);
            } else if extra21::matches(dev) {
                self.scan_simple(dev, "table-bitmouse-8k", extra21::vendor_name(dev), extra21::kind_of(dev), None, extra21::read_battery, &ids, &mut entries);
            } else if extra20::matches(dev) {
                self.scan_simple(dev, "table-mice-kb", extra20::vendor_name(dev), extra20::kind_of(dev), None, extra20::read_battery, &ids, &mut entries);
            } else if extra19::matches(dev) {
                self.scan_simple(dev, "table-headsets", extra19::vendor_name(dev), extra19::kind_of(dev), None, extra19::read_battery, &ids, &mut entries);
            } else if extra17::matches(dev) {
                self.scan_simple(dev, "table-nearlink", extra17::vendor_name(dev), extra17::kind_of(dev), None, extra17::read_battery, &ids, &mut entries);
            } else if extra16::matches(dev) {
                self.scan_simple(dev, "table-kb-dongles", "2.4G", extra16::kind_of(dev), None, extra16::read_battery, &ids, &mut entries);
            } else if extra15::matches(dev) {
                let vendor = if dev.vendor_id == 0x0b05 { "ASUS" } else { "MCHOSE" };
                self.scan_simple(dev, "table-asus2", vendor, extra15::kind_of(dev), None, extra15::read_battery, &ids, &mut entries);
            } else if extra14::matches(dev) {
                let vendor = if dev.vendor_id == 0x0b05 { "ASUS" } else { "MCHOSE" };
                self.scan_simple(dev, "table-mchose-asus", vendor, extra14::kind_of(dev), None, extra14::read_battery, &ids, &mut entries);
            } else if extra13::matches(dev) {
                self.scan_simple(dev, "corsair-sl", "Corsair", extra13::kind_of(dev), None, extra13::read_battery, &ids, &mut entries);
            } else if extra12::matches(dev) {
                self.scan_simple(dev, "steelseries", "SteelSeries", extra12::kind_of(dev), None, extra12::read_battery, &ids, &mut entries);
            } else if extra11::matches(dev) {
                let kind = if extra11::is_headset(dev) { DeviceKind::Headset } else { DeviceKind::Mouse };
                self.scan_simple(dev, "hyperx", extra11::vendor_name(dev.vendor_id), kind, None, extra11::read_battery, &ids, &mut entries);
            } else if extra10::matches(dev) {
                let vendor = match dev.vendor_id {
                    0x41e4 => "MCHOSE",
                    0x391d => "VGN",
                    0x258a => "Royal Kludge / BASIKE",
                    0x379a => "HATOR",
                    _ => "Compx",
                };
                self.scan_simple(dev, "compx-kb", vendor, DeviceKind::Keyboard, None, extra10::read_battery, &ids, &mut entries);
            } else if beken::matches(dev) {
                self.scan_simple(dev, "beken", "Xenta / Beken", DeviceKind::Mouse, None, beken::read_battery, &ids, &mut entries);
            } else if mchose_mouse::matches(dev) {
                self.scan_simple(dev, "mchose-mouse", "MCHOSE", DeviceKind::Mouse, None, mchose_mouse::read_battery, &ids, &mut entries);
            } else if kysona::matches(dev) {
                self.scan_kysona(dev, &devices, &ids, &mut entries);
            } else {
                handled = false;
            }
            if !handled && is_profile_candidate(dev) {
                let profile = wanted.get(&dev.id).cloned().flatten();
                self.scan_generic(dev, profile, &ids, &mut entries);
            }
        }

        // Wired ↔ wireless pairing (cable.js): a tracked card whose device is on its charging cable
        // reads it there, and cable-only identities of a tracked card stay out of Add device.
        Self::apply_cable(&devices, wanted, &mut entries);

        entries.extend(system::scan_bluetooth());
        // LE devices without a Windows battery level: read the GATT Battery Service (only for
        // devices the user added, because each read may take a few seconds when the device sleeps).
        for e in entries.iter_mut() {
            if e.device.driver == "ble" && wanted.contains_key(&e.device.id) {
                match crate::win::ble::mac_from_id(&e.device.id) {
                    Some(mac) => match crate::win::ble::read_battery(mac, 6000) {
                        Ok(level) => {
                            e.reading = Some(Reading::new(level, None));
                            e.connected = true;
                            e.error = None;
                        }
                        Err(err) => {
                            e.connected = false;
                            e.error = Some(err);
                        }
                    },
                    None => {
                        e.connected = false;
                        e.error = Some("Не удалось разобрать Bluetooth-адрес устройства".into());
                    }
                }
            }
        }
        entries.extend(system::scan_xinput());
        entries
    }

    /// Battery reader for the simple `fn(&HidDevice) -> Result<Reading, String>` drivers (used to read
    /// an untracked cable sibling for a tracked card).
    fn cable_reader(driver: &str) -> Option<fn(&HidDevice) -> Result<Reading, String>> {
        Some(match driver {
            "table-logitech-hs" => extra18::read_battery,
            "table-headsets" => extra19::read_battery,
            "table-nearlink" => extra17::read_battery,
            "table-kb-dongles" => extra16::read_battery,
            "table-asus2" => extra15::read_battery,
            "table-mchose-asus" => extra14::read_battery,
            "corsair-sl" => extra13::read_battery,
            "steelseries" => extra12::read_battery,
            "table-mice-kb" => extra20::read_battery,
            "table-bitmouse-8k" => extra21::read_battery,
            "hyperx" => extra11::read_battery,
            "compx-kb" => extra10::read_battery,
            "barracuda-x" => extra9::read_battery,
            "rawm" => extra8::read_battery,
            "rapoo" => extra7::read_battery,
            "inzone" => extra5::inzone::read_battery,
            "audeze" => extra5::audeze::read_battery,
            "hs6209" => extra4::hs6209::read_battery,
            "yjx" => extra4::yjx::read_battery,
            "akko" => extra4::akko::read_battery,
            "pulse3d" => extra3::pulse3d::read_battery,
            "turtle-beach" => extra3::turtle_beach::read_battery,
            "rog-omni" => extra3::rog_omni::read_battery,
            "logitech-f2" => extra3::logitech_f2::read_battery,
            "cherry" => extra2::cherry::read_battery,
            "zowie" => extra2::zowie::read_battery,
            "gearhub" => extra2::gearhub::read_battery,
            "elecom" => extra2::elecom::read_battery,
            "atk-holtek" => extra2::atk_holtek::read_battery,
            "bloody" => extra::bloody::read_battery,
            "msi-gm41" => extra::msi::read_battery,
            "bytech" => bytech::read_battery,
            "darmoshark" => darmoshark::read_battery,
            "sinowealth" => sinowealth::read_battery,
            "mchose-mouse" => mchose_mouse::read_battery,
            "beken" => beken::read_battery,
            "kysona" => kysona::read_battery,
            "glorious" => glorious::read_battery,
            "playstation" => playstation::read_battery,
            "corsair-nxp" => corsair::read_battery,
            "nintendo" => nintendo::read_battery,
            _ => return None,
        })
    }

    /// `cable.js` in the poller: cable members of a tracked card are read on the cable (when the
    /// receiver is off or says "off"), and cable-only identities of a tracked card are not offered
    /// in Add device.
    fn apply_cable(devices: &[HidDevice], wanted: &HashMap<String, Option<GenericProfile>>, entries: &mut Vec<ScanEntry>) {
        let dev_by_id: HashMap<&str, &HidDevice> = devices.iter().map(|d| (d.id.as_str(), d)).collect();
        let entry_family: Vec<Option<Family>> = entries
            .iter()
            .map(|e| {
                if e.device.connection != Connection::Usb {
                    return None;
                }
                dev_by_id.get(e.device.id.as_str()).and_then(|d| cable::family_of(d, e.device.driver))
            })
            .collect();
        // how many tracked cards are of each family (present this scan)
        let mut tracked_family_count: HashMap<&str, usize> = HashMap::new();
        for (i, e) in entries.iter().enumerate() {
            if wanted.contains_key(&e.device.id) {
                if let Some(f) = &entry_family[i] {
                    *tracked_family_count.entry(f.key.as_str()).or_insert(0) += 1;
                }
            }
        }
        let wanted_ids: HashSet<&str> = wanted.keys().map(|s| s.as_str()).collect();
        let mut updates: Vec<(usize, Option<Reading>, Option<String>)> = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            let Some(fam) = &entry_family[i] else { continue };
            if e.device.connection != Connection::Usb || !wanted.contains_key(&e.device.id) {
                continue;
            }
            if tracked_family_count.get(fam.key.as_str()).copied().unwrap_or(0) != 1 {
                continue;
            }
            let mut members: Vec<usize> = (0..entries.len())
                .filter(|&j| {
                    j != i
                        && entries[j].device.id != e.device.id
                        && !wanted_ids.contains(entries[j].device.id.as_str())
                        && match &entry_family[j] {
                            Some(f) => f.key == fam.key && !f.companion && f.cable != Some(false),
                            None => false,
                        }
                })
                .collect();
            if members.is_empty() {
                continue;
            }
            // known cable ids first
            members.sort_by_key(|&j| match entry_family[j].as_ref().and_then(|f| f.cable) {
                Some(true) => 0u8,
                _ => 1u8,
            });
            let mut cable_reading: Option<Reading> = None;
            for &j in &members {
                let member = &entries[j];
                let Some(dev) = dev_by_id.get(member.device.id.as_str()) else { continue };
                let Some(reader) = Self::cable_reader(member.device.driver) else { continue };
                let Ok(r) = reader(dev) else { continue };
                let known_cable = entry_family[j].as_ref().and_then(|f| f.cable) == Some(true);
                if known_cable {
                    // a known cable id counts as charging unless it says otherwise or is full
                    let charging = r.charging.unwrap_or(r.capacity < 100);
                    cable_reading = Some(Reading { charging: Some(charging), ..r });
                    break;
                }
                // an id that may be the receiver's is only taken when it says it is charging
                if r.charging == Some(true) {
                    cable_reading = Some(r);
                    break;
                }
            }
            if let Some(r) = cable_reading {
                updates.push((i, Some(r), None));
            } else if members.iter().any(|&j| entry_family[j].as_ref().and_then(|f| f.cable) == Some(true)) {
                // plugged in, but the cable gave no level
                if let Some(mut r) = e.reading {
                    r.charging = Some(r.charging == Some(true) || r.capacity < 100);
                    updates.push((i, Some(r), None));
                } else if e.connected && e.error.is_some() {
                    updates.push((i, None, Some("Заряжается на кабеле".into())));
                }
            }
        }
        for (i, reading, error) in updates {
            match (reading, error) {
                (Some(r), _) => {
                    entries[i].reading = Some(r);
                    entries[i].connected = true;
                    entries[i].error = None;
                }
                (None, Some(m)) => {
                    entries[i].connected = true;
                    entries[i].error = Some(m);
                }
                _ => {}
            }
        }
        // cable-only identities (and companion ids) of a tracked card are left out of Add device
        let mut keep = vec![true; entries.len()];
        for (i, e) in entries.iter().enumerate() {
            if e.device.connection != Connection::Usb || wanted.contains_key(&e.device.id) {
                continue;
            }
            let Some(f) = &entry_family[i] else { continue };
            let is_cable_id = f.cable == Some(true) || f.companion;
            if is_cable_id && tracked_family_count.get(f.key.as_str()).copied().unwrap_or(0) == 1 {
                keep[i] = false;
            }
        }
        let mut idx = 0;
        entries.retain(|_| {
            let k = keep[idx];
            idx += 1;
            k
        });
    }

    /// Controllers from the original `controllers.js` family (Flydigi, 8BitDo, Steam, SHIELD, Luna,
    /// SInput, GameSir).
    fn scan_controllers(&mut self, dev: &HidDevice, wanted: &HashSet<String>, entries: &mut Vec<ScanEntry>) {
        let id = dev.id.clone();
        let name = controllers::display_name(dev);
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        if wanted.contains(&id) {
            match controllers::read_battery(dev, &mut self.dock_levels) {
                Ok(r) => reading = Some(r),
                Err(e) => {
                    connected = false;
                    error = Some(e);
                }
            }
        }
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name,
                manufacturer: controllers::vendor_name(dev.vendor_id).into(),
                kind: DeviceKind::Controller,
                driver: "controllers",
                supported: true,
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping: false,
        });
    }

    /// Any driver with the shared `read_battery(&HidDevice) -> Result<Reading, String>` signature.
    #[allow(clippy::too_many_arguments)]
    fn scan_simple(
        &mut self,
        dev: &HidDevice,
        driver: &'static str,
        manufacturer: &str,
        kind: DeviceKind,
        name_override: Option<String>,
        read: fn(&HidDevice) -> Result<Reading, String>,
        wanted: &HashSet<String>,
        entries: &mut Vec<ScanEntry>,
    ) {
        let id = dev.id.clone();
        let name = name_override.unwrap_or_else(|| clean_product(&dev.product));
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        if wanted.contains(&id) {
            match read(dev) {
                Ok(r) => reading = Some(r),
                Err(e) => {
                    connected = false;
                    error = Some(e);
                }
            }
        }
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name,
                manufacturer: manufacturer.into(),
                kind,
                driver,
                supported: true,
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping: false,
        });
    }

    /// A device configured by hand in the setup wizard (driver "generic" with a profile).
    fn scan_generic(&mut self, dev: &HidDevice, profile: Option<GenericProfile>, wanted: &HashSet<String>, entries: &mut Vec<ScanEntry>) {
        let id = dev.id.clone();
        let name = clean_product(&dev.product);
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        if wanted.contains(&id) {
            match &profile {
                Some(p) => match generic::read_battery(dev, p) {
                    Ok(r) => reading = Some(r),
                    Err(e) => {
                        connected = false;
                        error = Some(e);
                    }
                },
                None => {
                    connected = false;
                    error = Some("Профиль устройства не найден — настройте устройство заново".into());
                }
            }
        }
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name,
                manufacturer: dev.manufacturer.clone(),
                kind: DeviceKind::guess(&dev.product),
                driver: "generic",
                supported: profile.is_some(),
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping: false,
        });
    }

    /// Sony DualSense / DualShock 4.
    fn scan_playstation(&mut self, dev: &HidDevice, wanted: &HashSet<String>, entries: &mut Vec<ScanEntry>) {
        let id = dev.id.clone();
        let name = playstation::model_name(dev.product_id).to_string();
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        if wanted.contains(&id) {
            match playstation::read_battery(dev) {
                Ok(r) => reading = Some(r),
                Err(e) => {
                    connected = false;
                    error = Some(e);
                }
            }
        }
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name,
                manufacturer: "Sony".into(),
                kind: DeviceKind::Controller,
                driver: "playstation",
                supported: true,
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping: false,
        });
    }

    /// Glorious Model O/D 2 Wireless (passive push frames).
    fn scan_glorious(&mut self, dev: &HidDevice, wanted: &HashSet<String>, entries: &mut Vec<ScanEntry>) {
        let id = dev.id.clone();
        let name = clean_product(&dev.product);
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        if wanted.contains(&id) {
            match glorious::read_battery(dev) {
                Ok(r) => reading = Some(r),
                Err(e) => {
                    connected = false;
                    error = Some(e);
                }
            }
        }
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name: name.clone(),
                manufacturer: "Glorious".into(),
                kind: DeviceKind::Mouse,
                driver: "glorious",
                supported: true,
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping: false,
        });
    }

    fn scan_receiver(
        &mut self,
        dev: &HidDevice,
        ch: &HidChannel,
        product: &str,
        wanted: &HashSet<String>,
        entries: &mut Vec<ScanEntry>,
    ) {
        let prefix = format!("{}:", dev.id);
        if !self.receivers.contains_key(&dev.id) {
            let found = discover_receiver(dev, ch);
            self.receivers.insert(dev.id.clone(), found);
        }

        // Tracked slot-numbered cards of this receiver stay listed even when their device is
        // asleep or off (pairing-register cards are already listed by the receiver itself).
        if let Some(list) = self.receivers.get_mut(&dev.id) {
            for id in wanted {
                if let Some(rest) = id.strip_prefix(&prefix) {
                    if rest.chars().all(|c| c.is_ascii_digit()) && !list.iter().any(|s| s.suffix == *rest) {
                        if let Ok(slot) = rest.parse::<u8>() {
                            list.push(LogiSlot { slot, route: None, suffix: rest.to_string(), name: None, kind: None });
                        }
                    }
                }
            }
        }

        let slots = self.receivers.get(&dev.id).cloned().unwrap_or_default();
        for s in slots {
            let id = format!("{}:{}", dev.id, s.suffix);
            let is_wanted = wanted.contains(&id);
            let mut reading = None;
            let mut error = None;
            let mut connected = true;
            let mut sleeping = false;
            if is_wanted {
                match read_slot(ch, s.slot, s.route.clone(), &mut self.receivers, &dev.id) {
                    Ok(r) => reading = Some(r),
                    Err(e) => {
                        // Receiver slots stay listed even when the paired device sleeps.
                        sleeping = matches!(e, HidppError::Timeout | HidppError::Off);
                        connected = !sleeping;
                        error = if sleeping { None } else { Some(e.message()) };
                    }
                }
            }
            let name = s.name.clone().unwrap_or_else(|| format!("{product} · #{}", s.slot));
            let kind = s.kind.unwrap_or_else(|| DeviceKind::guess(s.name.as_deref().unwrap_or(product)));
            entries.push(ScanEntry {
                device: Discovered {
                    id,
                    name,
                    manufacturer: "Logitech".into(),
                    kind,
                    driver: "hidpp",
                    supported: true,
                    vid: Some(dev.vendor_id),
                    pid: Some(dev.product_id),
                    serial: Some(dev.serial.clone()),
                    connection: Connection::Receiver { slot: s.slot },
                },
                connected,
                reading,
                error,
                sleeping,
            });
        }
    }

    /// Razer wireless mice and keyboards: 90-byte feature report (class 0x07, commands 0x80/0x84).
    fn scan_razer(&mut self, dev: &HidDevice, wanted: &HashSet<String>, entries: &mut Vec<ScanEntry>) {
        let id = dev.id.clone();
        let name = razer::display_name(dev.product_id);
        let kind = if razer::is_keyboard(dev.product_id) { DeviceKind::Keyboard } else { DeviceKind::Mouse };
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        if wanted.contains(&id) {
            match razer::read_battery(dev) {
                Ok(r) => reading = Some(r),
                Err(e) => {
                    connected = false;
                    error = Some(e);
                }
            }
        }
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name,
                manufacturer: "Razer".into(),
                kind,
                driver: "razer",
                supported: true,
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping: false,
        });
    }

    /// Kysona / VXE / ATK-family mice: protocol pokes the receiver directly, no route cache needed.
    fn scan_kysona(&mut self, dev: &HidDevice, all: &[HidDevice], wanted: &HashSet<String>, entries: &mut Vec<ScanEntry>) {
        let id = dev.id.clone();
        let is_dongle = kysona::is_dongle_name(&dev.product);

        // A mouse on its charging cable enumerates as another HID device of the same vendor. When a
        // dongle/receiver card of this vendor is already tracked, the cable is that card's "wired
        // sibling": it is read for the card instead of being offered as a second device.
        let tracked_receiver_of_vendor = wanted.iter().any(|w| {
            *w != id
                && kysona::id_vid_pid(w)
                    .map(|(vid, pid)| vid == dev.vendor_id && kysona::is_receiver_pid(pid))
                    .unwrap_or(false)
        });
        if !is_dongle && !wanted.contains(&id) && tracked_receiver_of_vendor {
            return;
        }

        // Receivers often report only a generic dongle name; use the known model name when we have one.
        let name = kysona::model_name(dev.vendor_id, dev.product_id)
            .map(str::to_string)
            .unwrap_or_else(|| clean_product(&dev.product));
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        let mut sleeping = false;
        if wanted.contains(&id) {
            match kysona::read_battery(dev) {
                Ok(r) => reading = Some(r),
                Err(e) => {
                    // Fallback: the mouse may be charging over its cable (an untracked sibling device
                    // of the same vendor that nobody else's card claims).
                    let mut sibling: Option<Reading> = None;
                    if is_dongle || tracked_receiver_of_vendor {
                        for sib in all.iter().filter(|d| d.id != id && d.vendor_id == dev.vendor_id && !wanted.contains(&d.id) && kysona::matches(d)) {
                            if let Ok(r) = kysona::read_battery(sib) {
                                sibling = Some(r);
                                break;
                            }
                        }
                    }
                    match sibling {
                        Some(r) => reading = Some(r),
                        None if kysona::is_sleeping_message(&e) => {
                            // The receiver is plugged in and answers, the mouse is just asleep:
                            // keep the last known charge instead of marking it offline.
                            connected = false;
                            sleeping = true;
                        }
                        None => {
                            connected = false;
                            error = Some(e);
                        }
                    }
                }
            }
        }
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name: name.clone(),
                manufacturer: kysona::vendor_name(dev.vendor_id).into(),
                kind: DeviceKind::guess(&name),
                driver: "kysona",
                supported: true,
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping,
        });
    }

    fn scan_direct(
        &mut self,
        dev: &HidDevice,
        ch: &HidChannel,
        product: &str,
        wanted: &HashSet<String>,
        entries: &mut Vec<ScanEntry>,
    ) {
        let id = dev.id.clone();
        let mut reading = None;
        let mut error = None;
        let mut connected = true;
        let mut sleeping = false;
        if wanted.contains(&id) {
            let cached = self.routes.get(&id).cloned();
            match read_direct(dev, ch, cached, &mut self.routes) {
                Ok(r) => reading = Some(r),
                Err(e) => {
                    // A device that is still enumerated but times out / reports "off" is asleep,
                    // not offline: keep showing its last reading.
                    sleeping = matches!(e, HidppError::Timeout | HidppError::Off);
                    connected = !sleeping;
                    error = if sleeping { None } else { Some(e.message()) };
                }
            }
        }
        let name = product.to_string();
        entries.push(ScanEntry {
            device: Discovered {
                id,
                name: name.clone(),
                manufacturer: "Logitech".into(),
                kind: DeviceKind::guess(&name),
                driver: "hidpp",
                supported: true,
                vid: Some(dev.vendor_id),
                pid: Some(dev.product_id),
                serial: Some(dev.serial.clone()),
                connection: Connection::Usb,
            },
            connected,
            reading,
            error,
            sleeping,
        });
    }
}

fn clean_product(product: &str) -> String {
    let p = product.trim();
    if p.is_empty() {
        "HID устройство".into()
    } else {
        p.to_string()
    }
}

fn probe_any(handle: &HidHandle, slots: &[u8], timeout_ms: u64) -> Result<Route, HidppError> {
    let mut failure: Option<HidppError> = None;
    for &slot in slots {
        let err = match hidpp::probe_slot(handle, slot, timeout_ms) {
            SlotProbe::Found(route) => return Ok(route),
            other => other.into_error(),
        };
        let better = failure.as_ref().map(|f| err.weight() > f.weight()).unwrap_or(true);
        if better {
            failure = Some(err);
        }
    }
    Err(failure.unwrap_or(HidppError::Timeout))
}

fn read_direct(
    dev: &HidDevice,
    ch: &HidChannel,
    cached: Option<Route>,
    routes: &mut HashMap<String, Route>,
) -> Result<Reading, HidppError> {
    let handle = HidHandle::open(ch).map_err(HidppError::Io)?;
    if let Some(route) = cached {
        match hidpp::read_route(&handle, &route) {
            Ok(r) => return Ok(r),
            // Silence or waiting: re-discover the route once (a device may have woken with another
            // firmware or the route cache may be stale). A refusal belongs to this route only.
            Err(e) if e.weight() == 1 => {}
            Err(e) => return Err(e),
        }
    }
    let slots = hidpp::slots_for(&dev.product);
    let route = probe_any(&handle, &slots, TRACKED_PROBE_MS)?;
    let r = hidpp::read_route(&handle, &route)?;
    routes.insert(dev.id.clone(), route);
    Ok(r)
}

fn read_slot(
    ch: &HidChannel,
    slot: u8,
    cached: Option<Route>,
    receivers: &mut HashMap<String, Vec<LogiSlot>>,
    receiver_id: &str,
) -> Result<Reading, HidppError> {
    let handle = HidHandle::open(ch).map_err(HidppError::Io)?;
    if let Some(route) = cached {
        match hidpp::read_route(&handle, &route) {
            Ok(r) => return Ok(r),
            Err(e) if e.weight() == 1 => {}
            Err(e) => return Err(e),
        }
    }
    match hidpp::probe_slot(&handle, slot, TRACKED_PROBE_MS) {
        SlotProbe::Found(route) => {
            let r = hidpp::read_route(&handle, &route)?;
            if let Some(list) = receivers.get_mut(receiver_id) {
                if let Some(s) = list.iter_mut().find(|s| s.slot == slot) {
                    s.route = Some(route);
                }
            }
            Ok(r)
        }
        other => Err(other.into_error()),
    }
}

/// Spawn the polling thread. Returns immediately; results arrive on `evt_tx` and `wake` is called
/// after every event so the UI (even a hidden one in the tray) reacts immediately instead of
/// polling for results on a timer. While waiting for the next poll the thread also calls `trim`
/// every couple of seconds (it only actually trims when the app is hidden/minimized), which keeps
/// the working set of the tray-resident app near zero.
pub fn spawn<F: Fn() + Send + 'static, T: Fn() + Send + 'static>(
    cmd_rx: Receiver<PollCommand>,
    evt_tx: Sender<PollEvent>,
    wake: F,
    trim: T,
) {
    thread::Builder::new()
        .name("battery-poller".into())
        .spawn(move || {
            let mut hub = Hub::new();
            let mut wanted: HashMap<String, Option<GenericProfile>> = HashMap::new();
            let mut interval = Duration::from_secs(60);
            // Give the UI a moment to deliver the saved device list (SetWanted) before the first scan,
            // so tracked devices are actually polled in it.
            let mut next_at = Instant::now() + Duration::from_millis(120);
            const TRIM_TICK: Duration = Duration::from_secs(2);

            loop {
                if Instant::now() >= next_at {
                    let entries = hub.scan(&wanted);
                    if evt_tx.send(PollEvent::Scan(entries)).is_err() {
                        break; // UI is gone
                    }
                    wake();
                    next_at = Instant::now() + interval;
                }

                let wait = next_at.saturating_duration_since(Instant::now());
                match cmd_rx.recv_timeout(wait.min(TRIM_TICK)) {
                    Ok(PollCommand::SetWanted(list)) => {
                        wanted = list.into_iter().map(|w| (w.id, w.profile)).collect();
                        next_at = Instant::now();
                    }
                    Ok(PollCommand::RefreshNow) => next_at = Instant::now(),
                    Ok(PollCommand::Probe(device_id)) => {
                        let frames = probe_hid_device(&device_id);
                        if evt_tx.send(PollEvent::Probed { device_id, frames }).is_err() {
                            break;
                        }
                        wake();
                    }
                    Ok(PollCommand::SetInterval(sec)) => {
                        interval = Duration::from_secs(sec.max(5));
                        next_at = Instant::now(); // apply the new interval with an immediate scan
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        // The recv timed out on the trim tick (not on the next poll): trim if hidden.
                        if Instant::now() < next_at {
                            trim();
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("spawn poller thread");
}

/// Unsupported HID devices the setup wizard can try: they expose vendor collections with input or
/// feature reports (Logitech devices known to HID++ and other supported families never get here).
pub fn is_profile_candidate(dev: &HidDevice) -> bool {
    dev.channels.iter().any(|c| c.usage_page >= 0xff00 && (c.feature_len > 0 || c.input_len > 0))
}

/// Read-only probe for the wizard: tries feature reports 0..=8 and passively listens for input
/// frames on every vendor collection of the device. Nothing is written to the device.
pub fn probe_hid_device(dev_id: &str) -> Vec<ProbedFrame> {
    let Some(dev) = hid::enumerate().into_iter().find(|d| d.id == dev_id) else {
        return Vec::new();
    };
    let mut frames: Vec<ProbedFrame> = Vec::new();
    for ch in &dev.channels {
        if ch.usage_page < 0xff00 {
            continue;
        }
        let Ok(handle) = HidHandle::open(ch) else { continue };
        let channel = format!("{:04x}:{:04x}", ch.usage_page, ch.usage);

        // Feature reports: only reading, report ids 0..=8.
        if ch.feature_len > 0 {
            for rid in 0..=8u8 {
                if let Ok(buf) = handle.get_feature(rid, ch.feature_len as usize) {
                    if buf.iter().skip(1).any(|&b| b != 0) {
                        let bytes: Vec<u8> = std::iter::once(rid).chain(buf.iter().skip(1).copied()).collect();
                        let dup = frames.iter().any(|f| f.channel == channel && f.kind == FrameKind::Feature && f.report_id == rid && f.bytes == bytes);
                        if !dup && frames.len() < 60 {
                            frames.push(ProbedFrame {
                                channel: channel.clone(),
                                usage_page: ch.usage_page,
                                usage: ch.usage,
                                kind: FrameKind::Feature,
                                report_id: rid,
                                read_length: ch.feature_len,
                                bytes,
                            });
                        }
                    }
                }
            }
        }

        // Input frames: listen passively for a little over a second per collection.
        if ch.input_len > 0 {
            handle.drain();
            let deadline = Instant::now() + Duration::from_millis(1200);
            let mut seen: Vec<Vec<u8>> = Vec::new();
            while Instant::now() < deadline && frames.len() < 60 {
                if let Some(f) = handle.read_timeout(80) {
                    if f.iter().skip(1).any(|&b| b != 0) && !seen.contains(&f) {
                        seen.push(f.clone());
                        frames.push(ProbedFrame {
                            channel: channel.clone(),
                            usage_page: ch.usage_page,
                            usage: ch.usage,
                            kind: FrameKind::Input,
                            report_id: f.first().copied().unwrap_or(0),
                            read_length: ch.input_len,
                            bytes: f,
                        });
                    }
                }
            }
        }
    }
    frames
}

/// Synchronous single scan for the `--probe` diagnostic mode.
pub fn probe_once() -> Vec<ScanEntry> {
    let mut hub = Hub::new();
    let first = hub.scan(&HashMap::new());
    let wanted: HashMap<String, Option<GenericProfile>> = first
        .iter()
        .filter(|e| e.device.supported && e.device.driver != "generic")
        .map(|e| (e.device.id.clone(), None))
        .collect();
    hub.scan(&wanted)
}

pub fn probe_report(entries: &[ScanEntry]) -> String {
    let mut s = String::new();
    for e in entries {
        let d = &e.device;
        let state = if let Some(r) = e.reading {
            let ch = match r.charging {
                Some(true) => ", заряжается",
                Some(false) => "",
                None => ", зарядка неизвестна",
            };
            format!("{}%{ch}", r.capacity)
        } else if let Some(err) = &e.error {
            format!("ошибка: {err}")
        } else {
            "не опрашивалось".to_string()
        };
        let conn = match d.connection {
            Connection::Receiver { slot } => format!("приёмник, слот {slot}"),
            ref c => c.label(),
        };
        s.push_str(&format!(
            "- {} [{}] драйвер={} vid={} pid={} подключение={} поддерживается={} состояние={}\n",
            d.name,
            d.id,
            d.driver,
            d.vid.map(|v| format!("{v:04x}")).unwrap_or_else(|| "-".into()),
            d.pid.map(|v| format!("{v:04x}")).unwrap_or_else(|| "-".into()),
            conn,
            if d.supported { "да" } else { "нет" },
            state
        ));
    }
    s
}
