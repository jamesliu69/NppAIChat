# NppAIChatRust Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 做出 `NppAIChatRust.dll`：功能與 C++ 版一致、可與 C++ 版同時安裝的 Notepad++ 外掛。

**Architecture:** 純邏輯模組（請求、SSE、網址、設定、Markdown、換行、對話狀態）不碰視窗，用 `cargo test` 測。Win32 模組負責外掛 ABI、對話框、繪圖、WinHTTP、圖片。版面沿用 `src/AIChat.rc`。

**Tech Stack:** Rust 2021、`windows-sys` 0.61、`serde_json` 1、`windres`、Python 3.11（實機驗收，`py` 啟動）。

**Spec:** `docs/superpowers/specs/2026-12-30-npp-ai-chat-rust-design.md`

**行為參考:** `src/*.cpp`、`src/ChatMarkdown.h`。下文沒寫到的行為、顏色、尺寸、文字，一律照抄 C++。

## Global Constraints

- 目標 `x86_64-pc-windows-gnu`，只做 x64。DLL 匯入表不得出現 `libgcc`、`libwinpthread`。
- 依賴只有 `windows-sys`、`serde_json`。
- 名稱：外掛與面板 `NppAIChatRust`；DLL `NppAIChatRust.dll`；設定檔 `NppAIChatRust.ini`，區段 `NppAIChatRust`；預設快捷鍵 `Ctrl+Shift+F11`。
- 模組代碼只能來自自己的 `DllMain`。
- 每個 `extern` 進入點（匯出函式、視窗/子類別程序、執行緒主體）都包在 `ffi::guard` 裡；`panic = "unwind"`。
- C++ 版原始碼只允許改 `src/AIChat.rc`，且改動都在 `#ifdef NPPAICHAT_RUST` 內。
- 版本號 `1.1.0`。
- 指令一律在專案根目錄執行。
- 開工先 `git switch -c feat/rust-port`，每個 Task 結束 commit 一次。

## Review Focus

1. **Big5/ANSI 文件**：選取中文送出、把回應插回去，文字不得變亂碼（Task 6 測 `decode`/`encode`）。C++ 版固定當 UTF-8，這裡刻意不同。
2. **HTTP 200 但內容是錯誤**（JSON 錯誤本文，或串流中途的 `error`）：要看得到錯誤訊息（Task 1、5、6）。
3. **串流中按 Clear 或直接關 Notepad++**：不閃退、舊片段不混入（Task 6 測過期序號；Task 9 實機）。
4. **很長或含中文、emoji 的多行 System Prompt**：重開後一字不差（Task 4）。
5. **網址寫法**：IPv6、大寫 scheme、前後空白、空字串（Task 1）。

## File Structure

```
rust/
  Cargo.toml  build.rs  README.md
  src/
    lib.rs         模組宣告
    request.rs     請求本文            （純）
    sse.rs         SSE 解碼            （純）
    endpoint.rs    網址解析            （純）
    config.rs      Config、預設、跳脫   （純）
    markdown.rs    Markdown 解析       （純）
    layout.rs      換行排版            （純）
    session.rs     對話狀態            （純）
    ffi.rs         guard、寬字串
    sdk.rs         Notepad++/Scintilla 型別與常數、資源 ID
    plugin.rs      DllMain、匯出函式、選單、通知、共用設定
    ini.rs         INI 讀寫
    config_dlg.rs  設定視窗
    http.rs        WinHTTP
    editor.rs      選取文字、插入、編碼轉換
    chat_dlg.rs    聊天面板
    chat_view.rs   泡泡繪圖、捲動、右鍵、完整訊息視窗
    image.rs       選檔、貼上、base64
  tests/qa_npp.py  實機驗收
```

---

### Task 1: 請求、SSE、網址解析

**Files:**
- Modify: `rust/Cargo.toml`, `rust/src/lib.rs`
- Create: `rust/src/request.rs`, `rust/src/sse.rs`, `rust/src/endpoint.rs`

**Interfaces — Produces:**

```rust
// request.rs
#[derive(Debug, Clone)]
pub struct Message { pub role: String, pub content: String, pub images: Vec<std::sync::Arc<str>> }
pub fn request_body(model: &str, temperature: f64, max_tokens: u32, reasoning: bool, messages: &[Message]) -> serde_json::Value;
pub fn uses_reasoning_params(host: &str, model: &str) -> bool;
// sse.rs
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent { Content(String), Truncated, Done, Error(String) }
#[derive(Default)] pub struct SseDecoder { /* private */ }
impl SseDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<StreamEvent>;
    pub fn finish(&mut self) -> Vec<StreamEvent>;
}
// endpoint.rs
#[derive(Debug, PartialEq)]
pub struct Endpoint { pub secure: bool, pub host: String, pub port: u16, pub path: String }
pub fn parse_endpoint(input: &str) -> Result<Endpoint, String>;
```

