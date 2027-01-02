use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub cognitive_priority: CognitivePriority,
    pub max_cognitive_complexity: Option<u32>,
    #[serde(rename = "max_if_complexity", skip_serializing)]
    retired_limit: Option<u32>,
    pub max_function_lines: Option<u32>,
    pub max_duplicate_tokens: Option<u32>,
    pub max_parameters: Option<u32>,
    #[serde(default)]
    pub ignore_promoted_constructor_parameters: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_nested_callable_lines: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_promoted_constructor_lines: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_route_registration_lines: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_laravel_migration_boilerplate: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_from_function_lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_from_duplication: Vec<String>,
    pub max_nesting: Option<u32>,
    pub max_cyclomatic_complexity: Option<u32>,
    #[serde(default, skip_serializing)]
    pub exceptions: Vec<Exception>,
    #[serde(default)]
    pub entry_points: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    pub symbol: String,
    pub rule: String,
    pub max_score: u32,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CognitivePriority {
    pub high: u32,
    pub review: u32,
    pub critical: u32,
}

impl Default for CognitivePriority {
    fn default() -> Self {
        Self {
            high: 25,
            review: 30,
            critical: 40,
        }
    }
}

impl Exception {
    pub fn key(&self) -> (String, String) {
        (self.symbol.to_ascii_lowercase(), self.rule.clone())
    }
}

pub(crate) fn named_symbol(symbol: &str) -> bool {
    fn identifier(name: &str) -> bool {
        !name.is_empty()
            && !name.as_bytes()[0].is_ascii_digit()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || !b.is_ascii())
    }
    let (owner, method) = match symbol.split_once("::") {
        Some((class, method)) => (class, Some(method)),
        None => (symbol, None),
    };
    owner.split('\\').all(identifier) && method.is_none_or(identifier)
}

pub fn exact_path(path: &str) -> bool {
    !path.contains(['\\', ':', '*', '?'])
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| matches!(part, "" | "." | ".."))
}

pub const STARTER: &str = include_str!("starter.toml");

impl Config {
    pub fn scan_settings(root: &Path) -> Result<(Self, bool), String> {
        match Self::read(root)? {
            Some(config) => Ok((config.require_limits()?, false)),
            None => toml::from_str(STARTER)
                .map(|config| (config, true))
                .map_err(|e| e.message().to_owned()),
        }
    }

    pub fn load(root: &Path) -> Result<Self, String> {
        Self::read(root)?
            .ok_or("missing briarpatch.toml")?
            .require_limits()
    }

    pub(crate) fn require_limits(self) -> Result<Self, String> {
        if self.max_duplicate_tokens.is_none()
            && self.limits().iter().all(|(_, limit)| limit.is_none())
        {
            return Err("configure at least one limit".into());
        }
        Ok(self)
    }

    pub fn read(root: &Path) -> Result<Option<Self>, String> {
        Self::read_text(root)?
            .as_deref()
            .map(Self::parse)
            .transpose()
    }

    pub fn read_text(root: &Path) -> Result<Option<String>, String> {
        let path = root.join("briarpatch.toml");
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if !metadata.is_file() {
            return Err("expected a regular configuration file".into());
        }
        fs::read_to_string(path)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        if config.retired_limit.is_some() {
            return Err("max_if_complexity was retired. Use max_cognitive_complexity and review the limit because more constructs now count.".into());
        }
        let bands = &config.cognitive_priority;
        if !(0 < bands.high && bands.high < bands.review && bands.review < bands.critical) {
            return Err("cognitive_priority requires 0 < high < review < critical".into());
        }
        config.validate_paths()?;
        config.validate_exceptions()?;
        Ok(config)
    }

