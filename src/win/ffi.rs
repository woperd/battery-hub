//! Minimal Win32 bindings (pure FFI, no C toolchain needed).
#![allow(non_snake_case, dead_code)]

use std::ffi::c_void;

pub type Handle = *mut c_void;
pub type Bool = i32;
pub type Boolean = u8;
pub type Dword = u32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

pub const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
    Guid { data1, data2, data3, data4 }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DevPropKey {
    pub fmtid: Guid,
    pub pid: u32,
}

pub const fn propkey(fmtid: Guid, pid: u32) -> DevPropKey {
    DevPropKey { fmtid, pid }
}

// ---- GUIDs we need ----
pub const GUID_HID: Guid = guid(0x4d1e55b2, 0xf16f, 0x11cf, [0x88, 0xcb, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30]);

pub const CLASS_BLUETOOTH: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
pub const CLASS_SYSTEM: &str = "{4d36e97d-e325-11ce-bfc1-08002be10318}";
pub const CLASS_KEYBOARD: &str = "{4d36e96b-e325-11ce-bfc1-08002be10318}";
pub const CLASS_MOUSE: &str = "{4d36e96f-e325-11ce-bfc1-08002be10318}";

// ---- Device property keys ----
pub const KEY_BATTERY: DevPropKey =
    propkey(guid(0x104EA319, 0x6EE2, 0x4701, [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5]), 2);
pub const KEY_CONNECTED: DevPropKey =
    propkey(guid(0x83DA6326, 0x97A6, 0x4088, [0x94, 0x53, 0xA1, 0x92, 0x3F, 0x57, 0x3B, 0x29]), 15);
pub const KEY_NAME: DevPropKey =
    propkey(guid(0xb725f130, 0x47ef, 0x101a, [0xa5, 0xf1, 0x02, 0x60, 0x8c, 0x9e, 0xeb, 0xac]), 10);
pub const KEY_CONTAINER: DevPropKey =
    propkey(guid(0x8c7ed206, 0x3f8a, 0x4827, [0xb3, 0xab, 0xae, 0x9e, 0x1f, 0xae, 0xfc, 0x6c]), 2);

// ---- constants ----
pub const GENERIC_READ: Dword = 0x8000_0000;
pub const GENERIC_WRITE: Dword = 0x4000_0000;
pub const FILE_SHARE_READ: Dword = 0x1;
pub const FILE_SHARE_WRITE: Dword = 0x2;
pub const OPEN_EXISTING: Dword = 3;
pub const FILE_FLAG_OVERLAPPED: Dword = 0x4000_0000;
pub const ERROR_IO_PENDING: Dword = 997;
pub const WAIT_OBJECT_0: Dword = 0;
pub const WAIT_TIMEOUT: Dword = 258;
pub const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

pub const DIGCF_PRESENT: Dword = 0x2;
pub const DIGCF_DEVICEINTERFACE: Dword = 0x10;

#[repr(C)]
pub struct Overlapped {
    pub internal: usize,
    pub internal_high: usize,
    pub offset: u32,
    pub offset_high: u32,
    pub event: Handle,
}

impl Overlapped {
    pub fn new(event: Handle) -> Self {
        Self { internal: 0, internal_high: 0, offset: 0, offset_high: 0, event }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn CreateFileW(
        name: *const u16,
        access: Dword,
        share: Dword,
        security: *const c_void,
        disposition: Dword,
        flags: Dword,
        template: Handle,
    ) -> Handle;
    pub fn CloseHandle(h: Handle) -> Bool;
    pub fn ReadFile(h: Handle, buf: *mut u8, n: Dword, read: *mut Dword, ov: *mut Overlapped) -> Bool;
    pub fn WriteFile(h: Handle, buf: *const u8, n: Dword, written: *mut Dword, ov: *mut Overlapped) -> Bool;
    pub fn GetOverlappedResult(h: Handle, ov: *mut Overlapped, transferred: *mut Dword, wait: Bool) -> Bool;
    pub fn CancelIoEx(h: Handle, ov: *mut Overlapped) -> Bool;
    pub fn CreateEventW(attrs: *const c_void, manual_reset: Bool, initial: Bool, name: *const u16) -> Handle;
    pub fn ResetEvent(h: Handle) -> Bool;
    pub fn WaitForSingleObject(h: Handle, ms: Dword) -> Dword;
    pub fn GetLastError() -> Dword;
    pub fn LoadLibraryW(name: *const u16) -> *mut c_void;
    pub fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    pub fn CreateMutexW(attrs: *const c_void, initial_owner: Bool, name: *const u16) -> Handle;
    pub fn GetCurrentProcessId() -> Dword;
    pub fn GetCurrentProcess() -> Handle;
    pub fn SetProcessWorkingSetSize(h_process: Handle, min_bytes: usize, max_bytes: usize) -> Bool;
}

pub const ERROR_ALREADY_EXISTS: Dword = 183;

#[link(name = "user32")]
unsafe extern "system" {
    pub fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut c_void;
    pub fn ShowWindow(hwnd: *mut c_void, cmd_show: i32) -> Bool;
    pub fn SetForegroundWindow(hwnd: *mut c_void) -> Bool;
    pub fn EnumWindows(cb: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Bool, lparam: *mut c_void) -> Bool;
    pub fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut Dword) -> Dword;
    pub fn GetWindowTextW(hwnd: *mut c_void, buf: *mut u16, max: i32) -> i32;
    pub fn IsWindowVisible(hwnd: *mut c_void) -> Bool;
}

