# NppAIChatRust 設計

日期：2026-12-30　狀態：待核准

## 目的

在 C++ 版 `NppAIChat` 之外，再提供一個用 Rust 寫的 Notepad++ 外掛 `NppAIChatRust`。兩版長期並存、可同時安裝，功能相同。

## 目標、非目標、不可發生的事

**目標**

- 產出 x64 的 `NppAIChatRust.dll`，安裝於 `plugins\NppAIChatRust\`。
- 功能與 C++ 版一致（清單見下）。
- 兩版同時啟用時互不干擾。

**非目標**

- 不新增功能。
- 不修改 C++ 版的行為。唯一會動到 C++ 端的是共用的 `src/AIChat.rc`（加條件編譯，C++ 建置結果不變）。
- 不支援 x86 與 ARM64。

**不可發生**

- Rust 版的任何錯誤讓 Notepad++ 閃退，造成使用者遺失未存檔內容。
- Rust 版讀寫到 C++ 版的設定、視窗或 DLL。

## 做法比較

| 做法 | 優點 | 代價 |
|---|---|---|
| **1. 純 Rust + `windows-sys`，沿用 `.rc`（已選）** | 版面維持宣告式定義；兩版外觀一致 | Win32 呼叫需要大量 `unsafe` |
| 2. 純 Rust + `native-windows-gui` | 寫法較安全 | 控制項在執行時以程式建立，違反「介面用宣告式配置」；停靠面板與泡泡自繪仍要寫 Win32 |
| 3. Rust 寫邏輯，介面沿用 C++ | 工最少 | 不是真正的 Rust 版，兩版無法獨立 |

## 功能清單

以 `src/` 的 C++ 原始碼行為為準。README 與原始碼不一致時，以原始碼為準，下節另列的差異除外。

**外掛介面**

- 匯出 `setInfo`、`getName`、`getFuncsArray`、`beNotified`、`messageProc`、`isUnicode`。
- 四個選單項目：Toggle AI Chat Panel、Send Selection to AI、Configure AI...、Configure Toggle Shortcut...（開啟 Shortcut Mapper）。
- 工具列按鈕（淺色與深色圖示）。
- 停靠面板（預設靠左）、跟隨深色模式、啟動後預設隱藏。

**聊天面板**

- Enter 送出；Shift+Enter、Ctrl+Enter 換行；按住 Enter 的自動重複不會重送。
- 串流顯示回應；等待時狀態列顯示 Thinking 動畫與模型名稱。
- 編輯器有選取文字時，送出會自動附上作為程式碼內容；畫面只顯示使用者輸入或佔位文字。
- Clear、Insert（把最後一則回應插入游標處）。
- 圓角泡泡自繪、捲動（滾輪、捲軸、方向鍵）、雙緩衝。
- 回應的 Markdown：標題、粗體、行內程式碼、程式碼區塊、清單、自動換行（比照 `ChatMarkdown.h`）。
- 右鍵 Copy Message；雙擊開啟完整訊息視窗。
- 回應被長度上限截斷時顯示警告。
- 請求失敗時顯示錯誤；該次若帶圖片，把那則訊息移出對話歷史。

**圖片**

- 選檔或直接貼上（剪貼簿 PNG 或點陣圖）。
- PNG／JPEG，最多 3 張，每張 10 MB；以檔頭判斷格式。
- 附加後按鈕變成 Remove。

**請求**

- OpenAI 相容的 `/chat/completions` 串流。
- 主機為 `api.openai.com` 且模型以 `gpt-5`、`gpt-6`、`o1`、`o3`、`o4` 開頭時，送 `max_completion_tokens`，不送 `temperature`。
- 使用系統 Proxy（WinHTTP）。

**設定**

- 欄位：Endpoint、Model、API Key、System Prompt、Temperature、Max Tokens。
- 預設值比照原始碼：`https://api.openai.com/v1`、`gpt-4o-mini`、空白 Key、"You are a helpful assistant. Always respond in the same language as the user's input."、0.7、4096。
- API Key 以明文存在 INI，與 C++ 版相同。

## 刻意與 C++ 版不同的地方

