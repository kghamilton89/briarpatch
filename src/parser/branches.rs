use super::Diagnostic;
use crate::engine::{Config, Decision, Finding, check_function};
use php_ast::{
    Block, ClassMember, ClassMemberKind, EnumMember, EnumMemberKind, Expr, ExprKind, Program, Span,
    Stmt, StmtKind,
    visitor::{self, Visitor},
};
use php_rs_parser::source_map::SourceMap;
use std::ops::ControlFlow;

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
    nesting: u32,
    decisions: Vec<Decision>,
}

struct Branches<'a> {
    map: &'a SourceMap,
    config: &'a Config,
    findings: Vec<Finding>,
    current: Option<Function>,
    expression_depth: usize,
}

impl Branches<'_> {
    fn location(&self, span: Span) -> (u32, u32) {
        self.map.offset_to_line_col(span.start).to_one_based()
    }

    fn function(
        &mut self,
        name: &str,
        span: Span,
        body: &Block<'_, '_>,
    ) -> ControlFlow<Diagnostic> {
        // A nested declaration or closure has its own nesting and score.
        let outer = self.current.replace(Function::default());
        self.visit_block(body)?;
        let function = std::mem::replace(&mut self.current, outer).unwrap();
        if let Some(finding) =
            check_function(self.config, name, self.location(span), function.decisions)
        {
            self.findings.push(finding);
        }
        ControlFlow::Continue(())
    }

    fn branch(
        &mut self,
        kind: &'static str,
        span: Span,
        body: &Stmt<'_, '_>,
    ) -> ControlFlow<Diagnostic> {
        let location = self.location(span);
        if let Some(function) = &mut self.current {
            function.decisions.push(Decision {
                location,
                kind,
                nesting: function.nesting,
            });
        }
        self.nested(body)
    }

    fn nested(&mut self, body: &Stmt<'_, '_>) -> ControlFlow<Diagnostic> {
        if let Some(function) = &mut self.current {
            function.nesting += 1;
        }
        self.visit_stmt(body)?;
        if let Some(function) = &mut self.current {
            function.nesting -= 1;
        }
        ControlFlow::Continue(())
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Branches<'_> {
    type Break = Diagnostic;

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> ControlFlow<Diagnostic> {
        match &stmt.kind {
            StmtKind::Function(f) => self.function(f.name.or_error(), f.name.span, f.body),
            StmtKind::If(branch) => {
                self.visit_expr(&branch.condition)?;
                self.branch("if", stmt.span, branch.then_branch)?;
                for alternate in branch.elseif_branches.iter() {
                    self.visit_expr(&alternate.condition)?;
                    self.branch("elseif", alternate.span, &alternate.body)?;
                }
                if let Some(otherwise) = branch.else_branch {
                    // PHP also spells an elseif as an unbraced "else if".
                    if matches!(otherwise.kind, StmtKind::If(_)) {
                        self.visit_stmt(otherwise)?;
                    } else {
                        self.nested(otherwise)?;
                    }
                }
                ControlFlow::Continue(())
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> ControlFlow<Diagnostic> {
        if let ExprKind::Closure(closure) = &expr.kind {
            return self.function("{closure}", expr.span, closure.body);
        }
        // Long chains can parse iteratively but the AST visitor is recursive.
        // Match the parser's nesting budget and discard partial results.
        if self.expression_depth >= 512 {
            return ControlFlow::Break(Diagnostic {
                location: Some(self.location(expr.span)),
                message: "expression too deep to analyse".into(),
            });
        }
        self.expression_depth += 1;
        let result = visitor::walk_expr(self, expr);
        self.expression_depth -= 1;
        result
    }

    fn visit_class_member(
        &mut self,
        member: &ClassMember<'arena, 'src>,
    ) -> ControlFlow<Diagnostic> {
        if let ClassMemberKind::Method(method) = &member.kind
            && let Some(body) = method.body
        {
            return self.function(method.name.or_error(), method.name.span, body);
        }
        // Property hook bodies must never be scored against an enclosing function.
        let outer = self.current.take();
        visitor::walk_class_member(self, member)?;
        self.current = outer;
        ControlFlow::Continue(())
    }

    fn visit_enum_member(&mut self, member: &EnumMember<'arena, 'src>) -> ControlFlow<Diagnostic> {
        if let EnumMemberKind::Method(method) = &member.kind
            && let Some(body) = method.body
        {
            return self.function(method.name.or_error(), method.name.span, body);
        }
        visitor::walk_enum_member(self, member)
    }
}
