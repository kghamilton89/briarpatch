use super::SourceMap;
use super::{
    Declarations, Diagnostic,
    cognitive::{self, Target},
    tokens::TokenRanges,
};
use crate::engine::{
    Branch, Config, Decision, Finding, Hotspot, Location, Metrics, check_function,
};
use php_ast::{
    AssignOp, CatchClause, ClassMember, ClassMemberKind, EnumMember, EnumMemberKind, Expr,
    ExprKind, IfStmt, MatchArm, MethodDecl, Program, Span, Stmt, StmtKind,
    resolve::NameResolver,
    visitor::{self, Visitor},
};
use std::ops::ControlFlow;

type Walk = ControlFlow<Diagnostic>;

pub(super) fn check(
    program: &Program<'_, '_>,
    map: &SourceMap,
    config: &Config,
    source: &str,
    declarations: Option<&mut Declarations>,
    route_blocks: &mut std::collections::HashSet<Location>,
    comparison: Option<&mut super::similar::Index>,
) -> Result<(Vec<Finding>, TokenRanges, usize), Diagnostic> {
    let mut visitor = Branches {
        map,
        config,
        source,
        declarations,
        route_blocks,
        comparison,
        ranges: TokenRanges {
            code_end: source.len(),
            separators: Vec::new(),
        },
        findings: Vec::new(),
        checked: 0,
        current: None,
        expression_depth: 0,
        names: NameResolver::new(),
        class: None,
    };
    if let ControlFlow::Break(error) = visitor.visit_program(program) {
        return Err(error);
    }
    // Nested functions finish first. Report in declaration order instead.
    visitor.findings.sort_by_key(|finding| finding.location);
    Ok((visitor.findings, visitor.ranges, visitor.checked))
}

#[derive(Default)]
struct Function {
    source_range: std::ops::Range<usize>,
    children: Vec<(u32, u32)>,
    owner: Option<String>,
    identity: Option<String>,
    // A try group affects physical nesting. Only its catches add cognitive depth.
    cognitive_depth: u32,
    cognitive_points: u64,
    guard_candidates: Vec<cognitive::Candidate>,
    blocks: Vec<(&'static str, Span, u64)>,
    recursion_target: Option<Target>,
    depth: u32,
    metrics: Metrics,
}

struct Branches<'a> {
    map: &'a SourceMap,
    config: &'a Config,
    source: &'a str,
    declarations: Option<&'a mut Declarations>,
    route_blocks: &'a mut std::collections::HashSet<Location>,
    comparison: Option<&'a mut super::similar::Index>,
    ranges: TokenRanges,
    findings: Vec<Finding>,
    checked: usize,
    current: Option<Function>,
    expression_depth: usize,
    names: NameResolver,
    class: Option<String>,
}

