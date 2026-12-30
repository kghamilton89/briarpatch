//! Drupal documents hooks with example functions and finds some implementations
//! by convention at runtime. Neither is evidence of a resolved function call.
use super::{
    Kind, Site, Symbol,
    callables::{Function, FunctionReason},
};
use crate::composer;

pub fn annotate(
    composer: &composer::Evidence,
    symbols: &[Symbol],
    functions: &mut [Site<Function>],
) {
    // Core can be scanned without the enclosing site's Composer metadata.
    if !composer.is_drupal && !symbols.iter().any(is_kernel) {
        return;
    }
    for site in functions {
        let function = &mut site.item;
        if function.hint.is_none() && !function.name.contains('\\') {
            function.hint = convention(&site.path, &function.name);
        }
    }
}

fn is_kernel(symbol: &Symbol) -> bool {
    matches!(
        symbol.path.as_str(),
        "core/lib/Drupal/Core/DrupalKernel.php" | "lib/Drupal/Core/DrupalKernel.php"
    ) && symbol.declaration.kind == Kind::Class
        && symbol.declaration.name.as_deref() == Some(r"Drupal\Core\DrupalKernel")
}

fn convention(path: &str, name: &str) -> Option<FunctionReason> {
    let (parent, file) = path.rsplit_once('/').unwrap_or(("", path));
    if let Some(topic) = file.strip_suffix(".api.php") {
        let example = name
            .strip_prefix("hook_")
            .or_else(|| name.strip_prefix("callback_"))?;
        return (!topic.is_empty() && !example.is_empty()).then_some(FunctionReason::DrupalExample);
    }

    let is_hook = if let Some(extension) = file.strip_suffix(".post_update.php") {
        let suffix = name.strip_prefix(extension)?;
        !extension.is_empty()
            && (suffix == "_removed_post_updates"
                || suffix
                    .strip_prefix("_post_update_")
                    .is_some_and(|update| !update.is_empty()))
    } else if file == "theme-settings.php" {
        let theme = parent.rsplit('/').next()?;
        !theme.is_empty() && name.strip_prefix(theme)? == "_form_system_theme_settings_alter"
    } else {
        false
    };
    is_hook.then_some(FunctionReason::DrupalHook)
}
