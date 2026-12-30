//! Line breaking for reply bubbles, with the measuring left to the caller.
//! Follows the second half of `LayoutChatMarkdown` in `src/ChatMarkdown.h`.

use crate::markdown::{parse_from, Block};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub code: bool,
    pub heading: bool,
}

#[derive(Debug)]
pub struct Run {
    pub text: String,
    pub style: Style,
    pub width: i32,
}

#[derive(Debug, Default)]
pub struct Line {
    pub runs: Vec<Run>,
    pub indent: i32,
    pub code_block: bool,
    pub heading: bool,
}

/// Bytes of the longest prefix no wider than `width`. Probes grow from one
/// character, so a huge token is never measured as a whole.
fn fit(text: &str, width: i32, style: Style, measure: &mut dyn FnMut(&str, Style) -> i32) -> usize {
    let ends: Vec<usize> = text.char_indices().map(|(i, c)| i + c.len_utf8()).take(width.max(0) as usize + 1).collect();
    let mut fits = |count: usize| measure(&text[..ends[count - 1]], style) <= width;
    let (mut good, mut probe) = (0, 1);
    while probe <= ends.len() && fits(probe) {
        good = probe;
        probe *= 2;
    }
    let mut bad = probe.min(ends.len() + 1);
    while good + 1 < bad {
        let middle = (good + bad) / 2;
        if fits(middle) {
            good = middle;
        } else {
            bad = middle;
        }
    }
    if good == 0 {
        0
    } else {
        ends[good - 1]
    }
}

/// Bytes of the next unbreakable piece: a word or a run of spaces in Latin
/// text, a single character from U+2E80 up (CJK, emoji).
fn token(text: &str) -> usize {
    let is_space = |c: char| c == ' ' || c == '\t';
    let mut chars = text.char_indices();
    let Some((_, first)) = chars.next() else {
        return 0;
    };
    if first >= '\u{2E80}' {
        return first.len_utf8();
    }
    chars
        .find(|&(_, c)| c >= '\u{2E80}' || is_space(c) != is_space(first))
        .map_or(text.len(), |(i, _)| i)
}

pub fn layout(blocks: &[Block], max_width: i32, measure: &mut dyn FnMut(&str, Style) -> i32) -> Vec<Line> {
    let mut lines = Vec::new();
    for block in blocks {
        let mut line = Line { code_block: block.code_block, heading: block.heading, ..Line::default() };
        let mut indent = 0;
        let mut width = 0;
        if let Some(prefix) = &block.prefix {
            let style = Style { bold: false, code: false, heading: block.heading };
            indent = measure(prefix, style);
            line.runs.push(Run { text: prefix.clone(), style, width: indent });
            width = indent;
        }
        macro_rules! wrap {
            () => {{
                let next = Line { indent, code_block: block.code_block, heading: block.heading, ..Line::default() };
                lines.push(std::mem::replace(&mut line, next));
                width = indent;
            }};
        }
        for span in &block.spans {
            let style = Style { bold: span.bold, code: span.code || block.code_block, heading: block.heading };
            let mut rest = span.text.as_str();
            while !rest.is_empty() {
                let mut count = token(rest);
                let space = rest.starts_with([' ', '\t']);
                // Spaces may be dropped at a line break, except inside code blocks.
                let keep = !space || block.code_block;
                let room = max_width - indent;
                let token_width;
                if keep && fit(&rest[..count], room, style, measure) < count {
                    // Wider than a whole line: cut it.
                    if width >= max_width {
                        wrap!();
                    }
                    let fitting = fit(&rest[..count], max_width - width, style, measure);
                    if fitting == 0 && width > indent {
                        wrap!();
                        continue;
                    }
                    count = if fitting > 0 { fitting } else { rest.chars().next().map_or(0, char::len_utf8) };
                    token_width = measure(&rest[..count], style);
                } else {
                    token_width = measure(&rest[..count], style);
                    if keep && width > indent && width + token_width > max_width {
                        wrap!();
                    }
                }
                if keep || (width > indent && width + token_width <= max_width) {
                    line.runs.push(Run { text: rest[..count].to_owned(), style, width: token_width });
                    width += token_width;
                }
                rest = &rest[count..];
            }
        }
        lines.push(line);
    }
    lines
}

