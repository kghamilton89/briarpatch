mod upgrade;
use crate::{HELP, command_hint, engine::Config};
use std::{ffi::OsString, path::Path, process::ExitCode};

pub const GUIDE: &str = "https://briarpatch.dev/docs/reference/";
#[derive(Default)]
pub struct Options<'a> {
    pub top: Option<usize>,
    pub exclude: Vec<&'a str>,
    pub path: Option<&'a str>,
    pub rule: Option<&'a str>,
    pub similar: bool,
    pub verbose: bool,
    pub quiet: bool,
    pub json: bool,
}
impl<'a> Options<'a> {
    pub fn parse(args: &'a [OsString]) -> Result<Self, &'static str> {
        let mut options = Self::default();
        let mut args = args.iter().map(|arg| arg.to_str().unwrap_or_default());
        let mut formatted = false;
        let mut all = false;
        while let Some(flag) = args.next() {
            match flag {
                "--format" if !formatted => {
                    formatted = true;
                    options.json = match args.next() {
                        Some("json") => true,
                        Some("text") => false,
                        _ => return Err("Expected --format text or --format json."),
                    };
                }
                "--top" if options.top.is_none() => {
                    options.top = Some(
                        args.next()
                            .and_then(|v| v.parse().ok())
                            .filter(|n| *n > 0)
                            .ok_or("Use a positive number, for example --top 20.")?,
                    )
                }
                "--all" if options.top.is_none() => {
                    all = true;
                    options.top = Some(usize::MAX);
                }
                "--exclude" => {
                    let path = exclusion(args.next())?;
                    if !options.exclude.contains(&path) {
                        options.exclude.push(path);
                    }
                }
                "--path" if options.path.is_none() => {
                    let path = args
                        .next()
                        .ok_or("Provide a relative path, for example --path src.")?
                        .trim_end_matches('/');
                    let path = path.strip_prefix("./").unwrap_or(path);
                    if path.starts_with('-')
                        || path.contains('\\')
                        || path.split('/').any(|p| matches!(p, "" | "." | ".."))
                    {
                        return Err(
                            "Use a relative file or directory with forward slashes, for example --path src.",
                        );
                    }
                    options.path = Some(path);
                }
                "--rule" if options.rule.is_none() => {
                    options.rule = Some(
                        args.next()
                            .filter(|v| rule(v).is_some())
                            .ok_or("Unknown rule. Run briarpatch explain to list rules.")?,
                    );
                }
                "--similar" if !options.similar => options.similar = true,
                "--verbose" if !options.verbose => options.verbose = true,
                "--quiet" if !options.quiet => options.quiet = true,
                _ => return Err("Unknown or conflicting option. Run briarpatch --help."),
            }
        }
        if options.similar && options.rule.is_some() {
            return Err("Use --similar without --rule. Narrow comparisons with --path.");
        }
        if options.json && (options.quiet || options.verbose || all) {
            return Err("Omit --quiet, --verbose and --all with JSON.");
        }
        if options.json && options.similar && (options.top.is_some() || options.path.is_some()) {
            return Err("Omit --top and --path with --similar --format json.");
        }
        if options.quiet
            && (options.verbose
                || options.top.is_some()
                || options.path.is_some()
                || options.rule.is_some())
        {
            return Err("Use --quiet alone to show only errors.");
        }
        Ok(options)
    }
}

pub fn exclusion(path: Option<&str>) -> Result<&str, &'static str> {
    path.filter(|p| !p.starts_with('-') && crate::engine::exact_path(p))
        .ok_or("Use an exact project-relative path, for example --exclude build/stubs.")
}

pub fn fail(message: &str) -> ExitCode {
    eprintln!("{message}\n{GUIDE}");
    ExitCode::from(2)
}

struct Rule {
    id: &'static str,
    label: &'static str,
    detail: &'static str,
}

