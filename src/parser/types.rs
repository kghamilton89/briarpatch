mod adjacent;
mod bindings;
#[cfg(test)]
pub(super) use bindings::NON_LOCALS;
mod bound;
mod callbacks;
mod classes;
mod factories;
mod guarded;
mod instances;
mod laravel;
pub(super) use laravel::{migration_methods, route_registration};
mod reflection;
mod tables;

use super::SourceMap;
use super::source::literal_name;
use super::{Diagnostic, Parsed, qualified};
use crate::symbols::callables::{
    CallbackValue, Function, FunctionName, FunctionReason, ProjectHints, Reference,
};
use crate::symbols::includes::{Context, Include, Operand};
use crate::symbols::methods::{
    Adaptation, Call, CallbackInput, Lookup, Method, Operator, Receiver, Rule, ThisContext,
    Visibility,
};
use crate::symbols::{
    ClassUse, Declaration, Kind, Link, Relation, Resolution,
    private::{Hints, NamePattern},
};
use bindings::{Body, ObjectSource};
use php_ast::{
    Arg, ArgKind, BinaryOp, CallableCreateKind, ClassDecl, ClassMember, ClassMemberKind,
    EnumMember, EnumMemberKind, Expr, ExprKind, Ident, IncludeKind, MagicConstKind, MethodDecl,
    Name, Program, Span, Stmt, StmtKind, StringPart, TraitAdaptationKind, TraitUseDecl,
    resolve::{NameContext, NameResolver, ResolvedName, SpecialClass},
    visitor::{self, Visitor},
};
use std::{
    collections::{HashMap, HashSet},
    ops::ControlFlow,
};

type Walk = ControlFlow<Diagnostic>;

pub(super) fn collect(
    program: &Program<'_, '_>,
    map: &SourceMap,
    project_hints: &mut ProjectHints,
    class_review: Option<&mut crate::symbols::classes::Evidence>,
) -> Result<Parsed, Diagnostic> {
    let mut collector = Collector {
        map,
        project_hints,
        class_review,
        names: NameResolver::new(),
        parsed: Parsed::default(),
        scope: Scope {
            file_scope: true,
            ..Scope::default()
        },
        depth: 0,
        class_callable_sites: HashSet::new(),
        closure_calls: HashSet::new(),
        callable_uses: HashSet::new(),
        callback_slots: HashMap::new(),
        method_patterns: HashMap::new(),
        loop_methods: HashMap::new(),
        closure_factories: HashMap::new(),
        local_callbacks: HashMap::new(),
        instances: instances::Instances::default(),
        tables: tables::Tables::default(),
        bound_closures: HashMap::new(),
        object_receivers: HashMap::new(),
        property_types: HashMap::new(),
    };
    if let ControlFlow::Break(error) = collector.statements(&program.stmts) {
        return Err(error);
    }
    collector.link_instances();
    collector.link_tables();
    let mut parsed = collector.parsed;
    parsed.provider_list = laravel::provider_list(program);
    parsed.class_references.sort_by_key(|r| (r.line, r.column));
    parsed.includes.sort_by_key(|i| (i.line, i.column));
    parsed.wrapper_calls.sort_by_key(|r| (r.line, r.column));
    parsed.reflections.sort_by_key(|r| (r.line, r.column));
    parsed.types.sort_by_key(|ty| (ty.line, ty.column));
    parsed.calls.sort_by_key(|call| (call.line, call.column));
    parsed
        .route_actions
        .sort_by_key(|action| (action.line, action.column));
    parsed
        .functions
        .sort_by_key(|function| (function.line, function.column));
    parsed.function_calls.sort_by_key(Reference::location);
    parsed.references.sort_by_key(Reference::location);
    parsed
        .callbacks
        .sort_by_key(|site| (site.line, site.column));
    Ok(parsed)
}

#[derive(Clone, Copy, Default)]
struct Scope {
    file_scope: bool,
    owner: Option<usize>,
    method: Option<(u32, u32)>,
    has_this: bool,
    in_closure: bool,
    consumed_literal: Option<u32>,
    bound: Option<u32>,
}

