use serde::Deserialize;
use std::{fs, path::Path};

#[derive(Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub max_cognitive_complexity: Option<u32>,
    #[serde(rename = "max_if_complexity")]
    retired_limit: Option<u32>,
    pub max_function_lines: Option<u32>,
    pub max_parameters: Option<u32>,
    pub max_nesting: Option<u32>,
    pub max_cyclomatic_complexity: Option<u32>,
}

impl Config {
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("briarpatch.toml");
        let metadata = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err("expected a regular configuration file".into());
        }
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let config: Self = toml::from_str(&text).map_err(|e| e.message().to_owned())?;
        if config.retired_limit.is_some() {
            return Err("max_if_complexity was retired. Use max_cognitive_complexity and review the limit because more constructs now count.".into());
        }
        if config == Self::default() {
            return Err("configure at least one limit".into());
        }
        Ok(config)
    }
}

/// One-based line and UTF-8 byte column.
pub type Location = (u32, u32);

pub struct Finding {
    pub rule: &'static str,
    pub symbol: String,
    pub location: Location,
    pub score: u64,
    pub limit: u32,
    pub evidence: Evidence,
}

pub enum Evidence {
    Cognitive(Vec<Decision>),
    Lines { last: u32 },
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
    pub parameters: usize,
    pub cognitive: Vec<Decision>,
    pub paths: Vec<Branch>,
    pub deepest: Option<(u32, Location)>,
}

pub fn check_function(
    config: &Config,
    name: &str,
    location: Location,
    metrics: Metrics,
    findings: &mut Vec<Finding>,
) {
    let mut check = |rule, limit: Option<u32>, score: u64, evidence| {
        if let Some(limit) = limit
            && score > u64::from(limit)
        {
            findings.push(Finding {
                rule,
                symbol: name.to_owned(),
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
    check(
        "function-lines",
        config.max_function_lines,
        u64::from(metrics.last_line - location.0 + 1),
        Evidence::Lines {
            last: metrics.last_line,
        },
    );
    check(
        "parameters",
        config.max_parameters,
        metrics.parameters as u64,
        Evidence::Parameters,
    );
    if let Some((depth, deepest)) = metrics.deepest {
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
