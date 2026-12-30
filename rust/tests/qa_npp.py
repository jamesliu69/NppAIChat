"""Acceptance run against a portable Notepad++ with both plugins installed.

Run from the repository root:  py rust/tests/qa_npp.py
Needs build/verify/NppAIChat.dll (C++) and rust/target/release/NppAIChatRust.dll.
"""
import ctypes as c
from ctypes import wintypes as w
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import shutil
import struct
import subprocess
import threading
import time
import zlib

ROOT = Path(__file__).resolve().parents[2]
QA = ROOT / "build/qa-rust"
INSTALLED = Path(r"C:\Program Files\Notepad++")
DLLS = {
    "NppAIChat": ROOT / "build/verify/NppAIChat.dll",
    "NppAIChatRust": ROOT / "rust/target/release/NppAIChatRust.dll",
}

WM_CLOSE, WM_COMMAND, GWLP_HINSTANCE, MF_BYPOSITION = 0x10, 0x111, -6, 0x400
CHAT, INPUT, SEND, INSERT, STATUS = 1001, 1002, 1003, 1005, 1006
ENDPOINT, MODEL, APIKEY, SYSPROMPT, TEMPERATURE = 1010, 1011, 1012, 1013, 1014
BM_CLICK, WM_SETTEXT, WM_GETTEXT, GWL_STYLE, ES_NUMBER, IDOK = 0xF5, 0xC, 0xD, -16, 0x2000, 1
CLEAR, IMAGE, WM_KEYDOWN, VK_RETURN = 1004, 1007, 0x100, 0x0D
WM_PASTE, SCI_GOTOPOS = 0x302, 2025
WM_CHAR, SCI_CLEARALL, SCI_SETCODEPAGE = 0x102, 2004, 2037
SCI_GETLENGTH, SCI_GETCHARAT, SCI_SELECTALL = 2006, 2007, 2013
SCI_GETCURRENTPOS = 2008
WM_CONTEXTMENU, WM_VSCROLL, WM_LBUTTONDBLCLK, VK_DOWN, VIEW_TEXT = 0x7B, 0x115, 0x203, 0x28, 1020
SB_LINEUP, SB_LINEDOWN, SB_TOP = 0, 1, 6

u = c.WinDLL("user32", use_last_error=True)
k = c.WinDLL("kernel32", use_last_error=True)
ENUM = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
u.GetMenu.restype = w.HMENU
u.GetMenu.argtypes = (w.HWND,)
u.GetSubMenu.restype = w.HMENU
u.GetSubMenu.argtypes = (w.HMENU, c.c_int)
u.GetMenuItemCount.argtypes = (w.HMENU,)
u.GetMenuItemID.argtypes = (w.HMENU, c.c_int)
u.GetMenuStringW.argtypes = (w.HMENU, w.UINT, w.LPWSTR, c.c_int, w.UINT)
u.GetWindowLongPtrW.restype = c.c_ssize_t
u.GetWindowLongPtrW.argtypes = (w.HWND, c.c_int)
u.GetDlgItem.restype = w.HWND
u.GetDlgItem.argtypes = (w.HWND, c.c_int)
u.SendMessageW.restype = c.c_ssize_t
u.SendMessageW.argtypes = (w.HWND, w.UINT, w.WPARAM, w.LPARAM)
u.PostMessageW.argtypes = (w.HWND, w.UINT, w.WPARAM, w.LPARAM)
u.GetWindowLongW.argtypes = (w.HWND, c.c_int)


class ModuleEntry(c.Structure):
    _fields_ = [("dwSize", w.DWORD), ("th32ModuleID", w.DWORD), ("th32ProcessID", w.DWORD),
                ("GlblcntUsage", w.DWORD), ("ProccntUsage", w.DWORD), ("modBaseAddr", c.c_void_p),
                ("modBaseSize", w.DWORD), ("hModule", w.HMODULE), ("szModule", w.WCHAR * 256),
                ("szExePath", w.WCHAR * 260)]


k.CreateToolhelp32Snapshot.restype = w.HANDLE
k.Module32FirstW.argtypes = k.Module32NextW.argtypes = (w.HANDLE, c.POINTER(ModuleEntry))
k.CloseHandle.argtypes = (w.HANDLE,)


def until(test, seconds=10):
    deadline = time.time() + seconds
    while True:
        result = test()
        if result:
            return result
        if time.time() > deadline:
            raise AssertionError("timed out: " + test.__name__)
        time.sleep(0.1)