    pub fn limits(&self) -> [(&'static str, Option<u32>); 5] {
        [
            ("cognitive-complexity", self.max_cognitive_complexity),
            ("cyclomatic-complexity", self.max_cyclomatic_complexity),
            ("function-lines", self.max_function_lines),
            ("nesting", self.max_nesting),
            ("parameters", self.max_parameters),
        ]
    }

    pub fn rule_exclusions(&self) -> [(&'static str, &[String]); 2] {
        [
            ("function-lines", &self.exclude_from_function_lines),
            ("duplication", &self.exclude_from_duplication),
        ]
    }

    pub fn validate_paths(&self) -> Result<(), String> {
        for (key, paths) in [
            ("exclude", &self.exclude),
            (
                "exclude_from_function_lines",
                &self.exclude_from_function_lines,
            ),
            ("exclude_from_duplication", &self.exclude_from_duplication),
        ] {
            let mut excluded = HashSet::new();
            for (index, path) in paths.iter().enumerate() {
                if !exact_path(path) {
                    return Err(format!(
                        "{key}[{index}] must be an exact project-relative file or directory using forward slashes"
                    ));
                }
                if !excluded.insert(path) {
                    return Err(format!("duplicate path at {key}[{index}]"));
                }
            }
        }
        let mut seen = HashSet::new();
        for (index, path) in self.entry_points.iter().enumerate() {
            if self
                .exclude
                .iter()
                .any(|base| Path::new(path).starts_with(base))
            {
                return Err(format!("entry_points[{index}] is excluded"));
            }
            if !exact_path(path) {
                return Err(format!(
                    "entry_points[{index}] must be an exact project-relative file path using forward slashes"
                ));
            }
            if !seen.insert(path) {
                return Err(format!("duplicate entry point at entry_points[{index}]"));
            }
        }
        Ok(())
    }

    fn validate_exceptions(&self) -> Result<(), String> {
        let limits = self.limits();
        let mut keys = HashSet::new();
        for (index, exception) in self.exceptions.iter().enumerate() {
            let error = |message: &str| format!("exception {}: {message}", index + 1);
            if exception.rule == "duplication" {
                return Err(error("exceptions cover function rules only"));
            }
            if !limits.iter().any(|(rule, _)| *rule == exception.rule) {
                return Err(error("unknown rule"));
            }
            if !named_symbol(&exception.symbol) {
                return Err(error(
                    "expected a named function or Class::method with its namespace",
                ));
            }
            if exception.reason.trim().is_empty() || exception.max_score == 0 {
                return Err(error("provide a reason and a positive max_score"));
            }
            if let Some(date) = &exception.until {
                deadline(date).map_err(error)?;
            }
            if !keys.insert(exception.key()) {
                return Err(error("duplicate symbol and rule"));
            }
        }
        Ok(())
    }
}

/// One-based line and original byte column.
pub type Location = (u32, u32);

#[derive(Serialize)]
pub struct Hotspot {
    pub kind: &'static str,
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
    pub points: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Guidance {
    EarlyReturn {
        line: u32,
        column: u32,
        nested_decisions: usize,
    },
    LoopGuard {
        line: u32,
        column: u32,
        nested_decisions: usize,
    },
    RedundantElse {
        line: u32,
        column: u32,
        exit: &'static str,
        nested_decisions: usize,
    },
}

pub struct Finding {
    pub guidance: Option<Box<Guidance>>,
    pub hotspot: Option<Box<Hotspot>>,
    pub body_ranges: Vec<std::ops::Range<Location>>,
    pub enclosing_symbol: Option<String>,
    pub rule: &'static str,
    pub symbol: String,
    pub location: Location,
    pub score: u64,
    pub limit: u32,
    pub evidence: Evidence,
}

pub enum Evidence {
    Cognitive(Vec<Decision>),
    Lines { last: u32, nested_lines: u32 },
    Parameters,
    Nesting { deepest: Location },
    Paths(Vec<Branch>),
}

pub struct Branch {
    pub location: Location,
    pub kind: &'static str,
}

pub struct Decision {
    pub location: Location,
    pub kind: &'static str,
    pub nesting: u32,
}

impl Decision {
    pub fn points(&self) -> u64 {
        1 + u64::from(self.nesting)
    }
}

#[derive(Default)]
pub struct Metrics {
    pub last_line: u32,
    pub nested_lines: u32,
    pub parameters: usize,
    pub simple_promoted_constructor: bool,
    pub cognitive: Vec<Decision>,
    pub paths: Vec<Branch>,
    pub deepest: Option<(u32, Location)>,
}

pub fn check_function(
    config: &Config,
    name: &str,
    enclosing_symbol: Option<&str>,
    location: Location,
    metrics: Metrics,
    include_passing: bool,
    findings: &mut Vec<Finding>,
) {
    let mut check = |rule, limit: Option<u32>, score: u64, evidence| {
        if let Some(limit) = limit
            && (include_passing || score > u64::from(limit))
        {
            findings.push(Finding {
                guidance: None,
                hotspot: None,
                body_ranges: Vec::new(),
                rule,
                symbol: name.to_owned(),
                enclosing_symbol: enclosing_symbol.map(str::to_owned),
                location,
                score,
                limit,
                evidence,
            });
        }
    };
    check(
        "cognitive-complexity",
        config.max_cognitive_complexity,
        metrics.cognitive.iter().map(Decision::points).sum(),
        Evidence::Cognitive(metrics.cognitive),
    );
    if !(config.ignore_promoted_constructor_lines
        && metrics.simple_promoted_constructor
        && metrics.parameters > 0)
    {
        check(
            "function-lines",
            config.max_function_lines,
            u64::from(metrics.last_line - location.0 + 1 - metrics.nested_lines),
            Evidence::Lines {
                last: metrics.last_line,
                nested_lines: metrics.nested_lines,
            },
        );
    }
    if !(config.ignore_promoted_constructor_parameters && metrics.simple_promoted_constructor) {
        check(
            "parameters",
            config.max_parameters,
            metrics.parameters as u64,
            Evidence::Parameters,
        );
    }
    if metrics.deepest.is_some() || include_passing {
        // A flat body has depth zero. No evidence is rendered for passing scores.
        let (depth, deepest) = metrics.deepest.unwrap_or((0, location));
        check(
            "nesting",
            config.max_nesting,
            u64::from(depth),
            Evidence::Nesting { deepest },
        );
    }
    check(
        "cyclomatic-complexity",
        config.max_cyclomatic_complexity,
        1 + metrics.paths.len() as u64,
        Evidence::Paths(metrics.paths),
    );
}

// Parse with TOML's Gregorian calendar validation, then count complete UTC
// days from the Unix epoch. Past dates remain valid in checked-in config.
pub fn deadline(value: &str) -> Result<std::time::SystemTime, &'static str> {
    let invalid = "until must be a calendar date in YYYY-MM-DD format";
    let parsed = value
        .parse::<toml::value::Datetime>()
        .map_err(|_| invalid)?;
    let date = parsed.date.ok_or(invalid)?;
    if date.to_string() != value || date.year == 0 {
        return Err(invalid);
    }
    let y = u64::from(date.year);
    let years = |year: u64| {
        let n = year - 1;
        365 * n + n / 4 - n / 100 + n / 400
    };
    let months = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = date.month > 2 && years(y + 1) - years(y) == 366;
    let day =
        years(y) + months[usize::from(date.month) - 1] + u64::from(leap) + u64::from(date.day) - 1;
    Ok(std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(day.saturating_sub(years(1970)) * 86400))
}

impl Exception {
    pub fn until_label(&self) -> String {
        self.until
            .as_ref()
            .map(|d| format!(", until {d} UTC"))
            .unwrap_or_default()
    }

    pub fn expired(&self, now: std::time::SystemTime) -> bool {
        self.until
            .as_ref()
            .is_some_and(|d| deadline(d).is_ok_and(|at| now >= at))
    }
}

#[test]
fn deadlines_begin_at_midnight_utc_after_leap_day() {
    use std::time::{Duration, UNIX_EPOCH};
    assert_eq!(
        deadline("1970-01-02"),
        Ok(UNIX_EPOCH + Duration::from_secs(86400))
    );
    assert_eq!(
        deadline("2000-03-01"),
        Ok(UNIX_EPOCH + Duration::from_secs(951868800))
    );
    assert!(deadline("2100-02-29").is_err());
    assert!(deadline("2030-01-01T00:00:00Z").is_err());
}
