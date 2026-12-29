//! Collect explicit policy choices before applying Laravel's naming convention.
use super::{Collector, Expr, ExprKind, Receiver, identifier, unwrapped};
use crate::symbols::laravel::PolicyOverride;
use php_ast::{ArgKind, ClassDecl, ClassMemberKind, StaticMethodCallExpr};

const GATE: &str = r"Illuminate\Support\Facades\Gate";
const PROVIDER: &str = r"Illuminate\Foundation\Support\Providers\AuthServiceProvider";
const ATTRIBUTE: &str = r"Illuminate\Database\Eloquent\Attributes\UsePolicy";

impl Collector<'_> {
    pub(in crate::parser::types) fn laravel_gate(&mut self, call: &StaticMethodCallExpr<'_, '_>) {
        let registration = identifier(call.method, "policy");
        if !registration && !identifier(call.method, "guessPolicyNamesUsing") {
            return;
        }
        if !matches!(self.receiver(call.class), Receiver::Named { name } if name.eq_ignore_ascii_case(GATE))
        {
            return;
        }
        let choice = if registration {
            let model = call.args.iter().enumerate().find(|(i, arg)| {
                arg.name
                    .as_ref()
                    .map_or(*i == 0, |name| name.parts_slice() == ["class"])
            });
            model.and_then(|(_, arg)| match &arg.kind {
                ArgKind::Value(value) => self.policy_model(value),
                _ => None,
            })
        } else {
            None
        };
        self.parsed
            .policy_overrides
            .push(choice.unwrap_or(PolicyOverride::Unknown));
    }

    pub(in crate::parser::types) fn laravel_policy_class(
        &mut self,
        owner: usize,
        class: &ClassDecl<'_, '_>,
    ) {
        self.parsed.types[owner].has_policy_attribute = class.attributes.iter().any(|attr| {
            self.type_name(&attr.name)
                .is_some_and(|name| name.eq_ignore_ascii_case(ATTRIBUTE))
        });
        // Reuse the resolved parent name. Only auth providers give a
        // property named $policies this meaning.
        if !self.parsed.types[owner].relations.iter().any(|r| {
            matches!(r.kind, crate::symbols::Link::Extends)
                && r.name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(PROVIDER))
        }) {
            return;
        }
        for member in class.body.members.iter() {
            let ClassMemberKind::Property(property) = &member.kind else {
                continue;
            };
            if property.name.as_str() != Some("policies") {
                continue;
            }
            let Some(ExprKind::Array(items)) = property
                .default
                .as_ref()
                .map(|value| &unwrapped(value).kind)
            else {
                self.parsed.policy_overrides.push(PolicyOverride::Unknown);
                continue;
            };
            for item in items.iter() {
                let model = item.key.as_ref().and_then(|key| self.policy_model(key));
                self.parsed
                    .policy_overrides
                    .push(model.unwrap_or(PolicyOverride::Unknown));
            }
        }
    }

    fn policy_model(&self, expr: &Expr<'_, '_>) -> Option<PolicyOverride> {
        match self.callback_receiver(unwrapped(expr))? {
            Receiver::Named { name } => Some(PolicyOverride::Model(name)),
            _ => None,
        }
    }
}