def windows(parent=None):
    found = []
    callback = ENUM(lambda hwnd, _: found.append(hwnd) or True)
    if parent is None:
        u.EnumWindows(callback, 0)
    else:
        u.EnumChildWindows(parent, callback, 0)
    return found


def class_name(hwnd):
    buffer = c.create_unicode_buffer(100)
    u.GetClassNameW(hwnd, buffer, len(buffer))
    return buffer.value


def commands(menu, path=()):
    for i in range(u.GetMenuItemCount(menu)):
        buffer = c.create_unicode_buffer(256)
        u.GetMenuStringW(menu, i, buffer, len(buffer), MF_BYPOSITION)
        label = buffer.value.split("\t")[0].replace("&", "")
        sub = u.GetSubMenu(menu, i)
        if sub:
            yield from commands(sub, path + (label,))
        else:
            yield path + (label,), u.GetMenuItemID(menu, i), buffer.value


def text(hwnd):
    buffer = c.create_unicode_buffer(8192)
    u.SendMessageW(hwnd, WM_GETTEXT, len(buffer), c.addressof(buffer))
    return buffer.value


def set_text(hwnd, value):
    buffer = c.create_unicode_buffer(value)
    u.SendMessageW(hwnd, WM_SETTEXT, 0, c.addressof(buffer))


def build_portable():
    shutil.rmtree(QA, ignore_errors=True)
    (QA / "plugins/Config").mkdir(parents=True)
    for name in ("notepad++.exe", "SciLexer.dll", "langs.model.xml", "stylers.model.xml"):
        if (INSTALLED / name).exists():
            shutil.copy2(INSTALLED / name, QA / name)
    (QA / "doLocalConf.xml").touch()
    for name, dll in DLLS.items():
        (QA / "plugins" / name).mkdir()
        shutil.copy2(dll, QA / "plugins" / name / f"{name}.dll")
    (QA / "sample.txt").write_bytes(b"")


class Notepad:
    def __init__(self):
        # This Notepad++ build fail-fasts on -noSession and -nosplash; a fresh portable folder has no session anyway.
        self.app = subprocess.Popen(
            [str(QA / "notepad++.exe"), "-multiInst", str(QA / "sample.txt")], cwd=QA)
        self.main = until(self._main_window, 20)

    def _main_window(self):
        for hwnd in windows():
            pid = w.DWORD()
            u.GetWindowThreadProcessId(hwnd, c.byref(pid))
            if pid.value == self.app.pid and class_name(hwnd) == "Notepad++":
                return hwnd

    def module(self, name):
        snapshot = k.CreateToolhelp32Snapshot(0x8, self.app.pid)
        entry = ModuleEntry()
        entry.dwSize = c.sizeof(entry)
        try:
            more = k.Module32FirstW(snapshot, c.byref(entry))
            while more:
                if entry.szModule.lower() == name.lower():
                    return entry.modBaseAddr
                more = k.Module32NextW(snapshot, c.byref(entry))
        finally:
            k.CloseHandle(snapshot)

    def command(self, plugin, label):
        def find():
            for path, command, raw in commands(u.GetMenu(self.main)):
                if path[-2:] == (plugin, label):
                    return command, raw
        return until(find)

    def run(self, plugin, label):
        u.PostMessageW(self.main, WM_COMMAND, self.command(plugin, label)[0], 0)

    def panel(self, plugin):
        """The visible chat dialog owned by one plugin's DLL; both use the same control IDs."""
        def find():
            base = self.module(f"{plugin}.dll")
            tops = windows()
            for hwnd in windows(self.main) + [child for top in tops for child in windows(top)] + tops:
                if (u.GetDlgItem(hwnd, CHAT) and u.GetDlgItem(hwnd, SEND) and u.IsWindowVisible(hwnd)
                        and u.GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) == base):
                    return {i: u.GetDlgItem(hwnd, i) for i in (CHAT, INPUT, SEND, INSERT, STATUS)} | {0: hwnd}
        return until(find)

    def dialog(self, title):
        def find():
            for hwnd in windows():
                pid = w.DWORD()
                u.GetWindowThreadProcessId(hwnd, c.byref(pid))
                if pid.value == self.app.pid and text(hwnd) == title:
                    return hwnd
        return until(find)

    def configure(self, **fields):
        """Fills the Rust settings dialog and presses OK."""
        self.run("NppAIChatRust", "Configure AI...")
        dialog = self.dialog("AI Chat Configuration (Rust)")
        assert not u.GetWindowLongW(u.GetDlgItem(dialog, TEMPERATURE), GWL_STYLE) & ES_NUMBER
        ids = {"endpoint": ENDPOINT, "model": MODEL, "api_key": APIKEY, "system_prompt": SYSPROMPT,
               "temperature": TEMPERATURE}
        for name, value in fields.items():
            set_text(u.GetDlgItem(dialog, ids[name]), value)
        u.PostMessageW(u.GetDlgItem(dialog, IDOK), BM_CLICK, 0, 0)
        until(lambda: not u.IsWindow(dialog))

    def close(self):
        u.PostMessageW(self.main, WM_CLOSE, 0, 0)
        assert self.app.wait(timeout=15) == 0, f"Notepad++ exit code {self.app.returncode}"

    def kill(self):
        if self.app.poll() is None:
            self.app.terminate()
            self.app.wait(timeout=5)


