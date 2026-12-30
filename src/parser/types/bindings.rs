//! Collect call sites only for bindings that survive a whole-body check.
//! A later write could reach an earlier invocation through a loop.
use super::{Collector, Expr, ExprKind, NameContext, NameResolver, ResolvedName, unwrapped};
use php_ast::{
    AssignOp, Block, CallableCreateKind, CatchClause, Param, Stmt, StmtKind, TypeHintKind,
    visitor::{self, Visitor},
};
use std::{collections::HashMap, ops::ControlFlow};

pub(super) enum Body<'arena, 'src> {
    Method(&'arena Block<'arena, 'src>),
    Block(&'arena Block<'arena, 'src>),
    Arrow(&'arena Expr<'arena, 'src>),
}

impl Collector<'_> {
    pub(super) fn collect_bindings(&mut self, params: &[Param<'_, '_>], body: Body<'_, '_>) {
        let mut uses = Uses {
            names: &self.names,
            bindings: HashMap::new(),
            depth: 0,
        };
        // A closure can capture a local by reference. Only trust local
        // closure assignments in the method scope used for private review.
        let review_closures = matches!(body, Body::Method(_))
            && self
                .scope
                .owner
                .is_some_and(|i| self.parsed.types[i].hints.tracks_names());
        if review_closures && let Body::Method(block) = body {
            for stmt in block.stmts.iter() {
                if let Some((name, start)) = local_closure(stmt) {
                    uses.bindings
                        .insert(name.to_owned(), Binding::closure(start));
                }
            }
        }
        for param in params {
            let Some(name) = param.name.as_str() else {
                continue;
            };
            // A parameter may already alias another variable.
            uses.bindings.remove(name);
            if !param.by_ref
                && !param.variadic
                && !NON_LOCALS.contains(&name)
                && let Some(binding) = self.parameter_binding(param, review_closures)
            {
                uses.bindings.insert(name.to_owned(), binding);
            }
        }
        if uses.bindings.is_empty() {
            return;
        }
        let result = match body {
            Body::Method(block) | Body::Block(block) => uses.visit_block(block),
            Body::Arrow(expr) => uses.visit_expr(expr),
        };
        if result.is_break() {
            return;
        }
        for binding in uses.bindings.into_values() {
            match binding {
                Binding::Closure { calls, .. } => self.closure_calls.extend(calls),
                Binding::Parameter { class, receivers } => {
                    self.parameter_receivers
                        .extend(receivers.into_iter().map(|pos| (pos, class.clone())));
                }
            }
        }
    }

    fn parameter_binding(&self, param: &Param<'_, '_>, review_closures: bool) -> Option<Binding> {
        let hint = &param.type_hint.as_ref()?.kind;
        let kind = match hint {
            TypeHintKind::Nullable(inner) => &inner.kind,
            kind => kind,
        };
        let TypeHintKind::Named(ty) = kind else {
            return None;
        };
        let class = self.type_name(ty)?;
        if class.eq_ignore_ascii_case("Closure") {
            return (review_closures && matches!(hint, TypeHintKind::Named(_)))
                .then(|| Binding::closure(param.name.span.start));
        }
        Some(Binding::Parameter {
            class,
            receivers: Vec::new(),
        })
    }
}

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

// Called only for top-level statements. A conditional assignment may
// leave an earlier callable in place on another path.
fn local_closure<'a>(stmt: &'a Stmt<'_, '_>) -> Option<(&'a str, u32)> {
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

enum Binding {
    Closure { start: u32, calls: Vec<u32> },
    Parameter { class: String, receivers: Vec<u32> },
}

impl Binding {
    fn closure(start: u32) -> Self {
        Self::Closure {
            start,
            calls: Vec::new(),
        }
    }
}

struct Uses<'a> {
    names: &'a NameResolver,
    bindings: HashMap<String, Binding>,
    depth: usize,
}

impl Uses<'_> {
    fn record_receiver(&mut self, object: &Expr<'_, '_>) -> bool {
        let object = unwrapped(object);
        if let ExprKind::Variable(var) = &object.kind
            && let Some(Binding::Parameter { receivers, .. }) = self.bindings.get_mut(var.as_str())
        {
            receivers.push(object.span.start);
            return true;
        }
        false
    }

    fn callee(&mut self, callee: &Expr<'_, '_>) -> ControlFlow<()> {
        match &callee.kind {
            ExprKind::Variable(var) => {
                if let Some(Binding::Closure { start, calls }) = self.bindings.get_mut(var.as_str())
                    && callee.span.start > *start
                {
                    calls.push(callee.span.start);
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

impl<'arena, 'src> Visitor<'arena, 'src> for Uses<'_> {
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
            ExprKind::MethodCall(call) | ExprKind::NullsafeMethodCall(call)
                if self.record_receiver(call.object) =>
            {
                self.visit_expr(call.method)?;
                for arg in call.args.iter() {
                    self.visit_arg(arg)?;
                }
            }
            ExprKind::CallableCreate(call)
                if let CallableCreateKind::Method { object, method } = &call.kind
                    && self.record_receiver(object) =>
            {
                self.visit_expr(method)?;
            }
            ExprKind::FunctionCall(call) => {
                self.callee(call.name)?;
                for arg in call.args.iter() {
                    self.visit_arg(arg)?;
                }
            }
            ExprKind::Variable(var) => {
                // Even a seemingly harmless argument could be passed by reference.
                if !matches!(self.bindings.get(var.as_str()), Some(Binding::Closure { start, .. }) if *start == expr.span.start)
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