/// The lines of one reply, kept between refreshes. A finished source line never
/// changes as text streams in, so only the unfinished one is laid out again.
// shortcut: one paragraph with no newline is still laid out whole on each redraw (0.5s at
// 3,000 CJK characters); cache character widths if that starts to matter.
#[derive(Default)]
pub struct Document {
    pub lines: Vec<Line>,
    width: i32,
    /// The source through its last newline, and what it produced.
    done: String,
    done_lines: usize,
    in_code: bool,
}

impl Document {
    pub fn update(&mut self, text: &str, width: i32, measure: &mut dyn FnMut(&str, Style) -> i32) {
        if width != self.width || !text.starts_with(&self.done) {
            *self = Document { width, ..Document::default() };
        }
        self.lines.truncate(self.done_lines);
        let fresh = &text[self.done.len()..];
        if let Some(end) = fresh.rfind('\n') {
            self.lines.extend(layout(&parse_from(&fresh[..end], &mut self.in_code), width, measure));
            self.done_lines = self.lines.len();
            self.done.push_str(&fresh[..=end]);
        }
        let mut in_code = self.in_code;
        self.lines.extend(layout(&parse_from(&text[self.done.len()..], &mut in_code), width, measure));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse;

    fn lines(src: &str, width: i32) -> Vec<String> {
        layout(&parse(src), width, &mut |t, _| t.chars().count() as i32 * 10)
            .iter()
            .map(|l| l.runs.iter().map(|r| r.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn wraps_words_cjk_emoji_and_long_tokens() {
        assert_eq!(lines("aaaa bbbb", 40), ["aaaa", "bbbb"]);
        assert_eq!(lines("中文字串", 20), ["中文", "字串"]);
        assert_eq!(lines("😀😀😀", 20), ["😀😀", "😀"]);
        assert_eq!(lines("abcdefgh", 30), ["abc", "def", "gh"]);
    }

    #[test]
    fn list_continuation_is_indented() {
        let l = layout(&parse("- aaaa bbbb"), 70, &mut |t, _| t.chars().count() as i32 * 10);
        assert_eq!((l.len(), l[1].indent), (2, 30));
    }

    fn measure(t: &str, _: Style) -> i32 {
        t.chars().count() as i32 * 10
    }

    #[test]
    fn appending_matches_a_full_layout() {
        let source = "# T\r\n- item one two\n```\ncode **x**\n```\n中文段落 and words\n\n**bold** tail\n";
        for width in [40, 200] {
            let mut document = Document::default();
            for (start, c) in source.char_indices() {
                let text = &source[..start + c.len_utf8()];
                document.update(text, width, &mut measure);
                let full = layout(&parse(text), width, &mut measure);
                assert_eq!(format!("{:?}", document.lines), format!("{full:?}"), "{text:?}");
            }
            // A changed width or different text starts over.
            for (text, width) in [(source, width + 30), ("other\ntext", width)] {
                document.update(text, width, &mut measure);
                let full = layout(&parse(text), width, &mut measure);
                assert_eq!(format!("{:?}", document.lines), format!("{full:?}"));
            }
        }
    }

    #[test]
    fn appending_measures_only_the_unfinished_line() {
        let mut text = "word word\n".repeat(1000);
        let mut document = Document::default();
        document.update(&text, 200, &mut measure);
        text.push_str("more");
        let mut calls = 0;
        document.update(&text, 200, &mut |t, s| {
            calls += 1;
            measure(t, s)
        });
        assert!(calls < 10, "{calls}");
    }

    #[test]
    fn zero_width_terminates() {
        assert!(!lines("abc", 0).is_empty());
    }

    #[test]
    fn huge_token_is_never_measured_whole() {
        let mut longest = 0;
        let source = "x".repeat(100_000);
        let l = layout(&parse(&source), 500, &mut |t, _| {
            longest = longest.max(t.len());
            t.len() as i32 * 10
        });
        assert_eq!(l.len(), 2000);
        assert!(longest <= 200, "{longest}");
    }
}
