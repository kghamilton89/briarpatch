use super::Diagnostic;
use super::SourceMap;
use crate::duplication::Token;
use php_ast::Span;
use php_lexer::{Lexer, TokenKind};
use std::collections::HashMap;

pub(super) struct TokenRanges {
    pub code_end: usize,
    pub separators: Vec<Span>,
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
        mut comparison: Option<&mut super::similar::Index>,
    ) -> Result<Vec<Token>, Diagnostic> {
        let mut lexer = Lexer::new(&source[..ranges.code_end]);
        let mut tokens = Vec::new();
        let mut separators = ranges.separators.into_iter().peekable();
        let mut skip_end = 0;
        loop {
            let token = lexer.next_token();
            let id = match token.kind {
                TokenKind::Eof => break,
                TokenKind::InlineHtml | TokenKind::CloseTag => continue,
                _ if token.span.start < skip_end => continue,
                // A unique separator prevents matches across an import or
                // ignored migration method. Other tokens remain in scope.
                _ if let Some(span) = separators.next_if(|s| s.start == token.span.start) => {
                    skip_end = span.end;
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
                        if let Some(index) = comparison.as_deref_mut() {
                            index.register(self.next, kind, text);
                        }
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
