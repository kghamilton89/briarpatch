//! A known entry only narrows a dynamic call when every way to populate
//! the private array is accounted for. Unknown uses invalidate earlier reads.
use super::{Collector, Expr, ExprKind, Tables, unwrapped};
use php_ast::{
    ArrayElement, ArrayElementKind, BuiltinType, PropertyDecl, TypeHintKind, Visibility,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Guards {
    properties: HashMap<usize, HashSet<String>>,
    // The full span distinguishes nested accesses with the same start.
    allowed: HashSet<(u32, u32)>,
}

impl Guards {
    pub(super) fn permits(&self, owner: usize, name: &str) -> bool {
        self.properties
            .get(&owner)
            .is_some_and(|p| p.contains(name))
    }

    pub(super) fn allow(&mut self, expr: &Expr<'_, '_>) {
        let span = unwrapped(expr).span;
        self.allowed.insert((span.start, span.end));
    }
}

impl Tables {
    pub(in crate::parser::types) fn declare(&mut self, owner: usize, p: &PropertyDecl<'_, '_>) {
        if matches!(p.modifiers.visibility, Some(Visibility::Private))
            && !p.modifiers.is_static
            && p.hooks.is_empty()
            && matches!(
                p.type_hint.as_ref().map(|t| &t.kind),
                Some(TypeHintKind::Keyword(BuiltinType::Array, _))
            )
            && p.default.as_ref().is_none_or(empty_array)
            && let Some(name) = p.name.as_str()
        {
            self.guards
                .properties
                .entry(owner)
                .or_default()
                .insert(name.to_owned());
        }
    }

    pub(in crate::parser::types) fn allow_read(&mut self, expr: &Expr<'_, '_>) {
        if let ExprKind::ArrayAccess(slot) = &unwrapped(expr).kind
            && matches!(unwrapped(slot.array).kind, ExprKind::PropertyAccess(_))
        {
            self.guards.allow(slot.array);
        }
    }
}

fn empty_array(expr: &Expr<'_, '_>) -> bool {
    matches!(&unwrapped(expr).kind, ExprKind::Array(items) if items.is_empty())
}

impl Collector<'_> {
    pub(in crate::parser::types) fn observe_table_access(&mut self, expr: &Expr<'_, '_>) {
        let Some(owner) = self.scope.owner else {
            return;
        };
        let name = match &expr.kind {
            ExprKind::PropertyAccess(p) | ExprKind::NullsafePropertyAccess(p) => {
                if !self.in_trait()
                    && self
                        .tables
                        .guards
                        .allowed
                        .remove(&(expr.span.start, expr.span.end))
                {
                    return;
                }
                match &p.property.kind {
                    ExprKind::Identifier(id) => Some(id.as_str()),
                    _ => None,
                }
            }
            ExprKind::Include(..) | ExprKind::Eval(_) | ExprKind::AnonymousClass(_) => None,
            ExprKind::Isset(items) if !self.in_trait() => {
                for item in items.iter() {
                    self.tables.allow_read(item);
                }
                return;
            }
            _ => return,
        };
        self.invalidate_table(owner, name);
    }

    pub(in crate::parser::types) fn table_iteration(
        &mut self,
        iter: &php_ast::ForeachStmt<'_, '_>,
    ) {
        let Some(owner) = self.scope.owner else {
            return;
        };
        // Destructuring can take individual cells by reference even
        // without an ampersand on the loop variable itself.
        if iter.by_ref || iter.key_by_ref || !matches!(iter.value.kind, ExprKind::Variable(_)) {
            self.invalidate_table(owner, None);
        } else if !self.in_trait()
            && matches!(unwrapped(&iter.expr).kind, ExprKind::PropertyAccess(_))
        {
            self.tables.guards.allow(&iter.expr);
        }
    }

    fn invalidate_table(&mut self, owner: usize, name: Option<&str>) {
        if self.in_trait() {
            self.parsed.types[owner].hints.trait_property(name);
        } else if let Some(properties) = self.tables.guards.properties.get_mut(&owner) {
            match name {
                Some(name) => {
                    properties.remove(name);
                }
                None => properties.clear(),
            }
        }
    }

    // A copy from $rows[$key][$column] is bounded only if every row
    // has a literal callback at the same positional offset.
    pub(in crate::parser::types) fn callback_column(&self, expr: &Expr<'_, '_>) -> Option<usize> {
        fn cells<'a>(item: &'a ArrayElement<'a, 'a>) -> Option<&'a [ArrayElement<'a, 'a>]> {
            let ArrayElementKind::Value(value) = &item.kind else {
                return None;
            };
            let ExprKind::Array(row) = &unwrapped(value).kind else {
                return None;
            };
            Some(row)
        }
        let ExprKind::Array(items) = &unwrapped(expr).kind else {
            return None;
        };
        if items.len() > super::MAX_TARGETS {
            return None;
        }
        let column = cells(items.first()?)?
            .iter()
            .position(|cell| self.fixed_pair(cell.value()))?;
        for item in items.iter() {
            let row = cells(item)?;
            // A later explicit key or spread could replace an earlier cell.
            if row.len() <= column
                || row.iter().any(|cell| {
                    cell.key.is_some() || !matches!(cell.kind, ArrayElementKind::Value(_))
                })
                || !self.fixed_pair(row[column].value())
            {
                return None;
            }
        }
        Some(column)
    }

    // Reject references even if the current value looks like a literal pair.
    pub(super) fn fixed_pair(&self, expr: &Expr<'_, '_>) -> bool {
        matches!(&unwrapped(expr).kind, ExprKind::Array(pair)
            if pair.len() == 2 && pair.iter().all(|cell|
                cell.key.is_none() && matches!(cell.kind, ArrayElementKind::Value(_))))
            && self.table_entry(expr).is_some()
    }
}
