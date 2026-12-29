use super::Diagnostic;
use crate::engine::{Branch, Config, Decision, Finding, Location, Metrics, check_function};
use php_ast::{
    AssignOp, BinaryOp, CatchClause, ClassMember, ClassMemberKind, EnumMember, EnumMemberKind,
    Expr, ExprKind, IfStmt, MatchArm, MethodDecl, Program, Span, Stmt, StmtKind,
    visitor::{self, Visitor},
};
use php_rs_parser::source_map::SourceMap;
use std::ops::ControlFlow;

type Walk = ControlFlow<Diagnostic>;

pub(super) fn check(
    program: &Program<'_, '_>,
    map: &SourceMap,
    config: &Config,
) -> Result<Vec<Finding>, Diagnostic> {
    let mut visitor = Branches {
        map,
        config,
        findings: Vec::new(),
        current: None,
        expression_depth: 0,
    };
    if let ControlFlow::Break(error) = visitor.visit_program(program) {
        return Err(error);
    }
    // Nested functions finish first. Report in declaration order instead.
    visitor.findings.sort_by_key(|finding| finding.location);
    Ok(visitor.findings)
}

#[derive(Default)]
struct Function {
    // Loops affect overall depth but never the existing if-only score.
    if_depth: u32,
    depth: u32,
    metrics: Metrics,
}

struct Branches<'a> {
    map: &'a SourceMap,
    config: &'a Config,
    findings: Vec<Finding>,
    current: Option<Function>,
    expression_depth: usize,
}

impl Branches<'_> {
    fn location(&self, span: Span) -> Location {
        self.map.offset_to_line_col(span.start).to_one_based()
    }

    fn function(
        &mut self,
        name: &str,
        start: Span,
        end: u32,
        parameters: usize,
        walk_body: impl FnOnce(&mut Self) -> Walk,
    ) -> Walk {
        if end <= start.start {
            return ControlFlow::Break(Diagnostic {
                location: Some(self.location(start)),
                message: "missing function source range".into(),
            });
        }
        let outer = self.current.replace(Function::default());
        walk_body(self)?;
        let mut function = std::mem::replace(&mut self.current, outer).unwrap();
        // Chained operators and switch labels can be visited out of source order.
        function.metrics.paths.sort_by_key(|branch| branch.location);
        // Spans are half-open. The final byte belongs to the last physical line.
        function.metrics.last_line = self.map.offset_to_line_col(end - 1).line + 1;
        function.metrics.parameters = parameters;
        check_function(
            self.config,
            name,
            self.location(start),
            function.metrics,
            &mut self.findings,
        );
        ControlFlow::Continue(())
    }

    fn method(&mut self, method: &MethodDecl<'_, '_>) -> Walk {
        let Some(body) = method.body else {
            return ControlFlow::Continue(());
        };
        self.function(
            method.name.or_error(),
            method.name.span,
            body.span.end,
            method.params.len(),
            |v| v.visit_block(body),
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

    fn condition(
        &mut self,
        kind: &'static str,
        span: Span,
        test: &Expr<'_, '_>,
        body: &Stmt<'_, '_>,
    ) -> Walk {
        self.path(kind, span);
        if self.config.max_if_complexity.is_some()
            && let Some(function) = &mut self.current
        {
            function.metrics.conditions.push(Decision {
                location: self.map.offset_to_line_col(span.start).to_one_based(),
                kind,
                nesting: function.if_depth,
            });
        }
        self.visit_expr(test)?;
        self.conditional_body(body)
    }

    fn conditional_body(&mut self, body: &Stmt<'_, '_>) -> Walk {
        if let Some(function) = &mut self.current {
            function.if_depth += 1;
        }
        self.visit_stmt(body)?;
        if let Some(function) = &mut self.current {
            function.if_depth -= 1;
        }
        ControlFlow::Continue(())
    }

    fn conditional(&mut self, span: Span, branch: &IfStmt<'_, '_>) -> Walk {
        self.condition("if", span, &branch.condition, branch.then_branch)?;
        for alternate in branch.elseif_branches.iter() {
            self.condition(
                "elseif",
                alternate.span,
                &alternate.condition,
                &alternate.body,
            )?;
        }
        if let Some(otherwise) = branch.else_branch {
            // An unbraced "else if" continues the chain at the same depth.
            if let StmtKind::If(next) = &otherwise.kind {
                return self.conditional(otherwise.span, next);
            }
            self.conditional_body(otherwise)?;
        }
        ControlFlow::Continue(())
    }

    fn expression(&mut self, expr: &Expr<'_, '_>) -> Walk {
        match &expr.kind {
            ExprKind::Closure(f) => {
                return self.function(
                    "{closure}",
                    expr.span,
                    f.body.span.end,
                    f.params.len(),
                    |v| v.visit_block(f.body),
                );
            }
            ExprKind::ArrowFunction(f) => {
                return self.function("{arrow}", expr.span, f.body.span.end, f.params.len(), |v| {
                    v.visit_expr(f.body)
                });
            }
            ExprKind::Match(_) => return self.nested(expr.span, |v| visitor::walk_expr(v, expr)),
            ExprKind::Ternary(_) => {
                self.path("ternary", expr.span);
                return self.nested(expr.span, |v| visitor::walk_expr(v, expr));
            }
            ExprKind::NullCoalesce(op) => self.path("??", op.right.span),
            ExprKind::Assign(op) if op.op == AssignOp::Coalesce => self.path("??=", op.value.span),
            ExprKind::Binary(op) => match op.op {
                BinaryOp::BooleanAnd => self.path("&&", op.right.span),
                BinaryOp::BooleanOr => self.path("||", op.right.span),
                BinaryOp::LogicalAnd => self.path("and", op.right.span),
                BinaryOp::LogicalOr => self.path("or", op.right.span),
                _ => {}
            },
            _ => {}
        }
        visitor::walk_expr(self, expr)
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Branches<'_> {
    type Break = Diagnostic;

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> Walk {
        match &stmt.kind {
            StmtKind::Function(f) => {
                return self.function(
                    f.name.or_error(),
                    f.name.span,
                    f.body.span.end,
                    f.params.len(),
                    |v| v.visit_block(f.body),
                );
            }
            StmtKind::If(branch) => {
                return self.nested(stmt.span, |v| v.conditional(stmt.span, branch));
            }
            StmtKind::While(_) => self.path("while", stmt.span),
            StmtKind::DoWhile(_) => self.path("do-while", stmt.span),
            StmtKind::For(_) => self.path("for", stmt.span),
            StmtKind::Foreach(_) => self.path("foreach", stmt.span),
            StmtKind::Switch(switch) => {
                for case in switch.body.cases.iter().filter(|case| case.value.is_some()) {
                    self.path("case", case.span);
                }
            }
            StmtKind::TryCatch(_) => {}
            _ => return visitor::walk_stmt(self, stmt),
        }
        self.nested(stmt.span, |v| visitor::walk_stmt(v, stmt))
    }

    fn visit_catch_clause(&mut self, catch: &CatchClause<'arena, 'src>) -> Walk {
        self.path("catch", catch.span);
        visitor::walk_catch_clause(self, catch)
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
        // Long chains can parse iteratively but the AST visitor is recursive.
        if self.expression_depth >= 512 {
            return ControlFlow::Break(Diagnostic {
                location: Some(self.location(expr.span)),
                message: "expression too deep to analyse".into(),
            });
        }
        self.expression_depth += 1;
        let result = self.expression(expr);
        self.expression_depth -= 1;
        result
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
