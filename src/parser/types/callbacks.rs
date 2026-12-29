//! Inspect only arguments with a known callback contract. The same array or
//! string elsewhere can be ordinary data.
use super::{
    Collector, Expr, ExprKind, FunctionName, Lookup, Receiver, Reference, Resolution, unwrapped,
};
use crate::symbols::callables::{Callback, CallbackValue, Form};
use php_ast::{Arg, ArgKind, ArrayElementKind, FunctionCallExpr, StaticMethodCallExpr};

impl Collector<'_> {
    pub(super) fn callback_argument(
        &self,
        call: &FunctionCallExpr<'_, '_>,
        callee: &Reference,
    ) -> Option<Callback> {
        let Reference::Function { names, .. } = callee else {
            return None;
        };
        let (builtin, namespace_candidate) = match names.as_slice() {
            [exact] => (exact, None),
            [local, global] => (global, Some(local)),
            _ => return None,
        };
        let builtin = builtin.name.to_ascii_lowercase();
        let position = callback_position(&builtin)?;
        self.callback_parameter(&call.args, builtin, namespace_candidate, position)
    }

    pub(super) fn closure_callback(
        &self,
        receiver: &Receiver,
        call: &StaticMethodCallExpr<'_, '_>,
    ) -> Option<Callback> {
        let (Receiver::Named { name }, ExprKind::Identifier(method)) =
            (receiver, &call.method.kind)
        else {
            return None;
        };
        if !name.eq_ignore_ascii_case("Closure")
            || !method.as_str().eq_ignore_ascii_case("fromCallable")
        {
            return None;
        }
        self.callback_parameter(&call.args, "Closure::fromCallable".into(), None, 0)
    }

    fn callback_parameter(
        &self,
        args: &[Arg<'_, '_>],
        builtin: String,
        namespace_candidate: Option<&FunctionName>,
        position: usize,
    ) -> Option<Callback> {
        for (i, arg) in args.iter().enumerate() {
            // Unpacking may fill positional and named arguments.
            let ArgKind::Value(expr) = &arg.kind else {
                return None;
            };
            let selected = match &arg.name {
                Some(name) => name.parts_slice() == ["callback"],
                None => i == position,
            };
            if selected {
                let (form, value) = self.callback_value(expr)?;
                let (line, column) = self.map.offset_to_line_col(expr.span.start).to_one_based();
                return Some(Callback {
                    caller: self.scope.method,
                    builtin,
                    namespace_candidate: namespace_candidate.map(|local| local.name.clone()),
                    form,
                    line,
                    column,
                    value,
                });
            }
        }
        None
    }

    // A stored [$this, $method] can escape to code outside the known
    // callback contracts. It warrants caution, not a resolved reference.
    pub(super) fn computed_local_callback(&self, expr: &Expr<'_, '_>) -> bool {
        let Some((_, CallbackValue::Method { receiver, name, .. })) = self.callback_value(expr)
        else {
            return false;
        };
        name.is_none() && matches!(receiver, Receiver::This { .. } | Receiver::Current { .. })
    }

    fn callback_value(&self, expr: &Expr<'_, '_>) -> Option<(Form, CallbackValue)> {
        match &unwrapped(expr).kind {
            ExprKind::String(text) => {
                let text = text.to_str()?;
                let value = match text.split_once("::") {
                    Some((class, method)) => method_callback(class_string(class)?, method)?,
                    None => CallbackValue::Function(FunctionName {
                        name: qualified_literal(text)?,
                        resolution: Resolution::Incomplete,
                    }),
                };
                Some((Form::String, value))
            }
            ExprKind::Array(items) => {
                let [first, second] = &items[..] else {
                    return None;
                };
                if first.key.is_some() || second.key.is_some() {
                    return None;
                }
                let (ArrayElementKind::Value(owner), ArrayElementKind::Value(method)) =
                    (&first.kind, &second.kind)
                else {
                    return None;
                };
                let receiver = self.callback_receiver(unwrapped(owner))?;
                let value = match &unwrapped(method).kind {
                    ExprKind::String(method) => method_callback(receiver, method.to_str()?)?,
                    ExprKind::Array(_) => return None,
                    kind if skip_callback(kind) => return None,
                    _ => CallbackValue::Method {
                        receiver,
                        name: None,
                        lookup: Lookup::Incomplete,
                    },
                };
                Some((Form::Array, value))
            }
            kind if skip_callback(kind) => None,
            _ => Some((Form::Expression, CallbackValue::Dynamic)),
        }
    }

    fn callback_receiver(&self, owner: &Expr<'_, '_>) -> Option<Receiver> {
        match &owner.kind {
            ExprKind::String(class) => class_string(class.to_str()?),
            ExprKind::ClassConstAccess(access) => match &access.member.kind {
                ExprKind::Identifier(id) if id.as_str().eq_ignore_ascii_case("class") => {
                    Some(self.receiver(access.class))
                }
                _ => Some(Receiver::Dynamic),
            },
            _ => Some(self.instance_receiver(owner)),
        }
    }
}

// Skip non-callable scalars and inline closures. The visitor records
// first-class callable creation separately, including inside parentheses.
fn skip_callback(kind: &ExprKind<'_, '_>) -> bool {
    matches!(
        kind,
        ExprKind::Closure(_)
            | ExprKind::ArrowFunction(_)
            | ExprKind::CallableCreate(_)
            | ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
    )
}

// These builtins all name the parameter $callback.
fn callback_position(builtin: &str) -> Option<usize> {
    match builtin {
        "array_map" | "call_user_func" | "call_user_func_array" | "register_shutdown_function" => {
            Some(0)
        }
        "array_filter"
        | "array_reduce"
        | "array_walk"
        | "array_walk_recursive"
        | "preg_replace_callback"
        | "uasort"
        | "uksort"
        | "usort" => Some(1),
        _ => None,
    }
}

fn method_callback(receiver: Receiver, method: &str) -> Option<CallbackValue> {
    identifier(method).then(|| CallbackValue::Method {
        receiver,
        name: Some(method.to_owned()),
        lookup: Lookup::Incomplete,
    })
}

// Runtime strings do not expand imports or inherit the current namespace.
fn class_string(class: &str) -> Option<Receiver> {
    let name = qualified_literal(class)?;
    match name.to_ascii_lowercase().as_str() {
        "self" | "parent" | "static" => Some(Receiver::Dynamic),
        _ => Some(Receiver::Named { name }),
    }
}

fn qualified_literal(text: &str) -> Option<String> {
    let name = text.strip_prefix('\\').unwrap_or(text);
    name.split('\\').all(identifier).then(|| name.to_owned())
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().enumerate().all(|(i, b)| {
            b == b'_' || b.is_ascii_alphabetic() || !b.is_ascii() || (i > 0 && b.is_ascii_digit())
        })
}