- [ ] **Step 1: Cargo 設定**。套件名 `nppaichat-rust`、版本 `1.1.0`、`[lib] name = "NppAIChatRust"`、`crate-type = ["cdylib"]`、`[profile.release] panic = "unwind"`。`lib.rs` 只留 `#![allow(non_snake_case)]` 與 `mod` 宣告；現有程式與測試搬進 `request.rs`、`sse.rs`。

- [ ] **Step 2: 寫失敗測試**

```rust
// request.rs
#[test] fn reasoning_params_only_for_openai_reasoning_models() {
    for m in ["gpt-5", "gpt-6-mini", "o1", "o3-mini", "o4"] { assert!(uses_reasoning_params("API.openai.com", m), "{m}"); }
    assert!(!uses_reasoning_params("api.openai.com", "gpt-4o"));
    assert!(!uses_reasoning_params("localhost", "o3"));
}
#[test] fn reasoning_body_omits_temperature() {
    let body = request_body("o3", 0.7, 100, true, &[]);
    assert_eq!(body["max_completion_tokens"], 100);
    assert!(body.get("temperature").is_none() && body.get("max_tokens").is_none());
}
// sse.rs
#[test] fn utf8_and_crlf_split_anywhere() {
    let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"中\"}}]}\r\n\r\n".as_bytes();
    for cut in 0..=raw.len() {
        let mut d = SseDecoder::default();
        let mut out = d.push(&raw[..cut]); out.extend(d.push(&raw[cut..]));
        assert_eq!(out, [StreamEvent::Content("中".into())], "cut={cut}");
    }
}
#[test] fn length_keeps_last_content() {
    let mut d = SseDecoder::default();
    assert_eq!(d.push(b"data:{\"choices\":[{\"delta\":{\"content\":\"a\"},\"finish_reason\":\"length\"}]}\n"),
               [StreamEvent::Content("a".into()), StreamEvent::Truncated]);
    assert_eq!(d.push(b"data: [DONE]\n"), [StreamEvent::Done]);
}
#[test] fn errors_are_not_swallowed() {
    let mut d = SseDecoder::default();
    assert_eq!(d.push(b"data: {\"error\":{\"message\":\"x\"}}\n"), [StreamEvent::Error("x".into())]);
    let mut d = SseDecoder::default();
    assert!(d.push(b"{\"error\":{\"message\":\"bad model\"}}").is_empty());
    assert_eq!(d.finish(), [StreamEvent::Error("bad model".into())]);
}
// endpoint.rs
#[test] fn parses_endpoint_forms() {
    let e = |s: &str| parse_endpoint(s).map(|e| (e.secure, e.host, e.port, e.path));
    let ok = |s: bool, h: &str, p: u16, path: &str| Ok::<_, String>((s, h.to_string(), p, path.to_string()));
    assert_eq!(e("https://api.openai.com/v1"), ok(true, "api.openai.com", 443, "/v1/chat/completions"));
    assert_eq!(e("http://localhost:11434"), ok(false, "localhost", 11434, "/chat/completions"));
    assert_eq!(e("  api.deepseek.com/  "), ok(true, "api.deepseek.com", 443, "/chat/completions"));
    assert_eq!(e("HTTP://[::1]:8080/v1/"), ok(false, "[::1]", 8080, "/v1/chat/completions"));
    for bad in ["", "https://", "http://h:99999", "ftp://h"] { assert!(e(bad).is_err(), "{bad}"); }
}
```

- [ ] **Step 3:** `cargo test --manifest-path rust/Cargo.toml` → 編譯失敗（型別不存在）。
- [ ] **Step 4: 實作**上述簽名。`SseDecoder` 以 `\n` 切位元組緩衝、完整一行才解碼；非 `data:` 的內容保留前 4096 位元組，整個串流沒有任何事件時由 `finish` 轉成 `Error`（能取到 `error.message` 就用它）。壞掉的 JSON 行忽略。
- [ ] **Step 5:** 同一指令 → 全部 PASS。
- [ ] **Step 6: Commit**（含 spec、本計畫、`rust/`）`feat(rust): add request, SSE and endpoint core`

---

### Task 2: 設定模型與 Markdown

**Files:** Create `rust/src/config.rs`, `rust/src/markdown.rs`

**Interfaces — Produces:**

