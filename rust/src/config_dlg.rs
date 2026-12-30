//! The settings dialog.

use crate::config::{parse_max_tokens, parse_temperature};
use crate::ffi::{guard, wide, window_text};
use crate::ini::save_to;
use crate::plugin::{config, ini_path, instance, npp, set_config, PLUGIN_NAME};
use crate::sdk::*;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn load_fields(hwnd: HWND) {
    let config = config();
    let fields = [
        (IDC_CFG_ENDPOINT, config.endpoint),
        (IDC_CFG_MODEL, config.model),
        (IDC_CFG_APIKEY, config.api_key),
        (IDC_CFG_SYSPROMPT, config.system_prompt),
        (IDC_CFG_TEMPERATURE, config.temperature.to_string()),
        (IDC_CFG_MAXTOKENS, config.max_tokens.to_string()),
    ];
    for (id, value) in fields {
        unsafe { SetDlgItemTextW(hwnd, id as i32, wide(&value).as_ptr()) };
    }
}

fn save_fields(hwnd: HWND) {
    let text = |id: u32| window_text(unsafe { GetDlgItem(hwnd, id as i32) });
    let mut updated = config();
    updated.endpoint = text(IDC_CFG_ENDPOINT);
    updated.model = text(IDC_CFG_MODEL);
    updated.api_key = text(IDC_CFG_APIKEY);
    updated.system_prompt = text(IDC_CFG_SYSPROMPT);
    // An unusable number keeps the previous value.
    if let Some(temperature) = parse_temperature(&text(IDC_CFG_TEMPERATURE)) {
        updated.temperature = temperature;
    }
    if let Some(max_tokens) = parse_max_tokens(&text(IDC_CFG_MAXTOKENS)) {
        updated.max_tokens = max_tokens;
    }
    set_config(updated);
    if !save_to(&ini_path(), &config()) {
        let message = wide("Could not save the settings. They apply until Notepad++ closes.");
        unsafe { MessageBoxW(hwnd, message.as_ptr(), wide(PLUGIN_NAME).as_ptr(), MB_OK | MB_ICONWARNING) };
    }
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, message: u32, wparam: WPARAM, _lparam: LPARAM) -> isize {
    guard(0, || match message {
        WM_INITDIALOG => {
            load_fields(hwnd);
            1
        }
        WM_COMMAND => {
            let command = (wparam & 0xFFFF) as i32;
            if command == IDOK {
                save_fields(hwnd);
            }
            if command == IDOK || command == IDCANCEL {
                unsafe { EndDialog(hwnd, command as isize) };
            }
            0
        }
        _ => 0,
    })
}

pub fn show() {
    unsafe {
        DialogBoxParamW(
            instance(),
            IDD_AICONFIG_DIALOG as usize as *const u16,
            npp().npp,
            Some(dialog_proc),
            0,
        )
    };
}
