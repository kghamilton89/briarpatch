//! A strict membership check can narrow a computed string to a few possible
//! function names. As with literals, the consumer might only use it as data.
use super::{
    Arg, ArgKind, BinaryOp, Collector, Expr, ExprKind, HashMap, NameContext, NameResolver,
    ResolvedName, Stmt, StmtKind, Visitor, Walk, argument, callbacks, unwrapped,
};
use php_ast::{ArrayElementKind, AssignOp, IfStmt};
use std::ops::ControlFlow;

// Bound the cost of expanding a list repeatedly, including self-merges.
const MAX_VALUES: usize = 256;
const MAX_BYTES: usize = 256;
type Lists<'a> = HashMap<&'a str, Vec<&'a str>>;

impl Collector<'_> {
    pub(super) fn statements(&mut self, statements: &[Stmt<'_, '_>]) -> Walk {
        let mut lists = Lists::new();
        let has_guard = statements.iter().any(|s| matches!(s.kind, StmtKind::If(_)));
        for (index, stmt) in statements.iter().enumerate() {
            let adjacent = statements
                .get(index + 1)
                .and_then(|next| super::adjacent::adjacent_call(stmt, next));
            // Register the temporary receiver before visiting the closure body.
            if self.scope.bound.is_none()
                && let Some(site) = &adjacent
                && let Some(target) = super::bound::closure_target(site.source, site.call)
            {
                self.bind_call(site.source, target, true);
            }
            self.visit_stmt(stmt)?;
            if let Some(site) = &adjacent {
                self.adjacent_lookup(site);
            }
            if !has_guard {
                continue;
            }
            match &stmt.kind {
                StmtKind::Expression(expr) => track_assignment(expr, &mut lists, &self.names),
                StmtKind::If(branch) => self.guarded_names(branch, &lists),
                StmtKind::Namespace(_) => lists.clear(),
                _ => {}
            }
        }
        ControlFlow::Continue(())
    }

    fn guarded_names(&mut self, branch: &IfStmt<'_, '_>, lists: &Lists<'_>) {
        let Some((needle, list)) = guard(&branch.condition, lists, &self.names) else {
            return;
        };
        // A later statement could be using a different input.
        let first = match &branch.then_branch.kind {
            StmtKind::Block(block) => block.stmts.first(),
            _ => Some(branch.then_branch),
        };
        let Some(StmtKind::Expression(expr)) = first.map(|s| &s.kind) else {
            return;
        };
        let ExprKind::FunctionCall(call) = &unwrapped(expr).kind else {
            return;
        };
        for arg in call.args.iter() {
            if let ArgKind::Value(expr) = &arg.kind
                && let ExprKind::Binary(op) = &unwrapped(expr).kind
                && op.op == BinaryOp::Concat
                && let Some(prefix) = literal(op.left)
                && let Some(transform) = transform(op.right, needle, &self.names)
            {
                for value in &list {
                    let mut name = prefix.to_owned();
                    match transform {
                        Transform::Replace(from, to) => name.push_str(&value.replace(from, to)),
                        Transform::Identity => name.push_str(value),
                    }
                    if let Some(name) = callbacks::qualified_literal(&name) {
                        self.project_hints.functions.record(name);
                    }
                }
            }
        }
    }
}

fn track_assignment<'a>(expr: &'a Expr<'_, '_>, lists: &mut Lists<'a>, names: &NameResolver) {
    let ExprKind::Assign(assign) = &unwrapped(expr).kind else {
        return;
    };
    let ExprKind::Variable(var) = &unwrapped(assign.target).kind else {
        // An element write can change a previously observed list.
        if let ExprKind::ArrayAccess(a) = &assign.target.kind
            && let ExprKind::Variable(v) = &a.array.kind
        {
            lists.remove(v.as_str());
        }
        return;
    };
    let name = var.as_str();
    if assign.op == AssignOp::Assign
        && !assign.by_ref
        && let Some(values) = values(assign.value, lists, names)
    {
        lists.insert(name, values);
    } else {
        lists.remove(name);
    }
}