impl Branches<'_> {
    fn location(&self, span: Span) -> Location {
        self.map.offset_to_line_col(span.start).to_one_based()
    }

    fn class_scope(&mut self, name: Option<&str>, walk: impl FnOnce(&mut Self) -> Walk) -> Walk {
        let class = name.map(|n| super::qualified(n, &self.names));
        let outer = std::mem::replace(&mut self.class, class);
        let result = walk(self);
        self.class = outer;
        result
    }

    fn register(&mut self, name: &str, target: Option<&Target>, source: &str) -> Option<String> {
        let counts = self.declarations.as_mut()?;
        let identity = match (target, &self.class) {
            (Some(Target::Function(qualified)), _) => qualified.clone(),
            (Some(Target::Method(_)), Some(class)) => format!("{class}::{name}"),
            // Keep callback labels short in focused reports. Anonymous class
            // methods still need a distinct identity to avoid a named match.
            (None, _) if counts.hints_only => return None,
            _ => {
                // A callback's position among its siblings changes when one is inserted.
                let owner = self
                    .current
                    .as_ref()
                    .and_then(|f| f.identity.as_deref())
                    .or_else(|| self.names.namespace())
                    .unwrap_or("");
                let digest = xxhash_rust::xxh3::xxh3_128(source.replace("\r\n", "\n").as_bytes());
                format!("{owner}::{name}@{digest:032x}")
            }
        };
        counts.record(&identity);
        Some(identity)
    }

    fn function(
        &mut self,
        name: &str,
        start: Span,
        body: Span,
        parameters: usize,
        target: Option<Target>,
        walk_body: impl FnOnce(&mut Self) -> Walk,
    ) -> Walk {
        let end = body.end;
        let Some(source) = self
            .source
            .get(start.start as usize..end as usize)
            .filter(|s| !s.is_empty())
        else {
            return ControlFlow::Break(Diagnostic {
                location: Some(self.location(start)),
                message: "missing function source range".into(),
            });
        };
        if self.current.is_none()
            && target.is_some()
            && let Some(index) = &mut self.comparison
        {
            let at = |offset| self.map.offset_to_line_col(offset).to_one_based();
            index.pending.push((
                name.to_owned(),
                at(start.start),
                at(body.start)..at(body.end),
            ));
        }
        let identity = self.register(name, target.as_ref(), source);
        // Keep the entire named context, including the closure signature
        // and captures. Only the closure body may differ between revisions.
        if name == "{closure}"
            && let Some(counts) = self.declarations.as_mut()
            && let Some(parent) = &self.current
            && let (Some(owner), Some(symbol)) = (&parent.identity, &identity)
            && let Some(prefix) = self
                .source
                .get(parent.source_range.start..body.start as usize)
            && let Some(suffix) = self.source.get(body.end as usize..parent.source_range.end)
        {
            counts.closure_site(owner, symbol, prefix, suffix);
        }
        // A callback inherits its nearest named scope, even through other callbacks.
        // Keep this short display name separate from the stable declaration identity.
        let owner = match (&target, self.class.as_deref()) {
            (Some(Target::Method(_)), Some(class)) => {
                let short = class.rsplit('\\').next().unwrap_or(class);
                Some(format!("{short}::{name}"))
            }
            (Some(_), _) => Some(name.to_owned()),
            (None, _) => self.current.as_ref().and_then(|f| f.owner.clone()),
        };
        let callback = target.is_none();
        let outer = self.current.replace(Function {
            source_range: start.start as usize..end as usize,
            owner,
            identity,
            recursion_target: self.config.max_cognitive_complexity.and(target),
            ..Function::default()
        });
        walk_body(self)?;
        let mut function = std::mem::replace(&mut self.current, outer).unwrap();
        // Chained operators and switch labels can be visited out of source order.
        function
            .metrics
            .cognitive
            .sort_by_key(|decision| decision.location);
        function.metrics.paths.sort_by_key(|branch| branch.location);
        // Spans are half-open. The final byte belongs to the last physical line.
        function.metrics.last_line = self.map.offset_to_line_col(end - 1).line + 1;
        // Only direct children contribute. Grandchildren are already inside
        // their parent's span. Keep boundary lines shared with the caller.
        if self.config.ignore_nested_callable_lines
            && let Some(parent) = &mut self.current
        {
            let first = self.map.offset_to_line_col(start.start).line + 1;
            parent.metrics.nested_lines += function.metrics.last_line.saturating_sub(first + 1);
        }
        function.metrics.parameters = parameters;
        self.checked += 1;
        let first = self.findings.len();
        let measure = self.declarations.as_ref().is_some_and(|counts| {
            !counts.audit_symbols.is_empty()
                && function
                    .identity
                    .as_ref()
                    .is_some_and(|name| counts.audit_symbols.contains(&name.to_ascii_lowercase()))
        });
        check_function(
            self.config,
            function.identity.as_deref().unwrap_or(name),
            if callback {
                function.owner.as_deref()
            } else {
                None
            },
            self.location(start),
            function.metrics,
            measure,
            &mut self.findings,
        );
        if let Some(finding) = self.findings[first..]
            .iter_mut()
            .find(|f| f.rule == "cognitive-complexity")
        {
            if let crate::engine::Evidence::Cognitive(decisions) = &finding.evidence {
                finding.guidance =
                    cognitive::best_guidance(self.map, function.guard_candidates, decisions)
                        .map(Box::new);
            }
            // Blocks finish inside out. Two disjoint blocks cannot both hold
            // a strict majority, so the first match is the innermost one.
            if let Some((kind, span, points)) = function
                .blocks
                .into_iter()
                .find(|&(_, _, points)| points > finding.score / 2 && points < finding.score)
            {
                let (line, column) = self.map.offset_to_line_col(span.start).to_one_based();
                let (end_line, end_column) = self.map.offset_to_line_col(span.end).to_one_based();
                finding.hotspot = Some(Box::new(Hotspot {
                    kind,
                    line,
                    column,
                    end_line,
                    end_column,
                    points,
                }));
            }
        }
        if self.config.max_duplicate_tokens.is_some() {
            if let Some(parent) = &mut self.current {
                parent.children.push((start.start, end));
            }
            // Keep only uninterrupted stretches of this body. Even a callback
            // below all thresholds must carve a hole in the enclosing range.
            let mut complex = self.findings[first..]
                .iter_mut()
                .filter(|f| matches!(f.rule, "cognitive-complexity" | "cyclomatic-complexity"))
                .peekable();
            if complex.peek().is_some() {
                function.children.sort_unstable();
                let mut cursor = body.start;
                let mut ranges = Vec::new();
                for (start, stop) in function.children.into_iter().chain([(end, end)]) {
                    if cursor < start {
                        ranges.push(
                            self.map.offset_to_line_col(cursor).to_one_based()
                                ..self.map.offset_to_line_col(start).to_one_based(),
                        );
                    }
                    cursor = cursor.max(stop);
                }
                for finding in complex {
                    finding.body_ranges = ranges.clone();
                }
            }
        }
        ControlFlow::Continue(())
    }

    fn callable_body(
        &mut self,
        body: &php_ast::Block<'_, '_>,
        return_type: Option<&php_ast::TypeHint<'_, '_>>,
        by_ref: bool,
    ) -> Walk {
        if self.config.max_cognitive_complexity.is_some()
            && let Some(function) = &mut self.current
            && let Some(candidate) = cognitive::early_return(body, return_type, by_ref)
        {
            function.guard_candidates.push(candidate);
        }
        self.visit_block(body)
    }

    fn method(&mut self, method: &MethodDecl<'_, '_>) -> Walk {
        let Some(body) = method.body else {
            return ControlFlow::Continue(());
        };
        self.function(
            method.name.or_error(),
            method.name.span,
            body.span,
            method.params.len(),
            Some(Target::Method(method.name.or_error().to_owned())),
            |v| {
                let metrics = &mut v.current.as_mut().unwrap().metrics;
                metrics.simple_promoted_constructor = body.stmts.is_empty()
                    && method.name.or_error().eq_ignore_ascii_case("__construct")
                    && method
                        .params
                        .iter()
                        .all(|p| !p.modifiers.is_empty() && !p.by_ref && p.hooks.is_empty());
                v.callable_body(body, method.return_type.as_ref(), method.by_ref)
            },
        )
    }

    fn path(&mut self, kind: &'static str, span: Span) {
        if self.config.max_cyclomatic_complexity.is_some()
            && let Some(function) = &mut self.current
        {
            let location = self.map.offset_to_line_col(span.start).to_one_based();
            function.metrics.paths.push(Branch { location, kind });
        }
    }

    fn nested(&mut self, span: Span, walk: impl FnOnce(&mut Self) -> Walk) -> Walk {
        if let Some(function) = &mut self.current {
            function.depth += 1;
            if function
                .metrics
                .deepest
                .is_none_or(|(depth, _)| depth < function.depth)
            {
                let location = self.map.offset_to_line_col(span.start).to_one_based();
                function.metrics.deepest = Some((function.depth, location));
            }
        }
        walk(self)?;
        if let Some(function) = &mut self.current {
            function.depth -= 1;
        }
        ControlFlow::Continue(())
    }

    fn point(&mut self, kind: &'static str, span: Span, nesting: u32) {
        if self.config.max_cognitive_complexity.is_some()
            && let Some(function) = &mut self.current
        {
            let decision = Decision {
                location: self.map.offset_to_line_col(span.start).to_one_based(),
                kind,
                nesting,
            };
            function.cognitive_points += decision.points();
            function.metrics.cognitive.push(decision);
        }
    }

    // Most control structures increase both depths. A try group only
    // increases physical nesting, while each catch only adds cognitive depth.
    fn control(
        &mut self,
        kind: &'static str,
        span: Span,
        walk: impl FnOnce(&mut Self) -> Walk,
    ) -> Walk {
        self.nested(span, |v| v.structure(kind, span, walk))
    }

    fn structure(
        &mut self,
        kind: &'static str,
        span: Span,
        walk: impl FnOnce(&mut Self) -> Walk,
    ) -> Walk {
        let depth = self.current.as_ref().map_or(0, |f| f.cognitive_depth);
        let before = self.current.as_ref().map_or(0, |f| f.cognitive_points);
        self.point(kind, span, depth);
        let after = self.current.as_ref().map_or(0, |f| f.cognitive_points);
        if let Some(function) = &mut self.current {
            function.cognitive_depth += 1;
        }
        walk(self)?;
        if let Some(function) = &mut self.current {
            function.cognitive_depth -= 1;
            let points = function.cognitive_points - before;
            // A lone decision already appears in the individual breakdown.
            if function.cognitive_points > after {
                function.blocks.push((kind, span, points));
            }
        }
        ControlFlow::Continue(())
    }

    fn conditional(&mut self, span: Span, branch: &IfStmt<'_, '_>) -> Walk {
        self.path("if", span);
        self.visit_expr(&branch.condition)?;
        self.visit_stmt(branch.then_branch)?;
        for alternate in branch.elseif_branches.iter() {
            self.path("elseif", alternate.span);
            self.point("elseif", alternate.span, 0);
            self.visit_expr(&alternate.condition)?;
            self.visit_stmt(&alternate.body)?;
        }
        if let Some(otherwise) = branch.else_branch {
            // Unbraced "else if" continues the chain without another nesting level.
            let keyword = branch.else_kw_span.unwrap_or(otherwise.span);
            if let StmtKind::If(next) = &otherwise.kind {
                self.point("else if", keyword, 0);
                return self.conditional(otherwise.span, next);
            }
            self.point("else", keyword, 0);
            self.visit_stmt(otherwise)?;
        }
        ControlFlow::Continue(())
    }

    fn recursion(&mut self, expr: &Expr<'_, '_>) {
        if let Some(function) = &mut self.current
            && let Some(target) = &function.recursion_target
            && target.matches(&expr.kind, &self.names, self.class.as_deref())
        {
            // A second self-call in this body must not add another point.
            function.recursion_target = None;
            self.point("direct recursion", expr.span, 0);
        }
    }

    // Visit logical trees in source order. Parentheses keep a sequence
    // together, while a call argument or negated expression starts its own.
    fn sequence(&mut self, expr: &Expr<'_, '_>, previous: &mut Option<&'static str>) -> Walk {
        super::check_depth(self.expression_depth, self.map, expr.span)?;
        self.expression_depth += 1;
        match &expr.kind {
            ExprKind::Parenthesized(inner) => self.sequence(inner, previous)?,
            ExprKind::Binary(op) if let Some(kind) = cognitive::logical(op.op) => {
                self.sequence(op.left, previous)?;
                if kind != "xor" {
                    self.path(kind, op.right.span);
                }
                if previous.replace(kind) != Some(kind) {
                    self.point(kind, op.right.span, 0);
                }
                self.sequence(op.right, previous)?;
            }
            _ => self.expression(expr)?,
        }
        self.expression_depth -= 1;
        ControlFlow::Continue(())
    }

    fn expression(&mut self, expr: &Expr<'_, '_>) -> Walk {
        self.recursion(expr);
        match &expr.kind {
            ExprKind::AnonymousClass(_) => {
                return self.class_scope(None, |v| visitor::walk_expr(v, expr));
            }
            ExprKind::Closure(f) => {
                if self.config.max_function_lines.is_some()
                    && !f.body.stmts.is_empty()
                    && f.body.stmts.iter().all(|stmt| {
                        matches!(&stmt.kind,
                        StmtKind::Expression(e) if super::types::route_registration(&self.names, e))
                    })
                {
                    self.route_blocks.insert(self.location(expr.span));
                }
                return self.function(
                    "{closure}",
                    expr.span,
                    f.body.span,
                    f.params.len(),
                    None,
                    |v| v.callable_body(f.body, f.return_type.as_ref(), f.by_ref),
                );
            }
            ExprKind::ArrowFunction(f) => {
                return self.function(
                    "{arrow}",
                    expr.span,
                    f.body.span,
                    f.params.len(),
                    None,
                    |v| v.visit_expr(f.body),
                );
            }
            ExprKind::Match(_) | ExprKind::Ternary(_) => {
                let kind = if matches!(expr.kind, ExprKind::Match(_)) {
                    "match"
                } else {
                    self.path("ternary", expr.span);
                    "ternary"
                };
                return self.control(kind, expr.span, |v| visitor::walk_expr(v, expr));
            }
            ExprKind::NullCoalesce(op) => self.path("??", op.right.span),
            ExprKind::Assign(op) if op.op == AssignOp::Coalesce => self.path("??=", op.value.span),
            _ => {}
        }
        visitor::walk_expr(self, expr)
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Branches<'_> {
    type Break = Diagnostic;

    fn visit_block(&mut self, block: &php_ast::Block<'arena, 'src>) -> Walk {
        // Only direct block children can safely expand into sibling statements.
        if self.config.max_cognitive_complexity.is_some()
            && let Some(function) = &mut self.current
        {
            function
                .guard_candidates
                .extend(block.stmts.iter().filter_map(cognitive::redundant_else));
        }
        visitor::walk_block(self, block)
    }

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> Walk {
        self.names.observe_stmt(stmt);
        let (kind, body) = match &stmt.kind {
            StmtKind::Use(_) if self.config.max_duplicate_tokens.is_some() => {
                self.ranges.separators.push(stmt.span);
                return ControlFlow::Continue(());
            }
            StmtKind::HaltCompiler(data) => {
                self.ranges.code_end = self.source.len() - data.len();
                return ControlFlow::Continue(());
            }
            StmtKind::Class(class) => {
                return self.class_scope(class.name.and_then(|n| n.as_str()), |v| {
                    visitor::walk_stmt(v, stmt)
                });
            }
            StmtKind::Enum(decl) => {
                return self.class_scope(decl.name.as_str(), |v| visitor::walk_stmt(v, stmt));
            }
            StmtKind::Trait(decl) => {
                return self.class_scope(decl.name.as_str(), |v| visitor::walk_stmt(v, stmt));
            }
            StmtKind::Function(f) => {
                let name = f.name.or_error();
                return self.function(
                    name,
                    f.name.span,
                    f.body.span,
                    f.params.len(),
                    Some(Target::Function(super::qualified(name, &self.names))),
                    |v| v.callable_body(f.body, f.return_type.as_ref(), f.by_ref),
                );
            }
            StmtKind::If(branch) => {
                return self.control("if", stmt.span, |v| v.conditional(stmt.span, branch));
            }
            StmtKind::While(s) => ("while", s.body),
            StmtKind::DoWhile(s) => ("do-while", s.body),
            StmtKind::For(s) => ("for", s.body),
            StmtKind::Foreach(s) => ("foreach", s.body),
            StmtKind::Switch(switch) => {
                for case in switch.body.cases.iter().filter(|case| case.value.is_some()) {
                    self.path("case", case.span);
                }
                return self.control("switch", stmt.span, |v| visitor::walk_stmt(v, stmt));
            }
            StmtKind::TryCatch(_) => {
                return self.nested(stmt.span, |v| visitor::walk_stmt(v, stmt));
            }
            _ => {
                if let Some(jump) = cognitive::jump(&stmt.kind) {
                    self.point(jump, stmt.span, 0);
                }
                return visitor::walk_stmt(self, stmt);
            }
        };
        if self.config.max_cognitive_complexity.is_some()
            && let Some(function) = &mut self.current
            && let Some(candidate) = cognitive::loop_guard(body)
        {
            function.guard_candidates.push(candidate);
        }
        self.path(kind, stmt.span);
        self.control(kind, stmt.span, |v| visitor::walk_stmt(v, stmt))
    }

    fn visit_catch_clause(&mut self, catch: &CatchClause<'arena, 'src>) -> Walk {
        self.path("catch", catch.span);
        self.structure("catch", catch.span, |v| {
            visitor::walk_catch_clause(v, catch)
        })
    }

    fn visit_match_arm(&mut self, arm: &MatchArm<'arena, 'src>) -> Walk {
        if let Some(conditions) = &arm.conditions {
            for test in conditions.iter() {
                self.path("match condition", test.span);
            }
        }
        visitor::walk_match_arm(self, arm)
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> Walk {
        self.sequence(expr, &mut None)
    }

    fn visit_class_member(&mut self, member: &ClassMember<'arena, 'src>) -> Walk {
        if let ClassMemberKind::Method(method) = &member.kind {
            return self.method(method);
        }
        // Property hook bodies must never be scored against an enclosing function.
        let outer = self.current.take();
        visitor::walk_class_member(self, member)?;
        self.current = outer;
        ControlFlow::Continue(())
    }

    fn visit_enum_member(&mut self, member: &EnumMember<'arena, 'src>) -> Walk {
        if let EnumMemberKind::Method(method) = &member.kind {
            return self.method(method);
        }
        visitor::walk_enum_member(self, member)
    }
}
