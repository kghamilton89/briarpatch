mod branches;
mod cognitive;
// Exercise extraction evidence on fixtures before connecting it to reports.
#[cfg(test)]
mod candidates;
#[cfg(test)]
mod dependencies;
pub mod similar;
mod source;
mod tokens;
mod types;

use crate::duplication::Token;
use crate::engine::{Config, Finding};
use php_ast::{Span, resolve::NameResolver};
use php_rs_parser::{ParseOptions, ParserContext, PhpVersion};
use source::SourceMap;
pub(crate) use source::original_utf8;
use std::{ops::ControlFlow, path::Path};
use tokens::Dictionary;

/// Count every declaration, including those below all limits. Two definitions
/// of the same symbol must not inherit a single allowance.
#[derive(Default)]
pub struct Declarations {
    names: std::collections::HashMap<String, usize>,
    hints_only: bool,
    // Only the working side of a Git audit needs passing measurements.
    audit_symbols: std::collections::HashSet<String>,
    // None disables collection outside Git audits. A second direct closure
    // invalidates the site even when it scores below every rule limit.
    closures: Option<std::collections::HashMap<String, Option<ClosureSite>>>,
}

struct ClosureSite {
    symbol: String,
    prefix: u128,
    suffix: u128,
}

impl Declarations {
    pub fn for_audit() -> Self {
        Self {
            closures: Some(Default::default()),
            ..Self::default()
        }
    }

    pub fn audit_worktree(&self, symbols: impl Iterator<Item = String>) -> Self {
        let mut current = Self::for_audit();
        current.audit_symbols.extend(symbols);
        // Keep passing measurements for possible replacements as well. A
        // measurement alone never establishes a match.
        for (owner, site) in self.closures.iter().flatten() {
            if let Some(site) = site
                && current.audit_symbols.contains(&site.symbol)
            {
                current.audit_symbols.insert(owner.clone());
            }
        }
        current
    }

    fn closure_site(&mut self, owner: &str, symbol: &str, prefix: &str, suffix: &str) {
        let Some(sites) = &mut self.closures else {
            return;
        };
        if !crate::engine::named_symbol(owner) {
            return;
        }
        let fingerprint = |s: &str| xxhash_rust::xxh3::xxh3_128(s.replace("\r\n", "\n").as_bytes());
        let owner = owner.to_ascii_lowercase();
        if self.audit_symbols.contains(&owner) {
            self.audit_symbols.insert(symbol.to_ascii_lowercase());
        }
        sites
            .entry(owner)
            .and_modify(|site| *site = None)
            .or_insert_with(|| {
                Some(ClosureSite {
                    symbol: symbol.to_ascii_lowercase(),
                    prefix: fingerprint(prefix),
                    suffix: fingerprint(suffix),
                })
            });
    }

    pub fn edited_closures<'a>(
        &'a self,
        old: &'a Self,
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.closures
            .iter()
            .flatten()
            .filter_map(move |(owner, site)| {
                let current = site.as_ref()?;
                let prior = old.closures.as_ref()?.get(owner)?.as_ref()?;
                (current.symbol != prior.symbol
                    && current.prefix == prior.prefix
                    && current.suffix == prior.suffix
                    && self.count(owner) == 1
                    && old.count(owner) == 1
                    && self.count(&current.symbol) == 1
                    && old.count(&prior.symbol) == 1)
                    .then_some((prior.symbol.as_str(), current.symbol.as_str()))
            })
    }

    pub fn for_hints() -> Self {
        Self {
            hints_only: true,
            ..Self::default()
        }
    }

    pub fn record(&mut self, symbol: &str) {
        *self.names.entry(symbol.to_ascii_lowercase()).or_default() += 1;
    }

    pub fn count(&self, symbol: &str) -> usize {
        self.names
            .get(&symbol.to_ascii_lowercase())
            .copied()
            .unwrap_or_default()
    }
}

fn qualified(name: &str, names: &NameResolver) -> String {
    match names.namespace() {
        Some(ns) => format!("{ns}\\{name}"),
        None => name.to_owned(),
    }
}

fn check_depth(depth: usize, map: &SourceMap, span: Span) -> ControlFlow<Diagnostic> {
    if depth >= 512 {
        return ControlFlow::Break(Diagnostic {
            location: Some(map.offset_to_line_col(span.start).to_one_based()),
            message: "expression too deep to analyse".into(),
        });
    }
    ControlFlow::Continue(())
}

pub enum Analysis<'a> {
    Parse,
    Combined(
        &'a mut crate::symbols::callables::ProjectHints,
        &'a Config,
        &'a mut Declarations,
    ),
    Symbols(
        &'a mut crate::symbols::callables::ProjectHints,
        Option<&'a mut crate::symbols::classes::Evidence>,
    ),
    Similar(&'a Config, &'a mut similar::Index),
    Check(&'a Config, Option<&'a mut Declarations>),
}

