//! A dynamic index can select a known method or a value supplied elsewhere.
//! Add possible targets alongside the dynamic site. Never replace it.
mod guards;
use super::{
    CallbackValue, Collector, Expr, ExprKind, HashMap, Lookup, Receiver, Scope, unwrapped,
};
use crate::symbols::callables::{Callback, Form, TableEntry};
use php_ast::{ArrayElement, ArrayElementKind, AssignExpr, AssignOp};

const MAX_TARGETS: usize = 64;
const MAX_LINKS: usize = 4096;

#[derive(Clone, Hash, Eq, PartialEq)]
enum Table {
    Property(usize, String),
    // Byte offset of the assignment and optional positional column.
    Local(u32, Option<usize>),
}

#[derive(Clone)]
struct Entry {
    name: String,
    source: TableEntry,
}

struct Read {
    callback: usize,
    owner: usize,
    table: Table,
}

#[derive(Default)]
pub(super) struct Tables {
    writes: HashMap<Table, Vec<Entry>>,
    locals: HashMap<((u32, u32), String), u32>,
    reads: Vec<Read>,
    guards: guards::Guards,
    pub(super) copies: std::collections::HashSet<u32>,
}

// Keep the proof of a copied column and collection of its possible
// targets on the same interpretation of the PHP array indexes.
pub(super) fn indexed_row<'a>(
    expr: &'a Expr<'a, 'a>,
) -> Option<(&'a php_ast::ArrayAccessExpr<'a, 'a>, Option<usize>)> {
    let ExprKind::ArrayAccess(outer) = &unwrapped(expr).kind else {
        return None;
    };
    Some(match &unwrapped(outer.array).kind {
        ExprKind::ArrayAccess(row) => {
            let ExprKind::Int(i) = unwrapped(outer.index?).kind else {
                return None;
            };
            (row, Some(usize::try_from(i).ok()?))
        }
        _ => (outer, None),
    })
}

impl Tables {
    fn base(&self, scope: Scope, expr: &Expr<'_, '_>) -> Option<Table> {
        if !scope.has_this || scope.in_closure {
            return None;
        }
        match &unwrapped(expr).kind {
            ExprKind::Variable(v) => {
                let start = self.locals.get(&(scope.method?, v.as_str().into()))?;
                Some(Table::Local(*start, None))
            }
            ExprKind::PropertyAccess(p)
                if matches!(&unwrapped(p.object).kind, ExprKind::Variable(v) if v.as_str() == "this")
                    && let ExprKind::Identifier(name) = &p.property.kind =>
            {
                Some(Table::Property(scope.owner?, name.as_str().into()))
            }
            _ => None,
        }
    }

    // $routes[$key] or a positional column such as $rows[$key][1].
    // A fixed row key should never expand into all other rows.
    fn selection(&self, scope: Scope, expr: &Expr<'_, '_>) -> Option<Table> {
        let (row, column) = indexed_row(expr)?;
        if !matches!(
            unwrapped(row.index?).kind,
            ExprKind::Variable(_)
                | ExprKind::MethodCall(_)
                | ExprKind::PropertyAccess(_)
                | ExprKind::FunctionCall(_)
        ) {
            return None;
        }
        let mut table = self.base(scope, row.array)?;
        if column.is_some() {
            let Table::Local(_, slot) = &mut table else {
                return None;
            };
            *slot = column;
        }
        Some(table)
    }

    fn add(&mut self, table: Table, entry: Entry) {
        let values = self.writes.entry(table).or_default();
        if values.len() < MAX_TARGETS
            && !values
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(&entry.name))
        {
            values.push(entry);
        }
    }

    pub(super) fn read(&mut self, scope: Scope, expr: &Expr<'_, '_>, index: usize) {
        if let Some(owner) = scope.owner
            && let Some(table) = self.selection(scope, expr)
        {
            self.reads.push(Read {
                callback: index,
                owner,
                table,
            });
        }
    }
}