```rust
// config.rs
#[derive(Debug, Clone, PartialEq)]
pub struct Config { pub endpoint: String, pub model: String, pub api_key: String,
                    pub system_prompt: String, pub temperature: f64, pub max_tokens: u32 }
impl Default for Config { /* 值見 spec「設定」 */ }
pub fn escape_ini(value: &str) -> String;    // \ → \\ ，CR → \r ，LF → \n
pub fn unescape_ini(value: &str) -> String;
pub fn parse_temperature(text: &str) -> Option<f64>;  // 0 < t <= 2
pub fn parse_max_tokens(text: &str) -> Option<u32>;   // > 0
// markdown.rs
#[derive(Debug, PartialEq)] pub struct Span { pub text: String, pub bold: bool, pub code: bool }
#[derive(Debug, PartialEq)] pub struct Block { pub prefix: Option<String>, pub spans: Vec<Span>, pub code_block: bool, pub heading: bool }
pub fn parse(text: &str) -> Vec<Block>;       // 每個原始行一個 Block；``` 行不產生 Block
```

- [ ] **Step 1: 寫失敗測試**

```rust
// config.rs
#[test] fn ini_escape_round_trips() {
    let v = "a\r\nb\\n \"q\"  \n中😀";
    assert!(!escape_ini(v).contains(['\r', '\n']));
    assert_eq!(unescape_ini(&escape_ini(v)), v);
}
#[test] fn number_limits() {
    assert_eq!(parse_temperature("0.7"), Some(0.7));
    for bad in ["0", "2.1", "x", ""] { assert_eq!(parse_temperature(bad), None); }
    assert_eq!(parse_max_tokens("0"), None);
}
// markdown.rs
fn texts(b: &Block) -> Vec<(&str, bool, bool)> { b.spans.iter().map(|s| (s.text.as_str(), s.bold, s.code)).collect() }
#[test] fn blocks() {
    let b = parse("# T\n- a\n12. b\n```\n**x**\n```");
    assert!(b[0].heading && texts(&b[0]) == [("T", false, false)]);
    assert_eq!(b[1].prefix.as_deref(), Some("\u{2022}  "));
    assert_eq!(b[2].prefix.as_deref(), Some("12.  "));
    assert!(b[3].code_block && texts(&b[3]) == [("**x**", false, false)]);
    assert_eq!(b.len(), 4);
}
#[test] fn inline() {
    assert_eq!(texts(&parse("**b** `c`")[0]), [("b", true, false), (" ", false, false), ("c", false, true)]);
    assert_eq!(texts(&parse("a ` b **x")[0]), [("a ` b **x", false, false)]);
    assert_eq!(texts(&parse("\ty")[0]), [("    y", false, false)]);
}
```

- [ ] **Step 2:** `cargo test --manifest-path rust/Cargo.toml` → FAIL。
- [ ] **Step 3: 實作**。解析規則照 `ChatMarkdown.h` 的 `LayoutChatMarkdown` 前半段。
- [ ] **Step 4:** 測試 PASS。
- [ ] **Step 5: Commit** `feat(rust): add config model and markdown parser`

---

### Task 3: 可載入的外掛骨架

交付：兩版同時裝進 Notepad++，Rust 版有選單、快捷鍵、工具列按鈕、可開關的空面板。

**Files:**
- Create: `rust/build.rs`, `rust/src/ffi.rs`, `rust/src/sdk.rs`, `rust/src/plugin.rs`, `rust/tests/qa_npp.py`
- Modify: `rust/Cargo.toml`, `src/AIChat.rc`

**Interfaces — Produces:**

```rust
// ffi.rs
pub fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T;
pub fn wide(s: &str) -> Vec<u16>;           // 結尾 NUL
pub fn from_wide(s: &[u16]) -> String;      // 到第一個 NUL
pub fn window_text(hwnd: HWND) -> String;   // 依 GetWindowTextLengthW 配置
// plugin.rs
pub fn instance() -> HINSTANCE;
pub fn npp() -> sdk::NppData;
pub fn config() -> config::Config;          // 回傳複本
pub fn set_config(c: config::Config);
```

`sdk.rs` 放 `#[repr(C)]` 的 `NppData`、`ShortcutKey`、`FuncItem`、`DockData`、`ToolbarIcons`、`NotifyHeader`、`TextRangeFull`，以及用到的 `NPPM_*`、`NPPN_*`、`DMN_*`、`SCI_*`（含 `SCI_GETCODEPAGE = 2137`）、`IDM_SETTING_SHORTCUT_MAPPER`、`IDD_*`/`IDC_*`/`IDI_*`/`IDB_*`，值抄自 `src/sdk/` 與 `src/resource.h`。

- [ ] **Step 1: 寫失敗測試**

