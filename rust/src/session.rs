//! The conversation: what the API is told, and what the bubbles show.

use crate::markdown::parse_from;
use crate::request::Message;
use crate::sse::StreamEvent;
use std::sync::Arc;

const TRUNCATED: &str = "\n\n⚠ Response truncated (max_tokens limit reached). Increase in Config or split your request.";

pub struct Attachment {
    pub name: String,
    pub data_url: Arc<str>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    User,
    Assistant,
}

pub struct Bubble {
    pub role: Role,
    pub text: String,
}

#[derive(Debug, PartialEq)]
pub enum Applied {
    Ignored,
    Updated,
    Finished,
}

struct Reply {
    id: u64,
    text: String,
    truncated: bool,
}

#[derive(Default)]
pub struct Session {
    history: Vec<Message>,
    bubbles: Vec<Bubble>,
    reply: Option<Reply>,
    last_id: u64,
    has_response: bool,
}

impl Session {
    /// Records the user's turn and returns the request id and what to send.
    /// `None` when there is nothing to send or a reply is still arriving.
    pub fn start(
        &mut self,
        typed: &str,
        code: Option<&str>,
        images: Vec<Attachment>,
        system_prompt: &str,
    ) -> Option<(u64, Vec<Message>)> {
        let code = code.filter(|code| !code.is_empty());
        if self.reply.is_some() || (typed.is_empty() && code.is_none() && images.is_empty()) {
            return None;
        }
        let content = match code {
            Some(code) if typed.is_empty() => format!("Please analyze this code:\n```\n{code}\n```"),
            Some(code) => format!("[Code context]:\n```\n{code}\n```\n\n{typed}"),
            None => typed.to_owned(),
        };
        let mut shown = if typed.is_empty() && code.is_some() {
            "*(Code selection sent as context)*".to_owned()
        } else {
            typed.to_owned()
        };
        if !images.is_empty() {
            if !shown.is_empty() {
                shown.push_str("\n\n");
            }
            let names: Vec<String> = images.iter().map(|image| format!("Image: {}", image.name)).collect();
            shown.push_str(&names.join("\n"));
        }
        let images = images.into_iter().map(|image| image.data_url).collect();
        self.history.push(Message { role: "user".into(), content, images });
        self.bubbles.push(Bubble { role: Role::User, text: shown });
        self.bubbles.push(Bubble { role: Role::Assistant, text: String::new() });
        self.last_id += 1;
        self.reply = Some(Reply { id: self.last_id, text: String::new(), truncated: false });
        self.has_response = false;

        let system = (!system_prompt.is_empty()).then(|| Message {
            role: "system".into(),
            content: system_prompt.to_owned(),
            images: Vec::new(),
        });
        Some((self.last_id, system.into_iter().chain(self.history.iter().cloned()).collect()))
    }

    /// Events of a cleared or replaced request are ignored.
    pub fn apply(&mut self, id: u64, event: StreamEvent) -> Applied {
        let Some(reply) = self.reply.as_mut().filter(|reply| reply.id == id) else {
            return Applied::Ignored;
        };
        match event {
            StreamEvent::Content(text) => {
                reply.text.push_str(&text);
                if let Some(bubble) = self.bubbles.last_mut() {
                    bubble.text.clone_from(&reply.text);
                }
                Applied::Updated
            }
            StreamEvent::Truncated => {
                reply.truncated = true;
                Applied::Updated
            }
            StreamEvent::Done => self.finish(None),
            StreamEvent::Error(error) => self.finish(Some(error)),
        }
    }

    fn finish(&mut self, error: Option<String>) -> Applied {
        let Some(reply) = self.reply.take() else {
            return Applied::Ignored;
        };
        let shown = if reply.text.is_empty() {
            // Keeping a rejected image would make every later request fail too.
            if self.history.last().is_some_and(|message| !message.images.is_empty()) {
                self.history.pop();
            }
            error.unwrap_or_else(|| "[Connection error or empty response]".to_owned())
        } else {
            let mut shown = reply.text.clone();
            // A notice appended inside an open ``` block would be drawn as code.
            let mut in_code = false;
            parse_from(&reply.text, &mut in_code);
            if in_code && (reply.truncated || error.is_some()) {
                shown.push_str("\n```");
            }
            if reply.truncated {
                shown.push_str(TRUNCATED);
            }
            if let Some(error) = error {
                shown.push_str("\n\n");
                shown.push_str(&error);
            }
            self.history.push(Message { role: "assistant".into(), content: reply.text, images: Vec::new() });
            self.has_response = true;
            shown
        };
        if let Some(bubble) = self.bubbles.last_mut() {
            bubble.text = shown;
        }
        Applied::Finished
    }