def check_skeleton(npp):
    _, raw_cpp = npp.command("NppAIChat", "Toggle AI Chat Panel")
    _, raw_rust = npp.command("NppAIChatRust", "Toggle AI Chat Panel")
    assert raw_cpp.endswith("Ctrl+Shift+F12"), raw_cpp
    assert raw_rust.endswith("Ctrl+Shift+F11"), raw_rust
    for label in ("Send Selection to AI", "Configure AI...", "Configure Toggle Shortcut..."):
        npp.command("NppAIChatRust", label)
    npp.run("NppAIChatRust", "Toggle AI Chat Panel")
    ids = npp.panel("NppAIChatRust")
    assert all(ids.values()), ids
    print("skeleton: both menus, both shortcuts, Rust panel opens")


def read_ini():
    path = QA / "plugins/Config/NppAIChatRust.ini"
    return path.read_text(encoding="utf-16") if path.exists() else ""


PROMPT = "第一行\r\n第二行 😀 \"q\" " + "長" * 9000


def check_settings(npp):
    cpp_ini = QA / "plugins/Config/NppAIChat.ini"
    before = cpp_ini.read_bytes() if cpp_ini.exists() else None
    npp.configure(temperature="1.25", system_prompt=PROMPT)
    saved = read_ini()
    assert "Temperature=125" in saved and "第一行\\r\\n第二行 😀" in saved, saved
    assert (cpp_ini.read_bytes() if cpp_ini.exists() else None) == before
    print("settings: decimal temperature and multi-line prompt saved; C++ ini untouched")


class MockServer:
    """OpenAI-compatible endpoint; each request takes the next queued reply."""

    def __init__(self, port=0):
        self.requests, self.replies = [], []
        mock = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.rfile.read(int(self.headers["Content-Length"]))
                mock.requests.append((self.path, dict(self.headers), json.loads(body)))
                status, chunks, delay = mock.replies.pop(0)
                self.send_response(status)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                try:
                    for chunk in chunks:
                        time.sleep(delay)
                        self.wfile.write(chunk)
                        self.wfile.flush()
                except OSError:
                    pass

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.endpoint = f"http://127.0.0.1:{self.server.server_address[1]}/v1"

    def reply(self, *texts, status=200, delay=0):
        chunks = [("data: " + json.dumps({"choices": [{"delta": {"content": t}}]}, separators=(",", ":")) + "\n\n").encode() for t in texts]
        self.replies.append((status, chunks + [b"data: [DONE]\n\n"], delay))


def editor_text(npp):
    view = next(h for h in windows(npp.main) if class_name(h) == "Scintilla" and u.IsWindowVisible(h))
    length = u.SendMessageW(view, SCI_GETLENGTH, 0, 0)
    return view, bytes(u.SendMessageW(view, SCI_GETCHARAT, i, 0) & 0xFF for i in range(length)).decode()


def send(ids, prompt, enter=False):
    # A status left from the previous turn must not satisfy the next wait.
    set_text(ids[STATUS], "")
    set_text(ids[INPUT], prompt)
    if enter:
        u.PostMessageW(ids[INPUT], WM_KEYDOWN, VK_RETURN, 0x001C0001)
    else:
        u.PostMessageW(ids[SEND], BM_CLICK, 0, 0)


def wait_status(ids, expected):
    def status():
        return text(ids[STATUS]) == expected
    try:
        until(status)
    except AssertionError:
        raise AssertionError(f"status is {text(ids[STATUS])!r}, expected {expected!r}")