const RULES: &[Rule] = &[
    Rule {
        id: "cognitive-complexity",
        label: "Cognitive complexity",
        detail: "Decisions cost more inside other decisions. Two nested ifs score 1 + 2 = 3.\n  if ($ready) { if ($valid) { save(); } }\nTry a guard clause when it makes the normal path easier to follow. Keep related checks together when splitting obscures intent.\n  max_cognitive_complexity = 15\nOverview defaults label high scores from 25, prioritise review from 30 and mark critical scores from 40. Configure these under [cognitive_priority].",
    },
    Rule {
        id: "cyclomatic-complexity",
        label: "Cyclomatic complexity",
        detail: "Count the entry and each recognised branch. This function has two paths.\n  function price($vip) { if ($vip) return 5; return 10; }\nTest each branch. A direct dispatch table can be clearer than many helpers.\n  max_cyclomatic_complexity = 15",
    },
    Rule {
        id: "function-lines",
        label: "Function length",
        detail: "Count physical lines from the function name through the closing line. Include blank lines and comments. With ignore_nested_callable_lines, subtract lines strictly inside nested callables. Suggested settings also skip property-only constructors, Laravel route registration blocks and recognised migration up/down methods.\n  function label() { return 'ready'; }  // one line\nExtract independent tasks. Keep a linear sequence together when that makes it clearer.\n  max_function_lines = 80",
    },
    Rule {
        id: "nesting",
        label: "Nesting depth",
        detail: "Count the deepest level of nested control structures. This loop reaches depth two.\n  foreach ($rows as $row) { if ($row) { save($row); } }\nConsider early exits. Keep nesting when the inner work belongs to the outer case.\n  max_nesting = 4",
    },
    Rule {
        id: "parameters",
        label: "Parameters",
        detail: "Count declared parameters, including optional and variadic ones. Suggested settings skip constructors that only promote properties.\n  function save($row, $force = false) {}  // two parameters\nGroup values that travel together. Avoid breaking a public API just to lower this count.\nUse --rule parameters --verbose to inspect linked method calls.\n  max_parameters = 7",
    },
    Rule {
        id: "duplication",
        label: "Duplicate code",
        detail: "Count matching PHP tokens across disjoint copies. Whitespace and comments do not count. Suggested settings skip recognised Laravel migration up/down methods.\n  $x = trim($s);  // seven tokens\nCompare copies before extracting shared logic. Independent features can change separately.\n  max_duplicate_tokens = 99",
    },
    Rule {
        id: "missing-method",
        label: "Missing method",
        detail: "A call such as $item->save() has no matching declaration in the indexed scope. Check renames, inherited methods and dynamic dispatch. Try review --with-vendor with installed Composer dependencies.",
    },
    Rule {
        id: "laravel-action",
        label: "Laravel action",
        detail: "A registered action such as [UserController::class, 'show'] could not be resolved. Check the route and controller, including inherited methods.",
    },
    Rule {
        id: "function",
        label: "Function to review",
        detail: "No recognised caller for a named function such as function render() {}. Check public APIs, templates and framework hooks before removing it.",
    },
    Rule {
        id: "private-method",
        label: "Private method to review",
        detail: "A private method such as private function build() {} lacks a recognised entry path. Check indirect callbacks and reflection before removing it.",
    },
];

fn rule(id: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.id == id)
}
pub fn label(id: &str) -> &str {
    rule(id).map_or(id, |r| r.label)
}

fn help(command: &str) -> ExitCode {
    let (purpose, example, anchor) = match command {
        "init" => (
            "Create briarpatch.toml without overwriting. Add --functions-only to leave duplication off.",
            "init --dry-run\n  briarpatch init --exclude build/stubs --dry-run",
            "first-run",
        ),
        "config" => (
            "Show or validate settings. Preview new starter options with upgrade. Only --apply writes changes.",
            "config show\n  briarpatch config validate\n  briarpatch config upgrade\n  briarpatch config upgrade --apply",
            "upgrade-settings",
        ),
        "check" => (
            "Enforce your configured limits. Run init first. Exit 1 means violations, 2 means incomplete.",
            "check . --report-only --format json\n  briarpatch check --baseline",
            "check-results",
        ),
        "--similar" => (
            "Compare named bodies of at least 100 tokens. Review changed names, literals and small insertions. Comparisons are advisory.",
            "--similar\n  briarpatch --similar --path src --verbose\n  briarpatch --similar --format json",
            "similar-bodies",
        ),
        "defer" => (
            "Save one named function finding at its current score in briarpatch.toml. Creates starter settings if missing. The optional date restores the check at 00:00 UTC.",
            "defer src/Reader.php:12 \"Required by the interface\"\n  briarpatch defer src/Reader.php:12 \"Pending rewrite\" --rule parameters --until 2030-06-01 --dry-run",
            "defer-a-finding",
        ),
        "baseline" => (
            "Record current function limits once. Duplication is still checked project-wide.",
            "baseline .\n  briarpatch check --baseline",
            "check-results",
        ),
        "audit" => (
            "Compare function scores to HEAD or a local Git revision. Includes untracked PHP.",
            "audit --base origin/main --format json",
            "compare-changes",
        ),
        "review" => (
            "Review missing references and potential removals. Check callers before deleting code.",
            "review . --format json\n  briarpatch review . --with-vendor\n  briarpatch review . --internal-classes src/Internal",
            "review-functions-and-private-methods",
        ),
        "parse" => (
            "Inspect selected files, parsing and symbols.",
            "parse . --list\n  briarpatch parse . --symbols",
            "check-project-discovery-and-parsing",
        ),
        "explain" => (
            "List rules or explain a specific finding.",
            "explain cognitive-complexity",
            "function-health",
        ),
        _ => return fail("Unknown command. Run briarpatch --help."),
    };
    let local = command_hint(Path::new("."));
    let example = example.replace("  briarpatch ", &format!("  {local} "));
    println!("{purpose}\n\n  {local} {example}\n\n{GUIDE}#{anchor}");
    ExitCode::SUCCESS
}

