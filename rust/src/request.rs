use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Message {
    pub role: String,
    pub content: String,
    pub images: Vec<Arc<str>>,
}

pub fn request_body(
    model: &str,
    temperature: f64,
    max_tokens: u32,
    reasoning: bool,
    messages: &[Message],
) -> Value {
    let messages: Vec<Value> = messages
        .iter()
        .map(|message| {
            let content = if message.images.is_empty() {
                json!(message.content)
            } else {
                let mut parts = Vec::new();
                if !message.content.is_empty() {
                    parts.push(json!({"type": "text", "text": message.content}));
                }
                parts.extend(message.images.iter().map(|url| {
                    json!({"type": "image_url", "image_url": {"url": &**url}})
                }));
                json!(parts)
            };
            json!({"role": message.role, "content": content})
        })
        .collect();
    let mut body = json!({"model": model, "stream": true, "messages": messages});
    if reasoning {
        body["max_completion_tokens"] = json!(max_tokens);
    } else {
        body["temperature"] = json!(temperature);
        body["max_tokens"] = json!(max_tokens);
    }
    body
}

/// OpenAI reasoning models reject `temperature` and `max_tokens`.
pub fn uses_reasoning_params(host: &str, model: &str) -> bool {
    host.eq_ignore_ascii_case("api.openai.com")
        && ["gpt-5", "gpt-6", "o1", "o3", "o4"]
            .iter()
            .any(|prefix| model.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn request_preserves_text_and_images() {
        let body = request_body("model\"name", 0.7, 100, false, &[Message {
            role: "user".into(), content: "中文\n\"test\"".into(),
            images: vec!["data:image/png;base64,YQ==".into()],
        }]);
        let encoded = serde_json::to_string(&body).unwrap();
        let decoded: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded["model"], "model\"name");
        assert_eq!(decoded["messages"][0]["content"][0]["text"], "中文\n\"test\"");
        assert_eq!(decoded["messages"][0]["content"][1]["image_url"]["url"], "data:image/png;base64,YQ==");
        assert_eq!(decoded["stream"], true);
        assert_eq!(decoded["max_tokens"], 100);
        assert_eq!(decoded["temperature"], 0.7);
    }

    #[test]
    fn reasoning_params_only_for_openai_reasoning_models() {
        for m in ["gpt-5", "gpt-6-mini", "o1", "o3-mini", "o4"] {
            assert!(uses_reasoning_params("API.openai.com", m), "{m}");
        }
        assert!(!uses_reasoning_params("api.openai.com", "gpt-4o"));
        assert!(!uses_reasoning_params("localhost", "o3"));
    }

    #[test]
    fn reasoning_body_omits_temperature() {
        let body = request_body("o3", 0.7, 100, true, &[]);
        assert_eq!(body["max_completion_tokens"], 100);
        assert!(body.get("temperature").is_none() && body.get("max_tokens").is_none());
    }
}
