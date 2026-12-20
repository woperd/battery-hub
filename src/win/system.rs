//! Batteries Windows itself knows about: paired Bluetooth devices and Xbox controllers.

use super::ffi::*;
use crate::model::{Connection, DeviceKind, Discovered, Reading, ScanEntry};
use std::collections::HashMap;

const CR_SUCCESS: u32 = 0;
const FILTER_PRESENT: u32 = 0x100;
const FILTER_CLASS: u32 = 0x200;

fn list_ids(class: &str) -> Vec<String> {
    let filter = wide(class);
    unsafe {
        let mut len = 0u32;
        if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), FILTER_CLASS | FILTER_PRESENT) != CR_SUCCESS || len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, FILTER_CLASS | FILTER_PRESENT) != CR_SUCCESS {
            return Vec::new();
        }
        let mut end = buf.len();
        if let Some(pos) = buf.iter().position(|&c| c == 0) {
            end = pos;
        }
        buf[..end]
            .split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf16_lossy(s))
            .collect()
    }
}

fn locate(id: &str) -> Option<u32> {
    let wid = wide(id);
    let mut node = 0u32;
    let r = unsafe { CM_Locate_DevNodeW(&mut node, wid.as_ptr(), 0) };
    (r == CR_SUCCESS).then_some(node)
}

fn node_prop(node: u32, key: &DevPropKey) -> Option<(u32, Vec<u8>)> {
    unsafe {
        let mut size: u32 = 512;
        let mut ptype = 0u32;
        let mut buf = vec![0u8; size as usize];
        let mut r = CM_Get_DevNode_PropertyW(node, key, &mut ptype, buf.as_mut_ptr(), &mut size, 0);
        if r == CR_BUFFER_SMALL && size > 0 {
            buf = vec![0u8; size as usize];
            r = CM_Get_DevNode_PropertyW(node, key, &mut ptype, buf.as_mut_ptr(), &mut size, 0);
        }
        if r != CR_SUCCESS {
            return None;
        }
        buf.truncate((size as usize).min(buf.len()));
        Some((ptype, buf))
    }
}

const CR_BUFFER_SMALL: u32 = 0x1A;

fn prop_u8(node: u32, key: &DevPropKey) -> Option<u8> {
    let (_, buf) = node_prop(node, key)?;
    buf.first().copied()
}

fn prop_string(node: u32, key: &DevPropKey) -> Option<String> {
    let (_, buf) = node_prop(node, key)?;
    if buf.len() < 2 {
        return None;
    }
    let units: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let s = from_wide(&units);
    (!s.is_empty()).then_some(s)
}

/// What Windows made of each physical device (keyed by container id): bit 1 = keyboard part,
/// bit 2 = mouse part.
fn container_kinds() -> HashMap<[u8; 16], u8> {
    let mut kinds: HashMap<[u8; 16], u8> = HashMap::new();
    for (class, bit) in [(CLASS_KEYBOARD, 1u8), (CLASS_MOUSE, 2u8)] {
        for id in list_ids(class) {
            let Some(node) = locate(&id) else { continue };
            let Some((_, buf)) = node_prop(node, &KEY_CONTAINER) else { continue };
            if buf.len() != 16 {
                continue;
            }
            let mut key = [0u8; 16];
            key.copy_from_slice(&buf);
            *kinds.entry(key).or_insert(0) |= bit;
        }
    }
    kinds
}

fn type_of(node: u32, kinds: &HashMap<[u8; 16], u8>) -> Option<DeviceKind> {
    let (_, buf) = node_prop(node, &KEY_CONTAINER)?;
    if buf.len() != 16 {
        return None;
    }
    let mut key = [0u8; 16];
    key.copy_from_slice(&buf);
    let k = *kinds.get(&key)?;
    match k {
        1 => Some(DeviceKind::Keyboard),
        2 => Some(DeviceKind::Mouse),
        _ => None,
    }
}

fn mac_from_device_id(id: &str) -> Option<String> {
    // BTHENUM\DEV_001122AABBCC\...
    let rest = id.strip_prefix("BTHENUM\\DEV_").or_else(|| id.strip_prefix("BTHLE\\DEV_"))?;
    let mac = rest.get(..12)?;
    if mac.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(mac.to_ascii_uppercase())
    } else {
        None
    }
}

fn mac_from_service_id(id: &str) -> Option<String> {
    // ...&001122AABBCC_C1234
    let bytes = id.as_bytes();
    for i in (0..bytes.len()).rev() {
        if bytes[i] == b'&' {
            let end = i + 1 + 12;
            if end + 2 > bytes.len() {
                continue;
            }
            let cand = &id[i + 1..end];
            if cand.chars().all(|c| c.is_ascii_hexdigit()) && id[end..end + 2].eq_ignore_ascii_case("_C") {
                return Some(cand.to_ascii_uppercase());
            }
        }
    }
    None
}

fn entry(id: String, name: String, node: u32, kinds: &HashMap<[u8; 16], u8>, capacity: u8, connected: bool, le: bool, label_fallback: &str) -> ScanEntry {
    let kind = type_of(node, kinds).unwrap_or_else(|| DeviceKind::guess(&name));
    let name = if name.is_empty() { label_fallback.to_string() } else { name };
    let connection = if le { Connection::BluetoothLe } else { Connection::Bluetooth };
    ScanEntry {
        device: Discovered {
            id,
            name,
            manufacturer: "Bluetooth".into(),
            kind,
            driver: "bt",
            supported: true,
            vid: None,
            pid: None,
            serial: None,
            connection,
        },
        connected,
        reading: Some(Reading::new(capacity, None)),
        error: None,
        sleeping: false,
    }
}

