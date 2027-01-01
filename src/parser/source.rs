//! PHP identifiers may contain arbitrary high bytes. The parser needs UTF-8.
//! Keep the spelling reversible across files and translate only reported
//! positions. Spans used for slicing and lexing stay in parser coordinates.

use super::Diagnostic;
use php_lexer::{Lexer, TokenKind};
use php_rs_parser::source_map::{self, LineCol};
use std::borrow::Cow;
use std::fmt::Write;

/// File names and manifest keys use their actual Unicode spelling. Never
/// join a byte escape to a file whose name literally contains that escape.
pub(crate) fn original_utf8(value: &str) -> Option<Cow<'_, str>> {
    if !value.contains('⟦') {
        return Some(Cow::Borrowed(value));
    }
    let mut decoded = String::with_capacity(value.len());
    let mut rest = value;
    while let Some((before, after)) = rest.split_once('⟦') {
        decoded.push_str(before);
        decoded.push('⟦');
        rest = after.strip_prefix('⟦')?;
    }
    decoded.push_str(rest);
    Some(Cow::Owned(decoded))
}

/// PHP can also spell a raw byte with a string escape such as "\xA9".
/// The parser has already decoded these strings. Literal opening brackets
/// from the source have already been doubled.
pub(super) fn literal_name(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(name) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(name);
    }
    let mut name = String::new();
    for chunk in bytes.utf8_chunks() {
        name.push_str(chunk.valid());
        for byte in chunk.invalid() {
            write!(name, "⟦{byte:02X}⟧").unwrap();
        }
    }
    Cow::Owned(name)
}

#[derive(Default)]
pub(super) struct Expansions(Vec<(u32, u32)>);

impl Expansions {
    fn record(&mut self, end: usize, original_end: usize) {
        // The parser rejects source longer than its u32 span range.
        self.0.push((end as u32, (end - original_end) as u32));
    }

    fn extra(&self, offset: u32) -> u32 {
        let n = self.0.partition_point(|&(end, _)| end <= offset);
        if n == 0 { 0 } else { self.0[n - 1].1 }
    }
}

pub(super) struct SourceMap {
    pub parser: source_map::SourceMap,
    pub expansions: Expansions,
}

impl SourceMap {
    pub fn offset_to_line_col(&self, offset: u32) -> LineCol {
        let mut pos = self.parser.offset_to_line_col(offset);
        if !self.expansions.0.is_empty() {
            let start = self.parser.line_start(pos.line).unwrap_or(0);
            pos.col -= self.expansions.extra(start + pos.col) - self.expansions.extra(start);
        }
        pos
    }
}

pub(super) fn prepare(bytes: &[u8]) -> Result<(Cow<'_, str>, Expansions), Diagnostic> {
    let utf8 = std::str::from_utf8(bytes);
    if let Ok(text) = utf8
        && !text.contains('⟦')
    {
        return Ok((Cow::Borrowed(text), Expansions::default()));
    }

    let unsupported = || Diagnostic {
        location: None,
        message: "expected UTF-8 or non-binary source with a PHP opening tag".into(),
    };
    if utf8.is_err() && (bytes.contains(&0) || !bytes.contains(&b'<')) {
        return Err(unsupported());
    }
    let mut text = String::with_capacity(bytes.len());
    let mut expansions = Expansions::default();
    let mut original = 0;
    for chunk in bytes.utf8_chunks() {
        // Double a literal opening bracket so even a real class named
        // ⟦A9⟧ stays distinct from a class named by the single byte A9.
        for part in chunk.valid().split_inclusive('⟦') {
            text.push_str(part);
            original += part.len();
            if part.ends_with('⟦') {
                text.push('⟦');
                expansions.record(text.len(), original);
            }
        }
        for byte in chunk.invalid() {
            write!(text, "⟦{byte:02X}⟧").unwrap();
            original += 1;
            expansions.record(text.len(), original);
        }
    }
    if utf8.is_err() {
        // Opaque data alone would otherwise parse as a successful HTML file.
        let mut lexer = Lexer::new(&text);
        let first = lexer.next_token().kind;
        let has_tag = first == TokenKind::OpenTag
            || (first == TokenKind::InlineHtml && lexer.next_token().kind == TokenKind::OpenTag);
        if !has_tag {
            return Err(unsupported());
        }
    }
    Ok((Cow::Owned(text), expansions))
}

/// Recognise a generator's file header, without treating string literals,
/// inline comments in a method or prose about a marker as declarations.
pub(super) fn generated(source: &str) -> bool {
    if !source.contains("@generated") {
        return false;
    }
    let mut lexer = Lexer::new(source);
    if lexer.next_token().kind != TokenKind::OpenTag {
        return false;
    }
    loop {
        let token = lexer.next_token();
        if !token.kind.is_comment() {
            return false;
        }
        if lexer.token_text(&token).lines().any(|line| {
            let text = line.trim_start_matches([' ', '\t', '/', '*', '#']);
            let mut words = text.trim_end_matches("*/").split_whitespace();
            match words.next() {
                Some("@generated") => true,
                Some(name) if name.ends_with(".php") => {
                    words.next() == Some("@generated")
                        && words.next() == Some("by")
                        && words.next() == Some("Composer")
                }
                _ => false,
            }
        }) {
            return true;
        }
    }
}
