//! Bluetooth LE GATT Battery Service (0x180F) reader for paired LE devices whose level Windows
//! does not expose as a device property. Uses the WinRT Bluetooth APIs; every call runs on a
//! helper thread with a timeout, because a sleeping device can block a GATT request for a long time.

use std::sync::mpsc;
use std::time::Duration;
use windows::Devices::Bluetooth::GenericAttributeProfile::{GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids};
use windows::Devices::Bluetooth::BluetoothLEDevice;
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// Bluetooth address from a device instance id like `BTHLE\DEV_001122AABBCC\...`.
pub fn mac_from_id(id: &str) -> Option<u64> {
    let upper = id.to_ascii_uppercase();
    let pos = upper.find("DEV_")?;
    let hex = upper.get(pos + 4..pos + 16)?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

fn read_level(address: u64) -> Result<u8, String> {
    unsafe {
        // Winit/eframe may have initialised COM differently; either result is fine for WinRT.
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let device = BluetoothLEDevice::FromBluetoothAddressAsync(address)
        .map_err(|e| format!("BLE: {e}"))?
        .join()
        .map_err(|e| format!("BLE: {e}"))?;
    let battery_uuid = GattServiceUuids::Battery().map_err(|e| format!("BLE: {e}"))?;
    let services = device
        .GetGattServicesForUuidAsync(battery_uuid)
        .map_err(|e| format!("BLE: {e}"))?
        .join()
        .map_err(|e| format!("BLE: {e}"))?;
    if services.Status().map_err(|e| format!("BLE: {e}"))? != GattCommunicationStatus::Success {
        return Err("Сервис батареи недоступен".into());
    }
    let level_uuid = GattCharacteristicUuids::BatteryLevel().map_err(|e| format!("BLE: {e}"))?;
    for service in services.Services().map_err(|e| format!("BLE: {e}"))?.into_iter() {
        let chars = match service.GetCharacteristicsForUuidAsync(level_uuid) {
            Ok(op) => match op.join() {
                Ok(c) => c,
                Err(_) => continue,
            },
            Err(_) => continue,
        };
        if chars.Status().map_err(|e| format!("BLE: {e}"))? != GattCommunicationStatus::Success {
            continue;
        }
        for c in chars.Characteristics().map_err(|e| format!("BLE: {e}"))?.into_iter() {
            let value = match c.ReadValueAsync() {
                Ok(op) => match op.join() {
                    Ok(v) => v,
                    Err(_) => continue,
                },
                Err(_) => continue,
            };
            if value.Status().map_err(|e| format!("BLE: {e}"))? != GattCommunicationStatus::Success {
                continue;
            }
            let buffer = value.Value().map_err(|e| format!("BLE: {e}"))?;
            let reader = DataReader::FromBuffer(&buffer).map_err(|e| format!("BLE: {e}"))?;
            let level = reader.ReadByte().map_err(|e| format!("BLE: {e}"))?;
            if level <= 100 {
                return Ok(level);
            }
        }
    }
    Err("Устройство не сообщило заряд".into())
}

/// Read the Battery Level characteristic (0x2A19) of a paired LE device, waiting at most
/// `timeout_ms`. Returns the percentage (0..=100).
pub fn read_battery(address: u64, timeout_ms: u64) -> Result<u8, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("ble-read".into())
        .spawn(move || {
            let _ = tx.send(read_level(address));
        })
        .map_err(|e| format!("BLE: {e}"))?;
    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(r) => r,
        Err(_) => Err("Bluetooth LE устройство не отвечает (спит или выключено)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mac_from_ids() {
        assert_eq!(mac_from_id("bt:BTHLE\\DEV_001122AABBCC\\7&1234&0&0000#{guid}"), Some(0x001122aabbcc));
        assert_eq!(mac_from_id("BTHENUM\\DEV_aabbccddeeff\\x"), Some(0xaabbccddeeff));
        assert_eq!(mac_from_id("bt:BTHENUM\\{123}\\7&1&0&0000"), None);
    }
}
