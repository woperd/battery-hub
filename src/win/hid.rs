//! HID enumeration and I/O through hid.dll / setupapi.dll.
#![allow(dead_code)]

use super::ffi::*;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

#[derive(Clone, Debug)]
pub struct HidChannel {
    pub path: String,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
}

/// One physical HID product (all its collections grouped together).
#[derive(Clone, Debug)]
pub struct HidDevice {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub product: String,
    pub manufacturer: String,
    pub serial: String,
    pub channels: Vec<HidChannel>,
}

impl HidDevice {
    pub fn channel(&self, usage_page: u16, usage: u16) -> Option<&HidChannel> {
        self.channels
            .iter()
            .find(|c| c.usage_page == usage_page && c.usage == usage)
            .or_else(|| self.channels.iter().find(|c| c.usage_page == usage_page))
    }
}

fn wide_string(h: Handle, f: unsafe extern "system" fn(Handle, *mut c_void, u32) -> Boolean) -> String {
    let mut buf = [0u16; 256];
    let ok = unsafe { f(h, buf.as_mut_ptr() as *mut c_void, (buf.len() * 2) as u32) };
    if ok == 0 {
        return String::new();
    }
    from_wide(&buf).trim().to_string()
}

struct RawInfo {
    vid: u16,
    pid: u16,
    product: String,
    manufacturer: String,
    serial: String,
    usage_page: u16,
    usage: u16,
    input_len: u16,
    output_len: u16,
    feature_len: u16,
}

fn probe_path(path: &str) -> Option<RawInfo> {
    let wpath = wide(path);
    unsafe {
        let mut h = CreateFileW(
            wpath.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            // Some collections (system keyboards, etc.) refuse read/write; metadata is still readable.
            h = CreateFileW(
                wpath.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                return None;
            }
        }

        let mut attrs = HiddAttributes { size: std::mem::size_of::<HiddAttributes>() as u32, vendor_id: 0, product_id: 0, version_number: 0 };
        if HidD_GetAttributes(h, &mut attrs) == 0 {
            CloseHandle(h);
            return None;
        }

        let mut preparsed: *mut c_void = null_mut();
        let mut caps = HidpCaps::default();
        let mut caps_ok = false;
        if HidD_GetPreparsedData(h, &mut preparsed) != 0 && !preparsed.is_null() {
            if HidP_GetCaps(preparsed, &mut caps) >= 0 {
                caps_ok = true;
            }
            HidD_FreePreparsedData(preparsed);
        }
        if !caps_ok {
            CloseHandle(h);
            return None;
        }

        let product = wide_string(h, HidD_GetProductString);
        let manufacturer = wide_string(h, HidD_GetManufacturerString);
        let serial = wide_string(h, HidD_GetSerialNumberString);
        CloseHandle(h);

        Some(RawInfo {
            vid: attrs.vendor_id,
            pid: attrs.product_id,
            product: product.replace('_', " ").trim().to_string(),
            manufacturer,
            serial,
            usage_page: caps.usage_page,
            usage: caps.usage,
            input_len: caps.input_report_byte_length,
            output_len: caps.output_report_byte_length,
            feature_len: caps.feature_report_byte_length,
        })
    }
}

/// Enumerate all present HID devices, grouped by vendor + product + serial.
pub fn enumerate() -> Vec<HidDevice> {
    let mut out: Vec<HidDevice> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();

    unsafe {
        let hdev = SetupDiGetClassDevsW(&GUID_HID, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if hdev == INVALID_HANDLE_VALUE || hdev.is_null() {
            return out;
        }

        let mut i = 0u32;
        loop {
            let mut iface: SpDeviceInterfaceData = std::mem::zeroed();
            iface.cb_size = std::mem::size_of::<SpDeviceInterfaceData>() as u32;
            if SetupDiEnumDeviceInterfaces(hdev, null_mut(), &GUID_HID, i, &mut iface) == 0 {
                break;
            }
            i += 1;

            let mut required = 0u32;
            SetupDiGetDeviceInterfaceDetailW(hdev, &mut iface, null_mut(), 0, &mut required, null_mut());
            if required < 8 {
                continue;
            }
            // Aligned buffer for SP_DEVICE_INTERFACE_DETAIL_DATA_W.
            let mut buf: Vec<u64> = vec![0; (required as usize).div_ceil(8)];
            let detail = buf.as_mut_ptr() as *mut u8;
            // cbSize is 8 on 64-bit, 6 on 32-bit.
            *(detail as *mut u32) = if cfg!(target_pointer_width = "64") { 8 } else { 6 };
            if SetupDiGetDeviceInterfaceDetailW(hdev, &mut iface, detail as *mut c_void, required, null_mut(), null_mut()) == 0 {
                continue;
            }
            let path_units = (required as usize - 4) / 2;
            let path_slice = std::slice::from_raw_parts(detail.add(4) as *const u16, path_units);
            let path = from_wide(path_slice);
            if path.is_empty() {
                continue;
            }

            let Some(info) = probe_path(&path) else { continue };
            if info.usage_page == 0 {
                continue;
            }

            let key = format!("{}:{}:{}", info.vid, info.pid, info.serial);
            let channel = HidChannel {
                path: path.clone(),
                usage_page: info.usage_page,
                usage: info.usage,
                input_len: info.input_len,
                output_len: info.output_len,
                feature_len: info.feature_len,
            };

            if let Some(&idx) = index.get(&key) {
                out[idx].channels.push(channel);
            } else {
                index.insert(key.clone(), out.len());
                out.push(HidDevice {
                    id: key,
                    vendor_id: info.vid,
                    product_id: info.pid,
                    product: if info.product.is_empty() { "Unknown device".to_string() } else { info.product },
                    manufacturer: info.manufacturer,
                    serial: info.serial,
                    channels: vec![channel],
                });
            }
        }
        SetupDiDestroyDeviceInfoList(hdev);
    }

    out
}

/// An open HID collection with overlapped I/O support.
pub struct HidHandle {
    handle: Handle,
    event: Handle,
    input_cap: usize,
    min_output: usize,
    pub path: String,
}

// The raw handles are only used synchronously from the owning thread.
unsafe impl Send for HidHandle {}

impl Drop for HidHandle {
    fn drop(&mut self) {
        unsafe {
            if !self.event.is_null() {
                CloseHandle(self.event);
            }
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                CloseHandle(self.handle);
            }
        }
    }
}

