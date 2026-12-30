//! The bubble list: a STATIC control, subclassed and painted by hand.
//! Sizes and colours follow `AIChatDlg.cpp` and `ChatMarkdown.h`.

use crate::chat_dlg::{set_status, with_view};
use crate::ffi::{guard, wide};
use crate::layout::{Document, Line, Style};
use crate::plugin::instance;
use crate::sdk::*;
use crate::session::{Bubble, Role};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_DOWN, VK_UP};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PAD_X: i32 = 12;
const PAD_Y: i32 = 8;
const RADIUS: i32 = 10;
const MARGIN: i32 = 8;
const COPY_COMMAND: i32 = 1;
// Missing from windows-sys: SPI_GETWHEELSCROLLLINES reports "a page per notch" as UINT_MAX.
const WHEEL_PAGESCROLL: u32 = u32::MAX;

#[derive(Default)]
struct View {
    /// Bottom edge of each bubble, in content coordinates.
    bottoms: Vec<i32>,
    /// Laid-out reply lines, one entry per bubble.
    documents: Vec<Document>,
    position: i32,
    limit: i32,
}

thread_local! {
    static VIEW: RefCell<View> = RefCell::default();
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as COLORREF | (g as COLORREF) << 8 | (b as COLORREF) << 16
}

/// The bold, code and heading variants of the dialog font, made on first use.
struct Fonts {
    dc: HDC,
    base: HGDIOBJ,
    variants: [HFONT; 8],
}

impl Fonts {
    fn new(dc: HDC) -> Fonts {
        Fonts { dc, base: unsafe { GetCurrentObject(dc, OBJ_FONT as u32) }, variants: [null_mut(); 8] }
    }

    fn select(&mut self, style: Style) {
        let index = usize::from(style.bold) | usize::from(style.code) << 1 | usize::from(style.heading) << 2;
        unsafe {
            SelectObject(self.dc, self.base);
            if index == 0 {
                return;
            }
            if self.variants[index].is_null() {
                let mut font: LOGFONTW = std::mem::zeroed();
                GetObjectW(self.base, std::mem::size_of::<LOGFONTW>() as i32, (&mut font as *mut LOGFONTW).cast());
                if style.bold || style.heading {
                    font.lfWeight = FW_BOLD as i32;
                }
                if style.heading && font.lfHeight < 0 {
                    font.lfHeight -= 2;
                }
                if style.code {
                    let face = wide("Consolas");
                    font.lfFaceName = [0; 32];
                    font.lfFaceName[..face.len()].copy_from_slice(&face);
                    font.lfPitchAndFamily = FIXED_PITCH | FF_MODERN;
                }
                self.variants[index] = CreateFontIndirectW(&font);
            }
            if !self.variants[index].is_null() {
                SelectObject(self.dc, self.variants[index]);
            }
        }
    }

    fn measure(&mut self, text: &str, style: Style) -> i32 {
        self.select(style);
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe { GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut size) };
        size.cx
    }

    fn line_height(&mut self, heading: bool) -> i32 {
        [false, true]
            .into_iter()
            .map(|code| {
                self.select(Style { bold: false, code, heading });
                let mut metrics: TEXTMETRICW = unsafe { std::mem::zeroed() };
                unsafe { GetTextMetricsW(self.dc, &mut metrics) };
                metrics.tmHeight + metrics.tmExternalLeading
            })
            .max()
            .unwrap_or(0)
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.base);
            for &font in &self.variants {
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
        }
    }
}

/// A line's text height and how far it moves down the next one. A blank line draws nothing.
fn advance(line: &Line, body: i32, heading: i32) -> (Option<i32>, i32) {
    if !line.code_block && line.runs.is_empty() {
        return (None, body / 2);
    }
    let height = if line.heading { heading } else { body };
    (Some(height), height + if line.code_block { 2 } else if line.heading { 3 } else { 0 })
}

/// Brings `document` up to date with `text` and returns the height it needs.
fn measure_markdown(dc: HDC, document: &mut Document, width: i32, text: &str) -> i32 {
    let saved = unsafe { SaveDC(dc) };
    let height = {
        let mut fonts = Fonts::new(dc);
        document.update(text, width, &mut |t, style| fonts.measure(t, style));
        let (body, heading) = (fonts.line_height(false), fonts.line_height(true));
        document.lines.iter().map(|line| advance(line, body, heading).1).sum()
    };
    unsafe { RestoreDC(dc, saved) };
    height
}

