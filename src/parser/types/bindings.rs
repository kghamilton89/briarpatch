//! Collect call sites only for bindings that survive a whole-body check.
//! A later write could reach an earlier invocation through a loop.
use super::{
    Collector, Expr, ExprKind, NameContext, NamePattern, NameResolver, Receiver, ResolvedName,
    callbacks, name_pattern, unwrapped,
};
use crate::symbols::methods::ContainerRequest;
use php_ast::{
    Arg, ArgKind, AssignOp, BinaryOp, Block, BuiltinType, CallableCreateKind, CatchClause,
    MethodCallExpr, Param, Span, Stmt, StmtKind, TypeHintKind, UnaryPrefixOp,
    visitor::{self, Visitor},
};
use std::{collections::HashMap, ops::ControlFlow};

pub(super) enum Body<'arena, 'src> {
    Named(&'arena Block<'arena, 'src>),
    Closure(&'arena Block<'arena, 'src>),
    Arrow(&'arena Expr<'arena, 'src>),
}

// A single required by-value callable gives each edge one unambiguous input.
pub(super) fn callable_slot(params: &[Param<'_, '_>]) -> Option<usize> {
    let mut slots = params.iter().enumerate().filter(|(_, param)| {
        matches!(
            param.type_hint.as_ref().map(|hint| &hint.kind),
            Some(TypeHintKind::Keyword(BuiltinType::Callable, _))
        )
    });
    let (index, param) = slots.next()?;
    (slots.next().is_none() && !param.by_ref && !param.variadic && param.default.is_none())
        .then_some(index)
}

#[derive(Default)]
pub(super) struct CallbackSlots(HashMap<String, usize>);

impl CallbackSlots {
    pub(super) fn insert(&mut self, name: &str, index: usize) {
        self.0.insert(name.to_ascii_lowercase(), index);
    }

    pub(super) fn argument<'a, 'arena, 'src>(
        &self,
        call: &'a MethodCallExpr<'arena, 'src>,
    ) -> Option<&'a Expr<'arena, 'src>> {
        let ExprKind::Variable(var) = &unwrapped(call.object).kind else {
            return None;
        };
        let ExprKind::Identifier(name) = &call.method.kind else {
            return None;
        };
        if var.as_str() != "this" {
            return None;
        }
        let index = *self.0.get(&name.as_str().to_ascii_lowercase())?;
        let args = call.args.get(..=index)?;
        if args
            .iter()
            .any(|a| a.name.is_some() || !matches!(a.kind, ArgKind::Value(_)))
        {
            return None;
        }
        let ArgKind::Value(value) = &args[index].kind else {
            return None;
        };
        Some(unwrapped(value))
    }
}

impl Collector<'_> {
    pub(super) fn collect_bindings(&mut self, params: &[Param<'_, '_>], body: Body<'_, '_>) {
        if let Body::Named(block) = body {
            self.collect_class_callables(params, block, &[]);
        }
        let review_private = matches!(body, Body::Named(_))
            && self
                .scope
                .owner
                .is_some_and(|i| self.parsed.types[i].hints.tracks_names());
        let slots = self.scope.owner.and_then(|i| self.callback_slots.get(&i));
        let callable = if review_private && slots.is_some() {
            callable_slot(params)
        } else {
            None
        };
        let mut uses = Uses::new(&self.names);
        uses.slots = slots.filter(|_| callable.is_some());
        uses.track_method_names = review_private;
        // Named functions and methods have their own locals. A closure
        // may already have captured a variable by reference.
        if let Body::Named(block) = body {
            uses.seed_locals(block, self);
        }
        for (index, param) in params.iter().enumerate() {
            let Some(name) = param.name.as_str() else {
                continue;
            };
            // A parameter may already alias another variable.
            uses.bindings.remove(name);
            if callable == Some(index) && !NON_LOCALS.contains(&name) {
                uses.bindings.insert(name, Binding::Callable(Vec::new()));
            } else if !param.by_ref
                && !param.variadic
                && !NON_LOCALS.contains(&name)
                && let Some(binding) = self.parameter_binding(param, review_private)
            {
                uses.bindings.insert(name, binding);
            }
        }
        if uses.bindings.is_empty() {
            return;
        }
        if review_private {
            uses.collect_captures();
        }
        if uses.visit_body(body).is_break() {
            return;
        }
        for binding in uses.bindings.into_values() {
            match binding {
                Binding::Closure { calls, .. } => self.closure_calls.extend(calls),
                Binding::Callable(uses) => self.callable_uses.extend(uses),
                Binding::Rows { copies, .. } => self.tables.copies.extend(copies),
                Binding::LoopMethods { names, calls, .. } => {
                    self.loop_methods
                        .extend(calls.into_iter().map(|pos| (pos, names.clone())));
                }
                Binding::MethodName {
                    pattern,
                    calls,
                    guard,
                    ..
                } => {
                    if !calls.is_empty()
                        && let Some(mut local) = guard
                        && let Some(owner) = self.scope.owner
                    {
                        // All unqualified checks in this type share a namespace.
                        local.make_ascii_lowercase();
                        self.parsed.types[owner].hints.method_exists_fallback = Some(local);
                    }
                    self.method_patterns
                        .extend(calls.into_iter().map(|pos| (pos, pattern)));
                }
                Binding::Callback { calls, .. } => {
                    for (pos, value) in calls {
                        if let Some(target) = self.stable_callback(value) {
                            self.local_callbacks.insert(pos, target);
                        }
                    }
                }
                Binding::Object {
                    receiver,
                    receivers,
                    ..
                } => {
                    self.object_receivers
                        .extend(receivers.into_iter().map(|pos| (pos, receiver.clone())));
                }
            }
        }
    }