```rust
// ffi.rs
#[test] fn guard_swallows_panic() { assert_eq!(guard(7, || panic!("boom")), 7); }
// sdk.rs
#[test] fn resource_ids_match_header() {
    let header = include_str!("../../src/resource.h");
    let value = |name: &str| header.lines().find_map(|l| {
        let mut p = l.split_whitespace();
        (p.next() == Some("#define") && p.next() == Some(name)).then(|| p.next().unwrap().parse::<i32>().unwrap())
    }).unwrap();
    for (name, id) in RESOURCE_IDS { assert_eq!(value(name), *id as i32, "{name}"); }
}
```

`RESOURCE_IDS: &[(&str, u32)]` 列出 `sdk.rs` 用到的每個資源常數。

- [ ] **Step 2:** `cargo test --manifest-path rust/Cargo.toml` → FAIL。
- [ ] **Step 3: 改 `src/AIChat.rc`**。在 `#ifdef NPPAICHAT_RUST` 內：版本資訊 `OriginalFilename "NppAIChatRust.dll"`、`ProductName "NppAIChatRust"`；設定視窗標題 `"AI Chat Configuration (Rust)"`；Temperature 的 `EDITTEXT` 拿掉 `ES_NUMBER`；嵌入 manifest `2 24 "AIChat.manifest"`。`#else` 保持原內容。
- [ ] **Step 4: `build.rs`** 執行 `windres -D NPPAICHAT_RUST -I ../src -c 65001 ../src/AIChat.rc -O coff -o $OUT_DIR/res.o`（`WINDRES` 環境變數可覆寫），失敗就中止建置；以 `cargo:rustc-link-arg-cdylib` 連結；對 `../src` 的資源檔下 `rerun-if-changed`。
- [ ] **Step 5: 實作** `ffi.rs`、`sdk.rs`、`plugin.rs`。行為照 `AIChat.cpp` 與 `dllmain.cpp`，名稱與快捷鍵照 Global Constraints（`VK_F11`）。面板用 `IDD_AICHAT_DIALOG` 建立，`pszModuleName` 為 `NppAIChatRust.dll`。`Send Selection to AI` 與 `Configure AI...` 先留空函式。
- [ ] **Step 6:** `cargo test` PASS；`cargo build --release --manifest-path rust/Cargo.toml` 無警告。
- [ ] **Step 7: 查匯出與匯入**

Run: `objdump -p rust/target/release/NppAIChatRust.dll | grep -E "DLL Name|setInfo|getName|getFuncsArray|beNotified|messageProc|isUnicode"`
Expected: 六個匯出都在；`DLL Name` 沒有 `libgcc`、`libwinpthread`。

- [ ] **Step 8: C++ 版仍能建置**

Run (PowerShell): `& "C:\Program Files\Microsoft Visual Studio\2022\Professional\MSBuild\Current\Bin\MSBuild.exe" NppAIChat.sln /p:Configuration=Release /p:Platform=x64 /p:OutDir="$PWD/build/verify/" /p:IntDir="$PWD/build/verify/obj/"`
Expected: `0 Error(s)`。

- [ ] **Step 9: 實機冒煙**。`qa_npp.py` 參考 `build/qa_npp.py` 的 ctypes 寫法：在 `build/qa-rust/` 組可攜版 Notepad++，同時放 C++ 版（Step 8 的 DLL）與 Rust 版；斷言兩個外掛子選單都存在、觸發 Rust 版 Toggle 後出現控制項 `1001,1002,1003,1005,1006`、關閉 Notepad++ 時結束碼 0。
Run: `py rust/tests/qa_npp.py` → PASS。
- [ ] **Step 10: Commit** `feat(rust): loadable plugin with dock panel`

---

### Task 4: 設定讀寫與設定視窗

**Files:** Create `rust/src/ini.rs`, `rust/src/config_dlg.rs`；Modify `rust/src/plugin.rs`

**Interfaces:**
- Consumes: `config::{Config, escape_ini, unescape_ini, parse_temperature, parse_max_tokens}`、`plugin::{config, set_config}`
- Produces: `ini::load_from(path: &Path) -> Config`、`ini::save_to(path: &Path, c: &Config) -> bool`、`config_dlg::show()`

- [ ] **Step 1: 寫失敗測試**

```rust
#[test] fn round_trips_long_unicode_prompt() {
    let path = std::env::temp_dir().join(format!("nppaichatrust-{}.ini", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let cfg = Config { system_prompt: "中文 簡体 😀 \"q\"\r\n".repeat(1000), api_key: " k ".into(), temperature: 1.25, ..Config::default() };
    assert!(save_to(&path, &cfg));
    assert_eq!(load_from(&path), cfg);
    std::fs::remove_file(&path).unwrap();
}
#[test] fn missing_file_gives_defaults() { assert_eq!(load_from(Path::new("Z:\\no\\such.ini")), Config::default()); }
```

