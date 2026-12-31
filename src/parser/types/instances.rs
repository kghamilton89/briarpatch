//! A private static property can hold the receiver of a literal callback.
//! Delay linking until even methods below the callback have been visited.
use super::{
    BinaryOp, ClassDecl, ClassMemberKind, Collector, Expr, ExprKind, HashMap, HashSet, Receiver,
    unwrapped,
};
use crate::symbols::callables::CallbackValue;
use php_ast::{ArrayElementKind, AssignOp, Visibility};

#[derive(Default)]
pub(super) struct Instances {
    classes: HashMap<usize, HashMap<String, Instance>>,
    // A parent marks the exact access it consumes before walking its children.
    allowed: HashSet<(u32, u32)>,
}

#[derive(Default)]
struct Instance {
    initialized_in: Option<(u32, u32)>,
    callbacks: Vec<usize>,
}

impl Instances {
    pub(super) fn declare(&mut self, owner: usize, class: &ClassDecl<'_, '_>) {
        if !class.modifiers.is_final || class.name.is_none() {
            return;
        }
        let mut properties = HashMap::new();
        for member in class.body.members.iter() {
            match &member.kind {
                ClassMemberKind::TraitUse(_) => return,
                ClassMemberKind::Method(m) if m.by_ref => return,
                ClassMemberKind::Property(p)
                    if p.modifiers.is_static
                        && matches!(p.modifiers.visibility, Some(Visibility::Private))
                        && p.hooks.is_empty()
                        && p.default
                            .as_ref()
                            .is_none_or(|e| matches!(e.kind, ExprKind::Null))
                        && let Some(name) = p.name.as_str() =>
                {
                    properties.insert(name.to_owned(), Instance::default());
                }
                _ => {}
            }
        }
        if !properties.is_empty() {
            self.classes.insert(owner, properties);
        }
    }

    pub(super) fn tracks(&self, owner: usize) -> bool {
        !self.classes.is_empty() && self.classes.contains_key(&owner)
    }

    fn property(&mut self, owner: usize, name: &str) -> Option<&mut Instance> {
        self.classes.get_mut(&owner)?.get_mut(name)
    }

    pub(super) fn allow(&mut self, expr: &Expr<'_, '_>) {
        let expr = unwrapped(expr);
        if matches!(expr.kind, ExprKind::StaticPropertyAccess(_)) {
            self.allowed.insert((expr.span.start, expr.span.end));
        }
    }
}

impl Collector<'_> {
    fn self_property<'a>(&self, expr: &'a Expr<'_, '_>) -> Option<&'a str> {
        let ExprKind::StaticPropertyAccess(access) = &unwrapped(expr).kind else {
            return None;
        };
        let ExprKind::Identifier(name) = &access.member.kind else {
            return None;
        };
        matches!(self.receiver(access.class), Receiver::Current { .. }).then(|| name.as_str())
    }

    pub(super) fn observe_instance(&mut self, expr: &Expr<'_, '_>) {
        let Some(owner) = self.scope.owner else {
            return;
        };
        if !self.instances.tracks(owner) {
            return;
        }
        match &expr.kind {
            ExprKind::Assign(write)
                if !write.by_ref
                    && write.op == AssignOp::Assign
                    && let Some(name) = self.self_property(write.target)
                    && let ExprKind::New(new) = &unwrapped(write.value).kind
                    && matches!(self.receiver(new.class), Receiver::Current { .. })
                    && let Some(property) = self.instances.property(owner, name) =>
            {
                property.initialized_in = self.scope.method;
                self.instances.allow(write.target);
            }
            ExprKind::Binary(op)
                if matches!(op.op, BinaryOp::Identical | BinaryOp::NotIdentical) =>
            {
                self.instances.allow(op.left);
                self.instances.allow(op.right);
            }
            ExprKind::PropertyAccess(access) | ExprKind::NullsafePropertyAccess(access) => {
                self.instances.allow(access.object)
            }
            ExprKind::StaticPropertyAccess(access) => {
                if self
                    .instances
                    .allowed
                    .remove(&(expr.span.start, expr.span.end))
                    && !self.scope.in_closure
                {
                    return;
                }
                // Includes reference aliases, arguments that might be passed
                // by reference and writes through a different class spelling.
                if let ExprKind::Identifier(name) = &access.member.kind {
                    if let Some(properties) = self.instances.classes.get_mut(&owner) {
                        properties.remove(name.as_str());
                    }
                } else {
                    self.instances.classes.remove(&owner);
                }
            }
            ExprKind::StaticPropertyAccessDynamic { .. }
            | ExprKind::Include(..)
            | ExprKind::Eval(_) => {
                self.instances.classes.remove(&owner);
            }
            _ => {}
        }
    }

    pub(super) fn instance_callback(&mut self, expr: &Expr<'_, '_>, index: usize) {
        let Some(owner) = self.scope.owner else {
            return;
        };
        if self.scope.in_closure || self.scope.method.is_none() {
            return;
        }
        let ExprKind::Array(items) = &unwrapped(expr).kind else {
            return;
        };
        let [first, second] = &items[..] else { return };
        if first.key.is_some() || second.key.is_some() {
            return;
        }
        let ArrayElementKind::Value(object) = &first.kind else {
            return;
        };
        if let Some(name) = self.self_property(object)
            && let Some(property) = self.instances.property(owner, name)
        {
            if property.initialized_in == self.scope.method {
                property.callbacks.push(index);
            }
            self.instances.allow(object);
        }
    }

    pub(super) fn link_instances(&mut self) {
        for (owner, properties) in self.instances.classes.drain() {
            let Some(name) = &self.parsed.types[owner].name else {
                continue;
            };
            for (property, instance) in properties {
                for index in instance.callbacks {
                    if let CallbackValue::Method { receiver, .. } =
                        &mut self.parsed.callbacks[index].value
                    {
                        *receiver = Receiver::StaticInstance {
                            name: name.clone(),
                            property: property.clone(),
                        };
                    }
                }
            }
        }
    }
}
