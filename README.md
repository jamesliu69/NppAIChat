# NppAIChat

AI Chat plugin for **Notepad++** — chat with OpenAI-compatible LLMs directly inside the editor.

**Version 1.1.0** adds a toolbar button to open or close the chat panel in both light and dark mode. The default shortcut is **Ctrl+Shift+F12**.

![screenshot](https://img.shields.io/badge/platform-Windows-blue)
![C++17](https://img.shields.io/badge/C++-17-blue)
![License](https://img.shields.io/badge/license-MIT-green)

## Features

- **Dockable chat panel** — toggle via toolbar or menu
- **Streaming responses** — see the AI reply as it's generated
- **Code context** — auto-sends selected editor text as context
- **Image input** — select PNG or JPEG files with **Add Image**, or paste an image or screenshot directly into the message box. Each message supports up to three images, up to 10 MB each. **Remove** clears the attachments. Requires an endpoint and model that support image inputs through Chat Completions.
- **Insert response** — paste the last AI reply at the cursor
- **System prompt** — customizable behaviour (language, style, etc.)
- **Rounded bubbles** — Claude-inspired chat UI with dark/light mode
- **Configurable** — endpoint, model, API key, temperature, max tokens
- **OpenAI-compatible** — works with DeepSeek, OpenAI, and any compatible API

## Installation

1. Get the x64 DLL by following [Building from Source](#building-from-source).
2. Close Notepad++.
3. Copy the DLL into the `plugins\NppAIChat` folder of your Notepad++ installation:
   ```
   Notepad++\plugins\NppAIChat\NppAIChat.dll
   ```
4. Restart Notepad++. Click the chat bubble in the toolbar or choose **Plugins → NppAIChat → Toggle AI Chat Panel**.

## Configuration

Open **Plugins → AI Chat → Configure** to set:

| Setting | Description | Default |
|---|---|---|
| API Endpoint | Base URL of the API | `https://api.deepseek.com` |
| Model | Model name | `deepseek-v4-flash` |
| API Key | Your API key | *(empty)* |
| System Prompt | Instruction prepended to every chat | `Always respond in the same language as the user's input` |
| Temperature | Randomness (0.0 – 2.0) | `0.7` |
| Max Tokens | Max response length | `16384` |

> **Note:** The path `/chat/completions` is appended automatically to the endpoint URL. Just provide the base URL.

## Provider Setup Guide

### DeepSeek (default)
| Setting | Value |
|---|---|
| API Endpoint | `https://api.deepseek.com` |
| Model | `deepseek-v4-flash` |
| API Key | Get one at [platform.deepseek.com](https://platform.deepseek.com) |

### OpenAI
| Setting | Value |
|---|---|
| API Endpoint | `https://api.openai.com` |
| Model | `gpt-4o` or `gpt-4o-mini` or `gpt-3.5-turbo` |
| API Key | Get one at [platform.openai.com](https://platform.openai.com/api-keys) |

### Ollama (local, free)
1. Install Ollama from [ollama.com](https://ollama.com) and pull a model, e.g. `ollama pull llama3.2`
2. Ensure Ollama is running (`ollama serve`)
3. Configure the plugin:
| Setting | Value |
|---|---|
| API Endpoint | `http://localhost:11434` |
| Model | `llama3.2` (or any model you pulled) |
| API Key | *(leave empty)* |

> Note: Ollama uses HTTP (not HTTPS). The plugin will use plain HTTP for localhost endpoints.

### GitHub Models
| Setting | Value |
|---|---|
| API Endpoint | `https://models.inference.ai.azure.com` |
| Model | `gpt-4o` or `gpt-4o-mini` |
| API Key | Get one from [GitHub Marketplace → Models](https://github.com/marketplace/models) |

### Anthropic (via third-party proxy)
Anthropic's API is **not** OpenAI-compatible by default. Use a proxy like [openrouter.ai](https://openrouter.ai) or [litellm](https://github.com/BerriAI/litellm):

| Setting | Value |
|---|---|
| API Endpoint | `https://openrouter.ai/api/v1` |
| Model | `anthropic/claude-3.5-sonnet` |
| API Key | Get one at [openrouter.ai](https://openrouter.ai/keys) |

### Azure OpenAI
| Setting | Value |
|---|---|
| API Endpoint | `https://YOUR_RESOURCE.openai.azure.com` |
| Model | Your deployment name (e.g. `gpt-4o-deployment`) |
| API Key | Get one from [Azure Portal](https://portal.azure.com) → Your OpenAI resource → Keys and Endpoint |

## Usage

| Action | How |
|---|---|
| Send message | Press **Enter** in the input box or click **Send** |
| Insert a line break | Press **Shift+Enter** in the input box |
| Toggle the chat panel | Click the chat bubble in the Notepad++ toolbar, press **Ctrl+Shift+F12** by default, or choose **Toggle AI Chat Panel** from the plugin menu |
| Change the chat panel shortcut | Choose **Configure Toggle Shortcut...** from the plugin menu. In **Plugin commands**, select **Toggle AI Chat Panel** and click **Modify** |
| Send code selection | Select text in the editor, then **Plugins → AI Chat → Send Selection** |
| Insert response | Click **Insert ▼** — pastes the last AI reply at the cursor |
| Copy a message | Right-click a bubble → **Copy Message**, or double-click to open a view dialog |
| Clear chat | Click **Clear** |

### Working with selected code

Two ways to ask the AI about selected lines:

1. **Menu** — Select lines in the editor, then **Plugins → AI Chat → Send Selection**. The code is sent as context so the AI can analyze it. You can also type a question in the input box before clicking Send — both the question and the code are sent together.

2. **Auto-context on Send** — Just select text in the editor and click **Send** (or press Enter). The plugin auto-detects the selection and includes it as context. If you typed a question, the code is prepended to it. If the input is empty, a generic "analyze this code" prompt is used.

The selected code is sent to the API but **not shown** in the chat window — only your message (or a placeholder) appears, keeping the conversation clean.

> **Tip:** Use this for code review, asking for explanations, refactoring suggestions, or finding bugs in selected lines.

## Building from Source

Requires Visual Studio 2022 (any edition) with C++ desktop workload.

```
git clone https://github.com/jamesliu69/NppAIChat.git
cd NppAIChat
```

Open `NppAIChat.sln`, set configuration to **Release x64**, and build.

The plugin DLL is output to `build\x64\Release\NppAIChat.dll`.
To verify the version, open the DLL's **Properties → Details** and check **File version**.

## Rust version

`NppAIChatRust` is the same plugin written in Rust. It can be installed next to the C++ plugin: each has its own menu, toolbar button, panel, shortcut and settings.

| | C++ version | Rust version |
|---|---|---|
| Plugin name | `NppAIChat` | `NppAIChatRust` |
| Default shortcut | **Ctrl+Shift+F12** | **Ctrl+Shift+F11** |
| Settings file | `NppAIChat.ini` | `NppAIChatRust.ini` |

The Rust version also differs in these ways:

- Settings apply as soon as you save them, without restarting Notepad++.
- The API key may be empty, for local servers such as Ollama.
- A port in the endpoint URL, such as `http://localhost:11434`, is honoured.
- Temperature accepts decimals.
- Documents that are not UTF-8 (for example Big5) send and insert text correctly.

### Build

Requires x64 Windows, Rust with the `x86_64-pc-windows-gnu` toolchain as the default, and MinGW `windres` on `PATH`. Visual Studio is not needed.

```
cargo build --release --manifest-path rust/Cargo.toml
```

The plugin DLL is output to `rust\target\release\NppAIChatRust.dll`.

### Install

1. Close Notepad++.
2. Copy the DLL into its own plugin folder. The folder name must match the DLL name:
   ```
   Notepad++\plugins\NppAIChatRust\NppAIChatRust.dll
   ```
3. Restart Notepad++. Click the chat bubble in the toolbar or choose **Plugins → NppAIChatRust → Toggle AI Chat Panel**.

Configure it from **Plugins → NppAIChatRust → Configure**.

## Contributing

**Issues** — Found a bug or have a suggestion? Open an [issue](https://github.com/isaacjuan/NppAIChat/issues). Comments from users are welcome.

**Pull Requests** — Want to contribute code?
1. Fork the repository.
2. Create a branch in your fork (`git checkout -b my-feature`).
3. Commit your changes.
4. Push to your fork and open a Pull Request.

All PRs are reviewed before merging.

## License

MIT
