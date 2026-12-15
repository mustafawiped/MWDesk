//! Windows' own switches that are values in the user's registry.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_BINARY, REG_DWORD, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW};
use windows::core::PCWSTR;

/// A number of the user's, or None when it isn't there.
pub fn read_number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut len = 4u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some((&mut v as *mut u32).cast()), Some(&mut len)) };
    (r == ERROR_SUCCESS).then_some(v)
}

pub fn write_number(key: PCWSTR, name: PCWSTR, v: u32) -> Result<(), String> {
    write(key, name, REG_DWORD, &v.to_le_bytes())
}

pub fn write_bytes(key: PCWSTR, name: PCWSTR, v: &[u8]) -> Result<(), String> {
    write(key, name, REG_BINARY, v)
}

fn write(key: PCWSTR, name: PCWSTR, kind: REG_VALUE_TYPE, v: &[u8]) -> Result<(), String> {
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, kind.0, Some(v.as_ptr().cast()), v.len() as u32) };
    r.ok().map_err(|e| e.message().to_string())
}
