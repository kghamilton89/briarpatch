mod branches;
mod cognitive;
mod tokens;

use crate::duplication::Token;
use crate::engine::{Config, Finding};
use php_rs_parser::{ParseOptions, ParserContext, PhpVersion};
use tokens::Dictionary;

/// Count every declaration, including those below all limits. Two definitions
/// of the same symbol must not inherit a single allowance.
#[derive(Default)]
pub struct Declarations(std::collections::HashMap<String, usize>);

impl Declarations {
    pub fn record(&mut self, symbol: &str) {
        *self.0.entry(symbol.to_ascii_lowercase()).or_default() += 1;
    }

    pub fn count(&self, symbol: &str) -> usize {
        self.0
            .get(&symbol.to_ascii_lowercase())
            .copied()
            .unwrap_or_default()
    }
}

pub struct Parser<'a> {
    context: ParserContext,
    dictionary: Dictionary,
    declarations: Option<&'a mut Declarations>,
}

pub struct Diagnostic {
    /// One-based line and UTF-8 byte column, when the parser supplied a span.
    pub location: Option<(u32, u32)>,
    pub message: String,
}

impl<'a> Parser<'a> {
    pub fn new(declarations: Option<&'a mut Declarations>) -> Self {
        let options = ParseOptions::default().version(PhpVersion::Php85);
        Self {
            dictionary: Dictionary::default(),
            context: ParserContext::with_options(options),
            declarations,
        }
    }

    pub fn parse(
        &mut self,
        source: &str,
        config: Option<&Config>,
    ) -> Result<(Vec<Finding>, Vec<Token>), Diagnostic> {
        // Recovery can produce a complete-looking tree even for broken input.
        // Keep the first cause per file and discard the tree before the next parse.
        let result = self.context.reparse(source);
        if let Some(error) = result.errors.first() {
            let location = result
                .source_map
                .offset_to_line_col(error.span().start)
                .to_one_based();
            return Err(Diagnostic {
                location: Some(location),
                message: error.to_string(),
            });
        }
        if result.errors_truncated {
            return Err(Diagnostic {
                location: None,
                message: "parser diagnostics truncated".into(),
            });
        }
        let Some(config) = config else {
            return Ok((Vec::new(), Vec::new()));
        };
        let (findings, code_end) = branches::check(
            &result.program,
            &result.source_map,
            config,
            source,
            self.declarations.as_deref_mut(),
        )?;
        let tokens = if config.max_duplicate_tokens.is_some() {
            self.dictionary
                .tokenize(&source[..code_end], &result.source_map)?
        } else {
            Vec::new()
        };
        Ok((findings, tokens))
    }
}
