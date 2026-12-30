#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub endpoint: String,
    pub model: String,
    pub api_key: String,
    pub system_prompt: String,
    pub temperature: f64,
    pub max_tokens: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            endpoint: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
            api_key: String::new(),
            system_prompt: "You are a helpful assistant. Always respond in the same language as the user's input.".into(),
            temperature: 0.7,
            // Reasoning models spend hidden tokens from this budget too.
            max_tokens: 16384,
        }
    }
}

/// INI values are one line; keeps multi-line system prompts intact.
pub fn escape_ini(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\r', "\\r").replace('\n', "\\n")
}

pub fn unescape_ini(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            other => {
                out.push('\\');
                out.extend(other);
            }
        }
    }
    out
}

pub fn parse_temperature(text: &str) -> Option<f64> {
    text.trim().parse().ok().filter(|t| *t > 0.0 && *t <= 2.0)
}

pub fn parse_max_tokens(text: &str) -> Option<u32> {
    text.trim().parse().ok().filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_cpp_source_except_max_tokens() {
        let c = Config::default();
        assert_eq!((c.endpoint.as_str(), c.model.as_str(), c.api_key.as_str()), ("https://api.openai.com/v1", "gpt-4o-mini", ""));
        assert_eq!(c.system_prompt, "You are a helpful assistant. Always respond in the same language as the user's input.");
        assert_eq!((c.temperature, c.max_tokens), (0.7, 16384));
    }

    #[test]
    fn ini_escape_round_trips() {
        let v = "a\r\nb\\n \"q\"  \n中😀";
        assert!(!escape_ini(v).contains(['\r', '\n']));
        assert_eq!(unescape_ini(&escape_ini(v)), v);
    }

    #[test]
    fn number_limits() {
        assert_eq!(parse_temperature("0.7"), Some(0.7));
        assert_eq!(parse_temperature("0.700000"), Some(0.7));
        for bad in ["0", "2.1", "x", ""] {
            assert_eq!(parse_temperature(bad), None);
        }
        assert_eq!(parse_max_tokens(" 16384 "), Some(16384));
        assert_eq!(parse_max_tokens("0"), None);
    }
}
