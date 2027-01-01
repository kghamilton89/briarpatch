//! Inspect only arguments with a known callback contract. The same array or
//! string elsewhere can be ordinary data.
use super::{
    BinaryOp, Collector, Expr, ExprKind, FunctionName, Lookup, Operator, Receiver, Reference,
    Resolution, literal_name, unwrapped,
};
use crate::symbols::callables::{Callback, CallbackValue, Form};
use php_ast::{Arg, ArgKind, ArrayElement, ArrayElementKind, FunctionCallExpr, MagicConstKind};

pub(super) fn namespace_suffix<'a>(expr: &'a Expr<'_, '_>) -> Option<&'a [u8]> {
    let ExprKind::Binary(op) = &unwrapped(expr).kind else {
        return None;
    };
    if op.op == BinaryOp::Concat
        && matches!(
            unwrapped(op.left).kind,
            ExprKind::MagicConst(MagicConstKind::Namespace)
        )
        && let ExprKind::String(text) = &unwrapped(op.right).kind
    {
        return Some(text.as_bytes());
    }
    None
}

impl Collector<'_> {
    pub(super) fn callback_argument(
        &mut self,
        call: &FunctionCallExpr<'_, '_>,
        callee: &Reference,
    ) {
        let Reference::Function { names, .. } = callee else {
            return;
        };
        let (builtin, namespace_candidate) = match names.as_slice() {
            [exact] => (exact, None),
            [local, global] => (global, Some(local)),
            _ => return,
        };
        let builtin = builtin.name.to_ascii_lowercase();
        if let Some(position) = callback_position(&builtin) {
            self.callback_parameter(&call.args, &builtin, namespace_candidate, position);
        }
    }

    pub(super) fn scoped_call(
        &mut self,
        class: &Expr<'_, '_>,
        method: &Expr<'_, '_>,
        operator: Operator,
        args: &[Arg<'_, '_>],
    ) {
        let call = self.method_use(self.receiver(class), method, operator, args);
        if matches!(&call.receiver, Receiver::Named { name } if name.eq_ignore_ascii_case("Closure"))
            && call
                .name
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("fromCallable"))
        {
            self.callback_parameter(args, "Closure::fromCallable", None, 0);
        }
        self.class_method_lookup(&call, method, args, None);
        self.parsed.calls.push(call);
    }

    fn callback_parameter(
        &mut self,
        args: &[Arg<'_, '_>],
        builtin: &str,
        namespace_candidate: Option<&FunctionName>,
        position: usize,
    ) {
        let Some(arg) = callback_slot(args, position) else {
            return;
        };
        let (expr, unpack) = match &arg.kind {
            ArgKind::Value(expr) => (expr, false),
            ArgKind::Spread(expr) => (expr, true),
            _ => return,
        };
        let mut pending = vec![expr];
        while let Some(expr) = pending.pop() {
            // A spread can supply the entire argument list. For a
            // short ternary the condition itself is the truthy value.
            let (form, value) = if unpack {
                (Form::Unpack, CallbackValue::Dynamic)
            } else if let ExprKind::Ternary(choice) = &unwrapped(expr).kind {
                pending.push(choice.else_expr);
                pending.push(choice.then_expr.unwrap_or(choice.condition));
                continue;
            } else if let Some(value) = self.local_callbacks.remove(&expr.span.start) {
                (Form::Expression, value)
            } else if let Some(callback) = self.callback_value(expr) {
                callback
            } else {
                continue;
            };
            let (line, column) = self.map.offset_to_line_col(expr.span.start).to_one_based();
            if matches!(form, Form::Expression) && matches!(value, CallbackValue::Dynamic) {
                if namespace_candidate.is_none()
                    && matches!(builtin, "call_user_func" | "call_user_func_array")
                {
                    self.tables.allow_read(expr);
                }
                self.tables
                    .read(self.scope, expr, self.parsed.callbacks.len());
            }
            if builtin == "Closure::fromCallable"
                && matches!(
                    value,
                    CallbackValue::Method {
                        receiver: Receiver::Dynamic,
                        name: Some(_),
                        ..
                    }
                )
            {
                self.instance_callback(expr, self.parsed.callbacks.len());
            }
            self.parsed.callbacks.push(Callback {
                direct_array: matches!(form, Form::Array)
                    && self.scope.method.is_some()
                    && !self.scope.in_closure,
                missing_method: false,
                table_entry: None,
                bounded_table: false,
                caller: self.scope.method,
                owner: self.scope.owner.map(|i| {
                    let ty = &self.parsed.types[i];
                    (ty.line, ty.column)
                }),
                builtin: builtin.to_owned(),
                namespace_candidate: namespace_candidate.map(|local| local.name.clone()),
                form,
                line,
                column,
                value,
            });
        }
    }

    // A stored [$this, $method] can escape to code outside the known
    // callback contracts. It warrants caution, not a resolved reference.
    pub(super) fn computed_local_callback(&self, items: &[ArrayElement<'_, '_>]) -> bool {
        let local = |receiver: Receiver| match receiver {
            Receiver::This { .. } | Receiver::Current { .. } | Receiver::LateStatic => true,
            // The named receiver could be a consumer of this trait.
            Receiver::Named { .. } if self.in_trait() => true,
            Receiver::Named { name } => self
                .scope
                .owner
                .and_then(|i| self.parsed.types[i].name.as_deref())
                .is_some_and(|owner| owner.eq_ignore_ascii_case(&name)),
            _ => false,
        };
        match self.array_callback(items) {
            Some(CallbackValue::Method {
                receiver,
                name: None,
                ..
            }) => local(receiver),
            Some(CallbackValue::Dynamic) => items.iter().any(|item| {
                !matches!(item.kind, ArrayElementKind::Spread(_))
                    && self
                        .callback_receiver(unwrapped(item.value()))
                        .is_some_and(local)
            }),
            _ => false,
        }
    }

    fn array_callback(&self, items: &[ArrayElement<'_, '_>]) -> Option<CallbackValue> {
        // A spread or a later key overwriting an earlier value can leave
        // exactly two slots at runtime. Do not discard that possible use.
        if items
            .iter()
            .any(|e| matches!(e.kind, ArrayElementKind::Spread(_)))
            || (items.len() > 2 && items.iter().any(|e| e.key.is_some()))
        {
            return Some(CallbackValue::Dynamic);
        }
        let [first, second] = items else {
            return None;
        };
        let (owner, method) = match (slot(first, Slot::Owner), slot(second, Slot::Method)) {
            (Slot::Owner, Slot::Method) => (first, second),
            (Slot::Method, Slot::Owner) => (second, first),
            (Slot::Other, _) | (_, Slot::Other) => return None,
            (Slot::Unknown, _) | (_, Slot::Unknown) => {
                return Some(CallbackValue::Dynamic);
            }
            _ => return None,
        };
        let (owner, method) = (owner.value(), method.value());
        let receiver = self.callback_receiver(unwrapped(owner))?;
        let value = match &unwrapped(method).kind {
            ExprKind::String(method) => {
                method_callback(receiver, &literal_name(method.as_bytes()))?
            }
            ExprKind::Array(_) => return None,
            kind if skip_callback(kind) => return None,
            _ => CallbackValue::Method {
                receiver,
                name: None,
                lookup: Lookup::Incomplete,
            },
        };
        Some(value)
    }

    // A computed receiver or method name may have changed before use.
    pub(super) fn stable_callback(&self, expr: &Expr<'_, '_>) -> Option<CallbackValue> {
        let (_, target) = self.callback_value(expr)?;
        match target {
            CallbackValue::Function(_)
            | CallbackValue::Method {
                receiver: Receiver::This { .. } | Receiver::Current { .. } | Receiver::Named { .. },
                name: Some(_),
                ..
            } => Some(target),
            _ => None,
        }
    }

    // PHP supplies the namespace without a trailing separator. The suffix
    // determines the rest of the runtime name, independent of imports.
    pub(super) fn namespace_function(&self, expr: &Expr<'_, '_>) -> Option<String> {
        let suffix = literal_name(namespace_suffix(expr)?);
        let namespace = self.names.namespace().unwrap_or_default();
        let name = format!("{namespace}{suffix}");
        qualified_literal(&name).map(str::to_owned)
    }

    fn callback_value(&self, expr: &Expr<'_, '_>) -> Option<(Form, CallbackValue)> {
        match &unwrapped(expr).kind {
            ExprKind::String(text) => {
                let text = literal_name(text.as_bytes());
                let value = match text.split_once("::") {
                    Some((class, method)) => method_callback(class_string(class)?, method)?,
                    None => CallbackValue::Function(FunctionName {
                        name: qualified_literal(&text)?.to_owned(),
                        resolution: Resolution::Incomplete,
                    }),
                };
                Some((Form::String, value))
            }
            ExprKind::Binary(_) if let Some(name) = self.namespace_function(expr) => Some((
                Form::Expression,
                CallbackValue::Function(FunctionName {
                    name,
                    resolution: Resolution::Incomplete,
                }),
            )),
            ExprKind::Array(items) => Some((Form::Array, self.array_callback(items)?)),
            kind if skip_callback(kind) => None,
            _ => Some((Form::Expression, CallbackValue::Dynamic)),
        }
    }

    pub(super) fn callback_receiver(&self, owner: &Expr<'_, '_>) -> Option<Receiver> {
        match &owner.kind {
            ExprKind::String(class) => class_string(&literal_name(class.as_bytes())),
            ExprKind::MagicConst(MagicConstKind::Class) => {
                let Some(owner) = self.scope.owner else {
                    return Some(Receiver::Dynamic);
                };
                // In a trait, __CLASS__ names the consuming class.
                let scope = if self.in_trait() {
                    None
                } else {
                    self.parsed.types[owner].name.clone()
                };
                Some(Receiver::Current { scope })
            }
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

// An explicit named callback can follow an unpack. Otherwise the first
// spread before or at the callback slot may supply it, even by name.
pub(super) fn callback_slot<'a, 'arena, 'src>(
    args: &'a [Arg<'arena, 'src>],
    position: usize,
) -> Option<&'a Arg<'arena, 'src>> {
    let mut spread = None;
    for (i, arg) in args.iter().enumerate() {
        if let Some(name) = &arg.name {
            if name.parts_slice() == ["callback"] {
                return Some(arg);
            }
        } else if matches!(arg.kind, ArgKind::Spread(_)) {
            spread.get_or_insert(arg);
        } else if i == position && spread.is_none() {
            return Some(arg);
        }
    }
    spread
}

