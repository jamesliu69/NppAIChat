//! The dockable chat panel.

use crate::ffi::{guard, wide, window_text};
use crate::http::send_chat;
use crate::image;
use crate::plugin::{config, instance, npp, PLUGIN_NAME};
use crate::sdk::*;
use crate::session::{Applied, Attachment, Bubble, Session};
use crate::sse::StreamEvent;
use crate::{chat_view, editor};
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetKeyState, SetFocus, VK_CONTROL, VK_INSERT, VK_SHIFT};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_CHAT_EVENT: u32 = WM_APP + 1;
const THINK_TIMER: usize = 1001;
const REDRAW_TIMER: usize = 1002;
const REDRAW_MS: u32 = 100;
const KEY_REPEAT: usize = 0x4000;

static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

struct Request {
    model: String,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    session: Session,
    images: Vec<Attachment>,
    /// Kept from "Send Selection to AI" in case the selection is gone at send time.
    selected: Option<String>,
    request: Option<Request>,
    thinking: bool,
    dots: usize,
    dark: bool,
    redraw_pending: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Never call into Windows from `f`: a re-entrant message would borrow again.
fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

pub fn with_view<R>(f: impl FnOnce(&[Bubble], bool) -> R) -> R {
    state(|s| f(s.session.bubbles(), s.dark))
}

pub fn window() -> HWND {
    WINDOW.load(Relaxed)
}

fn item(id: u32) -> HWND {
    unsafe { GetDlgItem(window(), id as i32) }
}

fn set_text(id: u32, text: &str) {
    unsafe { SetWindowTextW(item(id), wide(text).as_ptr()) };
}

pub fn set_status(text: &str) {
    set_text(IDC_STATUS_TEXT, text);
}

fn enable(id: u32, on: bool) {
    unsafe { EnableWindow(item(id), on.into()) };
}

fn notify_npp(message: u32, wparam: WPARAM, hwnd: HWND) {
    unsafe { SendMessageW(npp().npp, message, wparam, hwnd as LPARAM) };
}

fn refresh_chat(first_changed: usize, follow_end: bool) {
    chat_view::refresh(item(IDC_CHAT_EDIT), first_changed, follow_end);
}

fn bubble_count() -> usize {
    state(|s| s.session.bubbles().len())
}

fn update_dark_mode() {
    let dark = unsafe { SendMessageW(npp().npp, NPPM_ISDARKMODEENABLED, 0, 0) } != 0;
    state(|s| s.dark = dark);
    if dark {
        notify_npp(NPPM_DARKMODESUBCLASSANDTHEME, 0x0B, window());
    }
    unsafe { InvalidateRect(item(IDC_CHAT_EDIT), null(), 1) };
}

fn stop_thinking() {
    if state(|s| std::mem::take(&mut s.thinking)) {
        unsafe { KillTimer(window(), THINK_TIMER) };
    }
}

fn on_timer() {
    let status = state(|s| {
        if !s.thinking {
            return None;
        }
        s.dots = (s.dots + 1) % 4;
        let model = s.request.as_ref().map_or("", |request| &request.model);
        Some(format!("Thinking{}  [{model}]", ".".repeat(s.dots)))
    });
    if let Some(status) = status {
        set_status(&status);
    }
}

/// The worker thread may outlive Notepad++'s FreeLibrary while it waits on the
/// network; unmapping the code under it would crash.
fn pin_module() {
    let mut module = null_mut();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            pin_module as *const u16,
            &mut module,
        );
    }
}

