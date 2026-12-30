//! Trust a Closure parameter or an unconditional local closure assignment
//! only when every other use is a direct invocation. Check the whole method
//! for writes that could reach earlier calls on the next loop iteration.
use super::{Collector, Expr, ExprKind, MethodDecl, NameContext, NameResolver, ResolvedName};
use php_ast::{
    AssignOp, CatchClause, Stmt, StmtKind, TypeHintKind,
    visitor::{self, Visitor},
};
use std::{collections::HashMap, ops::ControlFlow};

impl Collector<'_> {
    pub(super) fn collect_closure_calls(&mut self, method: &MethodDecl<'_, '_>) {
        let Some(body) = method.body else { return };
        let mut uses = ClosureUses {
            names: &self.names,
            bindings: HashMap::new(),
            depth: 0,
        };
        for stmt in body.stmts.iter() {
            if let Some((name, start)) = local_closure(stmt) {
                uses.bindings.insert(name.to_owned(), Binding::new(start));
            }
        }
        for param in method.params.iter() {
            let Some(name) = param.name.as_str() else {
                continue;
            };
            // A parameter may already hold a callback or alias another variable.
            uses.bindings.remove(name);
            if !param.by_ref
                && !param.variadic
                && let Some(TypeHintKind::Named(ty)) = param.type_hint.as_ref().map(|t| &t.kind)
                && self
                    .type_name(ty)
                    .is_some_and(|name| name.eq_ignore_ascii_case("Closure"))
            {
                uses.bindings
                    .insert(name.to_owned(), Binding::new(param.name.span.start));
            }
        }
        if !uses.bindings.is_empty() && uses.visit_block(body).is_continue() {
            self.closure_calls.extend(
                uses.bindings
                    .into_values()
                    .flat_map(|binding| binding.calls),
            );
        }
    }
}

// Called only for top-level statements. A conditional assignment may
// leave an earlier callable in place on another path.
fn local_closure<'a>(stmt: &'a Stmt<'_, '_>) -> Option<(&'a str, u32)> {
    const NON_LOCALS: &[&str] = &[
        "this",
        "GLOBALS",
        "_SERVER",
        "_GET",
        "_POST",
        "_FILES",
        "_COOKIE",
        "_SESSION",
        "_REQUEST",
        "_ENV",
        "http_response_header",
        "php_errormsg",
    ];
    if let StmtKind::Expression(expr) = &stmt.kind
        && let ExprKind::Assign(assign) = &expr.kind
        && assign.op == AssignOp::Assign
        && !assign.by_ref
        && matches!(
            assign.value.kind,
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_)
        )
        && let ExprKind::Variable(var) = &assign.target.kind
        && !NON_LOCALS.contains(&var.as_str())
    {
        return Some((var.as_str(), assign.target.span.start));
    }
    None
}

struct Binding {
    start: u32,
    calls: Vec<u32>,
}

impl Binding {
    fn new(start: u32) -> Self {
        Self {
            start,
            calls: Vec::new(),
        }
    }
}

struct ClosureUses<'a> {
    names: &'a NameResolver,
    bindings: HashMap<String, Binding>,
    depth: usize,
}

impl ClosureUses<'_> {
    fn callee(&mut self, callee: &Expr<'_, '_>) -> ControlFlow<()> {
        match &callee.kind {
            ExprKind::Variable(var) => {
                if let Some(binding) = self.bindings.get_mut(var.as_str())
                    && callee.span.start > binding.start
                {
                    binding.calls.push(callee.span.start);
                }
            }
            ExprKind::Name(name) => {
                // extract() can overwrite a local without mentioning it.
                let target = match self.names.resolve_name(name, NameContext::Function) {
                    ResolvedName::Fqn(name) | ResolvedName::Fallback { global: name, .. } => name,
                    _ => return ControlFlow::Break(()),
                };
                if target.eq_ignore_ascii_case("extract") {
                    return ControlFlow::Break(());
                }
            }
            _ => return ControlFlow::Break(()),
        }
        ControlFlow::Continue(())
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for ClosureUses<'_> {
    type Break = ();

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> ControlFlow<()> {
        // Avoid new scopes and bindings that aren't ordinary variable expressions.
        match stmt.kind {
            StmtKind::Class(_)
            | StmtKind::Interface(_)
            | StmtKind::Trait(_)
            | StmtKind::Enum(_)
            | StmtKind::Function(_)
            | StmtKind::StaticVar(_)
            | StmtKind::Goto(_)
            | StmtKind::Global(_) => ControlFlow::Break(()),
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_catch_clause(&mut self, catch: &CatchClause<'arena, 'src>) -> ControlFlow<()> {
        // The visitor walks the body but the exception binding is an identifier.
        if let Some(var) = &catch.var
            && let Some(name) = var.as_str()
        {
            self.bindings.remove(name);
        }
        visitor::walk_catch_clause(self, catch)
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> ControlFlow<()> {
        // This optional pass can give up early. The main visitor still
        // checks depth and records every call site as usual.
        if self.bindings.is_empty() || self.depth >= 128 {
            return ControlFlow::Break(());
        }
        self.depth += 1;
        match &expr.kind {
            ExprKind::FunctionCall(call) => {
                self.callee(call.name)?;
                for arg in call.args.iter() {
                    self.visit_arg(arg)?;
                }
            }
            ExprKind::Variable(var) => {
                // Even a seemingly harmless argument could be passed by reference.
                if let Some(binding) = self.bindings.get(var.as_str())
                    && binding.start != expr.span.start
                {
                    self.bindings.remove(var.as_str());
                }
            }
            // Nested callees belong to another scope. The main visitor still
            // examines their bodies for real calls and dynamic dispatch.
            ExprKind::ArrowFunction(_) => {}
            ExprKind::Closure(closure) => {
                for capture in closure.use_vars.iter() {
                    if capture.by_ref
                        && let Some(name) = capture.name.as_str()
                    {
                        self.bindings.remove(name);
                    }
                }
            }
            ExprKind::VariableVariable(_)
            | ExprKind::Include(..)
            | ExprKind::Eval(_)
            | ExprKind::AnonymousClass(_) => {
                return ControlFlow::Break(());
            }
            _ => visitor::walk_expr(self, expr)?,
        }
        self.depth -= 1;
        ControlFlow::Continue(())
    }
}