/// Draws the lines that fall between the top of the view and `view_bottom`.
fn draw_markdown(dc: HDC, area: RECT, document: &Document, dark: bool, view_bottom: i32) {
    let saved = unsafe { SaveDC(dc) };
    let base_color = unsafe { GetTextColor(dc) };
    {
        let mut fonts = Fonts::new(dc);
        let (body, heading) = (fonts.line_height(false), fonts.line_height(true));
        let mut y = area.top;
        for line in &document.lines {
            if y >= view_bottom {
                break;
            }
            let (height, step) = advance(line, body, heading);
            if let Some(height) = height.filter(|height| y + height + 2 > 0) {
                let clip = RECT { left: area.left, top: y, right: area.right, bottom: y + height + 2 };
                unsafe {
                    if line.code_block {
                        fill(dc, &clip, if dark { rgb(48, 52, 60) } else { rgb(238, 240, 243) });
                    }
                    let mut x = area.left + line.indent;
                    // One call per style: a call per CJK character is slow.
                    for runs in line.runs.chunk_by(|a, b| a.style == b.style) {
                        let style = runs[0].style;
                        fonts.select(style);
                        SetTextColor(
                            dc,
                            if !style.code {
                                base_color
                            } else if dark {
                                rgb(190, 210, 235)
                            } else {
                                rgb(75, 90, 115)
                            },
                        );
                        let text: Vec<u16> = runs.iter().flat_map(|run| run.text.encode_utf16()).collect();
                        ExtTextOutW(
                            dc,
                            x,
                            y + i32::from(line.code_block),
                            ETO_CLIPPED,
                            &clip,
                            text.as_ptr(),
                            text.len() as u32,
                            null(),
                        );
                        x += runs.iter().map(|run| run.width).sum::<i32>();
                    }
                }
            }
            y += step;
        }
    }
    unsafe { RestoreDC(dc, saved) };
}

fn plain(dc: HDC, area: &mut RECT, text: &str, flags: u32) -> i32 {
    let text: Vec<u16> = text.encode_utf16().collect();
    if text.is_empty() {
        return 0;
    }
    unsafe {
        DrawTextW(dc, text.as_ptr(), text.len() as i32, area, flags | DT_WORDBREAK | DT_LEFT | DT_NOPREFIX)
    }
}

fn fill(dc: HDC, area: &RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, area, brush);
        DeleteObject(brush);
    }
}

fn bubble_height(dc: HDC, bubble: &Bubble, document: &mut Document, width: i32) -> i32 {
    let mut area = RECT { left: 0, top: 0, right: (width - 2 * (MARGIN + PAD_X)).max(1), bottom: 0 };
    let height = match bubble.role {
        Role::User => plain(dc, &mut area, &bubble.text, DT_CALCRECT),
        Role::Assistant => measure_markdown(dc, document, area.right, &bubble.text),
    };
    (height + 2 * (PAD_Y + 4)).max(50)
}

fn draw_bubble(dc: HDC, area: RECT, bubble: &Bubble, document: &Document, dark: bool, view_bottom: i32) {
    let user = bubble.role == Role::User;
    let fill_color = match (user, dark) {
        (true, true) => rgb(0x25, 0x33, 0x41),
        (true, false) => rgb(0xe8, 0xf0, 0xfe),
        (false, true) => rgb(0x2a, 0x2a, 0x2a),
        (false, false) => rgb(0xff, 0xff, 0xff),
    };
    let text_color = match (user, dark) {
        (true, true) => rgb(0xe6, 0xe6, 0xe6),
        (false, true) => rgb(0xcc, 0xcc, 0xcc),
        _ => rgb(0x1a, 0x1a, 0x1a),
    };
    let (left, top, right, bottom) = (area.left + MARGIN, area.top + 4, area.right - MARGIN, area.bottom - 4);
    if right <= left || bottom <= top {
        return;
    }
    let outline = |brush: HGDIOBJ, pen_color: COLORREF| unsafe {
        let pen = CreatePen(PS_SOLID, 1, pen_color);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, pen);
        RoundRect(dc, left, top, right, bottom, RADIUS * 2, RADIUS * 2);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
    };
    unsafe {
        let brush = CreateSolidBrush(fill_color);
        outline(brush, fill_color);
        DeleteObject(brush);
        if !user && !dark {
            outline(GetStockObject(NULL_BRUSH), rgb(0xe0, 0xe0, 0xe0));
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, text_color);
    }
    let mut text = RECT { left: left + PAD_X, top: top + PAD_Y, right: right - PAD_X, bottom: bottom - PAD_Y };
    if user {
        plain(dc, &mut text, &bubble.text, 0);
    } else {
        draw_markdown(dc, text, document, dark, view_bottom);
    }
}

fn client_rect(hwnd: HWND) -> RECT {
    let mut client: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut client) };
    client
}

fn dialog_font(list: HWND) -> HGDIOBJ {
    unsafe { SendMessageW(GetParent(list), WM_GETFONT, 0, 0) as HGDIOBJ }
}

