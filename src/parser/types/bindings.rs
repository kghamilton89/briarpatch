//! Collect call sites only for bindings that survive a whole-body check.
//! A later write could reach an earlier invocation through a loop.
use super::{
    Collector, Expr, ExprKind, NameContext, NameResolver, ResolvedName, callbacks, unwrapped,
};
use php_ast::{
    Arg, ArgKind, AssignOp, BinaryOp, Block, BuiltinType, CallableCreateKind, CatchClause, Param,
    Span, Stmt, StmtKind, TypeHintKind, UnaryPrefixOp,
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
            captures: Vec::new(),
            bindings: HashMap::new(),
            depth: 0,
        };
        let review_closures = matches!(body, Body::Method(_))
            && self
                .scope
                .owner
                .is_some_and(|i| self.parsed.types[i].hints.tracks_names());
        // Only seed local assignments in methods. A closure may already
        // have captured a variable by reference.
        if let Body::Method(block) = body {
            uses.seed_locals(block, review_closures.then_some(self));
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
                uses.bindings.insert(name, binding);
            }
        }
        if uses.bindings.is_empty() {
            return;
        }
        if review_closures {
            uses.collect_captures();
        }
        if uses.visit_body(body).is_break() {
            return;
        }
        for binding in uses.bindings.into_values() {
            match binding {
                Binding::Closure { calls, .. } => self.closure_calls.extend(calls),
                Binding::Callback { calls, .. } => {
                    for (pos, value) in calls {
                        if let Some(target) = self.stable_callback(value) {
                            self.local_callbacks.insert(pos, target);
                        }
                    }
                }
                Binding::Parameter { class, receivers } => {
                    self.parameter_receivers
                        .extend(receivers.into_iter().map(|pos| (pos, class.clone())));
                }
            }
        }
    }

    fn parameter_binding(
        &self,
        param: &Param<'_, '_>,
        review_closures: bool,
    ) -> Option<Binding<'static>> {
        let hint = param.type_hint.as_ref()?;
        // Null cannot supply a private method name. Any other union
        // alternative could be a different callable.
        let class = if let TypeHintKind::Union(parts) = &hint.kind {
            let [a, b] = &parts[..] else { return None };
            let other = match (&a.kind, &b.kind) {
                (TypeHintKind::Keyword(BuiltinType::Null, _), _) => b,
                (_, TypeHintKind::Keyword(BuiltinType::Null, _)) => a,
                _ => return None,
            };
            self.declared_type(other)
                .filter(|name| name.eq_ignore_ascii_case("Closure"))?
        } else {
            self.declared_type(hint)?
        };
        if class.eq_ignore_ascii_case("Closure") {
            return review_closures.then(|| Binding::closure(param.name.span));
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

// Bound repeated decoding when the same callback is used many times.
fn callback_literal(value: &Expr<'_, '_>) -> bool {
    value.span.len() <= 512
        && match &unwrapped(value).kind {
            ExprKind::Array(items) => items.len() == 2,
            ExprKind::String(_) => true,
            _ => false,
        }
}

struct Assignment<'a> {
    start: u32,
    value: &'a Expr<'a, 'a>,
}

enum Binding<'a> {
    Callback {
        assignments: Vec<Assignment<'a>>,
        block_end: u32,
        calls: Vec<(u32, &'a Expr<'a, 'a>)>,
        fallback: Option<String>,
    },
    Closure {
        span: Span,
        calls: Vec<u32>,
    },
    Parameter {
        class: String,
        receivers: Vec<u32>,
    },
}

impl Binding<'_> {
    fn is_assignment(&self, pos: u32) -> bool {
        match self {
            Self::Closure { span, .. } => span.start == pos,
            Self::Callback { assignments, .. } => {
                assignments.binary_search_by_key(&pos, |a| a.start).is_ok()
            }
            Self::Parameter { .. } => false,
        }
    }

    fn closure(span: Span) -> Self {
        Self::Closure {
            span,
            calls: Vec::new(),
        }
    }
}

struct Uses<'a> {
    names: &'a NameResolver,
    bindings: HashMap<&'a str, Binding<'a>>,
    captures: Vec<(&'a str, Span)>,
    depth: usize,
}

impl<'a> Uses<'a> {
    fn visit_body(&mut self, body: Body<'_, '_>) -> ControlFlow<()> {
        match body {
            Body::Method(block) | Body::Block(block) => self.visit_block(block),
            Body::Arrow(expr) => self.visit_expr(expr),
        }
    }

    // Bound repeated work in methods that create many nested functions.
    // Never pick a subset based on hash map iteration order.
    fn collect_captures(&mut self) {
        for (&name, binding) in &self.bindings {
            if let Binding::Closure { span, .. } = binding
                && name.len() <= 512
            {
                if self.captures.len() == 32 {
                    self.captures.clear();
                    return;
                }
                self.captures.push((name, *span));
            }
        }
    }