impl HidHandle {
    pub fn open(channel: &HidChannel) -> Result<Self, String> {
        let wpath = wide(&channel.path);
        unsafe {
            let handle = CreateFileW(
                wpath.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                return Err(format!("не удалось открыть устройство (код {})", GetLastError()));
            }
            let event = CreateEventW(null(), 1, 0, null());
            if event.is_null() {
                CloseHandle(handle);
                return Err("не удалось создать событие".into());
            }
            Ok(Self {
                handle,
                event,
                input_cap: (channel.input_len as usize).max(64),
                min_output: channel.output_len as usize,
                path: channel.path.clone(),
            })
        }
    }

    /// Feature report read. The first byte of the buffer is the report id.
    pub fn get_feature(&self, report_id: u8, len: usize) -> Result<Vec<u8>, String> {
        let size = len.max(1);
        let mut buf = vec![0u8; size];
        buf[0] = report_id;
        let ok = unsafe { HidD_GetFeature(self.handle, buf.as_mut_ptr() as *mut c_void, size as u32) };
        if ok == 0 {
            return Err(format!("HidD_GetFeature: код {}", unsafe { GetLastError() }));
        }
        Ok(buf)
    }

    /// Input report request (HidD_GetInputReport, Windows 8+). The first byte is the report id.
    pub fn get_input_report(&self, report_id: u8, len: usize) -> Result<Vec<u8>, String> {
        let size = len.max(1);
        let mut buf = vec![0u8; size];
        buf[0] = report_id;
        let ok = unsafe { HidD_GetInputReport(self.handle, buf.as_mut_ptr() as *mut c_void, size as u32) };
        if ok == 0 {
            return Err(format!("HidD_GetInputReport: код {}", unsafe { GetLastError() }));
        }
        Ok(buf)
    }

    /// Feature report write (the first byte of the buffer is the report id).
    pub fn set_feature(&self, data: &[u8]) -> Result<(), String> {
        let mut buf = data.to_vec();
        let ok = unsafe { HidD_SetFeature(self.handle, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
        if ok == 0 {
            return Err(format!("HidD_SetFeature: код {}", unsafe { GetLastError() }));
        }
        Ok(())
    }

    /// Write an output report (the buffer starts with the report id), padded to the device's
    /// output report length. Falls back to HidD_SetOutputReport when WriteFile is not accepted.
    pub fn write(&self, data: &[u8], timeout_ms: u32) -> Result<(), String> {
        let mut buf = vec![0u8; data.len().max(self.min_output)];
        buf[..data.len()].copy_from_slice(data);
        unsafe {
            ResetEvent(self.event);
            let mut ov = Overlapped::new(self.event);
            let mut written = 0u32;
            let ok = WriteFile(self.handle, buf.as_ptr(), buf.len() as u32, &mut written, &mut ov);
            if ok != 0 {
                return Ok(());
            }
            let err = GetLastError();
            if err == ERROR_IO_PENDING {
                let w = WaitForSingleObject(self.event, timeout_ms);
                if w == WAIT_OBJECT_0 {
                    let mut n = 0u32;
                    if GetOverlappedResult(self.handle, &mut ov, &mut n, 0) != 0 {
                        return Ok(());
                    }
                } else {
                    CancelIoEx(self.handle, &mut ov);
                    WaitForSingleObject(self.event, 200);
                    return Err("таймаут записи".into());
                }
            }
            // Fallback for devices that only accept output reports through HidD_SetOutputReport.
            let ok = HidD_SetOutputReport(self.handle, buf.as_mut_ptr() as *mut c_void, buf.len() as u32);
            if ok == 0 {
                return Err(format!("запись не удалась (код {})", GetLastError()));
            }
            Ok(())
        }
    }

    /// Read one input report, waiting up to `timeout_ms`.
    pub fn read_timeout(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; self.input_cap];
        unsafe {
            ResetEvent(self.event);
            let mut ov = Overlapped::new(self.event);
            let mut n = 0u32;
            let ok = ReadFile(self.handle, buf.as_mut_ptr(), buf.len() as u32, &mut n, &mut ov);
            if ok != 0 {
                if n == 0 {
                    return None;
                }
                buf.truncate(n as usize);
                return Some(buf);
            }
            let err = GetLastError();
            if err != ERROR_IO_PENDING {
                return None;
            }
            let w = WaitForSingleObject(self.event, timeout_ms);
            if w == WAIT_OBJECT_0 {
                let mut n = 0u32;
                if GetOverlappedResult(self.handle, &mut ov, &mut n, 0) != 0 && n > 0 {
                    buf.truncate(n as usize);
                    return Some(buf);
                }
                None
            } else {
                CancelIoEx(self.handle, &mut ov);
                WaitForSingleObject(self.event, 200);
                None
            }
        }
    }

    /// Throw away stale input frames (late replies to earlier requests, button events...).
    pub fn drain(&self) {
        for _ in 0..64 {
            if self.read_timeout(3).is_none() {
                break;
            }
        }
    }
}
