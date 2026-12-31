//! Trace a stored receiver through consecutive local copies to a method call.
use super::{Expr, ExprKind, Stmt, StmtKind, unwrapped};
use php_ast::{AssignOp, MethodCallExpr};

pub(super) struct AdjacentCall<'a, 'arena, 'src> {
    pub source: &'a Expr<'arena, 'src>,
    pub expr: &'a Expr<'arena, 'src>,
    pub call: &'a MethodCallExpr<'arena, 'src>,
    pub direct: bool,
}

fn assignment<'a, 'arena, 'src>(
    stmt: &'a Stmt<'arena, 'src>,
) -> Option<(&'a str, &'a Expr<'arena, 'src>)> {
    let StmtKind::Expression(first) = &stmt.kind else {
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
    Some((target.as_str(), unwrapped(assign.value)))
}

pub(super) fn adjacent_call<'a, 'arena, 'src>(
    statements: &'a [Stmt<'arena, 'src>],
) -> Option<AdjacentCall<'a, 'arena, 'src>> {
    let (first, mut rest) = statements.split_first()?;
    let (mut target, source) = assignment(first)?;
    if !matches!(
        source.kind,
        ExprKind::New(_)
            | ExprKind::StaticMethodCall(_)
            | ExprKind::Closure(_)
            | ExprKind::ArrowFunction(_)
    ) {
        return None;
    }
    // A copy cannot start a second scan, so each run is traversed once.
    // Stop at any other statement, including a write by reference.
    while let Some((copy, value)) = rest.first().and_then(assignment)
        && let ExprKind::Variable(var) = &value.kind
        && var.as_str() == target
    {
        target = copy;
        rest = &rest[1..];
    }
    let stmt = rest.first()?;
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
            && var.as_str() == target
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