    // Check by-value copies in their own scope. Keep their calls on the
    // outer binding so a later conflicting use can still invalidate them.
    fn captured_calls(
        &mut self,
        pos: u32,
        params: &[Param<'_, '_>],
        body: Body<'_, '_>,
        captures: impl Fn(&str) -> bool,
    ) {
        let mut inner = Uses {
            names: self.names,
            bindings: HashMap::new(),
            captures: Vec::new(),
            depth: self.depth,
        };
        for &(name, span) in &self.captures {
            if span.end <= pos && captures(name) {
                inner.bindings.insert(name, Binding::closure(span));
            }
        }
        for param in params {
            if let Some(name) = param.name.as_str() {
                inner.bindings.remove(name);
            }
        }
        if inner.bindings.is_empty() || inner.visit_body(body).is_break() {
            return;
        }
        for (name, binding) in inner.bindings {
            if let Binding::Closure { calls, .. } = binding
                && let Some(Binding::Closure { calls: outer, .. }) = self.bindings.get_mut(name)
            {
                outer.extend(calls);
            }
        }
    }

    // Collect candidates before checking the whole method for conflicting
    // uses, including aliases made before the block. Only seed assignments
    // directly in a statement list, never a bare single-statement branch.
    fn seed_locals(&mut self, method: &'a Block<'_, '_>, scope: Option<&Collector<'_>>) {
        let mut pending = Vec::new();
        self.seed_block(method, scope, &mut pending);
        while let Some(stmt) = pending.pop() {
            match &stmt.kind {
                StmtKind::Block(block) => self.seed_block(block, None, &mut pending),
                StmtKind::If(branch) => {
                    pending.push(branch.then_branch);
                    pending.extend(branch.elseif_branches.iter().map(|b| &b.body));
                    pending.extend(branch.else_branch);
                }
                StmtKind::While(loop_stmt) => pending.push(loop_stmt.body),
                StmtKind::DoWhile(loop_stmt) => pending.push(loop_stmt.body),
                StmtKind::For(loop_stmt) => pending.push(loop_stmt.body),
                StmtKind::Foreach(loop_stmt) => pending.push(loop_stmt.body),
                _ => {}
            }
        }
    }

    fn seed_block(
        &mut self,
        block: &'a Block<'a, 'a>,
        scope: Option<&Collector<'_>>,
        pending: &mut Vec<&'a Stmt<'a, 'a>>,
    ) {
        for stmt in block.stmts.iter() {
            if let StmtKind::Expression(expr) = &stmt.kind {
                self.seed_assignment(expr, block.span.end, scope);
            } else {
                pending.push(stmt);
            }
        }
    }

    fn seed_assignment(&mut self, expr: &'a Expr<'a, 'a>, end: u32, scope: Option<&Collector<'_>>) {
        let ExprKind::Assign(assign) = &expr.kind else {
            return;
        };
        let ExprKind::Variable(var) = &assign.target.kind else {
            return;
        };
        let name = var.as_str();
        if assign.op != AssignOp::Assign || assign.by_ref || NON_LOCALS.contains(&name) {
            return;
        }
        let start = assign.target.span.start;
        let value = assign.value;
        if scope.is_some_and(|collector| collector.closure_source(value)) {
            self.bindings.insert(name, Binding::closure(expr.span));
        } else if callback_literal(value) {
            // Assignments from one statement list run in source order. A write
            // in a different block stays unrecorded and invalidates the
            // binding during the whole-method visit.
            let binding = self
                .bindings
                .entry(name)
                .or_insert_with(|| Binding::Callback {
                    assignments: Vec::new(),
                    block_end: end,
                    calls: Vec::new(),
                    fallback: None,
                });
            if let Binding::Callback {
                assignments,
                block_end,
                ..
            } = binding
                && *block_end == end
            {
                assignments.push(Assignment { start, value });
            }
        }
    }

    fn closure_variable(&self, expr: &Expr<'_, '_>) -> bool {
        matches!(&unwrapped(expr).kind, ExprKind::Variable(var)
            if matches!(self.bindings.get(var.as_str()), Some(Binding::Closure { .. })))
    }

    fn visit_condition(&mut self, expr: &Expr<'_, '_>) -> ControlFlow<()> {
        let read = match &unwrapped(expr).kind {
            ExprKind::UnaryPrefix(op) if op.op == UnaryPrefixOp::BooleanNot => op.operand,
            ExprKind::Binary(op)
                if matches!(op.op, BinaryOp::Identical | BinaryOp::NotIdentical) =>
            {
                match (&unwrapped(op.left).kind, &unwrapped(op.right).kind) {
                    (ExprKind::Null, _) => op.right,
                    (_, ExprKind::Null) => op.left,
                    _ => return self.visit_expr(expr),
                }
            }
            _ => expr,
        };
        if self.closure_variable(read) {
            ControlFlow::Continue(())
        } else {
            self.visit_expr(expr)
        }
    }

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

