use serde_json::Value;

/// How much of a non-SSE response body is kept to report as an error.
const PLAIN_LIMIT: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    Content(String),
    Truncated,
    Done,
    Error(String),
}

#[derive(Default)]
pub struct SseDecoder {
    line: Vec<u8>,
    plain: Vec<u8>,
    saw_data: bool,
}

impl SseDecoder {
    /// Decodes only complete lines, so a character split across reads stays whole.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        for &byte in bytes {
            if byte == b'\n' {
                self.take_line(&mut events);
            } else {
                self.line.push(byte);
            }
        }
        events
    }

    /// Call once when the response body ends.
    pub fn finish(&mut self) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        if !self.line.is_empty() {
            self.take_line(&mut events);
        }
        if !self.saw_data && !self.plain.is_empty() {
            let text = String::from_utf8_lossy(&self.plain);
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| value["error"]["message"].as_str().map(str::to_owned))
                .unwrap_or_else(|| text.trim().to_owned());
            if !message.is_empty() {
                events.push(StreamEvent::Error(message));
            }
            self.plain.clear();
        }
        events
    }

    fn take_line(&mut self, events: &mut Vec<StreamEvent>) {
        let line = std::mem::take(&mut self.line);
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        let Some(data) = line.strip_prefix(b"data:") else {
            let room = PLAIN_LIMIT.saturating_sub(self.plain.len());
            if !line.is_empty() {
                self.plain.extend(line.iter().take(room));
                self.plain.extend((room > line.len()).then_some(b'\n'));
            }
            return;
        };
        self.saw_data = true;
        let data = data.trim_ascii();
        if data == b"[DONE]" {
            events.push(StreamEvent::Done);
            return;
        }
        let Ok(value) = serde_json::from_slice::<Value>(data) else {
            return;
        };
        if !value["error"].is_null() {
            let error = &value["error"];
            let message = error["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| error.to_string());
            events.push(StreamEvent::Error(message));
            return;
        }
        let choice = &value["choices"][0];
        if let Some(content) = choice["delta"]["content"].as_str() {
            if !content.is_empty() {
                events.push(StreamEvent::Content(content.to_owned()));
            }
        }
        if choice["finish_reason"].as_str() == Some("length") {
            events.push(StreamEvent::Truncated);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_and_crlf_split_anywhere() {
        let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"中\"}}]}\r\n\r\n".as_bytes();
        for cut in 0..=raw.len() {
            let mut d = SseDecoder::default();
            let mut out = d.push(&raw[..cut]);
            out.extend(d.push(&raw[cut..]));
            assert_eq!(out, [StreamEvent::Content("中".into())], "cut={cut}");
        }
    }

    #[test]
    fn length_keeps_last_content() {
        let mut d = SseDecoder::default();
        assert_eq!(d.push(b"data:{\"choices\":[{\"delta\":{\"content\":\"a\"},\"finish_reason\":\"length\"}]}\n"),
                   [StreamEvent::Content("a".into()), StreamEvent::Truncated]);
        assert_eq!(d.push(b"data: [DONE]\n"), [StreamEvent::Done]);
    }

    #[test]
    fn errors_are_not_swallowed() {
        let mut d = SseDecoder::default();
        assert_eq!(d.push(b"data: {\"error\":{\"message\":\"x\"}}\n"), [StreamEvent::Error("x".into())]);
        let mut d = SseDecoder::default();
        assert!(d.push(b"{\"error\":{\"message\":\"bad model\"}}").is_empty());
        assert_eq!(d.finish(), [StreamEvent::Error("bad model".into())]);
    }

    #[test]
    fn finish_flushes_last_line_and_ignores_bad_json() {
        let mut d = SseDecoder::default();
        assert!(d.push(b"data: {oops\ndata: {\"choices\":[{\"delta\":{\"content\":\"z\"}}]}").is_empty());
        assert_eq!(d.finish(), [StreamEvent::Content("z".into())]);
    }
}
