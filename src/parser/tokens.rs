use super::Diagnostic;
use crate::duplication::Token;
use php_ast::Span;
use php_lexer::{Lexer, TokenKind};
use php_rs_parser::source_map::SourceMap;
use std::collections::HashMap;

pub(super) struct TokenRanges {
    pub code_end: usize,
    pub imports: Vec<Span>,
}

/// IDs are local to one scan. Hash table lookups compare both the token
/// kind and its complete spelling, including bytes inside string literals.
#[derive(Default)]
pub(super) struct Dictionary {
    kinds: HashMap<TokenKind, HashMap<Box<str>, usize>>,
    next: usize,
}

impl Dictionary {
    fn separator(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    pub fn tokenize(
        &mut self,
        source: &str,
        map: &SourceMap,
        ranges: TokenRanges,
    ) -> Result<Vec<Token>, Diagnostic> {
        let mut lexer = Lexer::new(&source[..ranges.code_end]);
        let mut tokens = Vec::new();
        let mut imports = ranges.imports.into_iter().peekable();
        let mut import_end = 0;
        loop {
            let token = lexer.next_token();
            let id = match token.kind {
                TokenKind::Eof => break,
                TokenKind::InlineHtml | TokenKind::CloseTag => continue,
                _ if token.span.start < import_end => continue,
                // Only namespace imports have statement spans here. A unique
                // separator stops a match from joining code across the import.
                TokenKind::Use
                    if let Some(span) = imports.next_if(|s| s.start == token.span.start) =>
                {
                    import_end = span.end;
                    self.separator()
                }
                TokenKind::OpenTag => self.separator(),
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
