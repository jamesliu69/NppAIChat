//! Settings in `NppAIChatRust.ini`, through the same Win32 profile API as the C++ plugin.

use crate::config::{escape_ini, unescape_ini, Config};
use crate::ffi::{from_wide, wide};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::System::WindowsProgramming::{
    GetPrivateProfileIntW, GetPrivateProfileStringW, WritePrivateProfileStringW,
};

const SECTION: &str = "NppAIChatRust";

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

pub fn load_from(path: &Path) -> Config {
    let file = wide_path(path);
    let section = wide(SECTION);
    let text = |key: &str, fallback: String| {
        // A value no user can type, to tell "missing" from "empty".
        const MISSING: &str = "\u{1}";
        let (key, missing) = (wide(key), wide(MISSING));
        let mut buffer = vec![0u16; 512];
        loop {
            let length = unsafe {
                GetPrivateProfileStringW(
                    section.as_ptr(),
                    key.as_ptr(),
                    missing.as_ptr(),
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    file.as_ptr(),
                )
            } as usize;
            // length == len - 1 means the value was cut off.
            if length + 1 < buffer.len() {
                let value = from_wide(&buffer);
                return if value == MISSING { fallback } else { unescape_ini(&value) };
            }
            buffer.resize(buffer.len() * 2, 0);
        }
    };
    let number = |key: &str, fallback: u32| unsafe {
        GetPrivateProfileIntW(section.as_ptr(), wide(key).as_ptr(), fallback as i32, file.as_ptr()) as u32
    };
    let default = Config::default();
    Config {
        endpoint: text("Endpoint", default.endpoint),
        model: text("Model", default.model),
        api_key: text("ApiKey", default.api_key),
        system_prompt: text("SystemPrompt", default.system_prompt),
        temperature: f64::from(number("Temperature", (default.temperature * 100.0).round() as u32)) / 100.0,
        max_tokens: number("MaxTokens", default.max_tokens),
    }
}

pub fn save_to(path: &Path, config: &Config) -> bool {
    // Without a BOM the profile API writes ANSI and loses characters outside the code page.
    if !path.exists() && std::fs::write(path, [0xFF, 0xFE]).is_err() {
        return false;
    }
    let file = wide_path(path);
    let section = wide(SECTION);
    let write = |key: &str, value: String| unsafe {
        WritePrivateProfileStringW(section.as_ptr(), wide(key).as_ptr(), wide(&value).as_ptr(), file.as_ptr()) != 0
    };
    // The API strips one pair of quotes, which protects spaces and quotes inside.
    let quoted = |value: &str| format!("\"{}\"", escape_ini(value));
    write("Endpoint", quoted(&config.endpoint))
        && write("Model", quoted(&config.model))
        && write("ApiKey", quoted(&config.api_key))
        && write("SystemPrompt", quoted(&config.system_prompt))
        && write("Temperature", ((config.temperature * 100.0).round() as u32).to_string())
        && write("MaxTokens", config.max_tokens.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("nppaichatrust-{name}-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn round_trips_long_unicode_prompt() {
        let path = temp("long");
        let cfg = Config {
            system_prompt: "中文 簡体 😀 \"q\"\r\n".repeat(1000),
            api_key: " k ".into(),
            temperature: 1.25,
            max_tokens: 16384,
            ..Config::default()
        };
        assert!(save_to(&path, &cfg));
        assert!(save_to(&path, &cfg));
        assert_eq!(load_from(&path), cfg);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(load_from(Path::new("Z:\\no\\such.ini")), Config::default());
    }

    #[test]
    fn unwritable_path_reports_failure() {
        assert!(!save_to(Path::new("Z:\\no\\such.ini"), &Config::default()));
    }
}
