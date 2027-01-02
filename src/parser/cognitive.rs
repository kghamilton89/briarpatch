//! PHP-specific recognition for cognitive complexity. The main visitor owns
//! traversal so the other rules see each expression exactly once.
use super::SourceMap;
use crate::engine::{Decision, LoopGuard};
use php_ast::{
    BinaryOp, Expr, ExprKind, Span, Stmt, StmtKind,
    resolve::{NameContext, NameResolver, ResolvedName, SpecialClass},
};

// Only a direct final if can skip to the next iteration without bypassing
// later statements. Count decisions in its body, never its condition.
pub(super) fn loop_guard(body: &Stmt<'_, '_>) -> Option<(Span, Span)> {
    let StmtKind::Block(block) = &body.kind else {
        return None;
    };
    let tail = block.stmts.last()?;
    let StmtKind::If(branch) = &tail.kind else {
        return None;
    };
    if branch.else_branch.is_some() || !branch.elseif_branches.is_empty() {
        return None;
    }
    Some((tail.span, branch.then_branch.span))
}

pub(super) fn best_loop_guard(
    map: &SourceMap,
    candidates: Vec<(Span, Span)>,
    decisions: &[Decision],
) -> Option<LoopGuard> {
    if candidates.is_empty() {
        return None;
    }
    // Decisions are sorted and belong only to this callable. A guard
    // removes one level from each nested structure in the then body.
    let nested: Vec<_> = decisions
        .iter()
        .filter(|d| d.nesting > 0)
        .map(|d| d.location)
        .collect();
    candidates
        .into_iter()
        .filter_map(|(tail, body)| {
            let start = map.offset_to_line_col(body.start).to_one_based();
            let end = map.offset_to_line_col(body.end).to_one_based();
            let nested_decisions =
                nested.partition_point(|&p| p < end) - nested.partition_point(|&p| p < start);
            let (line, column) = map.offset_to_line_col(tail.start).to_one_based();
            (nested_decisions > 0).then_some(LoopGuard {
                line,
                column,
                nested_decisions,
            })
        })
        .max_by_key(|g| (g.nested_decisions, std::cmp::Reverse((g.line, g.column))))
}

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
