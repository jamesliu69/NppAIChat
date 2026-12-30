#[derive(Debug, PartialEq)]
pub struct Endpoint {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// Splits a configured base URL and appends `/chat/completions`.
pub fn parse_endpoint(input: &str) -> Result<Endpoint, String> {
    let input = input.trim();
    let invalid = || format!("Error: Invalid API endpoint: {input}");
    let (scheme, rest) = input.split_once("://").unwrap_or(("https", input));
    let secure = if scheme.eq_ignore_ascii_case("https") {
        true
    } else if scheme.eq_ignore_ascii_case("http") {
        false
    } else {
        return Err(invalid());
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    // A colon inside [..] belongs to an IPv6 address, not to a port.
    let port_colon = authority
        .rfind(':')
        .filter(|&colon| !authority[colon..].contains(']'));
    let (host, port) = match port_colon {
        Some(colon) => (
            &authority[..colon],
            authority[colon + 1..].parse().map_err(|_| invalid())?,
        ),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(invalid());
    }
    Ok(Endpoint {
        secure,
        host: host.to_owned(),
        port,
        path: format!("{}/chat/completions", path.trim_end_matches('/')),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_endpoint_forms() {
        let e = |s: &str| parse_endpoint(s).map(|e| (e.secure, e.host, e.port, e.path));
        let ok = |s: bool, h: &str, p: u16, path: &str| Ok::<_, String>((s, h.to_string(), p, path.to_string()));
        assert_eq!(e("https://api.openai.com/v1"), ok(true, "api.openai.com", 443, "/v1/chat/completions"));
        assert_eq!(e("http://localhost:11434"), ok(false, "localhost", 11434, "/chat/completions"));
        assert_eq!(e("  api.deepseek.com/  "), ok(true, "api.deepseek.com", 443, "/chat/completions"));
        assert_eq!(e("HTTP://[::1]:8080/v1/"), ok(false, "[::1]", 8080, "/v1/chat/completions"));
        for bad in ["", "https://", "http://h:99999", "ftp://h"] {
            assert!(e(bad).is_err(), "{bad}");
        }
    }
}
