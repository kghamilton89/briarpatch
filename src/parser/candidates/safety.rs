//! A helper evaluates every argument before its body. Only pass already
//! initialized scalar variables. Keep all computations in their original
//! branches and require exact function resolution in the caller's namespace.
use super::super::types::unwrapped;
use super::{Candidate, Projection, SourceMap, dependencies};
use php_ast::{
    Arg, ArgKind, Block, BuiltinType, Expr, ExprKind, FunctionCallExpr, Param, TypeHintKind,
    resolve::{NameContext, NameResolver, ResolvedName},
    visitor::{self, Visitor},
};
use std::ops::ControlFlow;

pub(super) fn screen(
    found: &mut Vec<Projection>,
    body: &Block<'_, '_>,
    map: &SourceMap,
    params: &[Param<'_, '_>],
    names: &NameResolver,
) {
    // A type declaration only describes a parameter on entry. Check writes
    // throughout the callable since later assignments can reach a loop again.
    let stmts = &body.stmts;
    let Some(whole) = stmts
        .first()
        .zip(stmts.last())
        .and_then(|(first, last)| dependencies::analyze(body, first.span.start..last.span.end))
    else {
        found.clear();
        return;
    };
    found.retain(|p| {
        let c = &p.candidate;
        if !c.inputs.is_disjoint(&whole.writes)
            || c.inputs.iter().any(|name| {
                !params
                    .iter()
                    .any(|p| p.name.as_str() == Some(name) && scalar(p))
            })
            || c.temporary
                .as_ref()
                .is_some_and(|t| params.iter().any(|p| p.name.as_str() == Some(t)))
        {
            return false;
        }
        Check { c, map, names }.visit_block(body).is_continue()
    });
}

fn scalar(param: &Param<'_, '_>) -> bool {
    !param.variadic
        && !param.by_ref
        && matches!(
            param.type_hint.as_ref().map(|t| &t.kind),
            Some(TypeHintKind::Keyword(
                BuiltinType::Int | BuiltinType::Float | BuiltinType::Bool | BuiltinType::String,
                _
            ))
        )
}

struct Check<'a> {
    c: &'a Candidate,
    map: &'a SourceMap,
    names: &'a NameResolver,
}

impl Check<'_> {
    fn inside(&self, offset: u32) -> bool {
        self.c
            .range
            .contains(&self.map.offset_to_line_col(offset).to_one_based())
    }

    fn call(&self, call: &FunctionCallExpr<'_, '_>, inside: bool) -> bool {
        let ExprKind::Name(name) = &call.name.kind else {
            return false;
        };
        let ResolvedName::Fqn(full) = self.names.resolve_name(name, NameContext::Function) else {
            // An unqualified call can fall back from a namespace to a builtin.
            return !inside;
        };
        let target = full.to_ascii_lowercase();
        if !inside {
            // An imported alias can hide a symbol-table operation from the
            // earlier syntactic check, including a use after the selection.
            return !matches!(target.as_str(), "compact" | "extract" | "get_defined_vars");
        }
        if call
            .args
            .iter()
            .any(|a| a.name.is_some() || !matches!(a.kind, ArgKind::Value(_)))
        {
            return false;
        }
        matches!(
            (target.as_str(), call.args.len()),
            ("ord" | "strlen", 1)
                | ("trim" | "ltrim" | "rtrim", 1..=2)
                | ("str_starts_with", 2)
                | ("substr", 2..=3)
        )
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Check<'_> {
    type Break = ();

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> ControlFlow<()> {
        let inside = self.inside(expr.span.start);
        match &expr.kind {
            ExprKind::FunctionCall(call) if !self.call(call, inside) => {
                return ControlFlow::Break(());
            }
            // Offset reads can invoke ArrayAccess and casts can invoke user code.
            ExprKind::ArrayAccess(_) | ExprKind::Cast(..) if inside => {
                return ControlFlow::Break(());
            }
            ExprKind::Variable(v) if !inside && self.c.temporary.as_deref() == Some(v.as_str()) => {
                return ControlFlow::Break(());
            }
            _ => {}
        }
        visitor::walk_expr(self, expr)
    }

    fn visit_arg(&mut self, arg: &Arg<'arena, 'src>) -> ControlFlow<()> {
        // A call elsewhere may receive the variable by reference even
        // without an ampersand at the call site.
        if !self.inside(arg.span.start)
            && let ArgKind::Value(value) = &arg.kind
            && let ExprKind::Variable(name) = &unwrapped(value).kind
            && self.c.inputs.contains(name.as_str())
        {
            return ControlFlow::Break(());
        }
        visitor::walk_arg(self, arg)
    }
}
