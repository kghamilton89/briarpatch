//! Additional source evidence collected only for --similar.
use crate::{duplication::Token, engine::Location, project::relative_path};
use php_lexer::TokenKind;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::Path,
};

const MINIMUM: usize = 100;

#[derive(Default)]
pub struct Index {
    pub(super) pending: Vec<(String, Location, Range<Location>)>,
    pub words: HashMap<usize, (TokenKind, Option<String>)>,
    pub bodies: Vec<Body>,
}

#[derive(Serialize)]
pub struct Site {
    pub path: String,
    pub name: String,
    pub line: u32,
    pub column: u32,
    pub tokens: usize,
}

impl Site {
    pub fn key(&self) -> (&str, u32, u32) {
        (&self.path, self.line, self.column)
    }
}

pub struct Body {
    pub site: Site,
    pub end: Location,
    pub tokens: Vec<(usize, Location)>,
    pub exact: HashSet<usize>,
}

impl Index {
    pub(super) fn register(&mut self, id: usize, kind: TokenKind, text: &str) {
        use TokenKind::*;
        let label = match kind {
            Variable if text != "$this" => Some(text.to_owned()),
            Identifier => Some(text.to_owned()),
            SingleQuotedString
            | IntLiteral
            | FloatLiteral
            | FloatLiteralSimple
            | FloatLiteralLeadingDot
            | HexIntLiteral
            | BinIntLiteral
            | OctIntLiteral
            | OctIntLiteralNew => None,
            DoubleQuotedString if !text.contains('$') => None,
            _ => return,
        };
        self.words.insert(id, (kind, label));
    }

    pub(super) fn collect(&mut self, path: &Path, tokens: &[Token]) {
        for (name, (line, column), range) in self.pending.drain(..) {
            let start = tokens.partition_point(|t| t.start < range.start);
            let stop = tokens.partition_point(|t| t.start < range.end);
            // The block includes its braces. Skipped migration bodies have
            // no interior tokens. Compare the entire block including callbacks.
            if stop < start + MINIMUM + 2 {
                continue;
            }
            let body = &tokens[start + 1..stop - 1];
            self.bodies.push(Body {
                site: Site {
                    path: relative_path(path),
                    name,
                    line,
                    column,
                    tokens: body.len(),
                },
                end: range.end,
                tokens: body.iter().map(|t| (t.id, t.start)).collect(),
                exact: HashSet::new(),
            });
        }
    }
}