/// The queue holds 10,000 messages; a full one must delay the stream, not lose text.
fn post(window: usize, id: u64, event: StreamEvent, cancel: &AtomicBool) {
    let window = window as HWND;
    let payload = Box::into_raw(Box::new((id, event)));
    while unsafe { PostMessageW(window, WM_CHAT_EVENT, 0, payload as LPARAM) } == 0 {
        if cancel.load(Relaxed) || unsafe { IsWindow(window) } == 0 {
            drop(unsafe { Box::from_raw(payload) });
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn on_send() {
    if state(|s| s.session.is_streaming()) {
        return;
    }
    let input = window_text(item(IDC_CHAT_INPUT));
    let nothing_attached = state(|s| s.selected.is_none() && s.images.is_empty());
    let selection = editor::selection();
    if input.is_empty() && nothing_attached && selection.is_none() {
        return;
    }
    if !input.is_empty() {
        set_text(IDC_CHAT_INPUT, "");
    }
    let config = config();
    let started = state(|s| {
        let context = selection.or_else(|| s.selected.clone());
        if context.is_some() {
            s.selected = None;
        }
        let had_images = !s.images.is_empty();
        let images = std::mem::take(&mut s.images);
        let (id, messages) = s.session.start(&input, context.as_deref(), images, &config.system_prompt)?;
        let cancel = Arc::new(AtomicBool::new(false));
        s.request = Some(Request { model: config.model.clone(), cancel: cancel.clone() });
        s.thinking = true;
        s.dots = 0;
        Some((id, messages, cancel, had_images))
    });
    let Some((id, messages, cancel, had_images)) = started else {
        return;
    };

    if had_images {
        set_text(IDC_CHAT_IMAGE, "Add I&mage");
        enable(IDC_CHAT_CLEAR, false);
    }
    enable(IDC_CHAT_SEND, false);
    enable(IDC_CHAT_INSERT, false);
    enable(IDC_CHAT_IMAGE, false);
    refresh_chat(bubble_count().saturating_sub(2), true);
    set_status(&format!("Thinking {}", config.model));
    unsafe {
        SetTimer(window(), THINK_TIMER, 400, None);
        UpdateWindow(item(IDC_CHAT_EDIT));
    }

    pin_module();
    let target = window() as usize;
    let worker = std::thread::Builder::new().spawn(move || {
        let finished = guard(false, || {
            send_chat(&config, &messages, &cancel, &mut |event| post(target, id, event, &cancel));
            true
        });
        if !finished {
            post(target, id, StreamEvent::Error("Error: Failed to receive response".into()), &cancel);
        }
    });
    if worker.is_err() {
        on_event(id, StreamEvent::Error("Error: Failed to start the request.".into()));
    }
}

fn on_event(id: u64, event: StreamEvent) {
    let has_text = matches!(event, StreamEvent::Content(_));
    let applied = state(|s| s.session.apply(id, event));
    if applied == Applied::Ignored {
        return;
    }
    if has_text || applied == Applied::Finished {
        stop_thinking();
    }
    if applied == Applied::Updated {
        // Redrawing for every delta starves the mouse and keyboard, so deltas are batched.
        if !state(|s| std::mem::replace(&mut s.redraw_pending, true)) {
            unsafe { SetTimer(window(), REDRAW_TIMER, REDRAW_MS, None) };
        }
        return;
    }
    redraw();
    if applied == Applied::Finished {
        let has_response = state(|s| {
            s.request = None;
            s.session.has_response()
        });
        enable(IDC_CHAT_SEND, true);
        enable(IDC_CHAT_INSERT, has_response);
        enable(IDC_CHAT_IMAGE, true);
        enable(IDC_CHAT_CLEAR, true);
        set_status(if has_response { "Ready." } else { "Request failed." });
    }
}

fn cancel_redraw() {
    if state(|s| std::mem::take(&mut s.redraw_pending)) {
        unsafe { KillTimer(window(), REDRAW_TIMER) };
    }
}

/// Shows the reply as it stands now.
fn redraw() {
    cancel_redraw();
    refresh_chat(bubble_count().saturating_sub(1), false);
}

fn cancel_request() {
    if let Some(request) = state(|s| s.request.take()) {
        request.cancel.store(true, Relaxed);
    }
}

fn show_image_status() {
    let status = state(|s| match &s.images[..] {
        [only] => format!("Attached: {}", only.name),
        images => format!("{} images attached.", images.len()),
    });
    set_text(IDC_CHAT_IMAGE, "&Remove");
    set_status(&status);
}

/// "Add Image", or "Remove" once something is attached.
fn on_image() {
    if state(|s| s.session.is_streaming()) {
        return;
    }
    let attached = state(|s| std::mem::take(&mut s.images)).len();
    if attached > 0 {
        set_text(IDC_CHAT_IMAGE, "Add I&mage");
        set_status(if attached > 1 { "Images removed." } else { "Image removed." });
        return;
    }
    let paths = match image::pick_files(window()) {
        Ok(paths) if paths.is_empty() => return,
        Ok(paths) => paths,
        Err(error) => return set_status(&error),
    };
    // All or nothing, so a bad file never leaves a partial selection.
    let mut images = Vec::new();
    for path in &paths {
        match image::load_file(path) {
            Ok(image) => images.push(image),
            Err(error) if paths.len() == 1 => return set_status(&error),
            Err(error) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                return set_status(&format!("{name}\n{error}"));
            }
        }
    }
    state(|s| s.images = images);
    show_image_status();
}

/// Returns false when the clipboard holds no image, so the edit control pastes text.
fn try_paste_image() -> bool {
    if !image::clipboard_has_image() {
        return false;
    }
    let (streaming, attached) = state(|s| (s.session.is_streaming(), s.images.len()));
    if streaming {
        set_status("Wait for the current response before attaching images.");
    } else if attached >= image::MAX_IMAGES {
        set_status("Select up to 3 images.");
    } else {
        match image::paste(window()) {
            Ok(image) => {
                state(|s| s.images.push(image));
                show_image_status();
            }
            Err(error) => set_status(&error),
        }
    }
    true
}

fn on_clear() {
    cancel_request();
    cancel_redraw();
    stop_thinking();
    state(|s| {
        s.session.clear();
        s.images.clear();
    });
    set_text(IDC_CHAT_IMAGE, "Add I&mage");
    refresh_chat(0, false);
    set_status("Chat cleared.");
    enable(IDC_CHAT_SEND, true);
    enable(IDC_CHAT_INSERT, false);
    enable(IDC_CHAT_IMAGE, true);
}

fn on_insert() {
    match state(|s| s.session.last_response().map(str::to_owned)) {
        Some(response) => {
            editor::insert(&response);
            set_status("Response inserted at cursor.");
        }
        None => set_status("No AI response to insert."),
    }
}

fn on_size(hwnd: HWND) {
    const MARGIN: i32 = 6;
    const GAP: i32 = 5;
    const BUTTON: i32 = 26;
    const STATUS: i32 = 24;
    const INPUT: i32 = 55;
    let mut client: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    let width = client.right - MARGIN * 2;
    let buttons_top = client.bottom - MARGIN - BUTTON;
    let image_top = buttons_top - GAP - BUTTON;
    let input_top = image_top - GAP - INPUT;
    let status_top = input_top - GAP - STATUS;
    let list_height = (status_top - MARGIN - GAP).max(40);
    let button_width = ((width - GAP * 2) / 3).max(0);
    let place = |id: u32, x: i32, y: i32, width: i32, height: i32, repaint: i32| unsafe {
        MoveWindow(GetDlgItem(hwnd, id as i32), x, y, width, height, repaint);
    };
    place(IDC_CHAT_EDIT, MARGIN, MARGIN, width, list_height, 0);
    place(IDC_STATUS_TEXT, MARGIN, list_height + MARGIN + GAP, width, STATUS, 1);
    place(IDC_CHAT_INPUT, MARGIN, input_top, width, INPUT, 1);
    place(IDC_CHAT_IMAGE, MARGIN, image_top, width, BUTTON, 1);
    for (index, id) in [IDC_CHAT_SEND, IDC_CHAT_CLEAR, IDC_CHAT_INSERT].into_iter().enumerate() {
        place(id, MARGIN + (button_width + GAP) * index as i32, buttons_top, button_width, BUTTON, 1);
    }
    refresh_chat(0, false);
    unsafe { InvalidateRect(hwnd, null(), 1) };
}

/// Enter sends; Shift+Enter and Ctrl+Enter stay line breaks.
unsafe extern "system" fn input_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    guard(0, || unsafe {
        let pasting = message == WM_PASTE
            || (message == WM_CHAR && wparam == 0x16)
            || (message == WM_KEYDOWN && wparam == usize::from(VK_INSERT) && GetKeyState(VK_SHIFT.into()) < 0);
        if pasting && try_paste_image() {
            return 0;
        }
        if message == WM_CHAR
            && wparam == usize::from(b'\r')
            && GetKeyState(VK_SHIFT.into()) >= 0
            && GetKeyState(VK_CONTROL.into()) >= 0
        {
            // Holding the key must not send again.
            if (lparam as usize >> 16) & KEY_REPEAT == 0 {
                on_send();
            }
            return 0;
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    })
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    guard(0, || unsafe {
        match message {
            WM_INITDIALOG => {
                WINDOW.store(hwnd, Relaxed);
                SetWindowSubclass(item(IDC_CHAT_INPUT), Some(input_proc), 0, 0);
                chat_view::attach(item(IDC_CHAT_EDIT));
                notify_npp(NPPM_MODELESSDIALOG, MODELESSDIALOGADD, hwnd);
                enable(IDC_CHAT_INSERT, false);
                set_status("Ready.");
                update_dark_mode();
                1
            }
            WM_CHAT_EVENT => {
                let (id, event) = *Box::from_raw(lparam as *mut (u64, StreamEvent));
                on_event(id, event);
                0
            }
            WM_SIZE => {
                if !window().is_null() {
                    on_size(hwnd);
                }
                0
            }
            WM_TIMER => {
                match wparam {
                    THINK_TIMER => on_timer(),
                    REDRAW_TIMER => redraw(),
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                match (wparam & 0xFFFF) as u32 {
                    IDC_CHAT_SEND => on_send(),
                    IDC_CHAT_CLEAR => on_clear(),
                    IDC_CHAT_INSERT => on_insert(),
                    IDC_CHAT_IMAGE => on_image(),
                    _ => {}
                }
                0
            }
            WM_MOUSEWHEEL => {
                let list = item(IDC_CHAT_EDIT);
                let mut area: RECT = std::mem::zeroed();
                GetWindowRect(list, &mut area);
                let x = i32::from(lparam as i16);
                let y = i32::from((lparam >> 16) as i16);
                if x >= area.left && x < area.right && y >= area.top && y < area.bottom {
                    return SendMessageW(list, message, wparam, lparam);
                }
                0
            }
            WM_NOTIFY => {
                match (*(lparam as *const NotifyHeader)).code {
                    DMN_CLOSE => stop_thinking(),
                    DMN_DOCK => update_dark_mode(),
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                cancel_request();
                stop_thinking();
                notify_npp(NPPM_MODELESSDIALOG, MODELESSDIALOGREMOVE, hwnd);
                RemoveWindowSubclass(item(IDC_CHAT_INPUT), Some(input_proc), 0);
                chat_view::detach(item(IDC_CHAT_EDIT));
                WINDOW.store(null_mut(), Relaxed);
                0
            }
            _ => 0,
        }
    })
}

pub fn create() -> HWND {
    let hwnd = unsafe {
        CreateDialogParamW(instance(), IDD_AICHAT_DIALOG as usize as *const u16, npp().npp, Some(dialog_proc), 0)
    };
    WINDOW.store(hwnd, Relaxed);
    hwnd
}

pub fn show() {
    if !window().is_null() {
        notify_npp(NPPM_DMMSHOW, 0, window());
        unsafe { SetFocus(item(IDC_CHAT_INPUT)) };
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

pub fn on_dark_mode_changed() {
    if !window().is_null() {
        update_dark_mode();
    }
}

pub fn send_selection() {
    let Some(selection) = editor::selection() else {
        let message = wide("No text selected in the editor.\nSelect some code first.");
        unsafe {
            MessageBoxW(npp().npp, message.as_ptr(), wide(PLUGIN_NAME).as_ptr(), MB_OK | MB_ICONINFORMATION)
        };
        return;
    };
    if window().is_null() {
        create();
    }
    state(|s| s.selected = Some(selection));
    show();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn full_message_queue_delays_events_instead_of_dropping_them() {
        const COUNT: u64 = 12_000; // more than the 10,000 a thread's queue holds
        let class = wide("STATIC");
        let window = unsafe {
            CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null())
        };
        assert!(!window.is_null());
        let target = window as usize;
        let worker = std::thread::spawn(move || {
            let cancel = AtomicBool::new(false);
            for id in 0..COUNT {
                post(target, id, StreamEvent::Done, &cancel);
            }
        });
        std::thread::sleep(Duration::from_millis(200)); // a busy UI thread
        let (mut received, deadline) = (0, Instant::now() + Duration::from_secs(5));
        let mut message: MSG = unsafe { std::mem::zeroed() };
        while received < COUNT && Instant::now() < deadline {
            if unsafe { PeekMessageW(&mut message, window, WM_CHAT_EVENT, WM_CHAT_EVENT, PM_REMOVE) } != 0 {
                drop(unsafe { Box::from_raw(message.lParam as *mut (u64, StreamEvent)) });
                received += 1;
            } else {
                std::thread::yield_now();
            }
        }
        worker.join().unwrap();
        assert_eq!(received, COUNT);
        unsafe { DestroyWindow(window) };
    }
}
