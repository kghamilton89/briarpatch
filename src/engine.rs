use serde::Deserialize;
use std::{fs, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub max_if_complexity: u32,
}

impl Config {
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("briarpatch.toml");
        let metadata = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err("expected a regular configuration file".into());
        }
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        toml::from_str(&text).map_err(|e| e.message().to_owned())
    }
}

pub struct Finding {
    pub rule: &'static str,
    pub symbol: String,
    pub location: (u32, u32),
    pub score: u64,
    pub limit: u32,
    pub evidence: Vec<Decision>,
}

pub struct Decision {
    pub location: (u32, u32),
    pub kind: &'static str,
    pub nesting: u32,
}

impl Decision {
    pub fn points(&self) -> u64 {
        1 + u64::from(self.nesting)
    }
}

pub fn check_function(
    config: &Config,
    name: &str,
    location: (u32, u32),
    decisions: Vec<Decision>,
) -> Option<Finding> {
    let score = decisions.iter().map(Decision::points).sum::<u64>();
    let limit = config.max_if_complexity;
    (score > u64::from(limit)).then(|| Finding {
        rule: "if-complexity",
        symbol: name.to_owned(),
        location,
        score,
        limit,
        evidence: decisions,
    })
}