pub fn guide(args: &[OsString]) -> Option<ExitCode> {
    let cmd = args.first()?.to_str()?;
    let arg = args.get(1).and_then(|v| v.to_str()).unwrap_or_default();
    if args.len() == 2 && matches!(arg, "-h" | "--help") {
        return Some(help(cmd));
    }
    let root = Path::new(".");
    match (cmd, args.len()) {
        ("--version" | "-V", 1) => println!("briarpatch {}", env!("CARGO_PKG_VERSION")),
        ("--help" | "-h" | "help", 1) => println!("{HELP}"),
        ("help", 2) => return Some(help(arg)),

        ("explain", 1) => {
            for r in RULES {
                println!("  {:24} {}", r.id, r.label);
            }
        }
        ("explain", 2) => {
            let Some(r) = rule(arg) else {
                return Some(fail("Unknown rule. Run briarpatch explain for names."));
            };
            let section = match arg {
                "duplication" => "duplication",
                "missing-method" | "function" | "private-method" | "laravel-action" => {
                    "review-functions-and-private-methods"
                }
                _ => "function-health",
            };
            println!("{}\n\n{}\n\n{GUIDE}#{section}", r.label, r.detail);
        }
        ("config", 2) if arg == "validate" => match Config::load(root) {
            Ok(_) => println!("Valid briarpatch.toml"),
            Err(e) => {
                return Some(fail(&format!(
                    "briarpatch.toml: {e}. Run {} init if the file is missing.",
                    command_hint(root)
                )));
            }
        },
        ("config", _) if arg == "upgrade" => {
            let apply = match &args[2..] {
                [] => false,
                [flag] if flag == "--apply" => true,
                [flag] if flag == "--help" || flag == "-h" => return Some(help("config")),
                _ => return Some(fail("Use config upgrade [--apply].")),
            };
            if let Err(e) = upgrade::run(root, apply) {
                return Some(fail(&format!("briarpatch.toml: {e}")));
            }
        }
        ("config", 2) if arg == "show" => match upgrade::Plan::read(root) {
            Ok(plan) => {
                let c = plan.config;
                let suggested = plan.original.is_none();
                println!(
                    "Limits from {}",
                    if suggested {
                        "suggested defaults"
                    } else {
                        "briarpatch.toml"
                    }
                );
                for (id, limit) in c
                    .limits()
                    .into_iter()
                    .chain([("duplication", c.max_duplicate_tokens)])
                {
                    println!(
                        "  {:26} {}",
                        label(id),
                        limit.map_or("off".to_owned(), |v| v.to_string())
                    );
                }
                if c.max_cognitive_complexity.is_some() {
                    let bands = &c.cognitive_priority;
                    println!(
                        "  Cognitive priority (overview only): high {}, review {}, critical {}",
                        bands.high, bands.review, bands.critical
                    );
                }
                println!(
                    "  Ignore promoted constructor parameters: {}\n  Reviewed exceptions: {}",
                    c.ignore_promoted_constructor_parameters,
                    c.exceptions.len()
                );
                for e in &c.exceptions {
                    println!(
                        "    {} · {} up to {}{} · {}",
                        crate::report::single_line(&e.symbol),
                        e.rule,
                        e.max_score,
                        e.until_label(),
                        crate::report::single_line(&e.reason)
                    );
                }
                println!(
                    "  Ignore nested callable lines: {}",
                    c.ignore_nested_callable_lines
                );
                println!(
                    "  Ignore promoted constructor lines: {}\n  Ignore route registration lines: {}\n  Ignore Laravel migration boilerplate: {}",
                    c.ignore_promoted_constructor_lines,
                    c.ignore_route_registration_lines,
                    c.ignore_laravel_migration_boilerplate
                );
                for (rule, paths) in c.rule_exclusions() {
                    for path in paths {
                        println!("  Skip {rule} in {}", crate::report::single_line(path));
                    }
                }
                println!("  Exclusions: {}", c.exclude.len());
                for path in c.exclude {
                    println!("    {}", crate::report::single_line(&path));
                }
                println!("  Entry points: {}", c.entry_points.len());
                for path in c.entry_points {
                    println!("    {}", crate::report::single_line(&path));
                }
                if !plan.additions.is_empty() {
                    println!(
                        "  Preview new starter settings with {} config upgrade",
                        command_hint(root)
                    );
                }
            }
            Err(e) => return Some(fail(&format!("briarpatch.toml: {e}"))),
        },
        ("config" | "explain", _) => {
            return Some(fail(
                "Use config show, config validate, config upgrade or explain <rule>.",
            ));
        }
        _ => return None,
    }
    Some(ExitCode::SUCCESS)
}
