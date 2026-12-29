mod branches;
mod cognitive;

use crate::engine::{Config, Finding};
use php_rs_parser::{ParseOptions, ParserContext, PhpVersion};

pub struct Parser(ParserContext);

pub struct Diagnostic {
    /// One-based line and UTF-8 byte column, when the parser supplied a span.
    pub location: Option<(u32, u32)>,
    pub message: String,
}

impl Parser {
    pub fn new() -> Self {
        let options = ParseOptions::default().version(PhpVersion::Php85);
        Self(ParserContext::with_options(options))
    }

    pub fn parse(
        &mut self,
        source: &str,
        config: Option<&Config>,
    ) -> Result<Vec<Finding>, Diagnostic> {
        // Recovery can produce a complete-looking tree even for broken input.
        // Keep the first cause per file and discard the tree before the next parse.
        let result = self.0.reparse(source);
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
        match config {
            Some(config) => branches::check(&result.program, &result.source_map, config),
            None => Ok(Vec::new()),
        }
    }
}