/// Paired Bluetooth devices whose battery level Windows exposes as a device property.
pub fn scan_bluetooth() -> Vec<ScanEntry> {
    let mut found: Vec<ScanEntry> = Vec::new();
    let kinds = container_kinds();
    let mut devices: HashMap<String, u32> = HashMap::new();

    for id in list_ids(CLASS_BLUETOOTH) {
        let Some(node) = locate(&id) else { continue };
        let le = id.to_ascii_uppercase().starts_with("BTHLE\\");
        // Remember the device node of classic Bluetooth devices by address.
        if !le {
            if let Some(mac) = mac_from_device_id(&id) {
                devices.insert(mac, node);
            }
        }
        let battery = prop_u8(node, &KEY_BATTERY).filter(|c| *c <= 100);
        let connected = prop_u8(node, &KEY_CONNECTED).map(|v| v != 0).unwrap_or(!le);
        let name = prop_string(node, &KEY_NAME);
        match battery {
            Some(capacity) => {
                let name = name.unwrap_or_else(|| "Bluetooth устройство".into());
                found.push(entry(format!("bt:{id}"), name, node, &kinds, capacity, connected, le, "Bluetooth устройство"));
            }
            None if le => {
                // Paired Bluetooth LE device whose level Windows doesn't expose: read its GATT
                // Battery Service directly once the user adds it (driver "ble").
                let name = name.unwrap_or_else(|| "Bluetooth LE устройство".into());
                let kind = type_of(node, &kinds).unwrap_or_else(|| DeviceKind::guess(&name));
                found.push(ScanEntry {
                    device: Discovered {
                        id: format!("bt:{id}"),
                        name,
                        manufacturer: "Bluetooth LE".into(),
                        kind,
                        driver: "ble",
                        supported: true,
                        vid: None,
                        pid: None,
                        serial: None,
                        connection: Connection::BluetoothLe,
                    },
                    connected,
                    reading: None,
                    error: None,
                    sleeping: false,
                });
            }
            None => {}
        }
    }

    // Classic headsets keep the battery on a Hands-Free service node (System class), whose own
    // link state reads false; the name and link state come from the device node.
    for id in list_ids(CLASS_SYSTEM) {
        if !id.to_ascii_uppercase().starts_with("BTHENUM\\") {
            continue;
        }
        let Some(node) = locate(&id) else { continue };
        let Some(capacity) = prop_u8(node, &KEY_BATTERY) else { continue };
        if capacity > 100 {
            continue;
        }
        let Some(mac) = mac_from_service_id(&id) else { continue };
        let Some(&device_node) = devices.get(&mac) else { continue };
        if prop_u8(device_node, &KEY_BATTERY).is_some() {
            continue; // already listed from the device node
        }
        let connected = prop_u8(device_node, &KEY_CONNECTED).map(|v| v != 0).unwrap_or(true);
        let name = prop_string(device_node, &KEY_NAME)
            .or_else(|| prop_string(node, &KEY_NAME))
            .unwrap_or_else(|| "Bluetooth гарнитура".into());
        found.push(entry(format!("bt:{id}"), name, device_node, &kinds, capacity, connected, false, "Bluetooth гарнитура"));
    }

    found
}

#[repr(C)]
struct XinputBatteryInfo {
    battery_type: u8,
    battery_level: u8,
}

/// Xbox controllers (XInput gives a coarse level: empty/low/medium/full).
pub fn scan_xinput() -> Vec<ScanEntry> {
    type FnGetBattery = unsafe extern "system" fn(u32, u8, *mut XinputBatteryInfo) -> u32;
    let mut found = Vec::new();
    unsafe {
        let lib = wide("xinput1_4.dll");
        let module = LoadLibraryW(lib.as_ptr());
        if module.is_null() {
            return found;
        }
        let proc = GetProcAddress(module, b"XInputGetBatteryInformation\0".as_ptr());
        if proc.is_null() {
            return found;
        }
        let get_battery: FnGetBattery = std::mem::transmute(proc);
        let levels = [5u8, 35, 65, 100];
        for slot in 0..4u32 {
            let mut info = XinputBatteryInfo { battery_type: 0, battery_level: 0 };
            if get_battery(slot, 0, &mut info) != 0 {
                continue;
            }
            // 2 = alkaline, 3 = rechargeable (NiMH); wired pads report neither.
            if info.battery_type != 2 && info.battery_type != 3 {
                continue;
            }
            let capacity = levels[(info.battery_level as usize).min(3)];
            found.push(ScanEntry {
                device: Discovered {
                    id: format!("xinput:{slot}"),
                    name: format!("Xbox контроллер {}", slot + 1),
                    manufacturer: "Xbox".into(),
                    kind: DeviceKind::Controller,
                    driver: "xinput",
                    supported: true,
                    vid: None,
                    pid: None,
                    serial: None,
                    connection: Connection::XInput,
                },
                connected: true,
                reading: Some(Reading::new(capacity, None)),
                error: None,
                sleeping: false,
            });
        }
    }
    found
}
