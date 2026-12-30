//! Keep reflection lookups separate from calls. PHP can use the same
//! object to inspect metadata or invoke the method much later.
use super::{Collector, Expr, ExprKind, Receiver, callbacks, literal_name, unwrapped};
use crate::symbols::callables::Reflection;
use php_ast::{Arg, ArgKind, BinaryOp};

impl Collector<'_> {
    pub(super) fn reflected_method(&self, expr: &Expr<'_, '_>) -> Option<Reflection> {
        let (owner, method) = match &expr.kind {
            ExprKind::New(new) => {
                let Receiver::Named { name } = self.receiver(new.class) else {
                    return None;
                };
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
                let ExprKind::New(new) = &unwrapped(call.object).kind else {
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
                (argument(&new.args, 0, param)?, method)
            }
            _ => return None,
        };

        let class = match self.callback_receiver(owner)? {
            Receiver::Named { name } => name,
            Receiver::This { scope } | Receiver::Current { scope } => scope?,
            _ => return None,
        };
        Some(self.reflection_site(expr, class, method.and_then(literal).as_deref()))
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

fn argument<'a, 'arena, 'src>(
    args: &'a [Arg<'arena, 'src>],
    index: usize,
    name: &str,
) -> Option<&'a Expr<'arena, 'src>> {
    let arg = args
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.parts_slice() == [name]))
        .or_else(|| args.get(index).filter(|a| a.name.is_none()))?;
    match &arg.kind {
        ArgKind::Value(value) => Some(unwrapped(value)),
        _ => None,
    }
}
