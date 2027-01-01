use super::{Report, Status, Violation, single_line};
use crate::{engine::Exception, parser::Declarations};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{self, Write},
};

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Outcome {
    Applied { finding: Violation },
    Exceeded,
    Expired,
    Ambiguous,
    Stale,
}

#[derive(Serialize)]
pub(super) struct Review {
    #[serde(flatten)]
    exception: Exception,
    #[serde(flatten)]
    outcome: Outcome,
}

impl Review {
    pub(super) fn matches(&self, finding: &Violation) -> bool {
        self.exception.rule == finding.rule
            && self.exception.symbol.eq_ignore_ascii_case(&finding.symbol)
    }

    pub(super) fn expired(&self) -> bool {
        matches!(self.outcome, Outcome::Expired)
    }

    pub(super) fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let status = match self.outcome {
            Outcome::Applied { .. } => "applied",
            Outcome::Exceeded => "exceeded",
            Outcome::Expired => "expired",
            Outcome::Ambiguous => "ambiguous",
            Outcome::Stale => "stale",
        };
        let exception = &self.exception;
        writeln!(
            out,
            "  {status} exception: {} in {} (max {}{}): {}",
            exception.rule,
            single_line(&exception.symbol),
            exception.max_score,
            exception.until_label(),
            single_line(&exception.reason)
        )?;
        if let Outcome::Applied { finding } = &self.outcome {
            writeln!(
                out,
                "    {}:{}:{} scored {}",
                single_line(&finding.path),
                finding.line,
                finding.column,
                finding.score
            )?;
        }
        Ok(())
    }
}

impl Report {
    pub fn apply_exceptions(&mut self, exceptions: Vec<Exception>, declarations: &Declarations) {
        if exceptions.is_empty() || !self.errors.is_empty() {
            return;
        }

        // Preserve configuration order in the report. Only unique declarations
        // can use an exception, even when just one duplicate crossed the limit.
        let mut index = HashMap::new();
        for exception in exceptions {
            let outcome = match declarations.count(&exception.symbol) {
                0 => Outcome::Stale,
                1 => {
                    index.insert(exception.key(), self.exceptions.len());
                    Outcome::Stale
                }
                _ => Outcome::Ambiguous,
            };
            self.exceptions.push(Review { exception, outcome });
        }
        let now = std::time::SystemTime::now();
        for finding in std::mem::take(&mut self.findings) {
            let key = (finding.symbol.to_ascii_lowercase(), finding.rule.to_owned());
            if let Some(position) = index.get(&key) {
                let review = &mut self.exceptions[*position];
                if review.exception.expired(now) {
                    review.outcome = Outcome::Expired;
                } else if finding.score <= u64::from(review.exception.max_score) {
                    review.outcome = Outcome::Applied { finding };
                    continue;
                } else {
                    review.outcome = Outcome::Exceeded;
                }
            }
            self.findings.push(finding);
        }
        if self.findings.is_empty() {
            self.status = Status::Passed;
        }
    }
}
