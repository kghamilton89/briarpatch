//! Binding changes which private methods a closure may access. It doesn't
//! identify the object on the left of an arbitrary method call.
use super::{
    Arg, Collector, Expr, ExprKind, Hints, Receiver, Scope, argument, identifier, unwrapped,
};
use php_ast::MethodCallExpr;

pub(super) struct BoundScope {
    pub class: String,
    // A typed object can be an instance of the enclosing class.
    pub possible_owner: Option<usize>,
    stored: bool,
}

// Only a non-static closure literal has a known call contract here.
// An arbitrary object's call() may accept its arguments by reference.
pub(super) fn closure_target<'a, 'arena, 'src>(
    closure: &Expr<'_, '_>,
    call: &'a MethodCallExpr<'arena, 'src>,
) -> Option<&'a Expr<'arena, 'src>> {
    if !identifier(call.method, "call") {
        return None;
    }
    match &unwrapped(closure).kind {
        ExprKind::Closure(closure) if !closure.is_static => {}
        ExprKind::ArrowFunction(arrow) if !arrow.is_static => {}
        _ => return None,
    }
    argument(&call.args, 0, "newThis")
}

impl Collector<'_> {
    pub(super) fn observe_binding(&mut self, expr: &Expr<'_, '_>) {
        match &expr.kind {
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_) => {
                if let Some(binding) = self.bound_closures.get(&expr.span.start) {
                    if binding.stored {
                        // A later $run() still uses the original binding.
                        self.scope.bound = Some(expr.span.start);
                        return;
                    }
                    // Do not resolve $this or self against the lexical class.
                    self.scope = Scope {
                        bound: Some(expr.span.start),
                        method: self.scope.method,
                        ..Scope::default()
                    };
                }
            }
            ExprKind::StaticMethodCall(call)
                if identifier(call.method, "bind")
                    && matches!(self.receiver(call.class), Receiver::Named { name }
                        if name.eq_ignore_ascii_case("Closure")) =>
            {
                if let Some(closure) = argument(&call.args, 0, "closure") {
                    self.bind(closure, &call.args, 1);
                }
            }
            ExprKind::MethodCall(call) if identifier(call.method, "bindTo") => {
                self.bind(unwrapped(call.object), &call.args, 0);
            }
            ExprKind::MethodCall(call) | ExprKind::NullsafeMethodCall(call) => {
                let Some(target) = closure_target(call.object, call) else {
                    return;
                };
                self.bind_call(unwrapped(call.object), target, false);
            }
            _ => {}
        }
    }

    pub(super) fn bind_call(
        &mut self,
        closure: &Expr<'_, '_>,
        target: &Expr<'_, '_>,
        stored: bool,
    ) {
        let (class, possible_owner) = match self.instance_receiver(target) {
            Receiver::Named { name } => (name, None),
            Receiver::Property { name } | Receiver::Parameter { name } => (name, self.scope.owner),
            _ => return,
        };
        self.bind_scope(closure, class, possible_owner, stored);
    }

    fn bind(&mut self, closure: &Expr<'_, '_>, args: &[Arg<'_, '_>], first: usize) {
        if !matches!(
            closure.kind,
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_)
        ) || args.len() != first + 2
            || argument(args, first, "newThis").is_none()
        {
            return;
        }
        let Some(scope) = argument(args, first + 1, "newScope") else {
            return;
        };
        let class = match self.callback_receiver(scope) {
            Some(Receiver::Named { name }) => name,
            Some(Receiver::Current { scope: Some(name) }) => name,
            _ => return,
        };
        self.bind_scope(closure, class, None, false);
    }

    fn bind_scope(
        &mut self,
        closure: &Expr<'_, '_>,
        class: String,
        possible_owner: Option<usize>,
        stored: bool,
    ) {
        // Keep ordinary call and callback resolution when visibility is unchanged.
        if self
            .scope
            .owner
            .and_then(|i| self.parsed.types[i].name.as_deref())
            .is_some_and(|owner| owner.eq_ignore_ascii_case(&class))
        {
            return;
        }
        // The visitor enters the literal later. Sibling arguments must
        // stay in the surrounding scope, even with reordered named arguments.
        let key = class.to_ascii_lowercase();
        self.project_hints
            .bound_scopes
            .entry(key.clone())
            .or_insert_with(Hints::indirect);
        self.bound_closures.insert(
            closure.span.start,
            BoundScope {
                class: key,
                possible_owner,
                stored,
            },
        );
    }
}
