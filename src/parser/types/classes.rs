//! Record only operands in class positions. Imports alone and bare constants
//! do not establish that the importing file refers to a declaration.
use super::{
    Arg, ArgKind, BinaryOp, Call, CallableCreateKind, ClassMemberKind, ClassUse, Collector, Expr,
    ExprKind, Name, NameContext, NameResolver, Receiver, Reference, Relation, Resolution,
    ResolvedName, callbacks, identifier, name_pattern, unwrapped,
};
use php_ast::{PropertyAccessExpr, TypeHint, TypeHintKind};

impl Collector<'_> {
    pub(super) fn declared_type(&self, hint: &TypeHint<'_, '_>) -> Option<String> {
        let kind = match &hint.kind {
            TypeHintKind::Nullable(inner) => &inner.kind,
            kind => kind,
        };
        match kind {
            TypeHintKind::Named(name) => self.type_name(name),
            _ => None,
        }
    }

    pub(super) fn collect_properties(&mut self, owner: usize, member: &ClassMemberKind<'_, '_>) {
        let mut record = |name: Option<&str>, hint: Option<&TypeHint<'_, '_>>| {
            if let Some(name) = name
                && let Some(class) = hint.and_then(|ty| self.declared_type(ty))
            {
                self.property_types
                    .entry(owner)
                    .or_default()
                    .insert(name.to_owned(), class);
            }
        };
        match member {
            ClassMemberKind::Property(p) if !p.modifiers.is_static && p.hooks.is_empty() => {
                record(p.name.as_str(), p.type_hint.as_ref());
            }
            ClassMemberKind::Method(m) if m.name.or_error().eq_ignore_ascii_case("__construct") => {
                for p in m.params.iter() {
                    if !p.modifiers.is_empty() && !p.by_ref && !p.variadic && p.hooks.is_empty() {
                        record(p.name.as_str(), p.type_hint.as_ref());
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn property_receiver(
        &self,
        access: &PropertyAccessExpr<'_, '_>,
    ) -> Option<Receiver> {
        if !self.scope.has_this
            || !matches!(&unwrapped(access.object).kind, ExprKind::Variable(v) if v.as_str() == "this")
        {
            return None;
        }
        let ExprKind::Identifier(id) = &access.property.kind else {
            return None;
        };
        let properties = self.property_types.get(&self.scope.owner?)?;
        let name = properties.get(id.as_str())?.clone();
        Some(Receiver::Property { name })
    }

    pub(super) fn class_function_lookup(
        &mut self,
        callee: &Reference,
        target: &Expr<'_, '_>,
        args: &[Arg<'_, '_>],
    ) {
        let Some(review) = &mut self.class_review else {
            return;
        };
        match callee {
            Reference::Function { names, .. }
                if names.iter().any(|n| {
                    n.name.eq_ignore_ascii_case("app") || n.name.eq_ignore_ascii_case("resolve")
                }) =>
            {
                container_lookup(review, &self.names, args, None, None)
            }
            Reference::Dynamic { .. }
                if super::factories::literal(target)
                    || self.class_callable_sites.remove(&target.span.start) =>
            {
                review.known_callable_calls += 1;
            }
            Reference::Dynamic { .. } => {
                *review.dynamic_blockers.entry("function").or_default() += 1
            }
            _ => {}
        }
    }

    pub(super) fn class_method_lookup(
        &mut self,
        call: &Call,
        method: &Expr<'_, '_>,
        args: &[Arg<'_, '_>],
        query: Option<&'static str>,
    ) {
        let Some(review) = &mut self.class_review else {
            return;
        };
        let Some(name) = &call.name else {
            // Only a loop variable can supply a finite list for static::$event.
            // Keep visiting the arrow body for nested lookups and dispatch.
            let inline = matches!(call.receiver, Receiver::LateStatic)
                && matches!(unwrapped(method).kind, ExprKind::Variable(_))
                && matches!(args, [arg] if arg.name.is_none()
                    && matches!(&arg.kind, ArgKind::Value(value)
                        if matches!(unwrapped(value).kind, ExprKind::ArrowFunction(_))));
            if let Some(names) = &call.possible_names
                && (args.is_empty() || inline)
                && !super::reflects_methods(names)
                && !names.iter().any(|name| container_method(name))
            {
                for name in names.iter() {
                    // Escaped literals can hide a spelling from the raw index.
                    review.observe(name);
                }
                review.bounded_method_calls += 1;
                return;
            }
            *review.dynamic_blockers.entry("method").or_default() += 1;
            return;
        };
        if container_method(name) {
            container_lookup(review, &self.names, args, Some(call), query);
        }
    }

    pub(super) fn expression_class(&mut self, expr: &Expr<'_, '_>) {
        use ClassUse::*;
        let (kind, operand) = match &expr.kind {
            ExprKind::New(new) => (New, new.class),
            ExprKind::Binary(op) if op.op == BinaryOp::Instanceof => (Instanceof, op.right),
            ExprKind::StaticMethodCall(call) => (StaticCall, call.class),
            ExprKind::StaticMethodCallDynamic(call) => (StaticCall, call.class),
            ExprKind::CallableCreate(call) => match &call.kind {
                CallableCreateKind::StaticMethod { class, .. } => (StaticCallable, *class),
                _ => return,
            },
            ExprKind::StaticPropertyAccess(access) => (StaticProperty, access.class),
            ExprKind::StaticPropertyAccessDynamic { class, .. } => (StaticProperty, *class),
            ExprKind::ClassConstAccess(access) => {
                let kind = match &access.member.kind {
                    ExprKind::Identifier(id) if id.as_str().eq_ignore_ascii_case("class") => {
                        ClassName
                    }
                    _ => ClassConstant,
                };
                (kind, access.class)
            }
            ExprKind::ClassConstAccessDynamic { class, .. } => (ClassConstant, *class),
            _ => return,
        };
        match &operand.kind {
            ExprKind::Name(name) => self.named_class(kind, name),
            // Inline declarations have no runtime name to look up. Keep the
            // unnamed symbol reference and walk the arguments and body as usual.
            ExprKind::AnonymousClass(_) if matches!(kind, New) => {
                self.class_reference(kind, None, operand.span.start);
            }
            _ => {
                if let Some(review) = &mut self.class_review {
                    review.computed_class(name_pattern(operand));
                }
                self.class_reference(kind, None, operand.span.start);
            }
        }
    }

    pub(super) fn named_class(&mut self, kind: ClassUse, name: &Name<'_, '_>) {
        let target = self.type_name(name);
        // Keep special names unresolved in the public report. A lexical
        // new self() still gives us construction evidence for this class.
        if target.is_none()
            && matches!(kind, ClassUse::New)
            && !self.scope.in_closure
            && let Some(owner) = self.scope.owner
            && name.to_string_repr().eq_ignore_ascii_case("self")
        {
            self.parsed.types[owner].constructed = true;
        }
        self.class_reference(kind, target, name.span().start);
    }

    fn class_reference(&mut self, kind: ClassUse, name: Option<String>, offset: u32) {
        let (line, column) = self.map.offset_to_line_col(offset).to_one_based();
        self.parsed.class_references.push(Relation {
            kind,
            name,
            line,
            column,
            resolution: Resolution::Incomplete,
        });
    }
}

pub(super) fn container_method(name: &str) -> bool {
    ["get", "make", "resolve", "makeWith"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

pub(super) fn named_class_constant(names: &NameResolver, expr: &Expr<'_, '_>) -> bool {
    class_constant_name(names, expr).is_some()
}

pub(super) fn class_constant_name(names: &NameResolver, expr: &Expr<'_, '_>) -> Option<String> {
    let ExprKind::ClassConstAccess(access) = &unwrapped(expr).kind else {
        return None;
    };
    if identifier(access.member, "class")
        && let ExprKind::Name(name) = &access.class.kind
        && let ResolvedName::Fqn(name) = names.resolve_name(name, NameContext::Class)
    {
        Some(name)
    } else {
        None
    }
}

// Only a single positional argument has an unambiguous role across these APIs.
// The ordinary visitor still records named ::class uses and nested calls.
fn container_lookup(
    review: &mut crate::symbols::classes::Evidence,
    names: &NameResolver,
    args: &[Arg<'_, '_>],
    method: Option<&Call>,
    query: Option<&'static str>,
) {
    let bounded = match args {
        [] => true,
        [
            Arg {
                name: None,
                kind: ArgKind::Value(value),
                ..
            },
        ] => match &unwrapped(value).kind {
            ExprKind::ClassConstAccess(_) => named_class_constant(names, value),
            ExprKind::String(text) => {
                // A decoded class string may have no raw spelling in the word index.
                if let Some(name) = text.to_str().and_then(callbacks::qualified_literal)
                    && name.contains('\\')
                {
                    review.observe(name);
                    true
                } else {
                    false
                }
            }
            _ => false,
        },
        _ => false,
    };
    if bounded {
        review.container_calls.bounded += 1;
    } else if let Some(owner) = query
        .map(str::to_owned)
        .or_else(|| method.and_then(|call| super::laravel::data_operation(names, call, args)))
    {
        // Confirm package requirements and competing declarations after the scan.
        if owner == crate::symbols::classes::DB_FACADE && literal_columns(args, review) {
            review.literal_query_reads += 1;
        }
        *review.framework.entry(owner).or_default() += 1;
    } else {
        let kind = match method {
            None => "helper",
            Some(call) => {
                let name = call.name.as_deref().unwrap_or_default();
                match (
                    call.operator.is_scoped(),
                    name.to_ascii_lowercase().as_str(),
                ) {
                    (true, "get") => "static_get",
                    (false, "get") => "instance_get",
                    (true, "make" | "makewith") => "static_make",
                    (false, "make" | "makewith") => "instance_make",
                    _ => "method_resolve",
                }
            }
        };
        *review.lookup_blockers.entry(kind).or_default() += 1;
    }
}

// A mock can change the receiver. Keep only explicit column lists as
// bounded arguments, preserving decoded words for candidate matching.
fn literal_columns(args: &[Arg<'_, '_>], review: &mut crate::symbols::classes::Evidence) -> bool {
    let [arg] = args else { return false };
    let Some(value) = arg.value() else {
        return false;
    };
    let ExprKind::Array(items) = &unwrapped(value).kind else {
        return false;
    };
    !items.is_empty()
        && items.iter().all(|item| {
            if item.key.is_some() || !matches!(item.kind, php_ast::ArrayElementKind::Value(_)) {
                return false;
            }
            let ExprKind::String(text) = &unwrapped(item.value()).kind else {
                return false;
            };
            let Some(column) = text.to_str() else {
                return false;
            };
            if !column.is_ascii() || !column.split('.').all(callbacks::identifier) {
                return false;
            }
            review.observe(column);
            true
        })
}