fn paint(list: HWND, dc: HDC) {
    let client = client_rect(list);
    if client.right <= 0 || client.bottom <= 0 {
        return;
    }
    let font = dialog_font(list);
    unsafe {
        let buffer = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, client.right, client.bottom);
        let previous = if buffer.is_null() || bitmap.is_null() { null_mut() } else { SelectObject(buffer, bitmap) };
        let target = if previous.is_null() { dc } else { buffer };
        let old_font = SelectObject(target, font);
        with_view(|bubbles, dark| {
            fill(target, &client, if dark { rgb(0x1e, 0x1e, 0x1e) } else { rgb(0xf0, 0xf0, 0xf0) });
            VIEW.with_borrow(|view| {
                let first = view.bottoms.partition_point(|&bottom| bottom <= view.position);
                for (index, bubble) in bubbles.iter().enumerate().take(view.bottoms.len()).skip(first) {
                    let top = if index == 0 { 0 } else { view.bottoms[index - 1] } - view.position;
                    if top >= client.bottom {
                        break;
                    }
                    let bottom = view.bottoms[index] - view.position;
                    let area = RECT { left: 0, top, right: client.right, bottom };
                    draw_bubble(target, area, bubble, &view.documents[index], dark, client.bottom);
                }
            });
        });
        SelectObject(target, old_font);
        if !previous.is_null() {
            BitBlt(dc, 0, 0, client.right, client.bottom, buffer, 0, 0, SRCCOPY);
            SelectObject(buffer, previous);
        }
        DeleteObject(bitmap);
        DeleteDC(buffer);
    }
}

/// Re-measures from `first_changed` down and keeps a view at the end pinned there.
pub fn refresh(list: HWND, first_changed: usize, follow_end: bool) {
    let client = client_rect(list);
    let font = dialog_font(list);
    let dc = unsafe { GetDC(list) };
    let old_font = unsafe { SelectObject(dc, font) };
    let info = with_view(|bubbles, _| {
        VIEW.with_borrow_mut(|view| {
            let at_end = follow_end || view.position == view.limit;
            let first = first_changed.min(view.bottoms.len()).min(bubbles.len());
            view.bottoms.truncate(first);
            view.documents.resize_with(bubbles.len(), Document::default);
            let mut bottom = view.bottoms.last().copied().unwrap_or(0);
            for (bubble, document) in bubbles.iter().zip(&mut view.documents).skip(first) {
                bottom += bubble_height(dc, bubble, document, client.right);
                view.bottoms.push(bottom);
            }
            view.limit = (bottom - client.bottom).max(0);
            view.position = if at_end { view.limit } else { view.position.clamp(0, view.limit) };
            let mut info: SCROLLINFO = unsafe { std::mem::zeroed() };
            info.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
            info.fMask = SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL;
            info.nMax = (bottom - 1).max(0);
            info.nPage = client.bottom.max(1) as u32;
            info.nPos = view.position;
            info
        })
    });
    unsafe {
        SelectObject(dc, old_font);
        ReleaseDC(list, dc);
        SetScrollInfo(list, SB_VERT, &info, 1);
        InvalidateRect(list, null(), 0);
    }
}

fn scroll_to(list: HWND, target: impl FnOnce(i32, i32) -> i32) {
    let moved = VIEW.with_borrow_mut(|view| {
        let position = target(view.position, view.limit).clamp(0, view.limit);
        (position != std::mem::replace(&mut view.position, position)).then_some(position)
    });
    if let Some(position) = moved {
        unsafe {
            SetScrollPos(list, SB_VERT, position, 1);
            InvalidateRect(list, null(), 0);
        }
    }
}

fn bubble_at(y: i32) -> Option<usize> {
    VIEW.with_borrow(|view| {
        if y < 0 {
            return None;
        }
        let index = view.bottoms.partition_point(|&bottom| bottom <= y + view.position);
        (index < view.bottoms.len()).then_some(index)
    })
}

/// The bubble text with the CRLF line ends that edit controls and the clipboard expect.
fn bubble_text(index: usize) -> Option<String> {
    with_view(|bubbles, _| bubbles.get(index).map(|bubble| bubble.text.replace('\n', "\r\n")))
        .filter(|text| !text.is_empty())
}