    // Class review needs the actual target. The private-method pass also
    // accepts Closure parameters, which can wrap arbitrary external callables.
    // Keep these facts separate so opting in cannot change ordinary results.
    pub(super) fn collect_class_callables(
        &mut self,
        params: &[Param<'_, '_>],
        block: &Block<'_, '_>,
        captures: &[php_ast::ClosureUseVar<'_>],
    ) {
        if self.class_review.is_none() {
            return;
        }
        let mut uses = Uses::new(&self.names);
        uses.class_callables = true;
        for stmt in block.stmts.iter() {
            let StmtKind::Expression(expr) = &stmt.kind else {
                continue;
            };
            let ExprKind::Assign(assign) = &expr.kind else {
                continue;
            };
            let ExprKind::Variable(var) = &assign.target.kind else {
                continue;
            };
            let name = var.as_str();
            if !assign.by_ref
                && assign.op == AssignOp::Assign
                && !NON_LOCALS.contains(&name)
                && self.known_class_callable(unwrapped(assign.value))
            {
                uses.bindings.insert(name, Binding::closure(expr.span));
            }
        }
        if uses.bindings.is_empty() {
            return;
        }
        for name in params
            .iter()
            .filter_map(|p| p.name.as_str())
            .chain(captures.iter().filter_map(|v| v.name.as_str()))
        {
            uses.bindings.remove(name);
        }
        uses.collect_captures();
        if uses.visit_block(block).is_break() {
            return;
        }
        for binding in uses.bindings.into_values() {
            if let Binding::Closure { calls, .. } = binding {
                self.class_callable_sites.extend(calls);
            }
        }
    }

    fn known_class_callable(&self, value: &Expr<'_, '_>) -> bool {
        // Only accept syntax whose class is also visited directly by
        // expression_class. Never turn a runtime string into an imported name.
        let method = match &value.kind {
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_) => return true,
            ExprKind::Array(items) => {
                let [owner, method] = &items[..] else {
                    return false;
                };
                if items.iter().any(|item| {
                    item.key.is_some() || !matches!(item.kind, php_ast::ArrayElementKind::Value(_))
                }) || !super::classes::named_class_constant(&self.names, owner.value())
                {
                    return false;
                }
                let ExprKind::String(text) = &unwrapped(method.value()).kind else {
                    return false;
                };
                let Some(name) = text.to_str() else {
                    return false;
                };
                name
            }
            ExprKind::CallableCreate(call) => {
                let CallableCreateKind::StaticMethod { class, method } = &call.kind else {
                    return false;
                };
                if !matches!(self.receiver(class), Receiver::Named { .. }) {
                    return false;
                }
                let ExprKind::Identifier(id) = &method.kind else {
                    return false;
                };
                id.as_str()
            }
            _ => return false,
        };
        callbacks::identifier(method) && !super::classes::container_method(method)
    }

    fn parameter_binding(
        &self,
        param: &Param<'_, '_>,
        review_private: bool,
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
            return review_private.then(|| Binding::closure(param.name.span));
        }
        Some(Binding::Object {
            receiver: ObjectSource::Known(Receiver::Parameter { name: class }),
            assignment: None,
            receivers: Vec::new(),
        })
    }
}

pub(in crate::parser) const NON_LOCALS: &[&str] = &[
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
            _ => callbacks::namespace_suffix(value).is_some(),
        }
}

struct Assignment<'a> {
    start: u32,
    value: &'a Expr<'a, 'a>,
}

