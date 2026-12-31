//! Keep explicit controller registrations separate from PHP call sites.
use super::super::{callbacks, literal_name};
use super::{Arg, ArgKind, Collector, Expr, ExprKind, Receiver, unwrapped};
use crate::symbols::{laravel::Action, methods::Lookup};
use php_ast::ArrayElementKind;

pub(super) fn argument<'a, 'arena, 'src>(
    method: &Expr<'_, '_>,
    args: &'a [Arg<'arena, 'src>],
    facade: bool,
) -> Option<&'a Expr<'arena, 'src>> {
    let ExprKind::Identifier(id) = &method.kind else {
        return None;
    };
    let count = match id.as_str() {
        "get" | "post" | "put" | "patch" | "delete" | "options" | "any" => 2,
        "match" => 3,
        "fallback" if facade => 1,
        _ => return None,
    };
    if args.len() != count
        || args
            .iter()
            .any(|arg| arg.name.is_some() || !matches!(arg.kind, ArgKind::Value(_)))
    {
        return None;
    }
    args.last()?.value().map(unwrapped)
}

impl Collector<'_> {
    pub(super) fn controller_action(&mut self, action: &Expr<'_, '_>) {
        let (controller, name) = match &action.kind {
            ExprKind::Array(items) => {
                let [owner, method] = &items[..] else { return };
                if items.iter().any(|item| {
                    item.key.is_some() || !matches!(item.kind, ArrayElementKind::Value(_))
                }) {
                    return;
                }
                let name = match &unwrapped(method.value()).kind {
                    ExprKind::String(text) => {
                        let name = literal_name(text.as_bytes());
                        callbacks::identifier(&name).then(|| name.into_owned())
                    }
                    _ => None,
                };
                (unwrapped(owner.value()), name)
            }
            ExprKind::ClassConstAccess(_) => (action, Some("__invoke".to_owned())),
            _ => return,
        };
        // A variable in the array can still supply a controller. Preserve
        // the method name without assuming which class the variable holds.
        let receiver = match &controller.kind {
            ExprKind::ClassConstAccess(access) if super::identifier(access.member, "class") => {
                let named @ Receiver::Named { .. } = self.receiver(access.class) else {
                    return;
                };
                named
            }
            ExprKind::Variable(_) => Receiver::Dynamic,
            _ => return,
        };
        let (line, column) = self
            .map
            .offset_to_line_col(action.span.start)
            .to_one_based();
        self.parsed.route_actions.push(Action {
            line,
            column,
            receiver,
            name,
            lookup: Lookup::Incomplete,
            review: None,
        });
    }
}