fn copy(owner: HWND, text: &str) {
    let text = wide(text);
    unsafe {
        if OpenClipboard(owner) == 0 {
            return;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if !memory.is_null() {
            let target = GlobalLock(memory).cast::<u16>();
            if !target.is_null() {
                target.copy_from_nonoverlapping(text.as_ptr(), text.len());
                GlobalUnlock(memory);
                SetClipboardData(u32::from(CF_UNICODETEXT), memory);
            }
        }
        CloseClipboard();
    }
    set_status("Message copied to clipboard.");
}

fn context_menu(list: HWND, screen: POINT) {
    let mut point = screen;
    unsafe { ScreenToClient(list, &mut point) };
    let Some(index) = bubble_at(point.y) else { return };
    let dialog = unsafe { GetParent(list) };
    let command = unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, COPY_COMMAND as usize, wide("Copy Message").as_ptr());
        let command =
            TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, screen.x, screen.y, 0, dialog, null());
        DestroyMenu(menu);
        command
    };
    if command == COPY_COMMAND {
        if let Some(text) = bubble_text(index) {
            copy(dialog, &text);
        }
    }
}

unsafe extern "system" fn message_dialog(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    guard(0, || unsafe {
        match message {
            WM_INITDIALOG => {
                let text = &*(lparam as *const String);
                let title: String = text.chars().take(40).collect();
                SetWindowTextW(hwnd, wide(&title).as_ptr());
                SetDlgItemTextW(hwnd, IDC_VIEWMSG_TEXT as i32, wide(text).as_ptr());
                1
            }
            WM_COMMAND => {
                let command = (wparam & 0xFFFF) as i32;
                if command == IDOK || command == IDCANCEL {
                    EndDialog(hwnd, command as isize);
                    return 1;
                }
                0
            }
            _ => 0,
        }
    })
}

fn open_message(list: HWND, index: usize) {
    let Some(text) = bubble_text(index) else { return };
    unsafe {
        DialogBoxParamW(
            instance(),
            IDD_VIEWMSG_DIALOG as usize as *const u16,
            GetParent(list),
            Some(message_dialog),
            &text as *const String as LPARAM,
        );
    }
}

unsafe extern "system" fn view_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    guard(0, || unsafe {
        let x = i32::from(lparam as i16);
        let y = i32::from((lparam >> 16) as i16);
        match message {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut paint_info: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut paint_info);
                // EndPaint must run even if drawing panics, or WM_PAINT repeats forever.
                guard((), || paint(hwnd, dc));
                EndPaint(hwnd, &paint_info);
                0
            }
            WM_PRINTCLIENT => {
                paint(hwnd, wparam as HDC);
                0
            }
            WM_VSCROLL => {
                let page = client_rect(hwnd).bottom;
                let action = (wparam & 0xFFFF) as i32;
                let mut track: SCROLLINFO = std::mem::zeroed();
                track.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
                track.fMask = SIF_TRACKPOS;
                let tracked = GetScrollInfo(hwnd, SB_VERT, &mut track) != 0;
                scroll_to(hwnd, |position, limit| match action {
                    SB_LINEUP => position - 24,
                    SB_LINEDOWN => position + 24,
                    SB_PAGEUP => position - page,
                    SB_PAGEDOWN => position + page,
                    SB_TOP => 0,
                    SB_BOTTOM => limit,
                    SB_THUMBTRACK | SB_THUMBPOSITION if tracked => track.nTrackPos,
                    _ => position,
                });
                0
            }
            WM_MOUSEWHEEL => {
                let mut lines = 3u32;
                SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&mut lines as *mut u32).cast(), 0);
                let step = if lines == WHEEL_PAGESCROLL { client_rect(hwnd).bottom } else { 20 * lines as i32 };
                let delta = i32::from((wparam >> 16) as i16);
                scroll_to(hwnd, |position, _| position - delta * step / WHEEL_DELTA as i32);
                0
            }
            WM_LBUTTONDOWN => {
                SetFocus(hwnd);
                0
            }
            WM_LBUTTONDBLCLK => {
                if let Some(index) = bubble_at(y) {
                    open_message(hwnd, index);
                }
                0
            }
            WM_CONTEXTMENU => {
                context_menu(hwnd, POINT { x, y });
                0
            }
            WM_GETDLGCODE => DLGC_WANTARROWS as LRESULT,
            WM_KEYDOWN if wparam == usize::from(VK_UP) || wparam == usize::from(VK_DOWN) => {
                let action = if wparam == usize::from(VK_UP) { SB_LINEUP } else { SB_LINEDOWN };
                SendMessageW(hwnd, WM_VSCROLL, action as WPARAM, 0);
                0
            }
            _ => DefSubclassProc(hwnd, message, wparam, lparam),
        }
    })
}

pub fn attach(list: HWND) {
    // A new panel starts at the top with nothing measured.
    VIEW.with_borrow_mut(|view| *view = View::default());
    unsafe { SetWindowSubclass(list, Some(view_proc), 0, 0) };
}

pub fn detach(list: HWND) {
    unsafe { RemoveWindowSubclass(list, Some(view_proc), 0) };
}