// Only literal keys can establish both slots without evaluating PHP.
enum Slot {
    Owner,
    Method,
    Other,
    Unknown,
}

fn slot(item: &ArrayElement<'_, '_>, implicit: Slot) -> Slot {
    let Some(key) = &item.key else {
        return implicit;
    };
    match &unwrapped(key).kind {
        ExprKind::Int(0) => Slot::Owner,
        ExprKind::Int(1) => Slot::Method,
        ExprKind::String(s) => match s.to_str() {
            Some("0") => Slot::Owner,
            Some("1") => Slot::Method,
            _ => Slot::Other,
        },
        ExprKind::Int(_) => Slot::Other,
        _ => Slot::Unknown,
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
pub(super) fn callback_position(builtin: &str) -> Option<usize> {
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
    let name = qualified_literal(class)?.to_owned();
    match name.to_ascii_lowercase().as_str() {
        "self" | "parent" | "static" => Some(Receiver::Dynamic),
        _ => Some(Receiver::Named { name }),
    }
}

pub(super) fn qualified_literal(text: &str) -> Option<&str> {
    let name = text.strip_prefix('\\').unwrap_or(text);
    name.split('\\').all(identifier).then_some(name)
}

pub(super) fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().enumerate().all(|(i, b)| {
            b == b'_' || b.is_ascii_alphabetic() || !b.is_ascii() || (i > 0 && b.is_ascii_digit())
        })
}
