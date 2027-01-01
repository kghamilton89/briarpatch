use super::{Detail, Violation};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Serialize)]
pub(super) struct Link {
    pub finding: usize,
    pub copy: usize,
    pub other_copy: usize,
    pub other_finding: usize,
}

pub(super) fn key(f: &Violation) -> (&str, u32, u32) {
    (&f.path, f.line, f.column)
}

// Index before display filters so a single-file view can still point at
// the other implementation. Only existing complexity findings own ranges.
pub(super) fn links(findings: &[Violation]) -> HashMap<(&str, u32, u32), Link> {
    if !findings.iter().any(|f| f.rule == "duplication") {
        return HashMap::new();
    }
    let mut bodies = HashMap::new();
    for (index, f) in findings.iter().enumerate() {
        for range in &f.body_ranges {
            bodies
                .entry(f.path.as_str())
                .or_insert_with(BTreeMap::new)
                .entry(range.start)
                .or_insert((range.end, index));
        }
    }
    let mut links = HashMap::new();
    for (finding, group) in findings
        .iter()
        .enumerate()
        .filter(|(_, f)| f.rule == "duplication")
    {
        let owners = group
            .evidence
            .iter()
            .enumerate()
            .filter_map(|(copy, detail)| {
                let Detail::Copy {
                    path,
                    line,
                    column,
                    end_line,
                    end_column,
                } = detail
                else {
                    return None;
                };
                // Both edges must belong to the same callable. A copy can
                // contain a whole callback but cannot end partway through it.
                let ranges = bodies.get(path.as_str())?;
                let start = (*line, *column);
                let end = (*end_line, *end_column);
                let (_, &(left_end, left)) = ranges.range(..=start).next_back()?;
                let (_, &(right_end, right)) = ranges.range(..end).next_back()?;
                (start < left_end && end <= right_end && left == right).then_some((copy, left))
            })
            .collect::<Vec<_>>();
        let Some(&first) = owners.first() else {
            continue;
        };
        let Some(&second) = owners.iter().find(|(_, owner)| *owner != first.1) else {
            continue;
        };
        for (copy, owner) in owners {
            let (other_copy, other_finding) = if owner == first.1 { second } else { first };
            links.entry(key(&findings[owner])).or_insert(Link {
                finding,
                copy,
                other_copy,
                other_finding,
            });
        }
    }
    links
}