fn guard<'a>(
    condition: &'a Expr<'_, '_>,
    lists: &Lists<'a>,
    names: &NameResolver,
) -> Option<(Input<'a>, Vec<&'a str>)> {
    // Only the last test in a conjunction. An OR or negation doesn't
    // require the input to be in the list.
    let condition = unwrapped(condition);
    let test = match &condition.kind {
        ExprKind::Binary(op) if op.op == BinaryOp::BooleanAnd => op.right,
        _ => condition,
    };
    let args = builtin(test, "in_array", names)?;
    if !matches!(argument(args, 2, "strict")?.kind, ExprKind::Bool(true)) {
        return None;
    }
    let needle = input(argument(args, 0, "needle")?)?;
    let list = values(argument(args, 1, "haystack")?, lists, names)?;
    Some((needle, list))
}

fn builtin<'a, 'arena, 'src>(
    expr: &'a Expr<'arena, 'src>,
    expected: &str,
    names: &NameResolver,
) -> Option<&'a [Arg<'arena, 'src>]> {
    if let ExprKind::FunctionCall(call) = &unwrapped(expr).kind
        && let ExprKind::Name(name) = &call.name.kind
        && let ResolvedName::Fqn(full) = names.resolve_name(name, NameContext::Function)
        && full.eq_ignore_ascii_case(expected)
    {
        return Some(&call.args);
    }
    None
}

fn literal<'a>(expr: &'a Expr<'_, '_>) -> Option<&'a str> {
    let ExprKind::String(text) = &unwrapped(expr).kind else {
        return None;
    };
    text.to_str().filter(|s| s.len() <= MAX_BYTES)
}

fn values<'a>(
    expr: &'a Expr<'_, '_>,
    lists: &Lists<'a>,
    names: &NameResolver,
) -> Option<Vec<&'a str>> {
    match &unwrapped(expr).kind {
        ExprKind::Variable(v) => lists.get(v.as_str()).cloned(),
        ExprKind::Array(items) if items.len() <= MAX_VALUES => items
            .iter()
            .map(|item| match &item.kind {
                ArrayElementKind::Value(value) if item.key.is_none() => literal(value),
                _ => None,
            })
            .collect(),
        _ => {
            let args = builtin(expr, "array_merge", names)?;
            let mut merged = Vec::new();
            for arg in args {
                let ArgKind::Value(value) = &arg.kind else {
                    return None;
                };
                let ExprKind::Variable(v) = &unwrapped(value).kind else {
                    return None;
                };
                let part = lists.get(v.as_str())?;
                if merged.len() + part.len() > MAX_VALUES {
                    return None;
                }
                merged.extend_from_slice(part);
            }
            Some(merged)
        }
    }
}

type Input<'a> = (&'a str, Option<&'a str>);

fn input<'a>(expr: &'a Expr<'_, '_>) -> Option<Input<'a>> {
    let (base, index) = match &unwrapped(expr).kind {
        ExprKind::ArrayAccess(a) => (unwrapped(a.array), Some(literal(a.index?)?)),
        _ => (unwrapped(expr), None),
    };
    let ExprKind::Variable(v) = &base.kind else {
        return None;
    };
    Some((v.as_str(), index))
}

enum Transform<'a> {
    Identity,
    Replace(&'a str, &'a str),
}

fn transform<'a>(
    expr: &'a Expr<'_, '_>,
    needle: Input<'_>,
    names: &NameResolver,
) -> Option<Transform<'a>> {
    if input(expr) == Some(needle) {
        return Some(Transform::Identity);
    }
    let args = builtin(expr, "str_replace", names)?;
    let from = literal(argument(args, 0, "search")?)?;
    let to = literal(argument(args, 1, "replace")?)?;
    (from.len() == 1 && to.len() <= 1 && input(argument(args, 2, "subject")?)? == needle)
        .then_some(Transform::Replace(from, to))
}
