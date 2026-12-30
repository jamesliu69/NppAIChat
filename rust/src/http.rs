//! One streaming chat request over WinHTTP, which follows the system proxy.

use crate::config::Config;
use crate::endpoint::parse_endpoint;
use crate::ffi::wide;
use crate::request::{request_body, uses_reasoning_params, Message};
use crate::sse::{SseDecoder, StreamEvent};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows_sys::Win32::Networking::WinHttp::*;

const EMPTY_RESPONSE: &str = "[Connection error or empty response]";
/// Longest error body shown in a bubble.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void, failure: &str) -> Result<Handle, String> {
        if handle.is_null() {
            Err(failure.to_owned())
        } else {
            Ok(Handle(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Blocks until the reply ends. Unless cancelled, the last event is exactly one
/// `Done` or `Error`.
pub fn send_chat(config: &Config, messages: &[Message], cancel: &AtomicBool, sink: &mut dyn FnMut(StreamEvent)) {
    if let Err(message) = run(config, messages, cancel, sink) {
        sink(StreamEvent::Error(message));
    }
}

fn run(
    config: &Config,
    messages: &[Message],
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(StreamEvent),
) -> Result<(), String> {
    if cancel.load(Relaxed) {
        return Ok(());
    }
    let endpoint = parse_endpoint(&config.endpoint)?;
    let reasoning = uses_reasoning_params(&endpoint.host, &config.model);
    let body = request_body(&config.model, config.temperature, config.max_tokens, reasoning, messages).to_string();
    let length = u32::try_from(body.len()).map_err(|_| "Error: Request is too large".to_owned())?;

    // Declared in this order so that they close request first, session last.
    let session = Handle::new(
        unsafe {
            let agent = wide(concat!("NppAIChatRust/", env!("CARGO_PKG_VERSION")));
            WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0)
        },
        "Error: Failed to create HTTP session",
    )?;
    let connection = Handle::new(
        unsafe { WinHttpConnect(session.0, wide(&endpoint.host).as_ptr(), endpoint.port, 0) },
        "Error: Failed to connect to host",
    )?;
    let secure = if endpoint.secure { WINHTTP_FLAG_SECURE } else { 0 };
    let request = Handle::new(
        unsafe {
            WinHttpOpenRequest(
                connection.0,
                wide("POST").as_ptr(),
                wide(&endpoint.path).as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_REFRESH | secure,
            )
        },
        "Error: Failed to create request",
    )?;

    let mut headers = "Content-Type: application/json".to_owned();
    if !config.api_key.is_empty() {
        // A line break in the key would inject further headers.
        if config.api_key.contains(['\r', '\n']) {
            return Err("Error: API key contains a line break".to_owned());
        }
        headers.push_str("\r\nAuthorization: Bearer ");
        headers.push_str(&config.api_key);
    }
    let headers = wide(&headers);
    unsafe {
        if WinHttpAddRequestHeaders(request.0, headers.as_ptr(), u32::MAX, WINHTTP_ADDREQ_FLAG_ADD) == 0
            || WinHttpSendRequest(request.0, null(), 0, body.as_ptr().cast(), length, length, 0) == 0
        {
            return Err("Error: Failed to send request".to_owned());
        }
        if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err("Error: Failed to receive response".to_owned());
        }
    }

    let mut status = 0u32;
    let mut size = 4u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        )
    };

    let mut buffer = [0u8; 4096];
    let mut read = || -> Result<Vec<u8>, String> {
        let mut count = 0u32;
        let ok = unsafe {
            WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut count)
        };
        if ok == 0 {
            return Err("Error: Failed to receive response".to_owned());
        }
        Ok(buffer[..count as usize].to_vec())
    };

    if status != 200 {
        let mut error = Vec::new();
        while error.len() < ERROR_BODY_LIMIT {
            match read() {
                Ok(chunk) if !chunk.is_empty() => error.extend(chunk),
                _ => break,
            }
        }
        return Err(format!("Error: HTTP {status}\n{}", String::from_utf8_lossy(&error)));
    }

    let mut decoder = SseDecoder::default();
    let mut has_content = false;
    loop {
        let chunk = read()?;
        if cancel.load(Relaxed) {
            return Ok(());
        }
        let last = chunk.is_empty();
        let events = if last { decoder.finish() } else { decoder.push(&chunk) };
        for event in events {
            match event {
                StreamEvent::Done if !has_content => return Err(EMPTY_RESPONSE.to_owned()),
                StreamEvent::Done | StreamEvent::Error(_) => {
                    sink(event);
                    return Ok(());
                }
                StreamEvent::Content(_) => {
                    has_content = true;
                    sink(event);
                }
                StreamEvent::Truncated => sink(event),
            }
        }
        if last {
            break;
        }
    }
    if !has_content {
        return Err(EMPTY_RESPONSE.to_owned());
    }
    sink(StreamEvent::Done);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread::{spawn, JoinHandle};
    use std::time::Duration;

    /// Answers one request with the chunks, then closes. Returns the request text.
    fn serve(status: &str, chunks: Vec<Vec<u8>>) -> (u16, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n");
        let server = spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut request, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                let end = line == "\r\n";
                request.push_str(&line);
                if end {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            request.push_str(&String::from_utf8(body).unwrap());
            stream.write_all(head.as_bytes()).unwrap();
            for chunk in chunks {
                let _ = stream.write_all(&chunk);
                std::thread::sleep(Duration::from_millis(30));
            }
            request
        });
        (port, server)
    }

    fn run(port: u16, api_key: &str) -> Vec<StreamEvent> {
        let config = Config {
            endpoint: format!("http://127.0.0.1:{port}/v1"),
            api_key: api_key.into(),
            ..Config::default()
        };
        let messages = [Message { role: "user".into(), content: "hi".into(), images: vec![] }];
        let mut events = Vec::new();
        send_chat(&config, &messages, &AtomicBool::new(false), &mut |e| events.push(e));
        events
    }

    fn delta(text: &str) -> Vec<u8> {
        format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n").into_bytes()
    }

    fn content(text: &str) -> StreamEvent {
        StreamEvent::Content(text.into())
    }

    fn single_error(events: Vec<StreamEvent>) -> String {
        match &events[..] {
            [StreamEvent::Error(message)] => message.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn no_auth_header_when_key_empty() {
        let (port, server) = serve("200 OK", vec![delta("a"), b"data: [DONE]\n\n".to_vec()]);
        assert_eq!(run(port, ""), [content("a"), StreamEvent::Done]);
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1"), "{request}");
        assert!(!request.contains("Authorization"));
        assert!(request.contains("\"stream\":true"));
    }

    #[test]
    fn sends_bearer_key() {
        let (port, server) = serve("200 OK", vec![delta("a"), b"data: [DONE]\n\n".to_vec()]);
        run(port, "abc");
        assert!(server.join().unwrap().contains("Authorization: Bearer abc"));
    }

    #[test]
    fn streams_split_chunks() {
        let mut first = delta("中");
        let rest = first.split_off(first.len() - 8);
        let (port, _) = serve("200 OK", vec![first, rest, delta("文"), b"data: [DONE]\n\n".to_vec()]);
        assert_eq!(run(port, ""), [content("中"), content("文"), StreamEvent::Done]);
    }

    #[test]
    fn http_error_shows_body() {
        let (port, _) = serve("401 Unauthorized", vec![b"nope".to_vec()]);
        let message = single_error(run(port, "bad"));
        assert!(message.starts_with("Error: HTTP 401") && message.contains("nope"), "{message}");
    }

    #[test]
    fn plain_json_200_is_error() {
        let (port, _) = serve("200 OK", vec![b"{\"error\":{\"message\":\"bad model\"}}".to_vec()]);
        assert_eq!(run(port, ""), [StreamEvent::Error("bad model".into())]);
    }

    #[test]
    fn close_without_done() {
        let (port, _) = serve("200 OK", vec![delta("a")]);
        assert_eq!(run(port, ""), [content("a"), StreamEvent::Done]);
    }

    #[test]
    fn empty_body_and_empty_reply_are_errors() {
        for chunks in [vec![], vec![b"data: [DONE]\n\n".to_vec()]] {
            let (port, _) = serve("200 OK", chunks);
            assert_eq!(single_error(run(port, "")), "[Connection error or empty response]");
        }
    }

    #[test]
    fn refused_port() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(single_error(run(port, "")).starts_with("Error:"));
    }

    #[test]
    fn cancelled_request_reports_nothing() {
        let (port, _) = serve("200 OK", vec![delta("a")]);
        let config = Config { endpoint: format!("http://127.0.0.1:{port}"), ..Config::default() };
        let mut events = Vec::new();
        send_chat(&config, &[], &AtomicBool::new(true), &mut |e| events.push(e));
        assert!(events.is_empty());
    }
}
