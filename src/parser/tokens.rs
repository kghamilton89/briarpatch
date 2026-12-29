use super::Diagnostic;
use crate::duplication::Token;
use php_lexer::{Lexer, TokenKind};
use php_rs_parser::source_map::SourceMap;
use std::collections::HashMap;

/// IDs are local to one scan. Hash table lookups compare both the token
/// kind and its complete spelling, including bytes inside string literals.
#[derive(Default)]
pub(super) struct Dictionary {
    kinds: HashMap<TokenKind, HashMap<Box<str>, usize>>,
    next: usize,
}

impl Dictionary {
    pub fn tokenize(&mut self, source: &str, map: &SourceMap) -> Result<Vec<Token>, Diagnostic> {
        let mut lexer = Lexer::new(source);
        let mut tokens = Vec::new();
        loop {
            let token = lexer.next_token();
            let id = match token.kind {
                TokenKind::Eof => break,
                TokenKind::InlineHtml | TokenKind::CloseTag => continue,
                // Unique even across files. The opening tag also separates
                // adjacent PHP blocks with no intervening HTML.
                TokenKind::OpenTag => {
                    self.next += 1;
                    self.next
                }
                kind if kind.is_comment() => continue,
                kind => {
                    let text = lexer.token_text(&token);
                    let spellings = self.kinds.entry(kind).or_default();
                    if let Some(&id) = spellings.get(text) {
                        id
                    } else {
                        self.next += 1;
                        spellings.insert(text.into(), self.next);
                        self.next
                    }
                }
            };
            tokens.push(Token {
                id,
                start: map.offset_to_line_col(token.span.start).to_one_based(),
                end: map.offset_to_line_col(token.span.end).to_one_based(),
            });
        }
        if let Some(error) = lexer.errors().first() {
            return Err(Diagnostic {
                location: Some(map.offset_to_line_col(error.span.start).to_one_based()),
                message: format!("tokenization failed: {:?}", error.kind),
            });
        }
        Ok(tokens)
    }
}