struct Collector<'a> {
    map: &'a SourceMap,
    project_hints: &'a mut ProjectHints,
    class_review: Option<&'a mut crate::symbols::classes::Evidence>,
    names: NameResolver,
    parsed: Parsed,
    scope: Scope,
    depth: usize,
    // File-local offsets keep evidence local to the original variable use.
    class_callable_sites: HashSet<u32>,
    closure_calls: HashSet<u32>,
    callable_uses: HashSet<u32>,
    callback_slots: HashMap<usize, bindings::CallbackSlots>,
    method_patterns: HashMap<u32, NamePattern>,
    loop_methods: HashMap<u32, Box<[String]>>,
    closure_factories: HashMap<usize, factories::Factories>,
    local_callbacks: HashMap<u32, CallbackValue>,
    instances: instances::Instances,
    tables: tables::Tables,
    bound_closures: HashMap<u32, bound::BoundScope>,
    object_receivers: HashMap<u32, ObjectSource>,
    property_types: HashMap<usize, HashMap<String, String>>,
}

pub(super) fn unwrapped<'a, 'arena, 'src>(
    mut expr: &'a Expr<'arena, 'src>,
) -> &'a Expr<'arena, 'src> {
    while let ExprKind::Parenthesized(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

fn identifier(expr: &Expr<'_, '_>, expected: &str) -> bool {
    matches!(&expr.kind, ExprKind::Identifier(id) if id.as_str().eq_ignore_ascii_case(expected))
}

fn argument<'a, 'arena, 'src>(
    args: &'a [Arg<'arena, 'src>],
    index: usize,
    name: &str,
) -> Option<&'a Expr<'arena, 'src>> {
    let arg = args
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.parts_slice() == [name]))
        .or_else(|| args.get(index).filter(|a| a.name.is_none()))?;
    match &arg.kind {
        ArgKind::Value(value) => Some(unwrapped(value)),
        _ => None,
    }
}

fn include_operand(expr: &Expr<'_, '_>) -> Operand {
    let mut current = unwrapped(expr);
    let mut parts = Vec::new();
    while let ExprKind::Binary(op) = &current.kind
        && op.op == BinaryOp::Concat
    {
        let ExprKind::String(text) = &unwrapped(op.right).kind else {
            return Operand::Dynamic;
        };
        let Some(part) = text.to_str().and_then(super::original_utf8) else {
            return Operand::Dynamic;
        };
        parts.push(part);
        current = unwrapped(op.left);
    }
    match current.kind {
        ExprKind::MagicConst(MagicConstKind::Dir) => {
            Operand::FromDirectory(parts.into_iter().rev().collect())
        }
        ExprKind::String(_) => Operand::Literal,
        _ => Operand::Dynamic,
    }
}

fn literal_method_name(expr: &Expr<'_, '_>) -> Option<String> {
    let ExprKind::String(text) = &unwrapped(expr).kind else {
        return None;
    };
    let name = text.to_str()?;
    (name.is_ascii() && callbacks::identifier(name)).then(|| name.to_owned())
}

// A full ternary has exactly two result expressions. Neither the
// condition nor a truthy shorthand operand is a literal alternative.
fn method_choices(method: &Expr<'_, '_>) -> Option<Box<[String]>> {
    let ExprKind::Ternary(choice) = &unwrapped(method).kind else {
        return None;
    };
    Some(Box::new([
        literal_method_name(choice.then_expr?)?,
        literal_method_name(choice.else_expr)?,
    ]))
}

// Arguments can supply a second method name or a callback. Reflection
// can enumerate private methods even without arguments.
fn reflects_methods(names: &[String]) -> bool {
    names.iter().any(|name| {
        name.eq_ignore_ascii_case("getMethod") || name.eq_ignore_ascii_case("getMethods")
    })
}