def check_chat(npp, server):
    ids = npp.panel("NppAIChatRust")
    npp.configure(endpoint=server.endpoint, api_key="", system_prompt="be brief", model="m1")

    server.replies.append((401, [b"nope"], 0))
    send(ids, "first")
    wait_status(ids, "Request failed.")
    assert not u.IsWindowEnabled(ids[INSERT]) and u.IsWindowEnabled(ids[SEND])
    path, headers, payload = server.requests[-1]
    assert path == "/v1/chat/completions" and "Authorization" not in headers, (path, headers)
    assert payload["messages"][0] == {"role": "system", "content": "be brief"}

    server.reply("Verified ", "回覆")
    send(ids, "second", enter=True)
    wait_status(ids, "Ready.")
    assert u.IsWindowEnabled(ids[INSERT]) and text(ids[INPUT]) == ""
    u.PostMessageW(ids[INSERT], BM_CLICK, 0, 0)
    until(lambda: editor_text(npp)[1] == "Verified 回覆")

    # A new model applies without restarting, and the selection is sent as context.
    npp.configure(model="m2")
    u.SendMessageW(editor_text(npp)[0], SCI_SELECTALL, 0, 0)
    server.reply("ok")
    send(ids, "explain")
    wait_status(ids, "Ready.")
    payload = server.requests[-1][2]
    assert payload["model"] == "m2"
    assert payload["messages"][-1]["content"] == "[Code context]:\n```\nVerified 回覆\n```\n\nexplain"
    npp.configure(system_prompt=PROMPT)
    u.PostMessageW(u.GetDlgItem(ids[0], CLEAR), BM_CLICK, 0, 0)
    wait_status(ids, "Chat cleared.")
    print("chat: error status, Enter to send, streaming, insert, live settings, selection context, clear")


g = c.WinDLL("gdi32", use_last_error=True)
u.GetDC.restype = w.HDC
u.GetDC.argtypes = (w.HWND,)
u.ReleaseDC.argtypes = (w.HWND, w.HDC)
u.PrintWindow.argtypes = (w.HWND, w.HDC, w.UINT)
u.GetClientRect.argtypes = (w.HWND, c.POINTER(w.RECT))
u.RedrawWindow.argtypes = (w.HWND, c.c_void_p, w.HRGN, w.UINT)
u.GetGuiResources.argtypes = (w.HANDLE, w.DWORD)
u.GetClipboardData.restype = w.HANDLE
u.SetClipboardData.argtypes = (w.UINT, w.HANDLE)
g.CreateCompatibleDC.restype = w.HDC
g.CreateCompatibleDC.argtypes = (w.HDC,)
g.CreateCompatibleBitmap.restype = w.HBITMAP
g.CreateCompatibleBitmap.argtypes = (w.HDC, c.c_int, c.c_int)
g.SelectObject.restype = w.HGDIOBJ
g.SelectObject.argtypes = (w.HDC, w.HGDIOBJ)
g.DeleteObject.argtypes = (w.HGDIOBJ,)
g.DeleteDC.argtypes = (w.HDC,)
g.GetDIBits.argtypes = (w.HDC, w.HBITMAP, w.UINT, w.UINT, c.c_void_p, c.c_void_p, w.UINT)
k.GlobalAlloc.restype = k.GlobalLock.restype = c.c_void_p
k.GlobalAlloc.argtypes = (w.UINT, c.c_size_t)
k.GlobalLock.argtypes = k.GlobalUnlock.argtypes = (c.c_void_p,)


def capture(hwnd):
    """The window's client pixels as (width, height, BGRA bytes)."""
    rect = w.RECT()
    u.GetClientRect(hwnd, c.byref(rect))
    width, height = rect.right, rect.bottom
    screen = u.GetDC(None)
    memory = g.CreateCompatibleDC(screen)
    bitmap = g.CreateCompatibleBitmap(screen, width, height)
    previous = g.SelectObject(memory, bitmap)
    u.PrintWindow(hwnd, memory, 1)
    g.SelectObject(memory, previous)
    header = c.create_string_buffer(struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0), 44)
    pixels = c.create_string_buffer(width * height * 4)
    g.GetDIBits(memory, bitmap, 0, height, pixels, header, 0)
    g.DeleteObject(bitmap)
    g.DeleteDC(memory)
    u.ReleaseDC(None, screen)
    return width, height, pixels.raw


