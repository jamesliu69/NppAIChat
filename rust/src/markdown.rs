//! The subset of Markdown drawn in reply bubbles, as parsed by `src/ChatMarkdown.h`.

#[derive(Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub code: bool,
}

/// One source line.
#[derive(Debug, PartialEq)]
pub struct Block {
    pub prefix: Option<String>,
    pub spans: Vec<Span>,
    pub code_block: bool,
    pub heading: bool,
}

#[cfg(test)]
pub fn parse(text: &str) -> Vec<Block> {
    parse_from(text, &mut false)
}

/// `in_code` carries an open ``` fence into the text and out of it.
pub fn parse_from(text: &str, in_code: &mut bool) -> Vec<Block> {
    let mut blocks = Vec::new();
    for line in text.split('\n') {
        let mut line = line.strip_suffix('\r').unwrap_or(line);
        if line.starts_with("```") {
            *in_code = !*in_code;
            continue;
        }
        let mut block = Block { prefix: None, spans: Vec::new(), code_block: *in_code, heading: false };
        if !*in_code {
            let hashes = line.bytes().take(6).take_while(|&b| b == b'#').count();
            if hashes > 0 && line[hashes..].starts_with(' ') {
                block.heading = true;
                line = &line[hashes + 1..];
            }
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            if ["- ", "* ", "+ "].iter().any(|marker| line.starts_with(marker)) {
                block.prefix = Some("\u{2022}  ".into());
                line = &line[2..];
            } else if digits > 0 && line[digits..].starts_with(". ") {
                block.prefix = Some(format!("{}  ", &line[..=digits]));
                line = &line[digits + 2..];
            }
        }
        block.spans = spans(line, *in_code);
        blocks.push(block);
    }
    blocks
}

fn spans(line: &str, in_code: bool) -> Vec<Span> {
    let chars: Vec<char> = line.chars().collect();
    let mut spans: Vec<Span> = Vec::new();
    let mut bold_marker = None;
    let mut code = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // A marker without a partner stays as literal text.
        if !in_code && c == '`' && (code || chars[i + 1..].contains(&'`')) {
            code = !code;
            i += 1;
            continue;
        }
        if !in_code && !code && matches!(c, '*' | '_') && chars.get(i + 1) == Some(&c) {
            let closes = bold_marker == Some(c);
            if closes || (bold_marker.is_none() && chars[i + 2..].windows(2).any(|w| w == [c, c])) {
                bold_marker = if closes { None } else { Some(c) };
                i += 2;
                continue;
            }
        }
        let bold = bold_marker.is_some();
        if spans.last().is_none_or(|s| s.bold != bold || s.code != code) {
            spans.push(Span { text: String::new(), bold, code });
        }
        if let Some(span) = spans.last_mut() {
            if c == '\t' {
                span.text.push_str("    ");
            } else {
                span.text.push(c);
            }
        }
        i += 1;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(b: &Block) -> Vec<(&str, bool, bool)> {
        b.spans.iter().map(|s| (s.text.as_str(), s.bold, s.code)).collect()
    }

    #[test]
    fn blocks() {
        let b = parse("# T\n- a\n12. b\n```\n**x**\n```");
        assert!(b[0].heading && texts(&b[0]) == [("T", false, false)]);
        assert_eq!(b[1].prefix.as_deref(), Some("\u{2022}  "));
        assert_eq!(b[2].prefix.as_deref(), Some("12.  "));
        assert!(b[3].code_block && texts(&b[3]) == [("**x**", false, false)]);
        assert_eq!(b.len(), 4);
    }

    #[test]
    fn inline() {
        assert_eq!(texts(&parse("**b** `c`")[0]), [("b", true, false), (" ", false, false), ("c", false, true)]);
        assert_eq!(texts(&parse("a ` b **x")[0]), [("a ` b **x", false, false)]);
        assert_eq!(texts(&parse("\ty")[0]), [("    y", false, false)]);
        assert_eq!(texts(&parse("__中__文\r")[0]), [("中", true, false), ("文", false, false)]);
    }

    #[test]
    fn blank_lines_are_kept() {
        assert_eq!(parse("a\n\nb").len(), 3);
        assert!(parse("a\n\nb")[1].spans.is_empty());
    }
}
