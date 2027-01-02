//! Evidence for a contiguous sequence of sibling statements in a parsed callable.
//! Summaries describe syntax only. They do not prove that extraction is safe.
//! Parameter references, captures, implicit call effects and exception paths
//! need separate checks before any consumer can recommend a rewrite.
use super::types::unwrapped;
use php_ast::{
    ArrayElementKind, AssignOp, BinaryOp, Block, CatchClause, Expr, ExprKind, Stmt, StmtKind,
    UnaryPrefixOp,
    visitor::{self, Visitor},
};
use std::{
    collections::BTreeSet,
    ops::{ControlFlow, Range},
};

type Names = BTreeSet<String>;
type Walk = ControlFlow<()>;

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
pub(super) enum Flow {
    Return,
    Throw,
    Exit,
    Yield,
    OuterBreak,
    OuterContinue,
    Jump,
}

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
pub(super) enum Unknown {
    Alias,
    DynamicScope,
    NestedScope,
    IndirectWrite,
    Call,
    NonLocal,
}

#[derive(Default, Debug)]
pub(super) struct Dependencies {
    pub reads: Names,
    pub writes: Names,
    // Possible inputs. Branch joins can overstate these, e.g. two arms
    // that both initialize the same temporary.
    pub inputs: Names,
    // Later reads are possible uses, even if an intervening write might kill them.
    pub read_after: Names,
    pub loop_carried: Names,
    // A caller may need the previous value if a write is skipped.
    pub possibly_preserved: Names,
    pub flow: BTreeSet<Flow>,
    pub unknown: BTreeSet<Unknown>,
}

/// Half-open parser byte offsets. Reject partial statements and ranges spanning
/// different blocks. The caller supplies the enclosing callable, not the file.
pub(super) fn analyze(body: &Block<'_, '_>, range: Range<u32>) -> Option<Dependencies> {
    let mut scan = Scan {
        range,
        ..Scan::default()
    };
    scan.visit_block(body).continue_value()?;
    if !scan.matched {
        return None;
    }
    let mut result = scan.result;
    result
        .read_after
        .retain(|name| result.writes.contains(name));
    result
        .loop_carried
        .retain(|name| result.writes.contains(name));
    result.possibly_preserved = result
        .read_after
        .union(&result.loop_carried)
        .filter(|name| !scan.replaced.contains(*name))
        .cloned()
        .collect();
    Some(result)
}

#[derive(Default)]
struct Scan {
    range: Range<u32>,
    result: Dependencies,
    matched: bool,
    inside: bool,
    defined: Names,
    replaced: Names,
    enclosing_loops: usize,
    local_targets: u32,
}

impl Scan {
    fn read(&mut self, name: &str, at: u32) {
        if self.inside {
            self.result.reads.insert(name.into());
            if !self.defined.contains(name) {
                self.result.inputs.insert(name.into());
                if self.enclosing_loops > 0 {
                    self.result.loop_carried.insert(name.into());
                }
            }
            if super::types::NON_LOCALS.contains(&name) {
                self.result.unknown.insert(Unknown::NonLocal);
            }
        } else if at >= self.range.end {
            if !self.defined.contains(name) {
                self.result.read_after.insert(name.into());
            }
        } else if self.enclosing_loops > 0 {
            self.result.loop_carried.insert(name.into());
        }
    }

    fn target(&mut self, expr: &Expr<'_, '_>, update: bool) -> Walk {
        match &expr.kind {
            ExprKind::Variable(var) => {
                let name = var.as_str();
                if update {
                    self.read(name, expr.span.start);
                }
                if self.inside {
                    if super::types::NON_LOCALS.contains(&name) {
                        self.result.unknown.insert(Unknown::NonLocal);
                    }
                    self.result.writes.insert(name.into());
                }
            }
            ExprKind::ArrayAccess(access) => {
                self.target(access.array, true)?;
                if let Some(index) = &access.index {
                    self.visit_expr(index)?;
                }
            }
            ExprKind::Array(items) => {
                for item in items.iter() {
                    if let Some(key) = &item.key {
                        self.visit_expr(key)?;
                    }
                    if matches!(item.kind, ArrayElementKind::ByRef(_)) {
                        self.result.unknown.insert(Unknown::Alias);
                    }
                    self.target(item.value(), false)?;
                }
            }
            ExprKind::Omit => {}
            _ => {
                if self.inside {
                    self.result.unknown.insert(Unknown::IndirectWrite);
                }
                self.visit_expr(expr)?;
            }
        }
        ControlFlow::Continue(())
    }