// ---- hid.dll ----
#[repr(C)]
pub struct HiddAttributes {
    pub size: u32,
    pub vendor_id: u16,
    pub product_id: u16,
    pub version_number: u16,
}

#[repr(C)]
pub struct HidpCaps {
    pub usage: u16,
    pub usage_page: u16,
    pub input_report_byte_length: u16,
    pub output_report_byte_length: u16,
    pub feature_report_byte_length: u16,
    pub reserved: [u16; 17],
    pub link_collection: u16,
    pub link_usage: u16,
    pub link_usage_page: u16,
    pub number_link_collections: u16,
    pub number_input_button_caps: u16,
    pub number_input_value_caps: u16,
    pub number_input_data_indices: u16,
    pub number_output_button_caps: u16,
    pub number_output_value_caps: u16,
    pub number_output_data_indices: u16,
    pub number_feature_button_caps: u16,
    pub number_feature_value_caps: u16,
    pub number_feature_data_indices: u16,
}

impl Default for HidpCaps {
    fn default() -> Self {
        // All-zero is a valid starting value for HidP_GetCaps.
        unsafe { std::mem::zeroed() }
    }
}

#[link(name = "hid")]
unsafe extern "system" {
    pub fn HidD_GetAttributes(h: Handle, attrs: *mut HiddAttributes) -> Boolean;
    pub fn HidD_GetProductString(h: Handle, buf: *mut c_void, len: u32) -> Boolean;
    pub fn HidD_GetManufacturerString(h: Handle, buf: *mut c_void, len: u32) -> Boolean;
    pub fn HidD_GetSerialNumberString(h: Handle, buf: *mut c_void, len: u32) -> Boolean;
    pub fn HidD_GetPreparsedData(h: Handle, data: *mut *mut c_void) -> Boolean;
    pub fn HidD_FreePreparsedData(data: *mut c_void) -> Boolean;
    pub fn HidP_GetCaps(data: *mut c_void, caps: *mut HidpCaps) -> i32;
    pub fn HidD_GetFeature(h: Handle, buf: *mut c_void, len: u32) -> Boolean;
    pub fn HidD_GetInputReport(h: Handle, buf: *mut c_void, len: u32) -> Boolean;
    pub fn HidD_SetFeature(h: Handle, buf: *mut c_void, len: u32) -> Boolean;
    pub fn HidD_SetOutputReport(h: Handle, buf: *mut c_void, len: u32) -> Boolean;
}

// ---- setupapi.dll ----
#[repr(C)]
pub struct SpDeviceInterfaceData {
    pub cb_size: u32,
    pub interface_class_guid: Guid,
    pub flags: u32,
    pub reserved: usize,
}

#[link(name = "setupapi")]
unsafe extern "system" {
    pub fn SetupDiGetClassDevsW(
        class_guid: *const Guid,
        enumerator: *const u16,
        hwnd_parent: *mut c_void,
        flags: Dword,
    ) -> Handle;
    pub fn SetupDiEnumDeviceInterfaces(
        hdev: Handle,
        devinfo: *mut c_void,
        interface_class_guid: *const Guid,
        member_index: Dword,
        data: *mut SpDeviceInterfaceData,
    ) -> Bool;
    pub fn SetupDiGetDeviceInterfaceDetailW(
        hdev: Handle,
        iface: *mut SpDeviceInterfaceData,
        detail: *mut c_void,
        detail_size: Dword,
        required: *mut Dword,
        devinfo: *mut c_void,
    ) -> Bool;
    pub fn SetupDiDestroyDeviceInfoList(hdev: Handle) -> Bool;
}

// ---- cfgmgr32.dll ----
#[link(name = "cfgmgr32")]
unsafe extern "system" {
    pub fn CM_Get_Device_ID_List_SizeW(len: *mut u32, filter: *const u16, flags: u32) -> u32;
    pub fn CM_Get_Device_ID_ListW(filter: *const u16, buffer: *mut u16, len: u32, flags: u32) -> u32;
    pub fn CM_Locate_DevNodeW(node: *mut u32, device_id: *const u16, flags: u32) -> u32;
    pub fn CM_Get_DevNode_PropertyW(
        node: u32,
        key: *const DevPropKey,
        prop_type: *mut u32,
        buffer: *mut u8,
        size: *mut u32,
        flags: u32,
    ) -> u32;
}

/// NUL-terminated UTF-16 for Win32 W APIs.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Decode a UTF-16 buffer up to the first NUL.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}
