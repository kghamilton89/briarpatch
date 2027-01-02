//! Test-only discovery for a callable already flagged for cognitive complexity.
//! Only expose projections that pass the conservative extraction checks.
//! This remains evidence for review, not a proof of equivalent behavior.
use super::{
    SourceMap,
    dependencies::{self, Unknown},
};
use crate::engine::{Decision, Location};
use php_ast::{
    ArgKind, AssignOp, Block, Expr, ExprKind, Param, Stmt, StmtKind, UnaryPrefixOp,
    resolve::NameResolver,
    visitor::{self, Visitor},
};
use std::{
    collections::BTreeSet,
    ops::{ControlFlow, Range},
};

#[derive(Debug)]
pub(super) struct Candidate {
    pub range: Range<Location>,
    pub inputs: BTreeSet<String>,
    pub output: String,
    pub calls: BTreeSet<String>,
    temporary: Option<String>,
}

// Each dependency check walks the enclosing body. Bound the work even for
// generated functions with thousands of similar assignments.
const MAX_CHECKS: usize = 32;

#[derive(Debug)]
pub(super) struct SearchLimit;

/// One hypothetical extraction, independent of other candidates in the caller.
/// Assume a fresh helper name, unchanged expressions and plain variable arguments.
#[derive(Debug)]
pub(super) struct Projection {
    pub candidate: Candidate,
    pub before: u64,
    pub caller: u64,
    pub helper: u64,
    pub saved: u64,
}

pub(super) fn discover(
    body: &Block<'_, '_>,
    map: &SourceMap,
    params: &[Param<'_, '_>],
    by_ref: bool,
    decisions: &[Decision],
    names: &NameResolver,
) -> Result<Vec<Projection>, SearchLimit> {
    let mut found = projected(body, map, params, by_ref, decisions)?;
    if !found.is_empty() {
        safety::screen(&mut found, body, map, params, names);
    }
    Ok(found)
}

fn projected(
    body: &Block<'_, '_>,
    map: &SourceMap,
    params: &[Param<'_, '_>],
    by_ref: bool,
    decisions: &[Decision],
) -> Result<Vec<Projection>, SearchLimit> {
    let candidates = calculations(body, map, params, by_ref)?;
    let before = decisions.iter().map(Decision::points).sum();
    Ok(candidates
        .into_iter()
        .filter_map(|candidate| project(candidate, decisions, before))
        .collect())
}

fn project(candidate: Candidate, decisions: &[Decision], before: u64) -> Option<Projection> {
    let mut moved = 0;
    let mut branches = 0;
    let mut outer = u32::MAX;
    let mut deepest = 0;
    for d in decisions
        .iter()
        .filter(|d| candidate.range.contains(&d.location))
    {
        match d.kind {
            "match" | "ternary" => {
                branches += 1;
                outer = outer.min(d.nesting);
                deepest = deepest.max(d.nesting);
            }
            // Logical sequences keep their base point in the helper.
            "&&" | "||" | "and" | "or" | "xor" if d.nesting == 0 => {}
            // A direct self-call can lose its recursion point or shift it to
            // another call. Withhold estimates for any unmodelled decision.
            _ => return None,
        }
        moved += d.points();
    }
    // Require evidence of both the surrounding depth and a nested branch.
    // Every match and ternary loses only the layers outside the selection.
    if outer == 0 || deepest <= outer {
        return None;
    }
    let saved = u64::from(outer) * branches;
    Some(Projection {
        candidate,
        before,
        caller: before - moved,
        helper: moved - saved,
        saved,
    })
}

fn calculations(
    body: &Block<'_, '_>,
    map: &SourceMap,
    params: &[Param<'_, '_>],
    by_ref: bool,
) -> Result<Vec<Candidate>, SearchLimit> {
    if by_ref || params.iter().any(|p| p.by_ref) {
        return Ok(Vec::new());
    }
    let mut search = Search {
        body,
        map,
        checks: 0,
        found: Vec::new(),
    };
    // Discard partial results if the search budget was exhausted.
    if search.visit_block(body).is_break() {
        return Err(SearchLimit);
    }
    Ok(search.found)
}

struct Search<'a, 'arena, 'src> {
    body: &'a Block<'arena, 'src>,
    map: &'a SourceMap,
    checks: usize,
    found: Vec<Candidate>,
}

type Walk = ControlFlow<()>;

