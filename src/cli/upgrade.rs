//! Explicit adoption of starter settings for an existing project.
use crate::{
    command_hint,
    engine::{Config, STARTER},
};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};

pub(super) struct Plan {
    pub config: Config,
    pub original: Option<String>,
    pub additions: Vec<&'static str>,
}

impl Plan {
    pub fn read(root: &Path) -> Result<Self, String> {
        let original = Config::read_text(root)?;
        let text = original.as_deref().unwrap_or(STARTER);
        let config = Config::parse(text)?.require_limits()?;
        // Serde defaults omitted booleans to false. Check the actual TOML keys
        // so explicit false, even with quoted keys, remains a project decision.
        let keys: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let length = config.max_function_lines.is_some();
        let options = [
            (
                "ignore_promoted_constructor_parameters",
                config.max_parameters.is_some(),
            ),
            ("ignore_nested_callable_lines", length),
            ("ignore_promoted_constructor_lines", length),
            ("ignore_route_registration_lines", length),
            (
                "ignore_laravel_migration_boilerplate",
                length || config.max_duplicate_tokens.is_some(),
            ),
        ];
        let additions = options
            .into_iter()
            .filter_map(|(key, enabled)| (enabled && !keys.contains_key(key)).then_some(key))
            .collect();
        Ok(Self {
            config,
            original,
            additions,
        })
    }
}

pub(super) fn run(root: &Path, apply: bool) -> Result<(), String> {
    let plan = Plan::read(root)?;
    let command = command_hint(root);
    let Some(text) = plan.original else {
        return Err(format!("file missing. Run {command} init to create it."));
    };
    let n = plan.additions.len();
    if n == 0 {
        println!("Your settings are up to date.");
        return Ok(());
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // Place new root keys before any [table] or [[exceptions]] header.
    let (mut next, body) = match text.strip_prefix('\u{feff}') {
        Some(body) => (String::from("\u{feff}"), body),
        None => (String::new(), text.as_str()),
    };
    for key in &plan.additions {
        next.push_str(&format!("{key} = true{newline}"));
    }
    next.push_str(newline);
    next.push_str(body);
    Config::parse(&next)?.require_limits()?;
    if apply {
        replace(root, &text, &next).map_err(|e| e.to_string())?;
        println!("Updated briarpatch.toml. Review the diff and run {command} check --report-only.");
    } else {
        println!(
            "{n} new starter setting{} available\n",
            if n == 1 { "" } else { "s" }
        );
        for key in plan.additions {
            println!("  + {key} = true");
        }
        println!(
            "\nThese settings can reduce findings. Use the same Briarpatch version in CI.\nApply with {command} config upgrade --apply"
        );
    }
    Ok(())
}

// Stage a complete file alongside the original. Never truncate the project
// config, and refuse a stale plan if another command edited it during preview.
fn replace(root: &Path, original: &str, next: &str) -> std::io::Result<()> {
    let path = root.join("briarpatch.toml");
    let mut current = OpenOptions::new().read(true).write(true).open(&path)?;
    let tmp = root.join(format!(".briarpatch.toml.{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = (|| {
        file.set_permissions(current.metadata()?.permissions())?;
        file.write_all(next.as_bytes())?;
        file.sync_all()?;
        drop(file);
        current.try_lock()?;
        let mut content = String::new();
        current.read_to_string(&mut content)?;
        if content != original || !path.symlink_metadata()?.is_file() {
            return Err(std::io::Error::other(
                "configuration changed during upgrade. Retry the command.",
            ));
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
