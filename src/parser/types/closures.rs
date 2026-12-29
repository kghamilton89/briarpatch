//! A Closure parameter used only as a direct callee can't be replaced by
//! a string or method pair. Check the entire body, including later writes
//! that could reach an earlier call on the next loop iteration.
use super::{Collector, Expr, ExprKind, MethodDecl, NameContext, NameResolver, ResolvedName};
use php_ast::{
    Stmt, StmtKind, TypeHintKind,
    visitor::{self, Visitor},
};
use std::{collections::HashMap, ops::ControlFlow};

impl Collector<'_> {
    pub(super) fn collect_closure_calls(&mut self, method: &MethodDecl<'_, '_>) {
        let Some(body) = method.body else { return };
        let mut uses = ClosureUses {
            names: &self.names,
            calls: HashMap::new(),
            depth: 0,
        };
        for param in method.params.iter() {
            if !param.by_ref
                && !param.variadic
                && let Some(TypeHintKind::Named(ty)) = param.type_hint.as_ref().map(|t| &t.kind)
                && self
                    .type_name(ty)
                    .is_some_and(|name| name.eq_ignore_ascii_case("Closure"))
                && let Some(name) = param.name.as_str()
            {
                uses.calls.insert(name.to_owned(), Vec::new());
            }
        }
        if !uses.calls.is_empty() && uses.visit_block(body).is_continue() {
            self.closure_calls
                .extend(uses.calls.into_values().flatten());
        }
    }
}

struct ClosureUses<'a> {
    names: &'a NameResolver,
    calls: HashMap<String, Vec<u32>>,
    depth: usize,
}

impl ClosureUses<'_> {
    fn callee(&mut self, callee: &Expr<'_, '_>) -> ControlFlow<()> {
        match &callee.kind {
            ExprKind::Variable(var) => {
                if let Some(sites) = self.calls.get_mut(var.as_str()) {
                    sites.push(callee.span.start);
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
            | StmtKind::TryCatch(_)
            | StmtKind::Global(_) => ControlFlow::Break(()),
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> ControlFlow<()> {
        // This optional pass can give up early. The main visitor still
        // checks depth and records every call site as usual.
        if self.calls.is_empty() || self.depth >= 128 {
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
                self.calls.remove(var.as_str());
            }
            ExprKind::VariableVariable(_)
            | ExprKind::Include(..)
            | ExprKind::Eval(_)
            | ExprKind::Closure(_)
            | ExprKind::ArrowFunction(_)
            | ExprKind::AnonymousClass(_) => {
                return ControlFlow::Break(());
            }
            _ => visitor::walk_expr(self, expr)?,
        }
        self.depth -= 1;
        ControlFlow::Continue(())
    }
}