impl Collector<'_> {
    fn table_entry(&self, value: &Expr<'_, '_>) -> Option<Entry> {
        if value.span.len() > 512 || !matches!(unwrapped(value).kind, ExprKind::Array(_)) {
            return None;
        }
        let CallbackValue::Method {
            receiver: Receiver::This { .. },
            name: Some(name),
            ..
        } = self.stable_callback(value)?
        else {
            return None;
        };
        let (line, column) = self.map.offset_to_line_col(value.span.start).to_one_based();
        Some(Entry {
            name,
            source: TableEntry { line, column },
        })
    }

    pub(super) fn table_write(&mut self, assign: &AssignExpr<'_, '_>) {
        let Some(method) = self.scope.method else {
            return;
        };
        if !self.scope.has_this || self.scope.in_closure {
            return;
        }
        // Keep earlier reads attached to their own literal even if the
        // variable is reassigned before the end of the method.
        let simple = !assign.by_ref && assign.op == AssignOp::Assign;
        if let ExprKind::Variable(var) = &unwrapped(assign.target).kind {
            if simple && matches!(unwrapped(assign.value).kind, ExprKind::Array(_)) {
                self.tables
                    .locals
                    .insert((method, var.as_str().into()), assign.target.span.start);
            } else {
                if !self.tables.locals.is_empty() {
                    self.tables.locals.remove(&(method, var.as_str().into()));
                }
                return;
            }
        }
        if !simple {
            return;
        }
        if let ExprKind::ArrayAccess(slot) = &unwrapped(assign.target).kind {
            let Some(table) = self.tables.base(self.scope, slot.array) else {
                return;
            };
            if let Some(entry) = self.table_entry(assign.value) {
                if matches!(table, Table::Property(..)) && self.fixed_pair(assign.value) {
                    self.tables.guards.allow(slot.array);
                }
                self.tables.add(table, entry);
            } else if matches!(table, Table::Property(..))
                && let Some(local @ Table::Local(..)) =
                    self.tables.selection(self.scope, assign.value)
                && let Some(entries) = self.tables.writes.get(&local).cloned()
            {
                if self.tables.copies.remove(&assign.value.span.start) {
                    self.tables.guards.allow(slot.array);
                }
                for entry in entries {
                    self.tables.add(table.clone(), entry);
                }
            }
            return;
        }
        let ExprKind::Array(items) = &unwrapped(assign.value).kind else {
            return;
        };
        let Some(table) = self.tables.base(self.scope, assign.target) else {
            return;
        };
        if matches!(table, Table::Property(..))
            && items
                .iter()
                .all(|item| matches!(&item.kind, ArrayElementKind::Value(v) if self.fixed_pair(v)))
        {
            self.tables.guards.allow(assign.target);
        }
        self.table_rows(table, items);
    }

    fn table_rows(&mut self, table: Table, items: &[ArrayElement<'_, '_>]) {
        for item in items {
            let ArrayElementKind::Value(value) = &item.kind else {
                continue;
            };
            if let Some(entry) = self.table_entry(value) {
                self.tables.add(table.clone(), entry);
            } else if let Table::Local(start, _) = &table
                && let ExprKind::Array(row) = &unwrapped(value).kind
            {
                for (i, cell) in row.iter().enumerate() {
                    let ArrayElementKind::Value(cell_value) = &cell.kind else {
                        break;
                    };
                    if cell.key.is_some() {
                        break;
                    }
                    if let Some(entry) = self.table_entry(cell_value) {
                        self.tables.add(Table::Local(*start, Some(i)), entry);
                    }
                }
            }
        }
    }

    // The method that fills the property can follow the one that reads it.
    pub(super) fn link_tables(&mut self) {
        let mut budget = MAX_LINKS;
        for read in &self.tables.reads {
            let Some(entries) = self.tables.writes.get(&read.table) else {
                continue;
            };
            for entry in entries {
                let site = &self.parsed.callbacks[read.callback];
                if matches!(read.table, Table::Local(..))
                    && (entry.source.line, entry.source.column) >= (site.line, site.column)
                {
                    continue;
                }
                if budget == 0 {
                    return;
                }
                budget -= 1;
                let scope = self.parsed.types[read.owner].name.clone();
                self.parsed.callbacks.push(Callback {
                    direct_array: false,
                    missing_method: false,
                    caller: site.caller,
                    owner: site.owner,
                    builtin: site.builtin.clone(),
                    namespace_candidate: site.namespace_candidate.clone(),
                    form: Form::Expression,
                    line: site.line,
                    column: site.column,
                    table_entry: Some(entry.source),
                    bounded_table: false,
                    value: CallbackValue::Method {
                        receiver: Receiver::This { scope },
                        name: Some(entry.name.clone()),
                        lookup: Lookup::Incomplete,
                    },
                });
            }
            // Reaching here means the link budget covered the entire read.
            if let Table::Property(owner, name) = &read.table
                && entries.len() < MAX_TARGETS
                && self.tables.guards.permits(*owner, name)
            {
                self.parsed.callbacks[read.callback].bounded_table = true;
                self.parsed.types[*owner].hints.guard_table(name);
            }
        }
    }
}