impl Search<'_, '_, '_> {
    fn check(
        &mut self,
        start: u32,
        end: u32,
        output: &str,
        calls: BTreeSet<String>,
    ) -> Option<Candidate> {
        self.checks += 1;
        if self.checks > MAX_CHECKS {
            return None;
        }
        let d = dependencies::analyze(self.body, start..end)?;
        if !d.flow.is_empty()
            || !d.loop_carried.is_empty()
            || !d.possibly_preserved.is_empty()
            || d.unknown.iter().any(|u| *u != Unknown::Call)
            || d.read_after.len() != 1
            || !d.read_after.contains(output)
            || !d.inputs.is_disjoint(&d.writes)
        {
            return None;
        }
        let at = |offset| self.map.offset_to_line_col(offset).to_one_based();
        Some(Candidate {
            range: at(start)..at(end),
            inputs: d.inputs,
            output: output.to_owned(),
            calls,
            temporary: d.writes.into_iter().find(|name| name != output),
        })
    }

    fn consider(
        &mut self,
        stmt: &Stmt<'_, '_>,
        previous: Option<&Stmt<'_, '_>>,
    ) -> Option<Candidate> {
        let (output, mut calc) = calculation(stmt)?;
        // Independent ternaries in an array do not add nesting to one another.
        if !calc.nested {
            return None;
        }
        let single = self.check(stmt.span.start, stmt.span.end, &output, calc.calls.clone())?;
        // Only absorb a directly preceding producer when it shrinks the
        // parameter list and its temporary is not needed outside this range.
        if let Some(prev) = previous
            && let Some((temp, producer)) = calculation(prev)
            && !producer.nested
            && single.inputs.contains(&temp)
        {
            calc.calls.extend(producer.calls);
            if let Some(pair) = self.check(prev.span.start, stmt.span.end, &output, calc.calls)
                && pair.inputs.len() < single.inputs.len()
            {
                return Some(pair);
            }
        }
        Some(single)
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Search<'_, '_, '_> {
    type Break = ();

    fn visit_block(&mut self, block: &Block<'arena, 'src>) -> Walk {
        let mut previous = None;
        for stmt in block.stmts.iter() {
            if let Some(candidate) = self.consider(stmt, previous) {
                self.found.push(candidate);
            }
            if self.checks > MAX_CHECKS {
                return ControlFlow::Break(());
            }
            self.visit_stmt(stmt)?;
            previous = Some(stmt);
        }
        ControlFlow::Continue(())
    }

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> Walk {
        match stmt.kind {
            StmtKind::Class(_)
            | StmtKind::Interface(_)
            | StmtKind::Enum(_)
            | StmtKind::Trait(_)
            | StmtKind::Function(_) => ControlFlow::Continue(()),
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    // Blocks in expressions belong to other callables or classes.
    fn visit_expr(&mut self, _: &Expr<'arena, 'src>) -> Walk {
        ControlFlow::Continue(())
    }
}

#[derive(Default)]
struct Calculation {
    in_branch: bool,
    nested: bool,
    calls: BTreeSet<String>,
}

fn calculation(stmt: &Stmt<'_, '_>) -> Option<(String, Calculation)> {
    let StmtKind::Expression(expr) = &stmt.kind else {
        return None;
    };
    let ExprKind::Assign(a) = &expr.kind else {
        return None;
    };
    let ExprKind::Variable(var) = &a.target.kind else {
        return None;
    };
    if a.by_ref || a.op != AssignOp::Assign {
        return None;
    }
    let mut calc = Calculation::default();
    calc.visit_expr(a.value).continue_value()?;
    Some((var.as_str().to_owned(), calc))
}

// Accept a small expression vocabulary. In particular, a write hidden in a
// match arm, a dynamic call or a property read can change caller-visible state.
impl<'arena, 'src> Visitor<'arena, 'src> for Calculation {
    type Break = ();
    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> Walk {
        match &expr.kind {
            ExprKind::Ternary(_) | ExprKind::Match(_) => {
                self.nested |= self.in_branch;
                let outer = std::mem::replace(&mut self.in_branch, true);
                visitor::walk_expr(self, expr)?;
                self.in_branch = outer;
                return ControlFlow::Continue(());
            }
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::String(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Variable(_)
            | ExprKind::Array(_)
            | ExprKind::ArrayAccess(_)
            | ExprKind::Binary(_)
            | ExprKind::Parenthesized(_)
            | ExprKind::Cast(..) => {}
            ExprKind::UnaryPrefix(op)
                if !matches!(
                    op.op,
                    UnaryPrefixOp::PreIncrement | UnaryPrefixOp::PreDecrement
                ) => {}
            ExprKind::FunctionCall(call) => {
                let ExprKind::Name(name) = &call.name.kind else {
                    return ControlFlow::Break(());
                };
                self.calls.insert(name.to_string_repr().into_owned());
                for arg in call.args.iter() {
                    let ArgKind::Value(value) = &arg.kind else {
                        return ControlFlow::Break(());
                    };
                    self.visit_expr(value)?;
                }
                return ControlFlow::Continue(());
            }
            _ => return ControlFlow::Break(()),
        }
        visitor::walk_expr(self, expr)
    }
}

mod safety;
mod tests;
