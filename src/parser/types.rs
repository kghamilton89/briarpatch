use super::{Diagnostic, Parsed, qualified};
use crate::symbols::methods::{Adaptation, Call, Lookup, Method, Receiver, Rule, Visibility};
use crate::symbols::{Declaration, Kind, Link, Relation, Resolution};
use php_ast::{
    ClassDecl, ClassMember, ClassMemberKind, EnumMember, EnumMemberKind, Expr, ExprKind, Ident,
    MethodDecl, Name, Program, Span, Stmt, StmtKind, TraitAdaptationKind, TraitUseDecl,
    resolve::{NameContext, NameResolver, ResolvedName, SpecialClass},
    visitor::{self, Visitor},
};
use php_rs_parser::source_map::SourceMap;
use std::ops::ControlFlow;

type Walk = ControlFlow<Diagnostic>;

pub(super) fn collect(program: &Program<'_, '_>, map: &SourceMap) -> Result<Parsed, Diagnostic> {
    let mut collector = Collector {
        map,
        names: NameResolver::new(),
        types: Vec::new(),
        calls: Vec::new(),
        owner: None,
        depth: 0,
    };
    if let ControlFlow::Break(error) = collector.visit_program(program) {
        return Err(error);
    }
    collector.types.sort_by_key(|ty| (ty.line, ty.column));
    collector.calls.sort_by_key(|call| (call.line, call.column));
    Ok(Parsed {
        types: collector.types,
        calls: collector.calls,
        ..Parsed::default()
    })
}

struct Collector<'a> {
    map: &'a SourceMap,
    names: NameResolver,
    types: Vec<Declaration>,
    calls: Vec<Call>,
    owner: Option<usize>,
    depth: usize,
}

fn visibility(value: php_ast::Visibility) -> Visibility {
    match value {
        php_ast::Visibility::Private => Visibility::Private,
        php_ast::Visibility::Protected => Visibility::Protected,
        _ => Visibility::Public,
    }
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
            methods: Vec::new(),
            trait_adaptations: false,
            adaptations: Vec::new(),
        });
    }

    fn type_name(&self, name: &Name<'_, '_>) -> Option<String> {
        match self.names.resolve_name(name, NameContext::Class) {
            ResolvedName::Fqn(name) => Some(name),
            _ => None,
        }
    }

    fn rule(&self, adaptation: &TraitAdaptationKind<'_, '_>) -> Option<Rule> {
        // Only trait qualifiers pass through namespace and import expansion.
        match adaptation {
            TraitAdaptationKind::Precedence {
                trait_name,
                method,
                insteadof,
            } => Some(Rule::Precedence {
                preferred: self.type_name(trait_name)?,
                method: method.to_string_repr().into_owned(),
                excluded: insteadof
                    .iter()
                    .map(|name| self.type_name(name))
                    .collect::<Option<_>>()?,
            }),
            TraitAdaptationKind::Alias {
                trait_name,
                method,
                new_modifier,
                new_name,
                invalid_modifier: None,
                is_final,
            } => Some(Rule::Alias {
                source: match trait_name {
                    Some(name) => Some(self.type_name(name)?),
                    None => None,
                },
                method: method.to_string_repr().into_owned(),
                alias: new_name.as_ref().map(|n| n.to_string_repr().into_owned()),
                visibility: new_modifier.map(visibility),
                is_final: *is_final,
            }),
            _ => None,
        }
    }

    fn link(&mut self, kind: Link, name: &Name<'_, '_>) {
        let Some(owner) = self.owner else { return };
        let (line, column) = self
            .map
            .offset_to_line_col(name.span().start)
            .to_one_based();
        let name = self.type_name(name);
        self.types[owner].relations.push(Relation {
            kind,
            name,
            line,
            column,
            resolution: Resolution::Incomplete,
        });
    }

    fn method(&mut self, method: &MethodDecl<'_, '_>) {
        let Some(owner) = self.owner else { return };
        let Some(name) = method.name.as_str() else {
            return;
        };
        let (line, column) = self
            .map
            .offset_to_line_col(method.name.span.start)
            .to_one_based();
        let visibility = method
            .modifiers
            .visibility
            .map(visibility)
            .unwrap_or(Visibility::Public);
        self.types[owner].methods.push(Method {
            name: name.to_owned(),
            line,
            column,
            visibility,
            is_static: method.modifiers.is_static,
            has_body: method.body.is_some(),
        });
    }

    fn receiver(&self, class: &Expr<'_, '_>) -> Receiver {
        let ExprKind::Name(name) = &class.kind else {
            return Receiver::Dynamic;
        };
        let scope = || self.owner.and_then(|i| self.types[i].name.clone());
        match self.names.resolve_name(name, NameContext::Class) {
            ResolvedName::Fqn(name) => Receiver::Named { name },
            ResolvedName::Special(SpecialClass::Self_) => Receiver::Current { scope: scope() },
            ResolvedName::Special(SpecialClass::Parent) => Receiver::Parent { scope: scope() },
            ResolvedName::Special(SpecialClass::Static) => Receiver::LateStatic,
            _ => Receiver::Dynamic,
        }
    }

    fn call(&mut self, class: &Expr<'_, '_>, method: &Expr<'_, '_>, dynamic: bool) {
        let (line, column) = self
            .map
            .offset_to_line_col(method.span.start)
            .to_one_based();
        let name = match &method.kind {
            ExprKind::Identifier(id) if !dynamic => Some(id.as_str().to_owned()),
            _ => None,
        };
        self.calls.push(Call {
            receiver: self.receiver(class),
            name,
            line,
            column,
            lookup: Lookup::Incomplete,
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
            StmtKind::Function(_) => self.owner = None,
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
        match &expr.kind {
            ExprKind::AnonymousClass(class) => self.class(class, expr.span),
            ExprKind::StaticMethodCall(call) => self.call(call.class, call.method, false),
            ExprKind::StaticMethodCallDynamic(call) => self.call(call.class, call.method, true),
            _ => {}
        }
        visitor::walk_expr(self, expr)?;
        self.owner = outer;
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn visit_class_member(&mut self, member: &ClassMember<'arena, 'src>) -> Walk {
        if let ClassMemberKind::Method(method) = &member.kind {
            self.method(method);
        }
        visitor::walk_class_member(self, member)
    }

    fn visit_enum_member(&mut self, member: &EnumMember<'arena, 'src>) -> Walk {
        if let EnumMemberKind::Method(method) = &member.kind {
            self.method(method);
        }
        visitor::walk_enum_member(self, member)
    }

    fn visit_trait_use(&mut self, usage: &TraitUseDecl<'arena, 'src>) -> Walk {
        if let Some(owner) = self.owner {
            for adaptation in usage.adaptations.iter() {
                let (line, column) = self
                    .map
                    .offset_to_line_col(adaptation.span.start)
                    .to_one_based();
                let rule = self.rule(&adaptation.kind).unwrap_or(Rule::Unsupported);
                self.types[owner].trait_adaptations = true;
                self.types[owner]
                    .adaptations
                    .push(Adaptation { line, column, rule });
            }
        }
        for name in usage.traits.iter() {
            self.link(Link::Uses, name);
        }
        visitor::walk_trait_use(self, usage)
    }
}