    fn define(&mut self, expr: &Expr<'_, '_>) {
        if let ExprKind::Variable(var) = &expr.kind {
            self.defined.insert(var.as_str().into());
        }
    }

    fn assignment(&mut self, expr: &Expr<'_, '_>) {
        if let ExprKind::Assign(a) = &expr.kind
            && a.op == AssignOp::Assign
            && !a.by_ref
        {
            self.define(a.target);
        }
    }

    // Only keep definitions along the current straight-line path. A nested
    // block can be skipped, so its assignments cannot hide later inputs.
    fn sequence(&mut self, stmts: &[Stmt<'_, '_>], selected: bool) -> Walk {
        let outer = self.defined.clone();
        for stmt in stmts {
            self.visit_stmt(stmt)?;
            if let StmtKind::Expression(expr) = &stmt.kind {
                self.assignment(expr);
            }
        }
        let assigned = std::mem::replace(&mut self.defined, outer);
        if selected {
            self.replaced = assigned;
        }
        ControlFlow::Continue(())
    }

    fn transfer(&mut self, flow: Flow) {
        if self.inside {
            self.result.flow.insert(flow);
        }
    }

    fn jump(&mut self, level: &Option<&Expr<'_, '_>>, flow: Flow) {
        let levels = match level {
            None => 1,
            Some(expr) => match expr.kind {
                ExprKind::Int(n) if n > 0 => n,
                _ => return self.transfer(Flow::Jump),
            },
        };
        if levels > i64::from(self.local_targets) {
            self.transfer(flow);
        }
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Scan {
    type Break = ();

    fn visit_block(&mut self, block: &Block<'arena, 'src>) -> Walk {
        if self.matched {
            return self.sequence(&block.stmts, false);
        }
        let Some(first) = block
            .stmts
            .iter()
            .position(|s| s.span.start == self.range.start)
        else {
            return visitor::walk_block(self, block);
        };
        let Some(last) = block
            .stmts
            .iter()
            .position(|s| s.span.end == self.range.end)
        else {
            return ControlFlow::Break(());
        };
        if last < first {
            return ControlFlow::Break(());
        }
        self.matched = true;
        for stmt in &block.stmts[..first] {
            self.visit_stmt(stmt)?;
        }
        self.inside = true;
        self.sequence(&block.stmts[first..=last], true)?;
        self.inside = false;
        self.sequence(&block.stmts[last + 1..], false)
    }

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> Walk {
        let loop_stmt = matches!(
            stmt.kind,
            StmtKind::While(_) | StmtKind::DoWhile(_) | StmtKind::For(_) | StmtKind::Foreach(_)
        );
        let enclosing =
            loop_stmt && stmt.span.start < self.range.start && stmt.span.end >= self.range.end;
        let local = self.inside && (loop_stmt || matches!(stmt.kind, StmtKind::Switch(_)));
        self.enclosing_loops += usize::from(enclosing);
        self.local_targets += u32::from(local);
        match &stmt.kind {
            StmtKind::Return(_) => self.transfer(Flow::Return),
            StmtKind::Throw(_) => self.transfer(Flow::Throw),
            StmtKind::Break(level) => self.jump(level, Flow::OuterBreak),
            StmtKind::Continue(level) => self.jump(level, Flow::OuterContinue),
            StmtKind::Goto(_) | StmtKind::Label(_) => {
                self.result.flow.insert(Flow::Jump);
            }
            StmtKind::StaticVar(_) | StmtKind::Global(_) | StmtKind::Unset(_) => {
                self.result.unknown.insert(Unknown::DynamicScope);
            }
            StmtKind::Class(_)
            | StmtKind::Enum(_)
            | StmtKind::Trait(_)
            | StmtKind::Interface(_)
            | StmtKind::Function(_) => {
                self.result.unknown.insert(Unknown::NestedScope);
                return ControlFlow::Continue(());
            }
            _ => {}
        }
        if let StmtKind::While(w) = &stmt.kind
            && self.inside
        {
            self.visit_expr(&w.condition)?;
            let outer = self.defined.clone();
            // The left operand of a strict comparison always runs before entry.
            let condition = unwrapped(&w.condition);
            let evaluated = match &condition.kind {
                ExprKind::Binary(op)
                    if matches!(op.op, BinaryOp::Identical | BinaryOp::NotIdentical) =>
                {
                    unwrapped(op.left)
                }
                _ => condition,
            };
            self.assignment(evaluated);
            self.visit_stmt(w.body)?;
            self.defined = outer;
        } else if let StmtKind::For(f) = &stmt.kind
            && self.inside
        {
            let outer = self.defined.clone();
            for expr in f.init.iter() {
                self.visit_expr(expr)?;
                self.assignment(expr);
            }
            for expr in f.condition.iter().chain(f.update.iter()) {
                self.visit_expr(expr)?;
            }
            self.visit_stmt(f.body)?;
            self.defined = outer;
        } else if let StmtKind::Foreach(f) = &stmt.kind {
            let outer = self.defined.clone();
            if f.by_ref {
                self.result.unknown.insert(Unknown::Alias);
            }
            self.visit_expr(&f.expr)?;
            if let Some(key) = &f.key {
                self.target(key, false)?;
            }
            self.target(&f.value, false)?;
            if self.inside {
                if let Some(key) = &f.key {
                    self.define(key);
                }
                self.define(&f.value);
            }
            self.visit_stmt(f.body)?;
            self.defined = outer;
        } else {
            visitor::walk_stmt(self, stmt)?;
        }
        self.local_targets -= u32::from(local);
        self.enclosing_loops -= usize::from(enclosing);
        ControlFlow::Continue(())
    }

    fn visit_catch_clause(&mut self, clause: &CatchClause<'arena, 'src>) -> Walk {
        let outer = self.defined.clone();
        if self.matched
            && let Some(name) = clause.var.and_then(|v| v.as_str())
        {
            if self.inside {
                self.result.writes.insert(name.into());
            }
            self.defined.insert(name.into());
        }
        visitor::walk_catch_clause(self, clause)?;
        self.defined = outer;
        ControlFlow::Continue(())
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> Walk {
        match &expr.kind {
            ExprKind::Variable(name) => self.read(name.as_str(), expr.span.start),
            ExprKind::Assign(a) => {
                if a.by_ref {
                    self.result.unknown.insert(Unknown::Alias);
                }
                self.visit_expr(a.value)?;
                return self.target(a.target, a.op != AssignOp::Assign);
            }
            ExprKind::UnaryPrefix(op)
                if matches!(
                    op.op,
                    UnaryPrefixOp::PreIncrement | UnaryPrefixOp::PreDecrement
                ) =>
            {
                return self.target(op.operand, true);
            }
            ExprKind::UnaryPostfix(op) => return self.target(op.operand, true),
            ExprKind::Closure(_) | ExprKind::ArrowFunction(_) | ExprKind::AnonymousClass(_) => {
                self.result.unknown.insert(Unknown::NestedScope);
                return ControlFlow::Continue(());
            }
            ExprKind::VariableVariable(_) | ExprKind::Eval(_) | ExprKind::Include(..) => {
                self.result.unknown.insert(Unknown::DynamicScope);
            }
            ExprKind::Array(items)
                if items
                    .iter()
                    .any(|e| matches!(e.kind, ArrayElementKind::ByRef(_))) =>
            {
                self.result.unknown.insert(Unknown::Alias);
            }
            ExprKind::Throw(_) => self.transfer(Flow::Throw),
            ExprKind::Exit(_) => self.transfer(Flow::Exit),
            ExprKind::Yield(_) => self.transfer(Flow::Yield),
            // These can observe or replace locals without a variable node,
            // including after the selected statements.
            ExprKind::FunctionCall(call)
                if matches!(&unwrapped(call.name).kind, ExprKind::Name(name)
                    if ["compact", "extract", "get_defined_vars"].iter().any(|s| name.join_parts().eq_ignore_ascii_case(s))) =>
            {
                self.result.unknown.insert(Unknown::DynamicScope);
            }
            ExprKind::FunctionCall(_)
            | ExprKind::StaticMethodCall(_)
            | ExprKind::StaticMethodCallDynamic(_)
            | ExprKind::MethodCall(_)
            | ExprKind::NullsafeMethodCall(_)
            | ExprKind::New(_)
                if self.inside =>
            {
                self.result.unknown.insert(Unknown::Call);
            }
            _ => {}
        }
        visitor::walk_expr(self, expr)
    }
}

mod tests;