#[derive(Default)]
pub struct Parsed {
    pub php_command: bool,
    pub attributed: bool,
    pub generated: bool,
    pub checked: usize,
    pub lines: usize,
    pub findings: Vec<Finding>,
    pub tokens: Vec<Token>,
    pub types: Vec<crate::symbols::Declaration>,
    pub class_references: Vec<crate::symbols::Relation<crate::symbols::ClassUse>>,
    pub includes: Vec<crate::symbols::includes::Include>,
    pub routes: Vec<crate::symbols::laravel::Registration>,
    pub route_blocks: std::collections::HashSet<crate::engine::Location>,
    pub route_actions: Vec<crate::symbols::laravel::Action>,
    pub policy_overrides: Vec<crate::symbols::laravel::PolicyOverride>,
    pub provider_list: Option<crate::symbols::laravel::ProviderList>,
    pub calls: Vec<crate::symbols::methods::Call>,
    pub functions: Vec<crate::symbols::callables::Function>,
    pub function_calls: Vec<crate::symbols::callables::Reference>,
    pub references: Vec<crate::symbols::callables::Reference>,
    pub callbacks: Vec<crate::symbols::callables::Callback>,
    pub wrapper_calls: Vec<crate::symbols::callables::WrapperCall>,
    pub reflections: Vec<crate::symbols::callables::Reflection>,
}

pub struct Parser<'a> {
    context: ParserContext,
    dictionary: Dictionary,
    analysis: Analysis<'a>,
}

pub struct Diagnostic {
    /// One-based line and original byte column, when the parser supplied a span.
    pub location: Option<(u32, u32)>,
    pub message: String,
}

impl<'a> Parser<'a> {
    pub fn new(analysis: Analysis<'a>) -> Self {
        let options = ParseOptions::default().version(PhpVersion::Php85);
        Self {
            dictionary: Dictionary::default(),
            context: ParserContext::with_options(options),
            analysis,
        }
    }

    pub fn parse(&mut self, bytes: &[u8]) -> Result<Parsed, Diagnostic> {
        self.parse_file(bytes, false, Path::new(""))
    }

    pub fn parse_file(
        &mut self,
        bytes: &[u8],
        command: bool,
        path: &Path,
    ) -> Result<Parsed, Diagnostic> {
        let (source, expansions) = source::prepare(bytes)?;
        let source = source.as_ref();
        // Recovery can produce a complete-looking tree even for broken input.
        // Keep the first cause per file and discard the tree before the next parse.
        let result = self.context.reparse(source);
        let map = SourceMap {
            parser: result.source_map,
            expansions,
        };
        if let Some(error) = result.errors.first() {
            let location = map.offset_to_line_col(error.span().start).to_one_based();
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
        let mut file = Parsed::default();
        let mut comparison = None;
        let (config, declarations) = match &mut self.analysis {
            Analysis::Parse => return Ok(Parsed::default()),
            Analysis::Symbols(hints, classes) => {
                let mut file =
                    types::collect(&result.program, &map, hints, classes.as_deref_mut())?;
                if let Some(evidence) = classes {
                    evidence.observe_file(source, path.starts_with("tests") && !command);
                    file.generated = source::generated(source);
                }
                return Ok(file);
            }
            Analysis::Combined(hints, config, counts) => {
                file = types::collect(&result.program, &map, hints, None)?;
                // Extensionless commands provide caller evidence only, as in review.
                if command {
                    return Ok(file);
                }
                (
                    *config,
                    (counts.hints_only || !config.exceptions.is_empty()).then_some(&mut **counts),
                )
            }
            Analysis::Similar(config, index) => {
                index.pending.clear();
                comparison = Some(&mut **index);
                (*config, None)
            }
            Analysis::Check(config, declarations) => (*config, declarations.as_deref_mut()),
        };
        let (mut findings, mut ranges, checked) = branches::check(
            &result.program,
            &map,
            config,
            source,
            declarations,
            &mut file.route_blocks,
            comparison.as_deref_mut(),
        )?;
        if config.ignore_route_registration_lines {
            findings
                .retain(|f| f.rule != "function-lines" || !file.route_blocks.contains(&f.location));
        }
        if config.ignore_laravel_migration_boilerplate
            && path
                .parent()
                .is_some_and(|p| p.ends_with("database/migrations"))
        {
            for (name, span) in types::migration_methods(&result.program) {
                let location = map.offset_to_line_col(name.start).to_one_based();
                findings.retain(|f| f.rule != "function-lines" || f.location != location);
                ranges.separators.push(span);
            }
            ranges.separators.sort_unstable_by_key(|s| s.start);
        }
        let excluded = |paths: &[String]| paths.iter().any(|base| path.starts_with(base));
        if excluded(&config.exclude_from_function_lines) {
            findings.retain(|f| f.rule != "function-lines");
        }
        let tokens = if config.max_duplicate_tokens.is_some()
            && !excluded(&config.exclude_from_duplication)
        {
            let tokens =
                self.dictionary
                    .tokenize(source, &map, ranges, comparison.as_deref_mut())?;
            if let Some(index) = comparison {
                index.collect(path, &tokens);
            }
            tokens
        } else {
            Vec::new()
        };
        Ok(Parsed {
            checked,
            generated: matches!(self.analysis, Analysis::Combined(..)) && source::generated(source),
            lines: if matches!(self.analysis, Analysis::Combined(..)) {
                bytes.iter().filter(|&&b| b == b'\n').count()
                    + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))
            } else {
                0
            },
            findings,
            tokens,
            ..file
        })
    }
}