- [ ] **Step 2:** 測試 FAIL。
- [ ] **Step 3: 實作**。檔案不存在時先寫 UTF-16LE BOM（否則 Win32 會用 ANSI 存，中文與 emoji 會壞）。字串值寫成 `"` + `escape_ini` + `"`。讀取緩衝區不足就加倍重讀。Temperature 存 `round(t*100)`。
- [ ] **Step 4:** 測試 PASS。
- [ ] **Step 5: 設定視窗**。照 `AIConfigDlg.cpp`：`IDD_AICONFIG_DIALOG`，Temperature/Max Tokens 不合法時保留舊值。按 OK 後 `set_config` 並 `save_to`；存檔失敗跳 `MessageBoxW` 告知。`setInfo` 載入；`NPPN_SHUTDOWN` 儲存。
- [ ] **Step 6:** `qa_npp.py` 加：開設定視窗、填 Temperature `1.25`、OK、檢查 `plugins/Config/NppAIChatRust.ini` 內容，且 `NppAIChat.ini` 未變。Run `py rust/tests/qa_npp.py` → PASS。
- [ ] **Step 7: Commit** `feat(rust): settings dialog and persistence`

---

### Task 5: WinHTTP 串流

**Files:** Create `rust/src/http.rs`

**Interfaces:**
- Consumes: `Config`、`request::*`、`endpoint::parse_endpoint`、`sse::{SseDecoder, StreamEvent}`
- Produces: `pub fn send_chat(config: &Config, messages: &[Message], cancel: &AtomicBool, sink: &mut dyn FnMut(StreamEvent));`
  - `messages` 由呼叫者組好（含 system）。
  - 沒被取消時，最後一個事件必定是恰好一個 `Done` 或 `Error`；`Truncated` 在 `Done` 之前。
  - `cancel` 在每次讀取之間檢查，成立就直接返回。

- [ ] **Step 1: 寫失敗測試**。測試內用 `std::net::TcpListener` 做假伺服器：`serve(status: &str, chunks: Vec<Vec<u8>>) -> (u16, JoinHandle<String>)`，讀完請求（依 `Content-Length`）後逐塊寫回再關閉，回傳收到的請求文字。`run(port, api_key) -> Vec<StreamEvent>` 以 `http://127.0.0.1:{port}/v1` 呼叫 `send_chat`。

| 測試名 | 伺服器回應 | 斷言 |
|---|---|---|
| `no_auth_header_when_key_empty` | 200，`data: [DONE]\n` 前帶一段內容 | 請求行 `POST /v1/chat/completions`；不含 `Authorization` |
| `sends_bearer_key` | 同上，key=`abc` | 含 `Authorization: Bearer abc` |
| `streams_split_chunks` | 「中」「文」兩事件，切在位元組中間 | `[Content("中"), Content("文"), Done]` |
| `http_error_shows_body` | `401`，本文 `nope` | 單一 `Error`，以 `Error: HTTP 401` 開頭且含 `nope` |
| `plain_json_200_is_error` | 200，`{"error":{"message":"bad model"}}` | `[Error("bad model")]` |
| `close_without_done` | 200，只有內容 | `[Content(..), Done]` |
| `empty_body` | 200，空 | `[Error("[Connection error or empty response]")]` |
| `refused_port` | 不開伺服器 | 單一 `Error`，以 `Error:` 開頭 |

- [ ] **Step 2:** 測試 FAIL。
- [ ] **Step 3: 實作**。WinHTTP 流程、錯誤字串照 `HttpClient.cpp`；User-Agent `NppAIChatRust/1.1.0`；`WINHTTP_ACCESS_TYPE_DEFAULT_PROXY`；handle 用 `Drop` 型別關閉。不做 C++ 的「Key 空白即報錯」。
- [ ] **Step 4:** 測試 PASS。
- [ ] **Step 5: Commit** `feat(rust): WinHTTP streaming client`

---

### Task 6: 對話流程

交付：面板能送出、收串流、Clear、Insert、帶入選取文字（泡泡尚未繪製）。

**Files:** Create `rust/src/session.rs`, `rust/src/editor.rs`, `rust/src/chat_dlg.rs`；Modify `rust/src/plugin.rs`, `rust/tests/qa_npp.py`

**Interfaces:**
- Consumes: `send_chat`、`plugin::{npp, instance, config}`
- Produces:

```rust
// session.rs
pub struct Attachment { pub name: String, pub data_url: std::sync::Arc<str> }
#[derive(Clone, Copy, PartialEq)] pub enum Role { User, Assistant }
pub struct Bubble { pub role: Role, pub text: String }
#[derive(Debug, PartialEq)] pub enum Applied { Ignored, Updated, Finished }
#[derive(Default)] pub struct Session { /* private */ }
impl Session {
    pub fn start(&mut self, typed: &str, code: Option<&str>, images: Vec<Attachment>, system_prompt: &str) -> Option<(u64, Vec<Message>)>;
    pub fn apply(&mut self, id: u64, event: StreamEvent) -> Applied;
    pub fn clear(&mut self);
    pub fn bubbles(&self) -> &[Bubble];
    pub fn is_streaming(&self) -> bool;
    pub fn last_response(&self) -> Option<&str>;
}
// editor.rs
pub fn decode(bytes: &[u8], codepage: u32) -> String;
pub fn encode(text: &str, codepage: u32) -> Vec<u8>;   // 不含 NUL
pub fn selection() -> Option<String>;
pub fn insert(text: &str);
// chat_dlg.rs
pub fn create() -> HWND;
pub fn show(); pub fn hide(); pub fn toggle(); pub fn on_dark_mode_changed();
pub fn send_selection();
```

- [ ] **Step 1: 寫失敗測試**

```rust
// session.rs
#[test] fn code_context_is_sent_but_not_shown() {
    let mut s = Session::default();
    let (_, m) = s.start("q", Some("X"), vec![], "sys").unwrap();
    assert_eq!((m[0].role.as_str(), m[0].content.as_str()), ("system", "sys"));
    assert_eq!(m[1].content, "[Code context]:\n```\nX\n```\n\nq");
    assert_eq!(s.bubbles()[0].text, "q");
    let mut s = Session::default();
    let (_, m) = s.start("", Some("X"), vec![], "").unwrap();
    assert_eq!(m[0].content, "Please analyze this code:\n```\nX\n```");
    assert_eq!(s.bubbles()[0].text, "*(Code selection sent as context)*");
}
#[test] fn nothing_to_send_and_busy() {
    let mut s = Session::default();
    assert!(s.start("", None, vec![], "sys").is_none());
    s.start("a", None, vec![], "").unwrap();
    assert!(s.start("b", None, vec![], "").is_none());
}
#[test] fn stale_events_after_clear_are_ignored() {
    let mut s = Session::default();
    let (old, _) = s.start("a", None, vec![], "").unwrap();
    s.clear();
    let (new, _) = s.start("b", None, vec![], "").unwrap();
    assert_eq!(s.apply(old, StreamEvent::Content("stale".into())), Applied::Ignored);
    assert_eq!(s.apply(new, StreamEvent::Content("ok".into())), Applied::Updated);
    assert_eq!(s.bubbles()[1].text, "ok");
}
#[test] fn failed_image_request_leaves_history() {
    let mut s = Session::default();
    let img = Attachment { name: "a.png".into(), data_url: "data:x".into() };
    let (id, _) = s.start("q", None, vec![img], "").unwrap();
    assert_eq!(s.bubbles()[0].text, "q\n\nImage: a.png");
    assert_eq!(s.apply(id, StreamEvent::Error("Error: HTTP 400".into())), Applied::Finished);
    assert_eq!(s.bubbles()[1].text, "Error: HTTP 400");
    let (_, m) = s.start("again", None, vec![], "").unwrap();
    assert_eq!(m.len(), 1);
}
#[test] fn partial_reply_keeps_text_and_shows_error_or_truncation() {
    let mut s = Session::default();
    let (id, _) = s.start("a", None, vec![], "").unwrap();
    s.apply(id, StreamEvent::Content("x".into()));
    s.apply(id, StreamEvent::Error("boom".into()));
    assert_eq!(s.bubbles()[1].text, "x\n\nboom");
    assert_eq!(s.last_response(), Some("x"));
    let (id, _) = s.start("b", None, vec![], "").unwrap();
    s.apply(id, StreamEvent::Content("y".into()));
    s.apply(id, StreamEvent::Truncated);
    s.apply(id, StreamEvent::Done);
    assert_eq!(s.bubbles()[3].text, "y\n\n*⚠ Response truncated (max_tokens limit reached). Increase in Config or split your request.*");
    assert_eq!(s.last_response(), Some("y"));
}
// editor.rs
#[test] fn big5_and_utf8() {
    assert_eq!(decode(&[0xA4, 0xA4], 950), "中");
    assert_eq!(encode("中", 950), [0xA4, 0xA4]);
    assert_eq!(decode("中".as_bytes(), 65001), "中");
}
```