def capture_child(parent, child):
    """A child's client area cut out of the parent: PrintWindow on a STATIC alone comes back black."""
    width, _, pixels = capture(parent)
    origin, corner, size = w.POINT(), w.POINT(), w.RECT()
    u.ClientToScreen(parent, c.byref(origin))
    u.ClientToScreen(child, c.byref(corner))
    u.GetClientRect(child, c.byref(size))
    x, y = corner.x - origin.x, corner.y - origin.y
    rows = [pixels[(row * width + x) * 4:(row * width + x + size.right) * 4] for row in range(y, y + size.bottom)]
    return size.right, size.bottom, b"".join(rows)


def save_png(path, image):
    width, height, bgra = image
    rows = b"".join(
        b"\0" + b"".join(bgra[i + 2:i + 3] + bgra[i + 1:i + 2] + bgra[i:i + 1]
                         for i in range(y * width * 4, (y + 1) * width * 4, 4))
        for y in range(height))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def clipboard_text(replace=None):
    until(lambda: u.OpenClipboard(None))
    try:
        if replace is not None:
            u.EmptyClipboard()
            data = (replace + "\0").encode("utf-16le")
            handle = k.GlobalAlloc(2, len(data))
            c.memmove(k.GlobalLock(handle), data, len(data))
            k.GlobalUnlock(handle)
            u.SetClipboardData(13, handle)
            return replace
        handle = u.GetClipboardData(13)
        if not handle:
            return ""
        value = c.wstring_at(k.GlobalLock(handle))
        k.GlobalUnlock(handle)
        return value
    finally:
        u.CloseClipboard()


MARKDOWN = ("# 標題 Heading\n\n一般文字 **粗體** 和 `inline code`，加上 emoji 😀。\n"
            "- 清單項目很長很長很長很長很長很長很長很長很長很長很長很長，需要換行並縮排\n2. second item\n"
            "```\nfn main() {\n    println!(\"hi\");\n}\n```\n" + "https://example.com/" + "a" * 120)


def show_markdown(npp, server):
    ids = npp.panel("NppAIChatRust")
    server.reply(MARKDOWN)
    send(ids, "使用者的問題 user question")
    wait_status(ids, "Ready.")
    return ids


def check_bubbles(npp, server):
    ids = show_markdown(npp, server)
    chat = ids[CHAT]
    image = capture_child(ids[0], chat)
    colors = {image[2][i:i + 3] for i in range(0, len(image[2]), 4)}
    assert len(colors) > 10, f"chat view looks blank: {len(colors)} colors"
    save_png(QA / "chat-light.png", image)

    u.SendMessageW(chat, WM_VSCROLL, SB_TOP, 0)
    u.PostMessageW(chat, WM_LBUTTONDBLCLK, 1, (15 << 16) | 40)
    dialog = npp.dialog("使用者的問題 user question")
    assert text(u.GetDlgItem(dialog, VIEW_TEXT)) == "使用者的問題 user question"
    u.PostMessageW(u.GetDlgItem(dialog, IDOK), BM_CLICK, 0, 0)
    until(lambda: not u.IsWindow(dialog))

    previous = clipboard_text()
    try:
        clipboard_text("sentinel")
        rect = w.RECT()
        u.GetWindowRect(chat, c.byref(rect))
        u.PostMessageW(chat, WM_CONTEXTMENU, chat, ((rect.top + 15) << 16) | (rect.left + 40))
        time.sleep(0.5)
        u.PostMessageW(ids[0], WM_KEYDOWN, VK_DOWN, 0)
        u.PostMessageW(ids[0], WM_KEYDOWN, VK_RETURN, 0)
        wait_status(ids, "Message copied to clipboard.")
        assert clipboard_text() == "使用者的問題 user question"
    finally:
        clipboard_text(previous)

    process = w.HANDLE(int(npp.app._handle))
    paint = lambda: u.RedrawWindow(chat, None, None, 0x1 | 0x100)
    paint()
    before = u.GetGuiResources(process, 0)
    for i in range(200):
        u.SendMessageW(chat, WM_VSCROLL, SB_LINEUP if i % 40 < 20 else SB_LINEDOWN, 0)
        paint()
    after = u.GetGuiResources(process, 0)
    assert after - before <= 10, f"GDI objects {before} -> {after}"
    print(f"bubbles: painted, open and copy work, GDI objects {before} -> {after}")


