//! PHP-specific recognition for cognitive complexity. The main visitor owns
//! traversal so the other rules see each expression exactly once.
use php_ast::{
    BinaryOp, Expr, ExprKind, StmtKind,
    resolve::{NameContext, NameResolver, ResolvedName, SpecialClass},
};

pub(super) fn logical(op: BinaryOp) -> Option<&'static str> {
    match op {
        BinaryOp::BooleanAnd => Some("&&"),
        BinaryOp::BooleanOr => Some("||"),
        BinaryOp::LogicalAnd => Some("and"),
        BinaryOp::LogicalOr => Some("or"),
        BinaryOp::LogicalXor => Some("xor"),
        _ => None,
    }
}

pub(super) fn jump(stmt: &StmtKind<'_, '_>) -> Option<&'static str> {
    match stmt {
        StmtKind::Goto(_) => Some("goto"),
        StmtKind::Break(Some(level)) | StmtKind::Continue(Some(level)) => {
            let mut level = *level;
            while let ExprKind::Parenthesized(inner) = &level.kind {
                level = inner;
            }
            if matches!(level.kind, ExprKind::Int(n) if n > 1) {
                return Some(if matches!(stmt, StmtKind::Break(_)) {
                    "multi-level break"
                } else {
                    "multi-level continue"
                });
            }
            None
        }
        _ => None,
    }
}

pub(super) enum Target {
    Function(String),
    Method(String),
}

pub(super) fn qualified(name: &str, names: &NameResolver) -> String {
    match names.namespace() {
        Some(ns) => format!("{ns}\\{name}"),
        None => name.to_owned(),
    }
}

impl Target {
    pub(super) fn matches(
        &self,
        expr: &ExprKind<'_, '_>,
        names: &NameResolver,
        class: Option<&str>,
    ) -> bool {
        match (self, expr) {
            (Self::Function(expected), ExprKind::FunctionCall(call)) => {
                let ExprKind::Name(name) = &call.name.kind else {
                    return false;
                };
                match names.resolve_name(name, NameContext::Function) {
                    ResolvedName::Fqn(actual)
                    | ResolvedName::Fallback {
                        namespaced: actual, ..
                    } => expected.eq_ignore_ascii_case(&actual),
                    _ => false,
                }
            }
            (
                Self::Method(expected),
                ExprKind::MethodCall(call) | ExprKind::NullsafeMethodCall(call),
            ) => {
                matches!(&call.object.kind, ExprKind::Variable(var) if var.as_str() == "this")
                    && same_method(expected, call.method)
            }
            (Self::Method(expected), ExprKind::StaticMethodCall(call)) => {
                let ExprKind::Name(receiver) = &call.class.kind else {
                    return false;
                };
                if !same_method(expected, call.method) {
                    return false;
                }
                match names.resolve_name(receiver, NameContext::Class) {
                    ResolvedName::Special(SpecialClass::Self_ | SpecialClass::Static) => true,
                    ResolvedName::Fqn(actual) => {
                        class.is_some_and(|name| name.eq_ignore_ascii_case(&actual))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

fn same_method(name: &str, method: &Expr<'_, '_>) -> bool {
    matches!(&method.kind, ExprKind::Identifier(id) if name.eq_ignore_ascii_case(id.as_str()))
}
