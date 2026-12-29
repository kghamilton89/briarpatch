use super::{Diagnostic, qualified};
use crate::symbols::{Declaration, Kind, Link, Relation, Resolution};
use php_ast::{
    ClassDecl, Expr, ExprKind, Ident, Name, Program, Span, Stmt, StmtKind, TraitUseDecl,
    resolve::{NameContext, NameResolver, ResolvedName},
    visitor::{self, Visitor},
};
use php_rs_parser::source_map::SourceMap;
use std::ops::ControlFlow;

type Walk = ControlFlow<Diagnostic>;

pub(super) fn collect(
    program: &Program<'_, '_>,
    map: &SourceMap,
) -> Result<Vec<Declaration>, Diagnostic> {
    let mut collector = Collector {
        map,
        names: NameResolver::new(),
        types: Vec::new(),
        owner: None,
        depth: 0,
    };
    if let ControlFlow::Break(error) = collector.visit_program(program) {
        return Err(error);
    }
    collector.types.sort_by_key(|ty| (ty.line, ty.column));
    Ok(collector.types)
}

struct Collector<'a> {
    map: &'a SourceMap,
    names: NameResolver,
    types: Vec<Declaration>,
    owner: Option<usize>,
    depth: usize,
}

impl Collector<'_> {
    fn declare(&mut self, kind: Kind, id: Option<Ident<'_>>, span: Span) {
        let offset = id.map_or(span.start, |id| id.span.start);
        let (line, column) = self.map.offset_to_line_col(offset).to_one_based();
        self.owner = Some(self.types.len());
        self.types.push(Declaration {
            kind,
            name: id
                .and_then(|id| id.as_str())
                .map(|name| qualified(name, &self.names)),
            line,
            column,
            relations: Vec::new(),
        });
    }

    fn link(&mut self, kind: Link, name: &Name<'_, '_>) {
        let Some(owner) = self.owner else { return };
        let (line, column) = self
            .map
            .offset_to_line_col(name.span().start)
            .to_one_based();
        let name = match self.names.resolve_name(name, NameContext::Class) {
            ResolvedName::Fqn(name) => Some(name),
            _ => None,
        };
        self.types[owner].relations.push(Relation {
            kind,
            name,
            line,
            column,
            resolution: Resolution::Incomplete,
        });
    }

    fn class(&mut self, class: &ClassDecl<'_, '_>, span: Span) {
        self.declare(Kind::Class, class.name, span);
        if let Some(parent) = &class.extends {
            self.link(Link::Extends, parent);
        }
        for interface in class.implements.iter() {
            self.link(Link::Implements, interface);
        }
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Collector<'_> {
    type Break = Diagnostic;

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> Walk {
        self.names.observe_stmt(stmt);
        let outer = self.owner;
        match &stmt.kind {
            StmtKind::Class(class) => self.class(class, stmt.span),
            StmtKind::Interface(interface) => {
                self.declare(Kind::Interface, Some(interface.name), stmt.span);
                for parent in interface.extends.iter() {
                    self.link(Link::Extends, parent);
                }
            }
            StmtKind::Trait(t) => self.declare(Kind::Trait, Some(t.name), stmt.span),
            StmtKind::Enum(e) => {
                self.declare(Kind::Enum, Some(e.name), stmt.span);
                for interface in e.implements.iter() {
                    self.link(Link::Implements, interface);
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt)?;
        self.owner = outer;
        ControlFlow::Continue(())
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> Walk {
        super::check_depth(self.depth, self.map, expr.span)?;
        self.depth += 1;
        let outer = self.owner;
        if let ExprKind::AnonymousClass(class) = &expr.kind {
            self.class(class, expr.span);
        }
        visitor::walk_expr(self, expr)?;
        self.owner = outer;
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn visit_trait_use(&mut self, usage: &TraitUseDecl<'arena, 'src>) -> Walk {
        for name in usage.traits.iter() {
            self.link(Link::Uses, name);
        }
        visitor::walk_trait_use(self, usage)
    }
}