def clipboard_bitmap():
    g.CreateBitmap.restype = w.HBITMAP
    g.CreateBitmap.argtypes = (c.c_int, c.c_int, w.UINT, w.UINT, c.c_void_p)
    bitmap = g.CreateBitmap(4, 4, 1, 32, c.create_string_buffer(b"\x80" * 64, 64))
    until(lambda: u.OpenClipboard(None))
    u.EmptyClipboard()
    u.SetClipboardData(2, bitmap)
    u.CloseClipboard()


def check_images(npp, server):
    ids = npp.panel("NppAIChatRust")
    button = u.GetDlgItem(ids[0], IMAGE)
    u.PostMessageW(u.GetDlgItem(ids[0], CLEAR), BM_CLICK, 0, 0)
    wait_status(ids, "Chat cleared.")
    previous = clipboard_text()
    try:
        clipboard_text("plain paste")
        set_text(ids[INPUT], "")
        u.SendMessageW(ids[INPUT], WM_PASTE, 0, 0)
        assert text(ids[INPUT]) == "plain paste"

        clipboard_bitmap()
        u.PostMessageW(ids[INPUT], WM_PASTE, 0, 0)
        wait_status(ids, "Attached: Clipboard image.png")
        assert text(button) == "&Remove"
        u.PostMessageW(button, BM_CLICK, 0, 0)
        wait_status(ids, "Image removed.")
        assert text(button) == "Add I&mage"

        for expected in ("Attached: Clipboard image.png", "2 images attached.", "3 images attached.",
                         "Select up to 3 images."):
            set_text(ids[STATUS], "")
            u.PostMessageW(ids[INPUT], WM_PASTE, 0, 0)
            wait_status(ids, expected)

        u.SendMessageW(editor_text(npp)[0], SCI_GOTOPOS, 0, 0)
        server.reply("I see three images")
        send(ids, "what is this")
        wait_status(ids, "Ready.")
        parts = server.requests[-1][2]["messages"][-1]["content"]
        assert parts[0] == {"type": "text", "text": "what is this"}, parts[0]
        urls = [part["image_url"]["url"] for part in parts[1:]]
        assert len(urls) == 3 and all(url.startswith("data:image/png;base64,iVBOR") for url in urls), urls[:1]
        assert text(button) == "Add I&mage"
    finally:
        clipboard_text(previous)
    print("images: paste, remove, three-image limit, sent as PNG data URLs; text paste unchanged")


def bubble_text(npp, ids, y):
    """The full text of the bubble at height y, read from its message dialog."""
    u.SendMessageW(ids[CHAT], WM_VSCROLL, SB_TOP, 0)
    before = set(windows())
    u.PostMessageW(ids[CHAT], WM_LBUTTONDBLCLK, 1, (y << 16) | 40)

    def message_dialog():
        return next((h for h in windows() if h not in before and u.GetDlgItem(h, VIEW_TEXT)), None)
    dialog = until(message_dialog)
    value = text(u.GetDlgItem(dialog, VIEW_TEXT))
    u.PostMessageW(u.GetDlgItem(dialog, IDOK), BM_CLICK, 0, 0)
    until(lambda: not u.IsWindow(dialog))
    return value


def clear(ids):
    u.PostMessageW(u.GetDlgItem(ids[0], CLEAR), BM_CLICK, 0, 0)
    wait_status(ids, "Chat cleared.")


def check_long_reply(npp, server):
    """A long streamed reply must leave mouse and keyboard responsive and arrive whole."""
    ids = npp.panel("NppAIChatRust")
    clear(ids)
    view = editor_text(npp)[0]
    u.SendMessageW(view, SCI_CLEARALL, 0, 0)
    for _ in range(60):
        u.SendMessageW(view, WM_CHAR, ord("x"), 1)
    chunks = [("字" if i % 40 else "\n") for i in range(1, 3001)]
    server.reply(*chunks, delay=0.005)
    send(ids, "long")
    start, worst, position = time.time(), 0.0, 0
    while text(ids[STATUS]) != "Ready.":
        assert time.time() - start < 30, f"still streaming after 30s, worst stall {worst:.2f}s"
        # A posted message waits behind every queued chat event, as mouse and keys do.
        position = position % 50 + 1
        posted = time.time()
        u.PostMessageW(view, SCI_GOTOPOS, position, 0)
        until(lambda: u.SendMessageW(view, SCI_GETCURRENTPOS, 0, 0) == position, 30)
        worst = max(worst, time.time() - posted)
        time.sleep(0.1)
    done = time.time() - start

    chat = ids[CHAT]
    started = time.time()
    for i in range(40):
        u.SendMessageW(chat, WM_VSCROLL, SB_LINEUP if i < 20 else SB_LINEDOWN, 0)
        u.RedrawWindow(chat, None, None, 0x1 | 0x100)
    scroll = (time.time() - started) / 40

    numbers = f"done in {done:.1f}s, worst stall {worst:.2f}s, scroll step {scroll * 1000:.0f}ms"
    assert worst < 0.5 and scroll < 0.03, numbers
    shown, expected = bubble_text(npp, ids, 65).replace("\r\n", "\n"), "".join(chunks)
    assert shown == expected, f"{len(shown)} of {len(expected)} chars shown"
    u.SendMessageW(view, SCI_CLEARALL, 0, 0)
    print(f"long reply: {numbers}, all text kept")


