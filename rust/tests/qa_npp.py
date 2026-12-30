"""Acceptance run against a portable Notepad++ with both plugins installed.

Run from the repository root:  py rust/tests/qa_npp.py
Needs build/verify/NppAIChat.dll (C++) and rust/target/release/NppAIChatRust.dll.
"""
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path
import shutil
import subprocess
import time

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


def check_settings(npp):
    cpp_ini = QA / "plugins/Config/NppAIChat.ini"
    before = cpp_ini.read_bytes() if cpp_ini.exists() else None
    npp.configure(temperature="1.25", system_prompt="第一行\r\n第二行 😀")
    saved = read_ini()
    assert "Temperature=125" in saved and "第一行\\r\\n第二行 😀" in saved, saved
    assert (cpp_ini.read_bytes() if cpp_ini.exists() else None) == before
    print("settings: decimal temperature and multi-line prompt saved; C++ ini untouched")


def main():
    build_portable()
    npp = Notepad()
    try:
        check_skeleton(npp)
        check_settings(npp)
        npp.close()
        print("Notepad++ closed cleanly")
    finally:
        npp.kill()


if __name__ == "__main__":
    main()
