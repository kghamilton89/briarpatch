//! Record only operands in class positions. Imports alone and bare constants
//! do not establish that the importing file refers to a declaration.
use super::{
    BinaryOp, CallableCreateKind, ClassMemberKind, ClassUse, Collector, Expr, ExprKind, Name,
    Receiver, Relation, Resolution, unwrapped,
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
            _ => {
                self.parsed.dynamic_class = true;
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