- [ ] **Step 2:** 測試 FAIL。
- [ ] **Step 3: 實作** `session.rs`、`editor.rs`（`SCI_GETCODEPAGE`；0 代表系統 ANSI）。測試 PASS。
- [ ] **Step 4: 實作** `chat_dlg.rs`，照 `AIChatDlg.cpp`（版面數值、狀態文字、按鈕啟停、Enter 規則、400 ms Thinking、深色模式、`MODELESSDIALOG`）。要點：
  - 狀態放 `thread_local!` 的 `RefCell`。呼叫 `SendMessageW`、`SetWindowTextW`、彈出視窗之前一定要先放掉借用，否則重入會 panic。
  - 背景執行緒以 `PostMessageW(WM_APP+1)` 傳 `Box<(u64, StreamEvent)>`；Post 失敗要收回 Box。
  - Clear 與面板銷毀時設定該請求的 `cancel`。
  - 每次送出呼叫 `plugin::config()`。
- [ ] **Step 5:** `qa_npp.py` 加（假 SSE 伺服器用隨機 port，涵蓋 port 解析；API Key 留空）：第一次回 401 → 狀態 `Request failed.`；第二次成功 → `Ready.`，Insert 後編輯器內容等於回應；改 Model 後不重開，下一個請求用新 Model。Run `py rust/tests/qa_npp.py` → PASS。
- [ ] **Step 6: Commit** `feat(rust): chat send, stream, insert and selection context`

---

### Task 7: 泡泡繪製

**Files:** Create `rust/src/layout.rs`, `rust/src/chat_view.rs`；Modify `rust/src/chat_dlg.rs`

**Interfaces:**
- Consumes: `markdown::{parse, Block}`、`session::Bubble`
- Produces:

```rust
// layout.rs
#[derive(Clone, Copy, PartialEq)] pub struct Style { pub bold: bool, pub code: bool, pub heading: bool }
pub struct Run { pub text: String, pub style: Style, pub width: i32 }
#[derive(Default)] pub struct Line { pub runs: Vec<Run>, pub indent: i32, pub code_block: bool, pub heading: bool }
pub fn layout(blocks: &[Block], max_width: i32, measure: &mut dyn FnMut(&str, Style) -> i32) -> Vec<Line>;
// chat_view.rs
pub fn attach(list: HWND);
pub fn refresh(list: HWND, first_changed: usize, follow_end: bool);
```

- [ ] **Step 1: 寫失敗測試**

```rust
fn lines(src: &str, width: i32) -> Vec<String> {
    layout(&parse(src), width, &mut |t, _| t.chars().count() as i32 * 10)
        .iter().map(|l| l.runs.iter().map(|r| r.text.as_str()).collect()).collect()
}
#[test] fn wraps_words_cjk_emoji_and_long_tokens() {
    assert_eq!(lines("aaaa bbbb", 40), ["aaaa", "bbbb"]);
    assert_eq!(lines("中文字串", 20), ["中文", "字串"]);
    assert_eq!(lines("😀😀😀", 20), ["😀😀", "😀"]);
    assert_eq!(lines("abcdefgh", 30), ["abc", "def", "gh"]);
}
#[test] fn list_continuation_is_indented() {
    let l = layout(&parse("- aaaa bbbb"), 70, &mut |t, _| t.chars().count() as i32 * 10);
    assert_eq!((l.len(), l[1].indent), (2, 30));
}
#[test] fn zero_width_terminates() { assert!(!lines("abc", 0).is_empty()); }
```

- [ ] **Step 2:** 測試 FAIL。
- [ ] **Step 3: 實作** `layout`，換行規則照 `ChatMarkdown.h` 後半段。測試 PASS。
- [ ] **Step 4: 實作** `chat_view.rs`：`AIChatDlg.cpp` 的 `ChatViewProc`、`RefreshChat`、`PaintChat`、`DrawBubble`、右鍵 `Copy Message`、雙擊開 `IDD_VIEWMSG_DIALOG`；量字與畫字照 `ChatMarkdown.h`（`Consolas`、程式碼底色）。GDI 物件用完刪除。
- [ ] **Step 5:** `cargo build --release` 後 `py rust/tests/qa_npp.py` → PASS，並加一步：收到長回應（含標題、清單、程式碼區塊、中文、emoji）後用 `PrintWindow` 存截圖 `build/qa-rust/chat.png`，深淺色各一張。開圖目視比對 C++ 版。
- [ ] **Step 6:** 捲動 200 次前後，`GetGuiResources(process, 0)`（GDI 物件數）增加不超過 10。
- [ ] **Step 7: Commit** `feat(rust): chat bubble rendering`

---

### Task 8: 圖片