    pub fn clear(&mut self) {
        *self = Session { last_id: self.last_id, ..Session::default() };
    }

    pub fn bubbles(&self) -> &[Bubble] {
        &self.bubbles
    }

    pub fn is_streaming(&self) -> bool {
        self.reply.is_some()
    }

    /// Whether the latest request produced a reply.
    pub fn has_response(&self) -> bool {
        self.has_response
    }

    pub fn last_response(&self) -> Option<&str> {
        self.history.iter().rev().find(|m| m.role == "assistant").map(|m| m.content.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WARNING: &str = "\n\n⚠ Response truncated (max_tokens limit reached). Increase in Config or split your request.";

    fn image() -> Attachment {
        Attachment { name: "a.png".into(), data_url: "data:x".into() }
    }

    #[test]
    fn code_context_is_sent_but_not_shown() {
        let mut s = Session::default();
        let (_, m) = s.start("q", Some("X"), vec![], "sys").unwrap();
        assert_eq!((m[0].role.as_str(), m[0].content.as_str()), ("system", "sys"));
        assert_eq!(m[1].content, "[Code context]:\n```\nX\n```\n\nq");
        assert_eq!(s.bubbles()[0].text, "q");
        let mut s = Session::default();
        let (_, m) = s.start("", Some("X"), vec![], "").unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].content, "Please analyze this code:\n```\nX\n```");
        assert_eq!(s.bubbles()[0].text, "*(Code selection sent as context)*");
    }

    #[test]
    fn nothing_to_send_and_busy() {
        let mut s = Session::default();
        assert!(s.start("", None, vec![], "sys").is_none());
        assert!(s.start("", Some(""), vec![], "sys").is_none());
        s.start("a", None, vec![], "").unwrap();
        assert!(s.is_streaming());
        assert!(s.start("b", None, vec![], "").is_none());
    }

    #[test]
    fn stale_events_after_clear_are_ignored() {
        let mut s = Session::default();
        let (old, _) = s.start("a", None, vec![], "").unwrap();
        s.clear();
        assert!(!s.is_streaming() && s.bubbles().is_empty());
        let (new, _) = s.start("b", None, vec![], "").unwrap();
        assert_eq!(s.apply(old, StreamEvent::Content("stale".into())), Applied::Ignored);
        assert_eq!(s.apply(new, StreamEvent::Content("ok".into())), Applied::Updated);
        assert_eq!(s.bubbles()[1].text, "ok");
    }

    #[test]
    fn failed_image_request_leaves_history() {
        let mut s = Session::default();
        let (id, m) = s.start("q", None, vec![image()], "").unwrap();
        assert_eq!(m[0].images.len(), 1);
        assert_eq!(s.bubbles()[0].text, "q\n\nImage: a.png");
        assert_eq!(s.apply(id, StreamEvent::Error("Error: HTTP 400".into())), Applied::Finished);
        assert_eq!(s.bubbles()[1].text, "Error: HTTP 400");
        assert!(!s.has_response());
        let (_, m) = s.start("again", None, vec![], "").unwrap();
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn a_reply_cut_inside_a_code_block_keeps_the_notice_outside_it() {
        for (end, notice) in [(StreamEvent::Done, WARNING), (StreamEvent::Error("boom".into()), "\n\nboom")] {
            let mut s = Session::default();
            let (id, _) = s.start("a", None, vec![], "").unwrap();
            s.apply(id, StreamEvent::Content("```\ncode".into()));
            if notice == WARNING {
                s.apply(id, StreamEvent::Truncated);
            }
            s.apply(id, end);
            assert_eq!(s.bubbles()[1].text, format!("```\ncode\n```{notice}"));
            assert_eq!(s.last_response(), Some("```\ncode"));
        }
    }

    #[test]
    fn partial_reply_keeps_text_and_shows_error_or_truncation() {
        let mut s = Session::default();
        let (id, _) = s.start("a", None, vec![], "").unwrap();
        s.apply(id, StreamEvent::Content("x".into()));
        s.apply(id, StreamEvent::Error("boom".into()));
        assert_eq!(s.bubbles()[1].text, "x\n\nboom");
        assert_eq!(s.last_response(), Some("x"));
        let (id, m) = s.start("b", None, vec![], "").unwrap();
        assert_eq!((m[1].role.as_str(), m[1].content.as_str()), ("assistant", "x"));
        s.apply(id, StreamEvent::Content("y".into()));
        s.apply(id, StreamEvent::Truncated);
        assert_eq!(s.apply(id, StreamEvent::Done), Applied::Finished);
        assert_eq!(s.bubbles()[3].text, format!("y{WARNING}"));
        assert_eq!(s.last_response(), Some("y"));
        assert!(s.has_response() && !s.is_streaming());
    }
}