// Inspect only the first and last operands of concatenation or interpolation.
// A conversion, variable or conditional at either end leaves that end open.
fn name_pattern<'a>(value: &'a Expr<'_, '_>) -> Option<NamePattern> {
    // Standalone literals are handled separately by the caller.
    if matches!(unwrapped(value).kind, ExprKind::String(_)) {
        return None;
    }
    let edge = |mut expr: &'a Expr<'_, '_>, first: bool| -> &'a [u8] {
        loop {
            match &unwrapped(expr).kind {
                ExprKind::Binary(op) if op.op == BinaryOp::Concat => {
                    expr = if first { op.left } else { op.right };
                }
                ExprKind::String(text) => return text.as_bytes(),
                ExprKind::InterpolatedString(parts) if parts.len() > 1 => {
                    let part = if first { parts.first() } else { parts.last() };
                    return match part {
                        Some(StringPart::Literal(text)) => text.as_bytes(),
                        _ => &[],
                    };
                }
                _ => return &[],
            }
        }
    };
    NamePattern::new(
        literal_name(edge(value, true)).as_bytes(),
        literal_name(edge(value, false)).as_bytes(),
    )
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
        self.scope = Scope {
            owner: Some(self.parsed.types.len()),
            ..Scope::default()
        };
        self.parsed.types.push(Declaration {
            kind,
            hints: Hints::for_type(kind),
            wrapper: Default::default(),
            config_path: Default::default(),
            is_abstract: false,
            is_final: kind == Kind::Enum,
            is_backed_enum: false,
            constructed: false,
            has_subclass: false,
            has_policy_attribute: false,
            command_load: None,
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
        let Some(owner) = self.scope.owner else {
            return;
        };
        let (line, column) = self
            .map
            .offset_to_line_col(name.span().start)
            .to_one_based();
        let name = self.type_name(name);
        self.parsed.types[owner].relations.push(Relation {
            kind,
            name,
            line,
            column,
            resolution: Resolution::Incomplete,
        });
    }

    fn method(&mut self, method: &MethodDecl<'_, '_>) {
        self.scope.has_this = !method.modifiers.is_static;
        let Some(owner) = self.scope.owner else {
            return;
        };
        let Some(name) = method.name.as_str() else {
            return;
        };
        if name.eq_ignore_ascii_case("configPath") {
            self.parsed.types[owner].config_path = laravel::config_path(method, &self.names);
        } else if name.eq_ignore_ascii_case("commands") && !method.modifiers.is_static {
            self.parsed.types[owner].command_load = self.command_load(method);
        }
        if let Some(body) = method.body {
            self.collect_bindings(&method.params, Body::Named(body));
        }
        let (line, column) = self
            .map
            .offset_to_line_col(method.name.span.start)
            .to_one_based();
        let visibility = method
            .modifiers
            .visibility
            .map(visibility)
            .unwrap_or(Visibility::Public);
        // An importing class can supply an abstract requirement or override
        // a trait implementation with a private method of the same name.
        if self.parsed.types[owner].kind == Kind::Trait {
            self.possible_use(Some(name));
        }
        self.scope.method = Some((line, column));
        self.parsed.types[owner].methods.push(Method {
            name: name.to_owned(),
            line,
            column,
            visibility,
            is_static: method.modifiers.is_static,
            has_body: method.body.is_some(),
            private_review: None,
        });
    }

    fn instance_receiver(&self, object: &Expr<'_, '_>) -> Receiver {
        let object = unwrapped(object);
        match &object.kind {
            ExprKind::Variable(var) if var.as_str() == "this" => {
                let scope = self
                    .scope
                    .owner
                    .filter(|_| self.scope.has_this)
                    .and_then(|i| self.parsed.types[i].name.clone());
                Receiver::This { scope }
            }
            ExprKind::Variable(_) => match self.object_receivers.get(&object.span.start) {
                Some(ObjectSource::Known(receiver)) => receiver.clone(),
                _ => Receiver::Dynamic,
            },
            ExprKind::PropertyAccess(access) | ExprKind::NullsafePropertyAccess(access) => {
                self.property_receiver(access).unwrap_or(Receiver::Dynamic)
            }
            ExprKind::New(new) => match self.receiver(new.class) {
                // A new parent object is not a parent:: call on the child.
                Receiver::Parent { .. } => Receiver::Dynamic,
                receiver => receiver,
            },
            _ => Receiver::Dynamic,
        }
    }

    fn receiver(&self, class: &Expr<'_, '_>) -> Receiver {
        let ExprKind::Name(name) = &class.kind else {
            return Receiver::Dynamic;
        };
        let scope = || {
            self.scope
                .owner
                .and_then(|i| self.parsed.types[i].name.clone())
        };
        match self.names.resolve_name(name, NameContext::Class) {
            ResolvedName::Fqn(name) => Receiver::Named { name },
            ResolvedName::Special(SpecialClass::Self_) => Receiver::Current { scope: scope() },
            ResolvedName::Special(SpecialClass::Parent) => Receiver::Parent { scope: scope() },
            ResolvedName::Special(SpecialClass::Static) => Receiver::LateStatic,
            _ => Receiver::Dynamic,
        }
    }

    fn in_trait(&self) -> bool {
        self.scope
            .owner
            .is_some_and(|i| self.parsed.types[i].kind == Kind::Trait)
    }

    fn method_hints(&mut self) -> impl Iterator<Item = &mut Hints> {
        let bound = self
            .scope
            .bound
            .and_then(|pos| self.bound_closures.get(&pos));
        let owner = self
            .scope
            .owner
            .or_else(|| bound.and_then(|b| b.possible_owner));
        let local = owner.map(|i| &mut self.parsed.types[i].hints);
        let external = bound.and_then(|b| self.project_hints.bound_scopes.get_mut(&b.class));
        local.into_iter().chain(external)
    }

    fn literal_use(&mut self, value: &str) {
        if let Some(name) = callbacks::qualified_literal(value) {
            self.project_hints.functions.record(name);
        }
        let method = value.rsplit_once("::").map_or(value, |(_, method)| method);
        if callbacks::identifier(method) {
            self.possible_use(Some(method));
        }
    }

    fn possible_use(&mut self, name: Option<&str>) {
        // An arbitrary function variable inside a bound closure gives no
        // method evidence for its external scope. Computed method calls
        // themselves still go through method_use, even without a name.
        if self.scope.bound.is_some() && name.is_none() {
            if let Some(owner) = self.scope.owner {
                self.parsed.types[owner].hints.possible_use(None);
            }
            return;
        }
        for hints in self.method_hints() {
            hints.possible_use(name);
        }
    }

    fn call(&mut self, site: &php_ast::MethodCallExpr<'_, '_>, operator: Operator) {
        let receiver = self.instance_receiver(site.object);
        let mut call = self.method_use(receiver, site.method, operator, &site.args);
        if matches!(call.receiver, Receiver::Dynamic)
            && matches!(site.method.kind, ExprKind::Identifier(_))
        {
            let object = unwrapped(site.object);
            // A chain can share its start offset with its first receiver.
            // Only the variable itself can consume this site's service hint.
            if matches!(object.kind, ExprKind::Variable(_)) {
                if let Some(ObjectSource::Service(request)) =
                    self.object_receivers.remove(&object.span.start)
                {
                    call.container_candidate = Some(request);
                }
            } else {
                call.container_candidate = self.container_request(object);
            }
        }
        if matches!(call.receiver, Receiver::This { scope: Some(_) })
            && let Some(slots) = self.scope.owner.and_then(|i| self.callback_slots.get(&i))
            && let Some(value) = slots.argument(site)
        {
            if factories::literal(value) {
                call.callback_input = CallbackInput::Literal;
            } else if matches!(value.kind, ExprKind::Variable(_))
                && self.callable_uses.remove(&value.span.start)
            {
                call.callback_input = CallbackInput::Forwarded;
            }
        }
        let query = self.query_read(&call, site.object, &site.args);
        self.class_method_lookup(&call, site.method, &site.args, query);
        self.parsed.calls.push(call);
    }

    fn named_call_context(&self) -> ThisContext {
        if self.scope.file_scope || self.scope.in_closure {
            return ThisContext::Unknown;
        }
        let Some(owner) = self.scope.owner else {
            return ThisContext::Absent; // Named function.
        };
        if self.scope.method.is_none() {
            return ThisContext::Unknown;
        }
        if !self.scope.has_this {
            return ThisContext::Absent;
        }
        let ty = &self.parsed.types[owner];
        match (ty.kind, &ty.name) {
            (Kind::Class | Kind::Enum, Some(name)) => {
                ThisContext::Instance(name.to_ascii_lowercase().into())
            }
            _ => ThisContext::Unknown,
        }
    }

    fn method_use(
        &mut self,
        receiver: Receiver,
        method: &Expr<'_, '_>,
        operator: Operator,
        args: &[Arg<'_, '_>],
    ) -> Call {
        let (line, column) = self
            .map
            .offset_to_line_col(method.span.start)
            .to_one_based();
        let name = match &unwrapped(method).kind {
            ExprKind::Identifier(id) if !matches!(operator, Operator::DynamicScoped) => {
                Some(id.as_str().to_owned())
            }
            ExprKind::String(text) => {
                // The visitor will see this literal again as a child. It
                // already represents this call, not a second possible use.
                self.scope.consumed_literal = Some(unwrapped(method).span.start);
                let name = literal_name(text.as_bytes());
                callbacks::identifier(&name).then(|| name.into_owned())
            }
            _ => None,
        };
        let possible = self.in_trait()
            || (self.scope.bound.is_some() && !matches!(receiver, Receiver::Named { .. }))
            || matches!(
                receiver,
                Receiver::Dynamic
                    | Receiver::Parameter { .. }
                    | Receiver::Property { .. }
                    | Receiver::LateStatic
                    | Receiver::This { scope: None }
            );
        let possible_names = if name.is_none() {
            self.loop_methods
                .remove(&method.span.start)
                .or_else(|| method_choices(method))
        } else {
            None
        };
        let local = self.method_patterns.remove(&method.span.start);
        for hints in self.method_hints() {
            if let Some(name) = &name {
                // A parameter or property can hold a subclass even when lookup
                // on the declared type finds a candidate.
                if possible {
                    hints.possible_use(Some(name));
                }
            } else if let Some(names) = &possible_names
                && args.is_empty()
                && !reflects_methods(names)
            {
                for name in names.iter() {
                    hints.possible_use(Some(name));
                }
            } else {
                hints.computed_use(local.or_else(|| name_pattern(method)));
            }
        }
        // Rebinding a closure can change self or $this, but an explicit
        // class name still uses the imports at the declaration site.
        let named_static =
            matches!(receiver, Receiver::Named { .. }) && matches!(operator, Operator::Scoped);
        // Unpacking and partial applications do not describe a complete
        // argument list. Keep the call for lookup without guessing its arity.
        let arguments = args.iter().try_fold((0, 0), |(positional, named), arg| {
            if !matches!(arg.kind, ArgKind::Value(_)) {
                None
            } else if arg.name.is_some() {
                Some((positional, named + 1))
            } else {
                Some((positional + 1, named))
            }
        });
        Call {
            arguments,
            container_candidate: None,
            this_context: if named_static {
                self.named_call_context()
            } else {
                ThisContext::Unknown
            },
            direct_method: matches!(method.kind, ExprKind::Identifier(_))
                && (named_static
                    || matches!(receiver, Receiver::Local { .. })
                    || (self.scope.method.is_some() && !self.scope.in_closure)),
            missing_on: None,
            callback_input: CallbackInput::Unknown,
            file_scope: self.scope.file_scope,
            caller: self.scope.method,
            operator,
            receiver,
            name,
            possible_names,
            line,
            column,
            lookup: Lookup::Incomplete,
        }
    }

    fn callable(&mut self, kind: &CallableCreateKind<'_, '_>, span: Span) -> Reference {
        match kind {
            CallableCreateKind::StaticMethod { class, method } => Reference::ScopedMethod(
                self.method_use(self.receiver(class), method, Operator::Scoped, &[]),
            ),
            CallableCreateKind::Method { object, method } => {
                Reference::InstanceMethod(self.method_use(
                    self.instance_receiver(object),
                    method,
                    Operator::Instance,
                    &[],
                ))
            }
            CallableCreateKind::Function(expr) => self.function_reference(expr),
            _ => {
                let (line, column) = self.map.offset_to_line_col(span.start).to_one_based();
                Reference::Dynamic { line, column }
            }
        }
    }

    fn function_reference(&self, expr: &Expr<'_, '_>) -> Reference {
        let (line, column) = self.map.offset_to_line_col(expr.span.start).to_one_based();
        let ExprKind::Name(name) = &expr.kind else {
            return Reference::Dynamic { line, column };
        };
        let pending = |name| FunctionName {
            name,
            resolution: Resolution::Incomplete,
        };
        let names = match self.names.resolve_name(name, NameContext::Function) {
            ResolvedName::Fqn(name) => vec![pending(name)],
            ResolvedName::Fallback { namespaced, global } => {
                vec![pending(namespaced), pending(global)]
            }
            _ => return Reference::Dynamic { line, column },
        };
        Reference::Function {
            names,
            line,
            column,
        }
    }

    fn class(&mut self, class: &ClassDecl<'_, '_>, span: Span) {
        self.declare(Kind::Class, class.name, span);
        if let Some(parent) = &class.extends {
            self.link(Link::Extends, parent);
        }
        // Calls and callback strings can precede their declarations.
        if let Some(owner) = self.scope.owner {
            self.parsed.types[owner].is_abstract = class.modifiers.is_abstract;
            self.parsed.types[owner].is_final = class.modifiers.is_final;
            self.instances.declare(owner, class);
            self.laravel_policy_class(owner, class);
            if class.name.is_some()
                && let Some(factories) = factories::collect(class)
            {
                self.closure_factories.insert(owner, factories);
            }
            for member in class.body.members.iter() {
                if class.name.is_some() {
                    self.collect_properties(owner, &member.kind);
                    if let ClassMemberKind::Property(p) = &member.kind {
                        self.tables.declare(owner, p);
                    }
                }
                if let ClassMemberKind::Method(method) = &member.kind
                    && let Some(name) = method.name.as_str()
                    && matches!(
                        method.modifiers.visibility,
                        Some(php_ast::Visibility::Private)
                    )
                {
                    self.parsed.types[owner]
                        .hints
                        .declare(name, !method.attributes.is_empty());
                    if !method.modifiers.is_static
                        && let Some(slot) = bindings::callable_slot(&method.params)
                    {
                        self.callback_slots
                            .entry(owner)
                            .or_default()
                            .insert(name, slot);
                    }
                }
            }
        }
        for interface in class.implements.iter() {
            self.link(Link::Implements, interface);
        }
    }
}

impl<'arena, 'src> Visitor<'arena, 'src> for Collector<'_> {
    type Break = Diagnostic;

    fn visit_block(&mut self, block: &php_ast::Block<'arena, 'src>) -> Walk {
        self.statements(&block.stmts)
    }

    fn visit_stmt(&mut self, stmt: &Stmt<'arena, 'src>) -> Walk {
        self.names.observe_stmt(stmt);
        let outer = self.scope;
        match &stmt.kind {
            StmtKind::Return(Some(value))
                if self
                    .scope
                    .owner
                    .is_some_and(|owner| self.instances.tracks(owner)) =>
            {
                self.instances.allow(value)
            }
            StmtKind::Foreach(iter) => self.table_iteration(iter),
            StmtKind::Function(function) => {
                self.scope = Scope::default();
                self.collect_bindings(&function.params, Body::Named(function.body));
                if let Some(name) = function.name.as_str() {
                    let (line, column) = self
                        .map
                        .offset_to_line_col(function.name.span.start)
                        .to_one_based();
                    self.parsed.functions.push(Function {
                        hint: (!function.attributes.is_empty())
                            .then_some(FunctionReason::Attribute),
                        function_review: None,
                        name: qualified(name, &self.names),
                        line,
                        column,
                    });
                }
            }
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
                if let Some(owner) = self.scope.owner {
                    self.parsed.types[owner].is_backed_enum = e.scalar_type.is_some();
                }
                for interface in e.implements.iter() {
                    self.link(Link::Implements, interface);
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt)?;
        self.scope = outer;
        ControlFlow::Continue(())
    }

    fn visit_expr(&mut self, expr: &Expr<'arena, 'src>) -> Walk {
        super::check_depth(self.depth, self.map, expr.span)?;
        self.depth += 1;
        let outer = self.scope;
        // Stored arrays and computed strings may later reach a callback
        // boundary outside the scan. Only gate public method name evidence.
        if let Some(review) = &mut self.class_review {
            review.computed_callback |= match &expr.kind {
                ExprKind::Array(_) | ExprKind::InterpolatedString(_) => true,
                // Escapes can hide a method name from the raw word index.
                ExprKind::String(text) => {
                    text.as_bytes().contains(&b'\\')
                        || expr.span.len() as usize != text.as_bytes().len() + 2
                }
                ExprKind::Binary(op) => op.op == BinaryOp::Concat,
                _ => false,
            };
        }
        self.expression_class(expr);
        self.observe_binding(expr);
        self.observe_table_access(expr);
        self.observe_instance(expr);
        if let Some(reflection) = self.reflected_method(expr) {
            self.parsed.reflections.push(reflection);
        }
        match &expr.kind {
            ExprKind::Include(kind, operand) => {
                let (line, column) = self.map.offset_to_line_col(expr.span.start).to_one_based();
                self.laravel_base_path(operand, "base_path", line, column);
                self.parsed.includes.push(Include {
                    context: match (self.scope.owner, self.scope.method) {
                        (Some(_), Some(position)) => Context::Method(position),
                        _ if self.scope.file_scope => Context::File,
                        _ => Context::Detached,
                    },
                    kind: match kind {
                        IncludeKind::Include => "include",
                        IncludeKind::IncludeOnce => "include_once",
                        IncludeKind::Require => "require",
                        IncludeKind::RequireOnce => "require_once",
                        _ => "unknown",
                    },
                    line,
                    column,
                    operand: include_operand(operand),
                });
            }
            ExprKind::FunctionCall(call) => {
                let callee = self.function_reference(call.name);
                self.class_function_lookup(&callee, call.name, &call.args);
                self.callback_argument(call, &callee);
                if matches!(callee, Reference::Dynamic { .. })
                    && !self.closure_calls.remove(&call.name.span.start)
                    && let Some(owner) = self.scope.owner
                {
                    self.parsed.types[owner].hints.dynamic_call(
                        self.scope.method,
                        matches!(call.name.kind, ExprKind::Variable(_))
                            && self.callable_uses.remove(&call.name.span.start),
                    );
                }
                self.parsed.function_calls.push(callee);
            }
            ExprKind::CallableCreate(callable) => {
                let reference = self.callable(&callable.kind, expr.span);
                if matches!(reference, Reference::Dynamic { .. }) {
                    self.possible_use(None);
                }
                self.parsed.references.push(reference);
            }
            ExprKind::AnonymousClass(class) => self.class(class, expr.span),
            ExprKind::Closure(closure) => {
                self.scope.in_closure = true;
                self.scope.has_this &= !closure.is_static;
                self.collect_class_callables(&closure.params, closure.body, &closure.use_vars);
                self.collect_bindings(&closure.params, Body::Closure(closure.body));
            }
            ExprKind::ArrowFunction(arrow) => {
                self.scope.in_closure = true;
                self.scope.has_this &= !arrow.is_static;
                self.collect_bindings(&arrow.params, Body::Arrow(arrow.body));
            }
            ExprKind::Assign(assign) => self.table_write(assign),
            ExprKind::Array(items) if items.len() == 2 && self.scope.owner.is_some() => {
                if self.computed_local_callback(items) {
                    self.possible_use(None);
                }
            }
            ExprKind::Binary(op) if let Some(name) = self.namespace_function(expr) => {
                self.literal_use(&name);
                // The suffix alone is not evidence for a global function.
                self.scope.consumed_literal = Some(unwrapped(op.right).span.start);
            }
            ExprKind::String(text) if self.scope.consumed_literal != Some(expr.span.start) => {
                let value = literal_name(text.as_bytes());
                self.literal_use(&value);
            }
            ExprKind::StaticMethodCall(call) => {
                self.laravel_static_route(call);
                self.laravel_gate(call);
                self.scoped_call(call.class, call.method, Operator::Scoped, &call.args)
            }
            ExprKind::StaticMethodCallDynamic(call) => {
                self.scoped_call(call.class, call.method, Operator::DynamicScoped, &call.args)
            }
            ExprKind::MethodCall(call) => {
                self.laravel_routing(call);
                self.call(call, Operator::Instance);
            }
            ExprKind::NullsafeMethodCall(call) => self.call(call, Operator::Nullsafe),
            _ => {}
        }
        visitor::walk_expr(self, expr)?;
        self.scope = outer;
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn visit_type_hint(&mut self, hint: &php_ast::TypeHint<'arena, 'src>) -> Walk {
        if let php_ast::TypeHintKind::Named(name) = &hint.kind {
            self.named_class(ClassUse::TypeHint, name);
        }
        visitor::walk_type_hint(self, hint)
    }

    fn visit_attribute(&mut self, attribute: &php_ast::Attribute<'arena, 'src>) -> Walk {
        self.parsed.attributed = true;
        self.named_class(ClassUse::Attribute, &attribute.name);
        visitor::walk_attribute(self, attribute)
    }

    fn visit_catch_clause(&mut self, catch: &php_ast::CatchClause<'arena, 'src>) -> Walk {
        for name in catch.types.iter() {
            self.named_class(ClassUse::Catch, name);
        }
        visitor::walk_catch_clause(self, catch)
    }

    fn visit_class_member(&mut self, member: &ClassMember<'arena, 'src>) -> Walk {
        let outer = self.scope;
        if let ClassMemberKind::Method(method) = &member.kind {
            if self.in_trait()
                && let Some(owner) = self.scope.owner
            {
                let hints = &mut self.parsed.types[owner].hints;
                for param in method.params.iter().filter(|p| !p.modifiers.is_empty()) {
                    hints.trait_property(param.name.as_str());
                }
            }
            self.method(method);
        }
        visitor::walk_class_member(self, member)?;
        self.scope = outer;
        ControlFlow::Continue(())
    }

    fn visit_enum_member(&mut self, member: &EnumMember<'arena, 'src>) -> Walk {
        let outer = self.scope;
        if let EnumMemberKind::Method(method) = &member.kind {
            self.method(method);
        }
        visitor::walk_enum_member(self, member)?;
        self.scope = outer;
        ControlFlow::Continue(())
    }

    fn visit_trait_use(&mut self, usage: &TraitUseDecl<'arena, 'src>) -> Walk {
        if let Some(owner) = self.scope.owner {
            for adaptation in usage.adaptations.iter() {
                let (line, column) = self
                    .map
                    .offset_to_line_col(adaptation.span.start)
                    .to_one_based();
                let rule = self.rule(&adaptation.kind).unwrap_or(Rule::Unsupported);
                self.parsed.types[owner].trait_adaptations = true;
                self.parsed.types[owner]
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