**Files:** Create `rust/src/image.rs`；Modify `rust/src/chat_dlg.rs`, `rust/tests/qa_npp.py`

**Interfaces:**
- Consumes: `session::Attachment`
- Produces:

```rust
pub const MAX_IMAGES: usize = 3;
pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
pub fn detect_mime(bytes: &[u8]) -> Option<&'static str>;
pub fn data_url(bytes: &[u8], mime: &str) -> String;
pub fn load_file(path: &Path) -> Result<Attachment, String>;
pub fn pick_files(owner: HWND) -> Result<Vec<PathBuf>, String>;        // 取消 → Ok(空)
pub fn clipboard_has_image() -> bool;
pub fn paste(owner: HWND) -> Result<Attachment, String>;
pub fn bitmap_to_png(bitmap: HBITMAP) -> Result<Vec<u8>, String>;      // GDI+ 與 SHCreateMemStream
```

- [ ] **Step 1: 寫失敗測試**

```rust
#[test] fn mime_by_signature() {
    assert_eq!(detect_mime(b"\x89PNG\r\n\x1a\n.."), Some("image/png"));
    assert_eq!(detect_mime(b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
    assert_eq!(detect_mime(b"GIF89a"), None);
    assert_eq!(data_url(b"a", "image/png"), "data:image/png;base64,YQ==");
}
#[test] fn rejects_bad_files() {
    let dir = std::env::temp_dir().join(format!("nppaichatrust-img-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, bytes: &[u8]| { let p = dir.join(name); std::fs::write(&p, bytes).unwrap(); p };
    assert_eq!(load_file(&file("empty.png", b"")).err().unwrap(), "Select a readable image up to 10 MB.");
    assert_eq!(load_file(&file("big.png", &vec![0; MAX_BYTES as usize + 1])).err().unwrap(), "Select a readable image up to 10 MB.");
    assert_eq!(load_file(&file("text.png", b"hello")).err().unwrap(), "Select a PNG or JPEG image.");
    assert_eq!(load_file(&file("測試.png", b"\x89PNG\r\n\x1a\n")).unwrap().name, "測試.png");
    std::fs::remove_dir_all(&dir).unwrap();
}
#[test] fn bitmap_encodes_as_png() {
    let bitmap = unsafe { CreateBitmap(2, 2, 1, 32, [0u32; 4].as_ptr().cast()) };
    assert_eq!(detect_mime(&bitmap_to_png(bitmap).unwrap()), Some("image/png"));
    unsafe { DeleteObject(bitmap) };
}
```

- [ ] **Step 2:** 測試 FAIL。
- [ ] **Step 3: 實作**，錯誤文字與剪貼簿順序（先 `PNG` 格式、再 `CF_BITMAP`）照 `AIChatDlg.cpp`。測試 PASS。
- [ ] **Step 4: 接到面板**：按鈕 `Add I&mage`/`&Remove`、貼上攔截、3 張上限、送出後清空、串流中的限制。
- [ ] **Step 5:** `qa_npp.py` 加：放一張點陣圖到剪貼簿 → 貼到輸入框 → 送出 → 假伺服器收到 `image_url` 開頭 `data:image/png;base64,`。Run `py rust/tests/qa_npp.py` → PASS。
- [ ] **Step 6: Commit** `feat(rust): image attachments`

---

### Task 9: 全面驗收與文件

**Files:** Modify `rust/tests/qa_npp.py`, `README.md`, `rust/README.md`

- [ ] **Step 1:** `qa_npp.py` 補齊並各自斷言：
  - 串流中按 Clear 再送出，舊內容不出現。
  - 串流中關閉 Notepad++，結束碼 0。
  - C++ 與 Rust 面板同時開啟，各送一則，請求打到各自設定的 Model。
  - 重開 Notepad++ 後設定仍在。
- [ ] **Step 2:** `cargo test --manifest-path rust/Cargo.toml`、`cargo build --release --manifest-path rust/Cargo.toml`、`py rust/tests/qa_npp.py` 全部通過，記下輸出。
- [ ] **Step 3: 手動檢查**（腳本做不到的，逐項回報結果或標明未測）：`Ctrl+Shift+F11` 與 `F12` 各開各的；工具列兩個按鈕；選檔對話框多選 3 張；Configure Toggle Shortcut；面板停靠/浮動。
- [ ] **Step 4:** `README.md` 加「Rust version」一節（建置指令、`Notepad++\plugins\NppAIChatRust\NppAIChatRust.dll`、快捷鍵、設定檔）；`rust/README.md` 改寫成建置與測試說明。
- [ ] **Step 5: Commit** `docs: add Rust plugin build and install guide`