def check_clear_while_streaming(npp, server):
    ids = npp.panel("NppAIChatRust")
    clear(ids)
    requests = len(server.requests)
    server.reply("OLD1 ", "OLD2 ", "OLD3 ", delay=0.4)
    send(ids, "slow")
    until(lambda: len(server.requests) > requests)
    time.sleep(0.6)
    clear(ids)
    server.reply("NEW")
    send(ids, "fast")
    wait_status(ids, "Ready.")
    time.sleep(1.5)
    assert bubble_text(npp, ids, 65) == "NEW"
    print("clear while streaming: stale chunks never reach the new reply")


def check_big5(npp, server):
    ids = npp.panel("NppAIChatRust")
    clear(ids)
    view = editor_text(npp)[0]
    u.SendMessageW(view, SCI_SETCODEPAGE, 950, 0)
    u.SendMessageW(view, SCI_CLEARALL, 0, 0)
    for character in "中文":
        u.SendMessageW(view, WM_CHAR, ord(character), 1)

    def raw():
        length = u.SendMessageW(view, SCI_GETLENGTH, 0, 0)
        return bytes(u.SendMessageW(view, SCI_GETCHARAT, i, 0) & 0xFF for i in range(length))
    assert raw() == "中文".encode("big5"), raw()
    u.SendMessageW(view, SCI_SELECTALL, 0, 0)
    server.reply("回覆")
    send(ids, "what")
    wait_status(ids, "Ready.")
    content = server.requests[-1][2]["messages"][-1]["content"]
    assert content == "[Code context]:\n```\n中文\n```\n\nwhat", content
    u.PostMessageW(ids[INSERT], BM_CLICK, 0, 0)
    until(lambda: raw() == "回覆".encode("big5"))
    u.SendMessageW(view, SCI_CLEARALL, 0, 0)
    u.SendMessageW(view, SCI_SETCODEPAGE, 65001, 0)
    print("big5 document: selection sent and reply inserted without mojibake")


def check_menu_commands(npp):
    npp.run("NppAIChatRust", "Send Selection to AI")
    box = npp.dialog("NppAIChatRust")
    u.PostMessageW(box, WM_CLOSE, 0, 0)
    until(lambda: not u.IsWindow(box))
    before = set(windows())
    npp.run("NppAIChatRust", "Configure Toggle Shortcut...")

    def mapper():
        return next((h for h in windows() if h not in before and "hortcut" in text(h)), None)
    dialog = until(mapper)
    u.PostMessageW(dialog, WM_CLOSE, 0, 0)
    until(lambda: not u.IsWindow(dialog))
    print("menu: empty selection warns, shortcut mapper opens")


