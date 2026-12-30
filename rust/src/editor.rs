//! The active Scintilla view. Its bytes are in the document's code page, not always UTF-8.

use crate::plugin::npp;
use crate::sdk::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

/// `codepage` 0 is the system ANSI code page, as Scintilla reports it.
pub fn decode(bytes: &[u8], codepage: u32) -> String {
    let Ok(length @ 1..) = i32::try_from(bytes.len()) else {
        return String::new();
    };
    unsafe {
        let size = MultiByteToWideChar(codepage, 0, bytes.as_ptr(), length, null_mut(), 0);
        let mut wide = vec![0u16; size.max(0) as usize];
        MultiByteToWideChar(codepage, 0, bytes.as_ptr(), length, wide.as_mut_ptr(), size);
        // Unlike from_wide, keeps anything after a NUL.
        String::from_utf16_lossy(&wide)
    }
}

pub fn encode(text: &str, codepage: u32) -> Vec<u8> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let Ok(length @ 1..) = i32::try_from(wide.len()) else {
        return Vec::new();
    };
    unsafe {
        let size = WideCharToMultiByte(codepage, 0, wide.as_ptr(), length, null_mut(), 0, null(), null_mut());
        let mut bytes = vec![0u8; size.max(0) as usize];
        WideCharToMultiByte(codepage, 0, wide.as_ptr(), length, bytes.as_mut_ptr(), size, null(), null_mut());
        bytes
    }
}

fn current_view() -> HWND {
    let npp = npp();
    let mut view = 0i32;
    unsafe { SendMessageW(npp.npp, NPPM_GETCURRENTSCINTILLA, 0, &mut view as *mut i32 as LPARAM) };
    if view == 0 {
        npp.scintilla_main
    } else {
        npp.scintilla_second
    }
}

fn send(view: HWND, message: u32, lparam: LPARAM) -> isize {
    unsafe { SendMessageW(view, message, 0, lparam) }
}

pub fn selection() -> Option<String> {
    let view = current_view();
    let start = send(view, SCI_GETSELECTIONSTART, 0);
    let end = send(view, SCI_GETSELECTIONEND, 0);
    if start >= end {
        return None;
    }
    let mut bytes = vec![0u8; (end - start) as usize + 1];
    let mut range = TextRangeFull { min: start, max: end, text: bytes.as_mut_ptr() };
    send(view, SCI_GETTEXTRANGEFULL, &mut range as *mut TextRangeFull as LPARAM);
    bytes.pop();
    Some(decode(&bytes, send(view, SCI_GETCODEPAGE, 0) as u32))
}

/// Replaces the selection, or inserts at the caret.
pub fn insert(text: &str) {
    let view = current_view();
    let mut bytes = encode(text, send(view, SCI_GETCODEPAGE, 0) as u32);
    bytes.push(0);
    send(view, SCI_REPLACESEL, bytes.as_ptr() as LPARAM);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big5_and_utf8() {
        assert_eq!(decode(&[0xA4, 0xA4], 950), "中");
        assert_eq!(encode("中", 950), [0xA4, 0xA4]);
        assert_eq!(decode("中".as_bytes(), 65001), "中");
        assert_eq!(decode(b"", 65001), "");
        assert!(encode("", 950).is_empty());
    }
}