以下是讀 C++ 原始碼推得的問題，尚未實機驗證。Rust 版不照抄。

| C++ 版現況 | Rust 版做法 |
|---|---|
| API Key 空白就直接報錯，README 卻說 Ollama 可留空 | 空白時不送 `Authorization` 標頭 |
| 網址中的 port 沒有拆出（如 `localhost:11434`） | 解析 port |
| 聊天面板有自己的一份設定，只在啟動時載入；改完設定要重開 Notepad++ 才生效 | 存檔後立即生效 |
| Temperature 欄位設了 `ES_NUMBER`，打不出小數點 | Rust 版資源拿掉該樣式 |
| 多行 System Prompt 寫入 INI 後，重開只剩第一行 | 寫入時跳脫換行，讀取時還原 |
| 串流中按 Clear 再送新訊息，舊回應的片段可能混進新回應 | 每個請求帶序號，丟棄過期訊息 |
| 只用 `\n\n` 切 SSE 事件，且 `\uXXXX` 未解碼 | 逐行解析（含 `\r\n`），用 `serde_json` 解 JSON |
| 編輯器內容固定當成 UTF-8，Big5/ANSI 文件送出與插入會變亂碼 | 依文件的 code page 轉換 |

## 並存規則

| 項目 | C++ 版 | Rust 版 |
|---|---|---|
| 外掛與面板名稱 | `NppAIChat` | `NppAIChatRust` |
| DLL | `NppAIChat.dll` | `NppAIChatRust.dll` |
| 設定檔 | `NppAIChat.ini`（區段 `NppAIChat`） | `NppAIChatRust.ini`（區段 `NppAIChatRust`） |
| 預設快捷鍵 | `Ctrl+Shift+F12` | `Ctrl+Shift+F11` |

- Rust 版首次啟動使用預設值，不複製 C++ 版的設定或 API Key。
- 模組代碼從自己的 `DllMain` 取得。不可比照 C++ 版用固定檔名呼叫 `GetModuleHandleW`。
- 停靠面板的 `pszModuleName` 填 `NppAIChatRust.dll`。

## 技術決定

- 沿用 `rust/` 目錄與現有的請求組裝、串流解析程式；crate 改為 `cdylib`，輸出 `NppAIChatRust.dll`。
- 依賴：`windows-sys`、`serde_json`。HTTP 用 WinHTTP。
- 工具鏈：本機現有的 `x86_64-pc-windows-gnu`。DLL 不得依賴 MinGW 的執行期 DLL。
- 資源：建置時編譯 `src/AIChat.rc`。版本資訊、Temperature 樣式用 `#ifdef` 區分 Rust 版。同一份 `AIChat.manifest` 要嵌入 DLL。
- 現有 `request_body` 要補上推理模型參數的分支。
- 所有 `extern` 進入點（匯出函式、視窗程序、子類別程序、背景執行緒）都用 `catch_unwind` 包住。`panic` 維持 `unwind`。
- 純邏輯（請求、SSE、網址解析、Markdown 解析）與 Win32 程式分開，讓前者能用 `cargo test` 測。

## 驗收

**自動測試（`cargo test`）**

- 請求本文：文字、圖片、推理模型分支。
- SSE：中文字元被切在兩個資料塊、`\r\n`、`[DONE]`、截斷。
- 網址解析：有無 scheme、port、路徑結尾斜線。
- 設定換行跳脫可來回還原。
- Markdown 解析。
- Rust 端的資源 ID 與 `src/resource.h` 一致。

**實機驗收（可攜版 Notepad++，兩版 DLL 同時安裝，本機假 SSE 伺服器）**

- 兩版選單、工具列、面板、快捷鍵各自獨立。
- 功能清單逐項操作，含深色模式與貼上圖片。
- 改設定後不重開即生效。
- C++ 版仍能建置且行為不變。若本機沒有 MSVC，需另行確認。

**文件**

- README 增加 Rust 版的建置與安裝說明；更新 `rust/README.md`。

## 留給實作者決定

模組切分、資源編譯方式（`build.rs` 直接呼叫 `windres` 或用 crate）、COM 介面（WIC）的宣告寫法、假伺服器的實作。
