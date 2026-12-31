//! Keep reflection lookups separate from calls. PHP can use the same
//! object to inspect metadata or invoke the method much later.
use super::{
    Collector, Expr, ExprKind, Receiver, Stmt, StmtKind, argument, callbacks, identifier,
    literal_name, unwrapped,
};
use crate::symbols::callables::{Reflection, WrapperCall};
use php_ast::{ArgKind, AssignOp, BinaryOp, MethodCallExpr};

impl Collector<'_> {
    pub(super) fn reflected_method(&mut self, expr: &Expr<'_, '_>) -> Option<Reflection> {
        let (owner, method) = match &expr.kind {
            ExprKind::New(new) => {
                let Receiver::Named { name } = self.receiver(new.class) else {
                    return None;
                };
                if let Some(owner) = self.scope.owner
                    && ["ReflectionClass", "ReflectionObject", "ReflectionMethod"]
                        .iter()
                        .any(|ty| name.eq_ignore_ascii_case(ty))
                {
                    self.parsed.types[owner].wrapper.constructs_reflector = true;
                }
                if !name.eq_ignore_ascii_case("ReflectionMethod") {
                    return None;
                }
                if let [arg] = &new.args[..]
                    && let ArgKind::Value(value) = &arg.kind
                    && let Some(value) = literal(unwrapped(value))
                    && let Some((class, name)) = value.split_once("::")
                {
                    // The single-string form uses the runtime class name.
                    return Some(self.reflection_site(
                        expr,
                        callbacks::qualified_literal(class)?.to_owned(),
                        Some(name),
                    ));
                }
                (
                    argument(&new.args, 0, "objectOrMethod")?,
                    argument(&new.args, 1, "method"),
                )
            }
            ExprKind::MethodCall(call) | ExprKind::NullsafeMethodCall(call) => {
                self.observe_wrapper(call);
                return self.reflection_lookup(expr, call, call.object);
            }
            _ => return None,
        };
        self.inspected_method(expr, owner, method)
    }

    fn reflection_lookup(
        &self,
        expr: &Expr<'_, '_>,
        call: &MethodCallExpr<'_, '_>,
        source: &Expr<'_, '_>,
    ) -> Option<Reflection> {
        let ExprKind::Identifier(id) = &call.method.kind else {
            return None;
        };
        let method = if id.as_str().eq_ignore_ascii_case("getMethod") {
            argument(&call.args, 0, "name")
        } else if id.as_str().eq_ignore_ascii_case("getMethods") {
            if let Some(filter) = argument(&call.args, 0, "filter")
                && self.excludes_private(filter)
            {
                return None;
            }
            // Enumeration can expose any private method of the inspected class.
            None
        } else {
            return None;
        };
        let ExprKind::New(new) = &unwrapped(source).kind else {
            return None;
        };
        let Receiver::Named { name } = self.receiver(new.class) else {
            return None;
        };
        let param = if name.eq_ignore_ascii_case("ReflectionClass") {
            "objectOrClass"
        } else if name.eq_ignore_ascii_case("ReflectionObject") {
            "object"
        } else {
            return None;
        };
        self.inspected_method(expr, argument(&new.args, 0, param)?, method)
    }

    fn inspected_method(
        &self,
        expr: &Expr<'_, '_>,
        owner: &Expr<'_, '_>,
        method: Option<&Expr<'_, '_>>,
    ) -> Option<Reflection> {
        let class = match self.callback_receiver(owner)? {
            Receiver::Named { name } => name,
            Receiver::This { scope } | Receiver::Current { scope } => scope?,
            _ => return None,
        };
        Some(self.reflection_site(expr, class, method.and_then(literal).as_deref()))
    }

    fn observe_wrapper(&mut self, call: &MethodCallExpr<'_, '_>) {
        if let Some(owner) = self.scope.owner
            && !self.scope.in_closure
            && (identifier(call.method, "invoke") || identifier(call.method, "invokeArgs"))
            && let Some(method) = self.parsed.types[owner].methods.last()
            && self.scope.method == Some((method.line, method.column))
            && !method.is_static
            && method.name.eq_ignore_ascii_case("__call")
        {
            self.parsed.types[owner].wrapper.invokes_in_call = true;
        }
        self.wrapper_call(call.object, call);
    }

    // Only pair adjacent statements in the same list. Never carry the
    // assignment over another write, a branch or a nested function.
    pub(super) fn adjacent_lookup(&mut self, previous: &Stmt<'_, '_>, stmt: &Stmt<'_, '_>) {
        let StmtKind::Expression(first) = &previous.kind else {
            return;
        };
        let ExprKind::Assign(assign) = &first.kind else {
            return;
        };
        let ExprKind::Variable(target) = &assign.target.kind else {
            return;
        };
        if assign.op != AssignOp::Assign || assign.by_ref {
            return;
        }
        let next = match &stmt.kind {
            StmtKind::Expression(expr) | StmtKind::Return(Some(expr)) => unwrapped(expr),
            StmtKind::Foreach(iter) => unwrapped(&iter.expr),
            _ => return,
        };
        let next = match &next.kind {
            ExprKind::ErrorSuppress(inner) => unwrapped(inner),
            _ => next,
        };
        // Follow only the receiver of a chain like $r->getMethod(...)->invoke(...).
        // A variable in an argument or nested closure may have another value.
        let mut expr = match &next.kind {
            ExprKind::Assign(write) if matches!(write.target.kind, ExprKind::Variable(_)) => {
                unwrapped(write.value)
            }
            _ => next,
        };
        while let ExprKind::MethodCall(call) | ExprKind::NullsafeMethodCall(call) = &expr.kind {
            let object = unwrapped(call.object);
            if let ExprKind::Variable(var) = &object.kind
                && var.as_str() == target.as_str()
            {
                if let Some(site) = self.reflection_lookup(expr, call, assign.value) {
                    self.parsed.reflections.push(site);
                }
                // Wrapper leads still require a direct expression or return.
                if expr.span == next.span && !matches!(stmt.kind, StmtKind::Foreach(_)) {
                    self.wrapper_call(assign.value, call);
                }
                return;
            }
            expr = object;
        }
    }

    fn wrapper_call(&mut self, source: &Expr<'_, '_>, call: &MethodCallExpr<'_, '_>) {
        let (class, factory, args) = match &unwrapped(source).kind {
            ExprKind::New(new) => (new.class, None, &new.args),
            ExprKind::StaticMethodCall(factory) => {
                let ExprKind::Identifier(id) = &factory.method.kind else {
                    return;
                };
                (factory.class, Some(id.as_str()), &factory.args)
            }
            _ => return,
        };
        let [arg] = &args[..] else { return };
        let ArgKind::Value(value) = &arg.kind else {
            return;
        };
        let ExprKind::Identifier(method) = &call.method.kind else {
            return;
        };
        let Receiver::Named { name: wrapper } = self.receiver(class) else {
            return;
        };
        // An arbitrary string passed to a factory may be data, even when
        // it looks like a class name. Only use explicit class syntax.
        let value = unwrapped(value);
        let argument_class = match &value.kind {
            ExprKind::String(_) => None,
            _ => match self.callback_receiver(value) {
                Some(Receiver::Named { name }) => Some(name),
                Some(Receiver::This { scope } | Receiver::Current { scope }) => scope,
                _ => None,
            },
        };
        let (line, column) = self
            .map
            .offset_to_line_col(call.method.span.start)
            .to_one_based();
        self.parsed.wrapper_calls.push(WrapperCall {
            wrapper,
            factory: factory.map(str::to_owned),
            argument_class,
            name: method.as_str().to_owned(),
            line,
            column,
        });
    }

    fn excludes_private(&self, filter: &Expr<'_, '_>) -> bool {
        let non_private = |expr| {
            let ExprKind::ClassConstAccess(access) = &unwrapped(expr).kind else {
                return false;
            };
            matches!(&access.member.kind, ExprKind::Identifier(id)
                if matches!(id.as_str(), "IS_PUBLIC" | "IS_PROTECTED"))
                && matches!(self.receiver(access.class), Receiver::Named { name }
                    if name.eq_ignore_ascii_case("ReflectionMethod"))
        };
        // PHP accepts any matching flag. Even IS_PUBLIC | IS_STATIC can select private methods.
        match &filter.kind {
            ExprKind::Binary(op) if op.op == BinaryOp::BitwiseOr => {
                non_private(op.left) && non_private(op.right)
            }
            _ => non_private(filter),
        }
    }

    fn reflection_site(
        &self,
        expr: &Expr<'_, '_>,
        class: String,
        method: Option<&str>,
    ) -> Reflection {
        let name = method
            .filter(|s| callbacks::identifier(s))
            .map(str::to_owned);
        let (line, column) = self.map.offset_to_line_col(expr.span.start).to_one_based();
        Reflection {
            class,
            name,
            line,
            column,
        }
    }
}

fn literal<'a>(expr: &'a Expr<'_, '_>) -> Option<std::borrow::Cow<'a, str>> {
    match &expr.kind {
        ExprKind::String(text) => Some(literal_name(text.as_bytes())),
        _ => None,
    }
}
