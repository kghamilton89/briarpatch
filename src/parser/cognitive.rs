//! PHP-specific recognition for cognitive complexity. The main visitor owns
//! traversal so the other rules see each expression exactly once.
use super::SourceMap;
use crate::engine::{Decision, Guidance};
use php_ast::{
    BinaryOp, Block, BuiltinType, Expr, ExprKind, Span, Stmt, StmtKind, TypeHint, TypeHintKind,
    resolve::{NameContext, NameResolver, ResolvedName, SpecialClass},
};

enum Kind {
    LoopGuard,
    EarlyReturn,
    RedundantElse(&'static str),
}

pub(super) struct Candidate {
    keyword: Span,
    body: Span,
    kind: Kind,
}

pub(super) fn redundant_else(stmt: &Stmt<'_, '_>) -> Option<Candidate> {
    let StmtKind::If(branch) = &stmt.kind else {
        return None;
    };
    if branch.uses_alternative || !branch.elseif_branches.is_empty() {
        return None;
    }
    let otherwise = branch.else_branch?;
    let StmtKind::Block(body) = &otherwise.kind else {
        return None;
    };
    if body.stmts.is_empty() {
        return None;
    }
    let last = match &branch.then_branch.kind {
        StmtKind::Block(block) => block.stmts.last()?,
        _ => branch.then_branch,
    };
    let exit = match last.kind {
        StmtKind::Return(_) => "return",
        StmtKind::Throw(_) => "throw",
        _ => return None,
    };
    Some(Candidate {
        keyword: branch.else_kw_span?,
        body: otherwise.span,
        kind: Kind::RedundantElse(exit),
    })
}

pub(super) fn early_return(
    block: &Block<'_, '_>,
    return_type: Option<&TypeHint<'_, '_>>,
    by_ref: bool,
) -> Option<Candidate> {
    // Even nullable and mixed return types forbid a bare return in PHP.
    if by_ref
        || !matches!(
            return_type.map(|t| &t.kind),
            None | Some(TypeHintKind::Keyword(BuiltinType::Void, _))
        )
    {
        return None;
    }
    tail_guard(block, Kind::EarlyReturn)
}

pub(super) fn loop_guard(body: &Stmt<'_, '_>) -> Option<Candidate> {
    let StmtKind::Block(block) = &body.kind else {
        return None;
    };
    tail_guard(block, Kind::LoopGuard)
}

// Only the final statement can skip to the end of this loop or callable.
// Count decisions in its body, never its condition.
fn tail_guard(block: &Block<'_, '_>, kind: Kind) -> Option<Candidate> {
    let tail = block.stmts.last()?;
    let StmtKind::If(branch) = &tail.kind else {
        return None;
    };
    if branch.else_branch.is_some() || !branch.elseif_branches.is_empty() {
        return None;
    }
    Some(Candidate {
        keyword: tail.span,
        body: branch.then_branch.span,
        kind,
    })
}

pub(super) fn best_guidance(
    map: &SourceMap,
    candidates: Vec<Candidate>,
    decisions: &[Decision],
) -> Option<Guidance> {
    if candidates.is_empty() {
        return None;
    }
    // Decisions are sorted and belong only to this callable. A guard
    // removes one level from each nested structure in the lifted body.
    let nested: Vec<_> = decisions
        .iter()
        .filter(|d| d.nesting > 0)
        .map(|d| d.location)
        .collect();
    let (_, candidate, nested_decisions) = candidates
        .into_iter()
        .filter_map(|candidate| {
            let start = map.offset_to_line_col(candidate.body.start).to_one_based();
            let end = map.offset_to_line_col(candidate.body.end).to_one_based();
            let count =
                nested.partition_point(|&p| p < end) - nested.partition_point(|&p| p < start);
            // Removing an else also removes the keyword's own point.
            let points = count + usize::from(matches!(candidate.kind, Kind::RedundantElse(_)));
            (points > 0).then_some((points, candidate, count))
        })
        .max_by_key(|(points, candidate, _)| {
            (*points, std::cmp::Reverse(candidate.keyword.start))
        })?;
    let (line, column) = map
        .offset_to_line_col(candidate.keyword.start)
        .to_one_based();
    Some(match candidate.kind {
        Kind::RedundantElse(exit) => Guidance::RedundantElse {
            line,
            column,
            exit,
            nested_decisions,
        },
        Kind::EarlyReturn => Guidance::EarlyReturn {
            line,
            column,
            nested_decisions,
        },
        Kind::LoopGuard => Guidance::LoopGuard {
            line,
            column,
            nested_decisions,
        },
    })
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
