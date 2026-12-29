//! Inspect only arguments with a known callback contract. The same array or
//! string elsewhere can be ordinary data.
use super::{
    Collector, Expr, ExprKind, FunctionName, Lookup, NameContext, Receiver, Resolution,
    ResolvedName,
};
use crate::symbols::callables::{Callback, CallbackValue, Form};
use php_ast::{ArgKind, ArrayElementKind, FunctionCallExpr};

impl Collector<'_> {
    pub(super) fn callback_argument(&self, call: &FunctionCallExpr<'_, '_>) -> Option<Callback> {
        let ExprKind::Name(name) = &call.name.kind else {
            return None;
        };
        let (mut builtin, namespace_candidate) =
            match self.names.resolve_name(name, NameContext::Function) {
                ResolvedName::Fqn(name) => (name, None),
                ResolvedName::Fallback { namespaced, global } => (global, Some(namespaced)),
                _ => return None,
            };
        builtin.make_ascii_lowercase();
        let position = callback_position(&builtin)?;
        for (i, arg) in call.args.iter().enumerate() {
            // Unpacking may fill positional and named arguments.
            let ArgKind::Value(expr) = &arg.kind else {
                return None;
            };
            let selected = match &arg.name {
                Some(name) => name.parts_slice() == ["callback"],
                None => i == position,
            };
            if selected {
                let (form, value) = self.literal_callback(expr)?;
                let (line, column) = self.map.offset_to_line_col(expr.span.start).to_one_based();
                return Some(Callback {
                    builtin,
                    namespace_candidate,
                    form,
                    line,
                    column,
                    value,
                });
            }
        }
        None
    }

    fn literal_callback(&self, expr: &Expr<'_, '_>) -> Option<(Form, CallbackValue)> {
        match &expr.kind {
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
                let ExprKind::String(method) = &method.kind else {
                    return None;
                };
                let receiver = self.callback_receiver(owner)?;
                Some((Form::Array, method_callback(receiver, method.to_str()?)?))
            }
            _ => None,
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
        name: method.to_owned(),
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