    fn callback_use(
        &mut self,
        args: &[Arg<'_, '_>],
        mut builtin: String,
        local: Option<String>,
    ) -> Option<u32> {
        builtin.make_ascii_lowercase();
        let position = callbacks::callback_position(&builtin)?;
        let arg = callbacks::callback_slot(args, position)?;
        let ArgKind::Value(expr) = &arg.kind else {
            return None;
        };
        let ExprKind::Variable(var) = &unwrapped(expr).kind else {
            return None;
        };
        let Binding::Callback {
            assignments,
            block_end,
            calls,
            fallback,
            ..
        } = self.bindings.get_mut(var.as_str())?
        else {
            return None;
        };
        // Reject reads inside the assignment itself or after its block,
        // where a branch or loop could have skipped the assignment.
        let preceding = assignments.partition_point(|a| a.start < expr.span.start);
        let value = assignments[..preceding].last()?.value;
        if expr.span.start < value.span.end || expr.span.start >= *block_end {
            return None;
        }
        // A local replacement might take the variable by reference. Only
        // share evidence across sites dropped by the same shadowing check.
        if !calls.is_empty() && *fallback != local {
            return None;
        }
        *fallback = local;
        calls.push((expr.span.start, value));
        Some(arg.span.start)
    }

    fn callee(
        &mut self,
        callee: &Expr<'_, '_>,
        args: &[Arg<'_, '_>],
    ) -> ControlFlow<(), Option<u32>> {
        match &callee.kind {
            ExprKind::Variable(var) => {
                if let Some(Binding::Closure { span, calls }) = self.bindings.get_mut(var.as_str())
                    && callee.span.start >= span.end
                {
                    calls.push(callee.span.start);
                }
            }
            ExprKind::Name(name) => {
                // extract() can overwrite a local without mentioning it.
                let (target, local) = match self.names.resolve_name(name, NameContext::Function) {
                    ResolvedName::Fqn(name) => (name, None),
                    ResolvedName::Fallback { global, namespaced } => (global, Some(namespaced)),
                    _ => return ControlFlow::Break(()),
                };
                if target.eq_ignore_ascii_case("extract") {
                    return ControlFlow::Break(());
                }
                return ControlFlow::Continue(self.callback_use(args, target, local));
            }
            _ => return ControlFlow::Break(()),
        }
        ControlFlow::Continue(None)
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
            StmtKind::If(branch) => {
                self.visit_condition(&branch.condition)?;
                self.visit_stmt(branch.then_branch)?;
                for other in branch.elseif_branches.iter() {
                    self.visit_condition(&other.condition)?;
                    self.visit_stmt(&other.body)?;
                }
                if let Some(other) = branch.else_branch {
                    self.visit_stmt(other)?;
                }
                ControlFlow::Continue(())
            }
            StmtKind::Expression(expr)
                if let ExprKind::Assign(assign) = &expr.kind
                    && assign.op == AssignOp::Coalesce
                    && !assign.by_ref
                    && self.closure_variable(assign.target)
                    && super::factories::literal(assign.value) =>
            {
                // A closure default preserves the type, but can capture by reference.
                self.visit_expr(assign.value)
            }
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
                let callback = self.callee(call.name, &call.args)?;
                for arg in call.args.iter() {
                    if Some(arg.span.start) != callback {
                        self.visit_arg(arg)?;
                    }
                }
            }
            ExprKind::Variable(var) => {
                // Even a seemingly harmless argument could be passed by reference.
                if !self
                    .bindings
                    .get(var.as_str())
                    .is_some_and(|b| b.is_assignment(expr.span.start))
                {
                    self.bindings.remove(var.as_str());
                }
            }
            ExprKind::ArrowFunction(arrow) => {
                if !self.captures.is_empty() {
                    self.captured_calls(
                        expr.span.start,
                        &arrow.params,
                        Body::Arrow(arrow.body),
                        |_| true,
                    );
                }
            }
            ExprKind::Closure(closure) => {
                for capture in closure.use_vars.iter() {
                    if capture.by_ref
                        && let Some(name) = capture.name.as_str()
                    {
                        self.bindings.remove(name);
                    }
                }
                if !self.captures.is_empty() {
                    self.captured_calls(
                        expr.span.start,
                        &closure.params,
                        Body::Block(closure.body),
                        |name| {
                            closure
                                .use_vars
                                .iter()
                                .any(|v| !v.by_ref && v.name.as_str() == Some(name))
                        },
                    );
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
