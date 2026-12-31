//! Pair a local assignment with a call on that variable in the next statement.
use super::{Expr, ExprKind, Stmt, StmtKind, unwrapped};
use php_ast::{AssignOp, MethodCallExpr};

pub(super) struct AdjacentCall<'a, 'arena, 'src> {
    pub source: &'a Expr<'arena, 'src>,
    pub expr: &'a Expr<'arena, 'src>,
    pub call: &'a MethodCallExpr<'arena, 'src>,
    pub direct: bool,
}

pub(super) fn adjacent_call<'a, 'arena, 'src>(
    previous: &'a Stmt<'arena, 'src>,
    stmt: &'a Stmt<'arena, 'src>,
) -> Option<AdjacentCall<'a, 'arena, 'src>> {
    let StmtKind::Expression(first) = &previous.kind else {
        return None;
    };
    let ExprKind::Assign(assign) = &first.kind else {
        return None;
    };
    let ExprKind::Variable(target) = &assign.target.kind else {
        return None;
    };
    if assign.op != AssignOp::Assign || assign.by_ref {
        return None;
    }
    let source = unwrapped(assign.value);
    if !matches!(
        source.kind,
        ExprKind::New(_)
            | ExprKind::StaticMethodCall(_)
            | ExprKind::Closure(_)
            | ExprKind::ArrowFunction(_)
    ) {
        return None;
    }
    let next = match &stmt.kind {
        StmtKind::Expression(expr) | StmtKind::Return(Some(expr)) => unwrapped(expr),
        StmtKind::Foreach(iter) => unwrapped(&iter.expr),
        _ => return None,
    };
    let next = match &next.kind {
        ExprKind::ErrorSuppress(inner) => unwrapped(inner),
        _ => next,
    };
    // Follow only the receiver of a chain like $r->getMethod(...)->invoke(...).
    // A variable in an argument or nested closure may have another value.
    let mut expr = match &next.kind {
        ExprKind::Assign(write) if matches!(write.target.kind, ExprKind::Variable(_)) => {
            unwrapped(write.value)
        }
        _ => next,
    };
    while let ExprKind::MethodCall(call) | ExprKind::NullsafeMethodCall(call) = &expr.kind {
        let object = unwrapped(call.object);
        if let ExprKind::Variable(var) = &object.kind
            && var.as_str() == target.as_str()
        {
            return Some(AdjacentCall {
                source,
                expr,
                call,
                direct: expr.span == next.span && !matches!(stmt.kind, StmtKind::Foreach(_)),
            });
        }
        expr = object;
    }
    None
}
