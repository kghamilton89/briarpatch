//! Conventional policy names for models directly under app/Models.
use super::Evidence;
use crate::{
    composer,
    symbols::{Kind, Resolution, Symbol, TypeIndex, lookup},
};

#[derive(Clone)]
pub enum PolicyOverride {
    Model(String),
    Unknown,
}

pub struct Pair {
    pub model: usize,
    pub policy: usize,
}

impl Evidence {
    pub fn collect_policies(
        &mut self,
        composer: &composer::Evidence,
        symbols: &[Symbol],
        types: &TypeIndex,
    ) {
        let Some(namespace) = &composer.app_namespace else {
            return;
        };
        for (model, symbol) in symbols.iter().enumerate() {
            let Some(stem) = symbol
                .path
                .strip_prefix("app/Models/")
                .and_then(|path| path.strip_suffix(".php"))
                .filter(|stem| !stem.contains('/'))
            else {
                continue;
            };
            let name = format!(r"{namespace}Models\{stem}");
            if symbol.declaration.has_policy_attribute
                || !concrete(symbol, &name, composer)
                || !matches!(
                    lookup(types, Some(&name), Some(Kind::Class)),
                    Resolution::Unique { .. }
                )
            {
                continue;
            }

            // The closer namespace wins. Ambiguous or incompatible
            // declarations there leave the choice uncertain.
            for dir in [r"Models\Policies", "Policies"] {
                let name = format!(r"{namespace}{dir}\{stem}Policy");
                match lookup(types, Some(&name), Some(Kind::Class)) {
                    Resolution::NotIndexed => continue,
                    Resolution::Unique { target }
                        if concrete(&symbols[target], &name, composer) =>
                    {
                        self.policies.push(Pair {
                            model,
                            policy: target,
                        });
                    }
                    _ => {}
                }
                break;
            }
        }
    }
}

fn concrete(symbol: &Symbol, name: &str, composer: &composer::Evidence) -> bool {
    let class = &symbol.declaration;
    class.kind == Kind::Class
        && !class.is_abstract
        && class.name.as_deref() == Some(name)
        && composer.production_matches(name, &symbol.path)
}