// Only Known receivers participate in ordinary method lookup. A service
// request can supply a separate hint even when its local is stable.
#[derive(Clone)]
pub(super) enum ObjectSource {
    Known(Receiver),
    Service(Box<ContainerRequest>),
}

enum Binding<'a> {
    Callable(Vec<u32>),
    Callback {
        assignments: Vec<Assignment<'a>>,
        block_end: u32,
        calls: Vec<(u32, &'a Expr<'a, 'a>)>,
        fallback: Option<String>,
    },
    Rows {
        span: Span,
        column: usize,
        copies: Vec<u32>,
    },
    LoopMethods {
        span: Span,
        block_end: u32,
        names: Box<[String]>,
        calls: Vec<u32>,
    },
    MethodName {
        span: Span,
        block_end: u32,
        pattern: NamePattern,
        guard: Option<String>,
        calls: Vec<u32>,
    },
    Closure {
        span: Span,
        calls: Vec<u32>,
    },
    Object {
        receiver: ObjectSource,
        assignment: Option<Span>,
        receivers: Vec<u32>,
    },
}

impl Binding<'_> {
    fn is_assignment(&self, pos: u32) -> bool {
        match self {
            Self::Rows { span, .. }
            | Self::Closure { span, .. }
            | Self::LoopMethods { span, .. }
            | Self::MethodName { span, .. } => span.start == pos,
            Self::Callback { assignments, .. } => {
                assignments.binary_search_by_key(&pos, |a| a.start).is_ok()
            }
            Self::Object { assignment, .. } => assignment.is_some_and(|span| span.start == pos),
            Self::Callable(_) => false,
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
    slots: Option<&'a CallbackSlots>,
    names: &'a NameResolver,
    bindings: HashMap<&'a str, Binding<'a>>,
    captures: Vec<(&'a str, Span)>,
    depth: usize,
    stored_target: Option<u32>,
    track_method_names: bool,
    class_callables: bool,
}

impl<'a> Uses<'a> {
    fn new(names: &'a NameResolver) -> Self {
        Self {
            slots: None,
            names,
            captures: Vec::new(),
            stored_target: None,
            bindings: HashMap::new(),
            depth: 0,
            track_method_names: false,
            class_callables: false,
        }
    }

    fn visit_body(&mut self, body: Body<'_, '_>) -> ControlFlow<()> {
        match body {
            Body::Named(block) | Body::Closure(block) => self.visit_block(block),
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
        let mut inner = Uses::new(self.names);
        inner.depth = self.depth;
        inner.class_callables = self.class_callables;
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

    // Collect candidates before checking the whole body for conflicting
    // uses, including aliases made before the block. Only seed assignments
    // directly in a statement list, never a bare single-statement branch.
    fn seed_locals(&mut self, body: &'a Block<'_, '_>, collector: &Collector<'_>) {
        let mut pending = Vec::new();
        self.seed_block(body, Some(collector), &mut pending);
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
                StmtKind::Foreach(loop_stmt) => {
                    self.seed_loop_methods(loop_stmt);
                    pending.push(loop_stmt.body);
                }
                _ => {}
            }
        }
    }

    fn seed_loop_methods(&mut self, iter: &'a php_ast::ForeachStmt<'a, 'a>) {
        let (ExprKind::Variable(var), ExprKind::Array(items)) =
            (&iter.value.kind, &unwrapped(&iter.expr).kind)
        else {
            return;
        };
        let name = var.as_str();
        // Keep the evidence copied to each call small. Every item must be
        // a positional literal and the target must be an ordinary local.
        if iter.by_ref
            || iter.key.is_some()
            || NON_LOCALS.contains(&name)
            || !(1..=16).contains(&items.len())
            || iter.expr.span.len() > 512
        {
            return;
        }
        let mut names = Vec::with_capacity(items.len());
        for item in items.iter() {
            if item.key.is_some() || !matches!(item.kind, php_ast::ArrayElementKind::Value(_)) {
                return;
            }
            let Some(literal) = super::literal_method_name(item.value()) else {
                return;
            };
            names.push(literal);
        }
        self.bindings.insert(
            name,
            Binding::LoopMethods {
                span: iter.value.span,
                block_end: iter.body.span.end,
                names: names.into_boxed_slice(),
                calls: Vec::new(),
            },
        );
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
        // Only a standalone assignment in the outer statement list
        // necessarily runs before later uses in this function.
        let source = scope.and_then(|collector| match &unwrapped(value).kind {
            ExprKind::New(new) if let ExprKind::Name(class) = &new.class.kind => collector
                .type_name(class)
                .map(|name| ObjectSource::Known(Receiver::Local { name })),
            _ => collector
                .container_request(value)
                .map(ObjectSource::Service),
        });
        let scope = scope.filter(|_| self.track_method_names);
        if let Some(receiver) = source {
            self.bindings.insert(
                name,
                Binding::Object {
                    receiver,
                    assignment: Some(expr.span),
                    receivers: Vec::new(),
                },
            );
        } else if scope.is_some_and(|collector| collector.closure_source(value)) {
            self.bindings.insert(name, Binding::closure(expr.span));
        } else if let Some(column) = scope.and_then(|c| c.callback_column(value)) {
            self.bindings.insert(
                name,
                Binding::Rows {
                    span: expr.span,
                    column,
                    copies: Vec::new(),
                },
            );
        } else if callback_literal(value) {
            // Assignments from one statement list run in source order. A write
            // in a different block stays unrecorded and invalidates the
            // binding during the whole-body visit.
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
        } else if self.track_method_names
            && value.span.len() <= 512
            && let Some(pattern) = name_pattern(value)
        {
            // Any other assignment, even one in a later loop iteration,
            // invalidates this binding during the whole-body visit.
            self.bindings.insert(
                name,
                Binding::MethodName {
                    span: expr.span,
                    block_end: end,
                    pattern,
                    guard: None,
                    calls: Vec::new(),
                },
            );
        }
    }

    // Whitelist only by-value reads. Return the row key so any side
    // effects inside it are checked by the ordinary binding visitor.
    fn row_key<'b>(&mut self, expr: &'b Expr<'b, 'b>, copy: bool) -> Option<&'b Expr<'b, 'b>> {
        let (row, selected) = super::tables::indexed_row(expr)?;
        let ExprKind::Variable(var) = &unwrapped(row.array).kind else {
            return None;
        };
        let Binding::Rows {
            span,
            column,
            copies,
        } = self.bindings.get_mut(var.as_str())?
        else {
            return None;
        };
        let key = row.index?;
        if expr.span.start < span.end {
            return None;
        }
        if copy && selected == Some(*column) {
            copies.push(expr.span.start);
        }
        Some(key)
    }

    fn visit_dispatch(&mut self, method: &Expr<'_, '_>, args: &[Arg<'_, '_>]) -> ControlFlow<()> {
        if let ExprKind::Variable(var) = &unwrapped(method).kind
            && let Some(
                Binding::MethodName {
                    span,
                    block_end,
                    calls,
                    ..
                }
                | Binding::LoopMethods {
                    span,
                    block_end,
                    calls,
                    ..
                },
            ) = self.bindings.get_mut(var.as_str())
            && (span.end..*block_end).contains(&method.span.start)
        {
            calls.push(method.span.start);
        } else {
            self.visit_expr(method)?;
        }
        for arg in args {
            self.visit_arg(arg)?;
        }
        ControlFlow::Continue(())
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

    fn record_callable(&mut self, expr: &Expr<'_, '_>) -> bool {
        if let ExprKind::Variable(var) = &expr.kind
            && let Some(Binding::Callable(sites)) = self.bindings.get_mut(var.as_str())
        {
            sites.push(expr.span.start);
            return true;
        }
        false
    }

    fn record_receiver(&mut self, object: &Expr<'_, '_>) -> bool {
        let object = unwrapped(object);
        if let ExprKind::Variable(var) = &object.kind
            && let Some(Binding::Object {
                receivers,
                assignment,
                ..
            }) = self.bindings.get_mut(var.as_str())
            && assignment.is_none_or(|span| object.span.start >= span.end)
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

    // Only the method name is a known read. Walk the receiver expression
    // normally because even a nested call there can overwrite the name.
    fn method_exists_read(&mut self, args: &[Arg<'_, '_>], local: Option<String>) -> Option<u32> {
        let [object, method] = args else { return None };
        if object.name.is_some()
            || method.name.is_some()
            || !matches!(object.kind, ArgKind::Value(_))
        {
            return None;
        }
        let ArgKind::Value(value) = &method.kind else {
            return None;
        };
        let ExprKind::Variable(var) = &unwrapped(value).kind else {
            return None;
        };
        let Binding::MethodName {
            span,
            block_end,
            guard,
            ..
        } = self.bindings.get_mut(var.as_str())?
        else {
            return None;
        };
        if !(span.end..*block_end).contains(&value.span.start) {
            return None;
        }
        if local.is_some() {
            *guard = local;
        }
        Some(method.span.start)
    }

    fn callee(
        &mut self,
        callee: &Expr<'_, '_>,
        args: &[Arg<'_, '_>],
    ) -> ControlFlow<(), Option<u32>> {
        match &callee.kind {
            ExprKind::Variable(var) => {
                if self.record_callable(callee) {
                    return ControlFlow::Continue(None);
                }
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
                if target.eq_ignore_ascii_case("method_exists") {
                    return ControlFlow::Continue(self.method_exists_read(args, local));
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

    fn visit_block(&mut self, block: &Block<'arena, 'src>) -> ControlFlow<()> {
        let outer = self.stored_target.take();
        for (index, stmt) in block.stmts.iter().enumerate() {
            // Only the exact newThis argument offset is exempt from the
            // escape check. Visit the assignment and all copies normally.
            if let Some(site) = super::adjacent::adjacent_call(&block.stmts[index..]) {
                self.stored_target = super::bound::closure_target(site.source, site.call)
                    .map(|target| target.span.start);
            }
            self.visit_stmt(stmt)?;
        }
        self.stored_target = outer;
        ControlFlow::Continue(())
    }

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
            ExprKind::Assign(assign)
                if !assign.by_ref
                    && assign.op == AssignOp::Assign
                    && let Some(key) = self.row_key(assign.value, true) =>
            {
                self.visit_expr(assign.target)?;
                self.visit_expr(key)?;
            }
            ExprKind::Isset(items) => {
                for item in items.iter() {
                    let read = self.row_key(item, false).unwrap_or(item);
                    self.visit_expr(read)?;
                }
            }
            ExprKind::ArrayAccess(access)
                if let Some(index) = access.index
                    && let Some(key) = self.row_key(index, false) =>
            {
                self.visit_expr(access.array)?;
                self.visit_expr(key)?;
            }
            ExprKind::MethodCall(call) | ExprKind::NullsafeMethodCall(call) => {
                if !self.record_receiver(call.object) {
                    self.visit_expr(call.object)?;
                }
                // Skip only a known by-value argument. Check every other
                // argument for writes or escapes as usual.
                let safe = super::bound::closure_target(call.object, call)
                    .filter(|target| self.record_receiver(target))
                    .or_else(|| {
                        self.slots?
                            .argument(call)
                            .filter(|arg| self.record_callable(arg))
                    });
                if let Some(target) = safe {
                    for arg in call.args.iter() {
                        if !matches!(&arg.kind, ArgKind::Value(value) if unwrapped(value).span == target.span)
                        {
                            self.visit_arg(arg)?;
                        }
                    }
                } else {
                    self.visit_dispatch(call.method, &call.args)?;
                }
            }
            ExprKind::StaticMethodCall(call) => {
                self.visit_expr(call.class)?;
                self.visit_dispatch(call.method, &call.args)?;
            }
            ExprKind::StaticMethodCallDynamic(call) => {
                self.visit_expr(call.class)?;
                self.visit_dispatch(call.method, &call.args)?;
            }
            ExprKind::CallableCreate(call) => match &call.kind {
                CallableCreateKind::Method { object, method } => {
                    if !self.record_receiver(object) {
                        self.visit_expr(object)?;
                    }
                    self.visit_dispatch(method, &[])?;
                }
                CallableCreateKind::StaticMethod { class, method } => {
                    self.visit_expr(class)?;
                    self.visit_dispatch(method, &[])?;
                }
                _ => visitor::walk_expr(self, expr)?,
            },
            // Looking up a handler by name reads the key, even when the
            // selected element itself is passed by reference.
            ExprKind::ArrayAccess(access)
                if let Some(key) = access.index
                    && let ExprKind::Variable(var) = &unwrapped(key).kind
                    && matches!(
                        self.bindings.get(var.as_str()),
                        Some(Binding::MethodName { .. })
                    ) =>
            {
                self.visit_expr(access.array)?;
            }
            ExprKind::FunctionCall(call) => {
                let read = self.callee(call.name, &call.args)?;
                for arg in call.args.iter() {
                    if Some(arg.span.start) != read {
                        self.visit_arg(arg)?;
                    }
                }
            }
            ExprKind::Variable(_)
                if self.stored_target == Some(expr.span.start) && self.record_receiver(expr) => {}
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
                        Body::Closure(closure.body),
                        |name| {
                            closure
                                .use_vars
                                .iter()
                                .any(|v| !v.by_ref && v.name.as_str() == Some(name))
                        },
                    );
                }
            }
            // The outer callable cannot be changed by a same-named local
            // in a class member. The parent New expression still visits all
            // constructor arguments. The main collector walks the class itself.
            ExprKind::AnonymousClass(_) if self.class_callables => {}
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
