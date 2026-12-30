//! The DLL entry point and the six functions Notepad++ looks up.

use crate::config::Config;
use crate::ffi::{from_wide, guard, wide};
use crate::sdk::*;
use crate::{chat_dlg, config_dlg, ini};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, PoisonError};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, TRUE, WPARAM};
use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const PLUGIN_NAME: &str = "NppAIChatRust";
const VK_F11: u8 = 0x7A;

static INSTANCE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static NPP: [AtomicPtr<c_void>; 3] =
    [AtomicPtr::new(null_mut()), AtomicPtr::new(null_mut()), AtomicPtr::new(null_mut())];
static CONFIG: Mutex<Option<Config>> = Mutex::new(None);
static TOOLBAR_ADDED: AtomicBool = AtomicBool::new(false);
// Notepad++ keeps these pointers after registration.
static NAME: LazyLock<Vec<u16>> = LazyLock::new(|| wide(PLUGIN_NAME));
static MODULE: LazyLock<Vec<u16>> = LazyLock::new(|| wide("NppAIChatRust.dll"));

static mut SHORTCUT: ShortcutKey = ShortcutKey { ctrl: true, alt: false, shift: true, key: VK_F11 };
static mut FUNCS: [FuncItem; 4] = [const {
    FuncItem { name: [0; 64], func: None, cmd_id: 0, checked: false, shortcut: null_mut() }
}; 4];

pub fn instance() -> HINSTANCE {
    INSTANCE.load(Relaxed)
}

pub fn npp() -> NppData {
    NppData {
        npp: NPP[0].load(Relaxed),
        scintilla_main: NPP[1].load(Relaxed),
        scintilla_second: NPP[2].load(Relaxed),
    }
}

pub fn config() -> Config {
    CONFIG.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
}

pub fn set_config(config: Config) {
    *CONFIG.lock().unwrap_or_else(PoisonError::into_inner) = Some(config);
}

pub fn ini_path() -> PathBuf {
    let mut directory = [0u16; 260];
    unsafe {
        SendMessageW(npp().npp, NPPM_GETPLUGINSCONFIGDIR, directory.len(), directory.as_mut_ptr() as LPARAM);
    }
    PathBuf::from(from_wide(&directory)).join("NppAIChatRust.ini")
}

#[no_mangle]
pub extern "system" fn DllMain(module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        INSTANCE.store(module, Relaxed);
        unsafe { DisableThreadLibraryCalls(module) };
    }
    TRUE
}

#[no_mangle]
pub extern "C" fn setInfo(data: NppData) {
    guard((), || {
        NPP[0].store(data.npp, Relaxed);
        NPP[1].store(data.scintilla_main, Relaxed);
        NPP[2].store(data.scintilla_second, Relaxed);
        set_config(ini::load_from(&ini_path()));
        chat_dlg::create();
    })
}

#[no_mangle]
pub extern "C" fn getName() -> *const u16 {
    guard(std::ptr::null(), || NAME.as_ptr())
}

extern "C" fn toggle_chat() {
    guard((), chat_dlg::toggle)
}

extern "C" fn send_selection() {
    guard((), chat_dlg::send_selection)
}

extern "C" fn configure() {
    guard((), config_dlg::show)
}

extern "C" fn configure_shortcut() {
    guard((), || unsafe {
        SendMessageW(npp().npp, NPPM_MENUCOMMAND, 0, IDM_SETTING_SHORTCUT_MAPPER);
    })
}

#[no_mangle]
pub extern "C" fn getFuncsArray(count: *mut i32) -> *mut FuncItem {
    guard(null_mut(), || unsafe {
        let items: [(&str, extern "C" fn()); 4] = [
            ("Toggle AI Chat Panel", toggle_chat),
            ("Send Selection to AI", send_selection),
            ("Configure AI...", configure),
            ("Configure Toggle Shortcut...", configure_shortcut),
        ];
        let funcs = &mut *(&raw mut FUNCS);
        for (item, (label, func)) in funcs.iter_mut().zip(items) {
            let label = wide(label);
            item.name[..label.len()].copy_from_slice(&label);
            item.func = Some(func);
        }
        funcs[0].shortcut = &raw mut SHORTCUT;
        *count = funcs.len() as i32;
        funcs.as_mut_ptr()
    })
}

fn add_toolbar_icon() {
    if TOOLBAR_ADDED.load(Relaxed) {
        return;
    }
    unsafe {
        let module = instance();
        let resource = |id: u32| id as usize as *const u16;
        let icons = ToolbarIcons {
            bitmap: LoadImageW(
                module,
                resource(IDB_AICHAT_TOOLBAR),
                IMAGE_BITMAP,
                0,
                0,
                LR_SHARED | LR_LOADMAP3DCOLORS | LR_LOADTRANSPARENT,
            ),
            icon: LoadIconW(module, resource(IDI_AICHAT_ICON)),
            icon_dark: LoadIconW(module, resource(IDI_AICHAT_ICON_DARK)),
        };
        if !icons.bitmap.is_null() && !icons.icon.is_null() && !icons.icon_dark.is_null() {
            let command = (*(&raw const FUNCS))[0].cmd_id;
            let added = SendMessageW(
                npp().npp,
                NPPM_ADDTOOLBARICON_FORDARKMODE,
                command as WPARAM,
                &icons as *const _ as LPARAM,
            );
            TOOLBAR_ADDED.store(added != 0, Relaxed);
        }
    }
}

fn register_panel() {
    let data = DockData {
        client: chat_dlg::window(),
        name: NAME.as_ptr(),
        dlg_id: ID_PLUGIN_TOGGLE_CHAT as i32,
        mask: DWS_ICONTAB | DWS_DF_CONT_LEFT,
        icon_tab: null_mut(),
        add_info: std::ptr::null(),
        rc_float: unsafe { std::mem::zeroed() },
        prev_cont: 0,
        module_name: MODULE.as_ptr(),
    };
    unsafe { SendMessageW(npp().npp, NPPM_DMMREGASDCKDLG, 0, &data as *const _ as LPARAM) };
    chat_dlg::hide();
}

#[no_mangle]
pub extern "C" fn beNotified(notification: *const NotifyHeader) {
    guard((), || {
        let Some(header) = (unsafe { notification.as_ref() }) else { return };
        match header.code {
            NPPN_TBMODIFICATION => add_toolbar_icon(),
            NPPN_READY => register_panel(),
            NPPN_DARKMODECHANGED => chat_dlg::on_dark_mode_changed(),
            NPPN_SHUTDOWN => {
                ini::save_to(&ini_path(), &config());
            }
            _ => {}
        }
    })
}

#[no_mangle]
pub extern "C" fn messageProc(_message: u32, _wparam: WPARAM, _lparam: LPARAM) -> LRESULT {
    0
}

#[no_mangle]
pub extern "C" fn isUnicode() -> BOOL {
    TRUE
}
