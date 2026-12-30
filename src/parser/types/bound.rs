//! Binding changes which private methods a closure may access. It doesn't
//! identify the object on the left of an arbitrary method call.
use super::{
    Arg, Collector, Expr, ExprKind, Hints, Receiver, Scope, argument, identifier, unwrapped,
};

impl Collector<'_> {
    pub(super) fn observe_binding(&mut self, expr: &Expr<'_, '_>) {
        match &expr.kind {
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_) => {
                if self.bound_closures.contains_key(&expr.span.start) {
                    // Neither $this nor self refers to the enclosing class.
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
            _ => {}
        }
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
        self.bound_closures.insert(closure.span.start, key);
    }
}
