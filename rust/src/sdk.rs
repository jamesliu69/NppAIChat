//! Notepad++ and Scintilla definitions, copied from `src/sdk/` and `src/resource.h`.

use std::ffi::c_void;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::HBITMAP;
use windows_sys::Win32::UI::WindowsAndMessaging::{HICON, WM_USER};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NppData {
    pub npp: HWND,
    pub scintilla_main: HWND,
    pub scintilla_second: HWND,
}

#[repr(C)]
pub struct ShortcutKey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: u8,
}

#[repr(C)]
pub struct FuncItem {
    pub name: [u16; 64],
    pub func: Option<extern "C" fn()>,
    pub cmd_id: i32,
    pub checked: bool,
    pub shortcut: *mut ShortcutKey,
}

#[repr(C)]
pub struct DockData {
    pub client: HWND,
    pub name: *const u16,
    pub dlg_id: i32,
    pub mask: u32,
    pub icon_tab: HICON,
    pub add_info: *const u16,
    pub rc_float: RECT,
    pub prev_cont: i32,
    pub module_name: *const u16,
}

#[repr(C)]
pub struct ToolbarIcons {
    pub bitmap: HBITMAP,
    pub icon: HICON,
    pub icon_dark: HICON,
}

#[repr(C)]
pub struct NotifyHeader {
    pub hwnd_from: *mut c_void,
    pub id_from: usize,
    pub code: u32,
}

#[repr(C)]
pub struct TextRangeFull {
    pub min: isize,
    pub max: isize,
    pub text: *mut u8,
}

const NPPMSG: u32 = WM_USER + 1000;
pub const NPPM_GETCURRENTSCINTILLA: u32 = NPPMSG + 4;
pub const NPPM_MODELESSDIALOG: u32 = NPPMSG + 12;
pub const NPPM_DMMSHOW: u32 = NPPMSG + 30;
pub const NPPM_DMMHIDE: u32 = NPPMSG + 31;
pub const NPPM_DMMREGASDCKDLG: u32 = NPPMSG + 33;
pub const NPPM_GETPLUGINSCONFIGDIR: u32 = NPPMSG + 46;
pub const NPPM_MENUCOMMAND: u32 = NPPMSG + 48;
pub const NPPM_ADDTOOLBARICON_FORDARKMODE: u32 = NPPMSG + 101;
pub const NPPM_ISDARKMODEENABLED: u32 = NPPMSG + 107;
pub const NPPM_DARKMODESUBCLASSANDTHEME: u32 = NPPMSG + 112;
pub const MODELESSDIALOGADD: usize = 0;
pub const MODELESSDIALOGREMOVE: usize = 1;

pub const NPPN_READY: u32 = 1001;
pub const NPPN_TBMODIFICATION: u32 = 1002;
pub const NPPN_SHUTDOWN: u32 = 1009;
pub const NPPN_DARKMODECHANGED: u32 = 1027;

pub const DMN_CLOSE: u32 = 1051;
pub const DMN_DOCK: u32 = 1052;
pub const DWS_ICONTAB: u32 = 0x0000_0001;
pub const DWS_DF_CONT_LEFT: u32 = 0;

pub const IDM_SETTING_SHORTCUT_MAPPER: isize = 48009;

pub const SCI_GETTEXTRANGEFULL: u32 = 2039;
pub const SCI_GETCODEPAGE: u32 = 2137;
pub const SCI_GETSELECTIONSTART: u32 = 2143;
pub const SCI_GETSELECTIONEND: u32 = 2145;
pub const SCI_REPLACESEL: u32 = 2170;

macro_rules! resource_ids {
    ($($name:ident = $value:expr),* $(,)?) => {
        $(pub const $name: u32 = $value;)*
        #[cfg(test)]
        const RESOURCE_IDS: &[(&str, u32)] = &[$((stringify!($name), $name)),*];
    };
}

resource_ids! {
    IDD_AICHAT_DIALOG = 101,
    IDD_AICONFIG_DIALOG = 102,
    IDD_VIEWMSG_DIALOG = 103,
    IDC_CHAT_EDIT = 1001,
    IDC_CHAT_INPUT = 1002,
    IDC_CHAT_SEND = 1003,
    IDC_CHAT_CLEAR = 1004,
    IDC_CHAT_INSERT = 1005,
    IDC_STATUS_TEXT = 1006,
    IDC_CHAT_IMAGE = 1007,
    IDC_CFG_ENDPOINT = 1010,
    IDC_CFG_MODEL = 1011,
    IDC_CFG_APIKEY = 1012,
    IDC_CFG_SYSPROMPT = 1013,
    IDC_CFG_TEMPERATURE = 1014,
    IDC_CFG_MAXTOKENS = 1015,
    IDC_VIEWMSG_TEXT = 1020,
    IDI_AICHAT_ICON = 2001,
    IDI_AICHAT_ICON_DARK = 2002,
    IDB_AICHAT_TOOLBAR = 2003,
    ID_PLUGIN_TOGGLE_CHAT = 40001,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_ids_match_header() {
        let header = include_str!("../../src/resource.h");
        let value = |name: &str| {
            header
                .lines()
                .find_map(|l| {
                    let mut p = l.split_whitespace();
                    (p.next() == Some("#define") && p.next() == Some(name))
                        .then(|| p.next().unwrap().parse::<u32>().unwrap())
                })
                .unwrap()
        };
        for (name, id) in RESOURCE_IDS {
            assert_eq!(value(name), *id, "{name}");
        }
    }
}