def check_file_picker(npp, server):
    ids = npp.panel("NppAIChatRust")
    clear(ids)
    button = u.GetDlgItem(ids[0], IMAGE)
    images = QA / "images"
    images.mkdir(exist_ok=True)
    png, jpg = b"\x89PNG\r\n\x1a\n0000", b"\xff\xd8\xff\xe00000"
    for name, data in (("a.png", png), ("測試 b.jpg", jpg), ("c.png", png), ("d.png", png), ("bad.png", b"text")):
        (images / name).write_bytes(data)

    def pick(*names):
        set_text(ids[STATUS], "")
        u.PostMessageW(button, BM_CLICK, 0, 0)
        dialog = npp.dialog("Attach up to 3 images")
        time.sleep(0.5)
        field = u.GetDlgItem(dialog, 0x47C) or u.GetDlgItem(dialog, 0x480)
        value = str(images / names[0]) if len(names) == 1 else " ".join(f'"{images / n}"' for n in names)
        set_text(field, value)
        u.PostMessageW(u.GetDlgItem(dialog, IDOK), BM_CLICK, 0, 0)
        until(lambda: not u.IsWindow(dialog))

    pick("bad.png")
    wait_status(ids, "Select a PNG or JPEG image.")
    assert text(button) == "Add I&mage"
    pick("a.png", "測試 b.jpg", "c.png", "d.png")
    wait_status(ids, "Select up to 3 images.")
    pick("a.png", "測試 b.jpg", "c.png")
    wait_status(ids, "3 images attached.")
    server.reply("ok")
    send(ids, "")
    wait_status(ids, "Ready.")
    urls = [p["image_url"]["url"] for p in server.requests[-1][2]["messages"][-1]["content"]]
    assert sorted(u_.split(";")[0] for u_ in urls) == ["data:image/jpeg", "data:image/png", "data:image/png"], urls
    print("file picker: rejects non-images and a fourth file, sends PNG and JPEG")


def check_both_plugins(npp, rust_server, cpp_server):
    npp.run("NppAIChat", "Toggle AI Chat Panel")
    cpp = npp.panel("NppAIChat")
    cpp_server.reply("from cpp")
    send(cpp, "hello cpp")
    wait_status(cpp, "Ready.")
    npp.run("NppAIChatRust", "Toggle AI Chat Panel")
    npp.run("NppAIChatRust", "Toggle AI Chat Panel")
    rust = npp.panel("NppAIChatRust")
    rust_server.reply("from rust")
    send(rust, "hello rust")
    wait_status(rust, "Ready.")
    assert cpp_server.requests[-1][2]["model"] == "cpp-model"
    assert rust_server.requests[-1][2]["model"] == "m2"
    save_png(QA / "main.png", capture(npp.main))
    print("both plugins: each panel talks to its own endpoint and model")


def check_restart_and_close_while_streaming(server):
    npp = Notepad()
    try:
        npp.run("NppAIChatRust", "Toggle AI Chat Panel")
        ids = npp.panel("NppAIChatRust")
        requests = len(server.requests)
        server.reply("slow ", "slow ", "slow ", "slow ", delay=2)
        send(ids, "after restart")
        until(lambda: len(server.requests) > requests)
        payload = server.requests[-1][2]
        assert payload["model"] == "m2" and payload["messages"][0]["content"] == PROMPT, payload["messages"][0]
        time.sleep(2.5)
        npp.close()
        print("restart keeps settings; closing mid-stream exits cleanly")
    finally:
        npp.kill()


def check_dark_mode(server):
    config = QA / "config.xml"
    xml = config.read_text(encoding="utf-8")
    xml, count = re.subn(r'(<GUIConfig name="DarkMode" enable=)"no"', r'\1"yes"', xml)
    assert count == 1, "config.xml has no DarkMode setting"
    config.write_text(xml, encoding="utf-8")
    npp = Notepad()
    try:
        npp.run("NppAIChatRust", "Toggle AI Chat Panel")
        ids = show_markdown(npp, server)
        image = capture_child(ids[0], ids[CHAT])
        assert image[2][:3] == bytes([0x1E, 0x1E, 0x1E]), image[2][:3]
        save_png(QA / "chat-dark.png", image)
        npp.close()
        print("dark mode: chat view follows Notepad++")
    finally:
        npp.kill()


def main():
    build_portable()
    server = MockServer()
    # The C++ plugin cannot parse a port and rejects an empty key, so it needs port 80.
    cpp_server = MockServer(80)
    (QA / "plugins/Config/NppAIChat.ini").write_text(
        "[NppAIChat]\nEndpoint=http://127.0.0.1/v1\nModel=cpp-model\nApiKey=mock\n")
    npp = Notepad()
    try:
        check_skeleton(npp)
        check_settings(npp)
        check_chat(npp, server)
        check_bubbles(npp, server)
        check_images(npp, server)
        check_file_picker(npp, server)
        check_long_reply(npp, server)
        check_clear_while_streaming(npp, server)
        check_big5(npp, server)
        check_menu_commands(npp)
        check_both_plugins(npp, server, cpp_server)
        npp.close()
        print("Notepad++ closed cleanly")
        check_restart_and_close_while_streaming(server)
        check_dark_mode(server)
    finally:
        npp.kill()


if __name__ == "__main__":
    main()
