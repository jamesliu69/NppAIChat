use std::panic::{catch_unwind, AssertUnwindSafe};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};

/// A panic that unwinds into Notepad++ aborts it and loses unsaved documents,
/// so every entry point called by Windows or Notepad++ runs inside this.
pub fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

/// NUL-terminated UTF-16.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Reads up to the first NUL.
pub fn from_wide(s: &[u16]) -> String {
    let len = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..len])
}

pub fn window_text(hwnd: HWND) -> String {
    unsafe {
        let mut buffer = vec![0u16; GetWindowTextLengthW(hwnd) as usize + 1];
        GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
        from_wide(&buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_swallows_panic() {
        assert_eq!(guard(7, || panic!("boom")), 7);
    }

    #[test]
    fn wide_strings_round_trip() {
        assert_eq!(wide("中a"), [0x4E2D, 0x61, 0]);
        assert_eq!(from_wide(&[0x61, 0, 0x62]), "a");
    }
}
