//! The dockable chat panel.

use crate::ffi::guard;
use crate::plugin::{instance, npp};
use crate::sdk::*;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

pub fn window() -> HWND {
    WINDOW.load(Relaxed)
}

fn notify_npp(message: u32, wparam: WPARAM, hwnd: HWND) {
    unsafe { SendMessageW(npp().npp, message, wparam, hwnd as LPARAM) };
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, message: u32, _wparam: WPARAM, _lparam: LPARAM) -> isize {
    guard(0, || match message {
        WM_INITDIALOG => {
            notify_npp(NPPM_MODELESSDIALOG, MODELESSDIALOGADD, hwnd);
            1
        }
        WM_DESTROY => {
            notify_npp(NPPM_MODELESSDIALOG, MODELESSDIALOGREMOVE, hwnd);
            WINDOW.store(null_mut(), Relaxed);
            0
        }
        _ => 0,
    })
}

pub fn create() -> HWND {
    let hwnd = unsafe {
        CreateDialogParamW(
            instance(),
            IDD_AICHAT_DIALOG as usize as *const u16,
            npp().npp,
            Some(dialog_proc),
            0,
        )
    };
    WINDOW.store(hwnd, Relaxed);
    hwnd
}

pub fn show() {
    if !window().is_null() {
        notify_npp(NPPM_DMMSHOW, 0, window());
    }
}

pub fn hide() {
    if !window().is_null() {
        notify_npp(NPPM_DMMHIDE, 0, window());
    }
}

pub fn toggle() {
    if unsafe { IsWindowVisible(window()) } != 0 {
        hide();
    } else {
        show();
    }
}

pub fn on_dark_mode_changed() {}

pub fn send_selection() {}
