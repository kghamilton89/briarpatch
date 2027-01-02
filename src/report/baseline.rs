//! An explicit, versioned record of existing violations. Scores are ceilings,
//! not part of identity, so a regression stays attached to its prior score.
use super::{Problem, Report, Status, Violation, single_line};
use crate::{engine::Exception, parser::Declarations};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

const FILE: &str = "briarpatch.baseline.json";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    entries: Vec<Allowance>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Allowance {
    symbol: String,
    rule: String,
    score: u64,
    limit: u32,
}

impl From<&Violation> for Allowance {
    fn from(finding: &Violation) -> Self {
        Self {
            symbol: finding.symbol.clone(),
            rule: finding.rule.into(),
            score: finding.score,
            limit: finding.limit,
        }
    }
}

type Index = BTreeMap<(String, String), Allowance>;

pub(super) fn validate_existing(root: &Path, exceptions: &[Exception]) -> Result<(), String> {
    match fs::symlink_metadata(root.join(FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => load(root, exceptions)
            .map(|_| ())
            .map_err(|e| format!("{FILE}: {e}")),
    }
}

fn load(root: &Path, exceptions: &[Exception]) -> Result<Index, String> {
    let path = root.join(FILE);
    if !fs::symlink_metadata(&path)
        .map_err(|e| e.to_string())?
        .is_file()
    {
        return Err("expected a regular baseline file".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if snapshot.version != VERSION {
        return Err("unsupported baseline version".into());
    }
    let mut index = Index::new();
    for entry in snapshot.entries {
        if entry.symbol.is_empty() || entry.rule.is_empty() || entry.score <= u64::from(entry.limit)
        {
            return Err("expected a named violation above its recorded limit".into());
        }
        let key = (entry.symbol.to_ascii_lowercase(), entry.rule.clone());
        if index.insert(key, entry).is_some() {
            return Err("duplicate symbol and rule in baseline".into());
        }
    }
    if let Some(overlap) = exceptions.iter().find(|e| index.contains_key(&e.key())) {
        return Err(format!(
            "remove the baseline entry for {} in {} before adding its exception",
            overlap.rule, overlap.symbol
        ));
    }
    Ok(index)
}

#[derive(Default, Serialize)]
pub(super) struct Summary {
    matched: usize,
    stale: Vec<Allowance>,
    ambiguous: Vec<Allowance>,
}

impl Summary {
    pub(super) fn write(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(out, "Baseline matches: {}", self.matched)?;
        for (kind, entries) in [("stale", &self.stale), ("ambiguous", &self.ambiguous)] {
            for entry in entries {
                writeln!(
                    out,
                    "  {kind} baseline: {} in {}",
                    single_line(&entry.rule),
                    single_line(&entry.symbol)
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub(super) struct Audit {
    pub base: String,
    pub configuration: &'static str,
    scope: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    improvements: Option<Vec<Improvement>>,
}

#[derive(Serialize)]
struct Improvement {
    path: String,
    line: u32,
    column: u32,
    symbol: String,
    rule: &'static str,
    previous_score: u64,
    score: u64,
    limit: u32,
    resolved: bool,
}

impl Audit {
    fn collect_improvements(
        current: &mut [crate::project::Entry],
        index: &mut Index,
        counts: &Declarations,
    ) -> Vec<Improvement> {
        use crate::project;
        // Compare only measurements that survived the parser's rule-specific
        // exclusions. Never infer resolution from a missing violation.
        let mut improvements = Vec::new();
        for entry in current {
            let project::Outcome::Parsed(file) = &mut entry.outcome else {
                continue;
            };
            file.findings.retain(|finding| {
                let passing = finding.score <= u64::from(finding.limit);
                let key = (finding.symbol.to_ascii_lowercase(), finding.rule.to_owned());
                if let Some(saved) = index.get(&key)
                    && counts.count(&finding.symbol) == 1
                    && saved.limit == finding.limit
                    && finding.score < saved.score
                {
                    improvements.push(Improvement {
                        path: project::relative_path(&entry.path),
                        line: finding.location.0,
                        column: finding.location.1,
                        symbol: finding.symbol.clone(),
                        rule: finding.rule,
                        previous_score: saved.score,
                        score: finding.score,
                        limit: finding.limit,
                        resolved: passing,
                    });
                    if passing {
                        index.remove(&key);
                    }
                }
                !passing
            });
        }
        improvements
    }

    pub(super) fn write_improvements(&self, out: &mut impl Write) -> io::Result<()> {
        for item in self.improvements.iter().flatten() {
            writeln!(
                out,
                "{}:{}:{}: {} {} in {} from {} to {} (limit {})",
                single_line(&item.path),
                item.line,
                item.column,
                if item.resolved {
                    "Resolved"
                } else {
                    "Improved"
                },
                item.rule,
                single_line(&item.symbol),
                item.previous_score,
                item.score,
                item.limit
            )?;
        }
        Ok(())
    }
}

impl Report {
    pub fn audit(base: &str) -> Self {
        use crate::{engine::Config, parser::Analysis, project};
        let root = Path::new(".");
        let (mut config, suggested) = match Config::scan_settings(root) {
            Ok(pair) => pair,
            Err(error) => return Self::config_error(error),
        };
        if config.limits().iter().all(|(_, limit)| limit.is_none()) {
            return Self::config_error("audit needs at least one function limit".into());
        }
        config.max_duplicate_tokens = None;
        let mut old = Declarations::for_audit();
        let (commit, entries) = match project::revision::scan(
            base,
            Analysis::Check(&config, Some(&mut old)),
            &config.exclude,
        ) {
            Ok(pair) => pair,
            Err(error) => {
                return Self::from_entries(vec![project::Entry {
                    path: "Git base".into(),
                    outcome: project::Outcome::Failed(error.to_string()),
                }]);
            }
        };
        let mut index = Index::new();
        if !entries.is_empty() {
            let mut before = Self::from_entries(entries);
            if !before.errors.is_empty() {
                for error in &mut before.errors {
                    error.path = format!("{commit}:{}", error.path);
                }
                before.findings.clear();
                return before;
            }
            // An exceeded exception must stay visible even when the score is unchanged.
            let reviewed: HashSet<_> = config.exceptions.iter().map(Exception::key).collect();
            for finding in &before.findings {
                let key = (finding.symbol.to_ascii_lowercase(), finding.rule.to_owned());
                if old.count(&finding.symbol) == 1 && !reviewed.contains(&key) {
                    index.insert(key, Allowance::from(finding));
                }
            }
        }
        let mut counts = old.audit_worktree(index.keys().map(|(name, _)| name.clone()));
        let mut current = project::scan(
            root,
            Analysis::Check(&config, Some(&mut counts)),
            &config.exclude,
            None,
        );
        // Only rekey the temporary Git comparison. Saved baselines keep
        // exact source fingerprints and never inherit these allowances.
        for (previous, edited) in counts.edited_closures(&old) {
            for (rule, _) in config.limits() {
                if let Some(saved) = index.remove(&(previous.to_owned(), rule.to_owned())) {
                    index.insert((edited.to_owned(), rule.to_owned()), saved);
                }
            }
        }
        let improvements = Audit::collect_improvements(&mut current, &mut index, &counts);
        let mut report = Self::from_entries(current);
        report.audit = Some(Audit {
            base: commit,
            configuration: if suggested {
                "suggested"
            } else {
                "briarpatch.toml"
            },
            scope: "functions",
            improvements: report.errors.is_empty().then_some(improvements),
        });
        if report.errors.is_empty() {
            report.compare(index, &counts);
            report.apply_exceptions(config.exceptions, &counts);
        }
        report
    }

    pub fn save_baseline(
        &self,
        root: &Path,
        declarations: &Declarations,
        exceptions: &[Exception],
    ) -> io::Result<Option<usize>> {
        if !self.errors.is_empty() {
            return Ok(None);
        }
        // An exceeded exception must never turn into a larger baseline allowance.
        let reviewed: HashSet<_> = exceptions.iter().map(Exception::key).collect();
        let mut entries = Vec::new();
        for finding in &self.findings {
            if finding.rule == "duplication" {
                continue;
            }
            if reviewed.contains(&(finding.symbol.to_ascii_lowercase(), finding.rule.into())) {
                continue;
            }
            if declarations.count(&finding.symbol) == 1 {
                entries.push(Allowance::from(finding));
            } else {
                eprintln!(
                    "Skipping ambiguous {} in {}",
                    finding.rule,
                    single_line(&finding.symbol)
                );
            }
        }
        entries.sort_by(|a, b| (&a.symbol, &a.rule).cmp(&(&b.symbol, &b.rule)));
        let snapshot = Snapshot {
            version: VERSION,
            entries,
        };
        let mut bytes = serde_json::to_vec_pretty(&snapshot)?;
        bytes.push(b'\n');
        File::create_new(root.join(FILE))?.write_all(&bytes)?;
        Ok(Some(snapshot.entries.len()))
    }

    pub fn apply_baseline(
        &mut self,
        root: &Path,
        declarations: &Declarations,
        exceptions: &[Exception],
    ) {
        // Partial results cannot establish uniqueness or detect stale entries.
        if !self.errors.is_empty() {
            return;
        }
        let index = match load(root, exceptions) {
            Ok(index) => index,
            Err(message) => {
                self.errors.push(Problem::new(FILE.into(), None, message));
                self.status = Status::Incomplete;
                return;
            }
        };
        self.compare(index, declarations);
    }

    fn compare(&mut self, mut index: Index, declarations: &Declarations) {
        let mut summary = Summary::default();
        self.findings.retain_mut(|finding| {
            if finding.rule == "duplication" {
                return true;
            }
            let key = (finding.symbol.to_ascii_lowercase(), finding.rule.into());
            let Some(saved) = index.get(&key) else {
                return true;
            };
            if saved.limit != finding.limit || declarations.count(&finding.symbol) != 1 {
                return true;
            }
            let ceiling = saved.score;
            index.remove(&key);
            if finding.score > ceiling {
                finding.previous_score = Some(ceiling);
                return true;
            }
            summary.matched += 1;
            false
        });
        for saved in index.into_values() {
            if declarations.count(&saved.symbol) > 1 {
                summary.ambiguous.push(saved);
            } else {
                summary.stale.push(saved);
            }
        }
        self.baseline = Some(summary);
        if self.findings.is_empty() {
            self.status = Status::Passed;
        }
    }
}
