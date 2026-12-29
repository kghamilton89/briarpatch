//! Conventional Laravel command directories, limited to classes Composer
//! can load at the names Laravel derives from the application namespace.
use super::{Call, Evidence, Link, Resolution, Site, Symbol};
use crate::{
    composer,
    symbols::{Kind, Relation, TypeIndex, lookup},
};

const KERNEL: &str = "app/Console/Kernel.php";
const BASE_KERNEL: &str = r"Illuminate\Foundation\Console\Kernel";
const COMMAND: &str = r"Illuminate\Console\Command";

pub struct Command {
    pub target: usize,
    pub line: u32,
    pub column: u32,
}

impl Evidence {
    pub fn collect_commands(
        &mut self,
        composer: &composer::Evidence,
        symbols: &[Symbol],
        types: &TypeIndex,
        calls: &[Site<Call>],
    ) {
        let Some(namespace) = &composer.app_namespace else {
            return;
        };
        let mut loaders = Vec::new();
        if let Some(site) = calls.iter().find(|site| Self::builder(site)) {
            loaders.push((site.path.as_str(), site.item.line, site.item.column));
        }
        let kernel = format!(r"{namespace}Console\Kernel");
        if let Resolution::Unique { target } = lookup(types, Some(&kernel), Some(Kind::Class))
            && composer.production_matches(&kernel, KERNEL)
            && let Some((line, column)) = kernel_load(&symbols[target])
        {
            loaders.push((KERNEL, line, column));
        }
        if loaders.is_empty() {
            return;
        }

        let mut ancestry = vec![None; symbols.len()];
        for (target, symbol) in symbols.iter().enumerate() {
            let class = &symbol.declaration;
            if class.kind != Kind::Class || class.is_abstract {
                continue;
            }
            let Some(file) = symbol
                .path
                .strip_prefix("app/Console/Commands/")
                .and_then(|s| s.strip_suffix(".php"))
            else {
                continue;
            };
            let name = format!(r"{namespace}Console\Commands\{}", file.replace('/', "\\"));
            if class.name.as_ref() != Some(&name)
                || !composer.production_matches(&name, &symbol.path)
                || !matches!(
                    lookup(types, Some(&name), Some(Kind::Class)),
                    Resolution::Unique { .. }
                )
                || !extends_command(target, symbols, composer, &mut ancestry)
            {
                continue;
            }
            for &(path, line, column) in &loaders {
                self.commands.push(Site {
                    path: path.into(),
                    item: Command {
                        target,
                        line,
                        column,
                    },
                });
            }
        }
    }
}

fn kernel_load(kernel: &Symbol) -> Option<(u32, u32)> {
    let class = &kernel.declaration;
    let site = class.command_load?;
    if class.is_abstract
        || class.methods.iter().any(|method| {
            method.name.eq_ignore_ascii_case("load")
                || method.name.eq_ignore_ascii_case("commandClassFromFile")
        })
    {
        return None;
    }
    parent(kernel)?
        .name
        .as_deref()?
        .eq_ignore_ascii_case(BASE_KERNEL)
        .then_some(site)
}

fn parent(symbol: &Symbol) -> Option<&Relation<Link>> {
    symbol
        .declaration
        .relations
        .iter()
        .find(|r| matches!(r.kind, Link::Extends))
}

// A command can inherit through a shared abstract base. Mark each node
// false on entry to break cycles, then cache the result for all siblings.
fn extends_command(
    mut current: usize,
    symbols: &[Symbol],
    composer: &composer::Evidence,
    ancestry: &mut [Option<bool>],
) -> bool {
    let mut chain = Vec::new();
    let result = loop {
        if let Some(found) = ancestry[current] {
            break found;
        }
        ancestry[current] = Some(false);
        chain.push(current);
        let Some(base) = parent(&symbols[current]) else {
            break false;
        };
        let Some(name) = base.name.as_deref() else {
            break false;
        };
        if name.eq_ignore_ascii_case(COMMAND) {
            break true;
        }
        let Resolution::Unique { target } = base.resolution else {
            break false;
        };
        if !composer.production_matches(name, &symbols[target].path) {
            break false;
        }
        current = target;
    };
    for index in chain {
        ancestry[index] = Some(result);
    }
    result
}
