//! Compact an already ranked overview without renumbering copy evidence.
use super::{Finding, Group, Options, Violation};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Selection<'a> {
    path: Option<&'a str>,
    rule: Option<&'a str>,
    top: Option<usize>,
    matching_groups: usize,
    total_findings: usize,
    total_review_findings: usize,
}

pub(super) fn focus<'a>(
    options: &Options<'a>,
    groups: &mut Vec<Group<'_>>,
    findings: &mut Vec<&Violation>,
    review: &mut Vec<Finding<'_>>,
) -> Selection<'a> {
    let selection = Selection {
        path: options.path,
        rule: options.rule,
        top: options.top,
        matching_groups: groups.len(),
        total_findings: findings.len(),
        total_review_findings: review.len(),
    };
    if let Some(top) = options.top {
        groups.truncate(top);
    }

    let mut health_ids = Vec::new();
    let mut review_ids = Vec::new();
    for group in groups {
        match group {
            Group::Findings {
                findings,
                related_duplication,
                ..
            } => {
                health_ids.extend(findings);
                // The other implementation may be outside the selected path.
                if let Some(link) = related_duplication {
                    health_ids.push(&mut link.finding);
                    health_ids.push(&mut link.other_finding);
                }
            }
            Group::Review { review } => review_ids.push(review),
        }
    }
    compact(findings, health_ids);
    compact(review, review_ids);
    selection
}

// A finding can be both a selected item and another group's supporting
// evidence. Keep it once in source order and rewrite every reference to it.
fn compact<T>(items: &mut Vec<T>, indexes: Vec<&mut usize>) {
    let mut positions = vec![None; items.len()];
    for index in &indexes {
        positions[**index] = Some(0);
    }
    let mut next = 0;
    let mut slots = positions.iter_mut();
    items.retain(|_| {
        if let Some(position) = slots.next().unwrap() {
            *position = next;
            next += 1;
            true
        } else {
            false
        }
    });
    for index in indexes {
        *index = positions[*index].unwrap();
    }
}
