//! Exact repeats in the project's token stream. Each PHP region starts with
//! a unique separator, so no common prefix can cross a file or HTML boundary.
use crate::engine::Location;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub struct Token {
    pub id: usize,
    pub start: Location,
    pub end: Location,
}

pub struct Group {
    pub length: usize,
    pub starts: Vec<usize>,
}

// Sort suffixes by doubling the known prefix length on each pass. Comparing
// entire suffixes directly becomes quadratic on long runs of boilerplate.
fn suffix_array(tokens: &[Token]) -> Vec<usize> {
    let n = tokens.len();
    let mut order: Vec<_> = (0..n).collect();
    let mut ranks: Vec<_> = tokens.iter().map(|t| t.id).collect();
    let mut next = vec![0; n];
    let mut width = 1;
    while width < n {
        let key = |i: usize| (ranks[i], ranks.get(i + width).copied());
        if width == 1 {
            order.sort_unstable_by_key(|&i| key(i));
        } else {
            // The previous pass already ordered the first half of each
            // prefix. Only equal ranks can change their relative order.
            for tied in order.chunk_by_mut(|&a, &b| ranks[a] == ranks[b]) {
                if tied.len() > 1 {
                    tied.sort_unstable_by_key(|&i| ranks.get(i + width).copied());
                }
            }
        }
        let mut rank = 0;
        next[order[0]] = rank;
        for pair in order.windows(2) {
            rank += usize::from(key(pair[0]) != key(pair[1]));
            next[pair[1]] = rank;
        }
        if rank + 1 == n {
            break;
        }
        std::mem::swap(&mut ranks, &mut next);
        width *= 2;
    }
    order
}

// Kasai's algorithm. Advancing one token preserves at least length - 1
// tokens of the previous match. All comparisons use exact interned IDs.
fn common_prefixes(tokens: &[Token], order: &[usize]) -> Vec<usize> {
    let mut ranks = vec![0; order.len()];
    for (rank, &start) in order.iter().enumerate() {
        ranks[start] = rank;
    }
    let mut common = vec![0; order.len()];
    let mut length = 0;
    for (i, rank) in ranks.into_iter().enumerate() {
        if rank == 0 {
            length = 0;
            continue;
        }
        let j = order[rank - 1];
        while i.max(j) + length < tokens.len() && tokens[i + length].id == tokens[j + length].id {
            length += 1;
        }
        common[rank] = length;
        length = length.saturating_sub(1);
    }
    common
}

struct Candidate {
    length: usize,
    left: usize,
    right: usize,
    first: usize,
    last: usize,
}

// Equal prefixes occupy a contiguous interval of the suffix array. Close
// each interval once, retaining the two most distant starts in source order.
// Their distance caps the length of two copies that do not overlap.
fn candidates(order: &[usize], common: &[usize], minimum: usize) -> Vec<Candidate> {
    let mut stack: Vec<Candidate> = Vec::new();
    let mut result = Vec::new();
    for right in 1..=order.len() {
        let length = common.get(right).copied().unwrap_or(0);
        let mut left = right - 1;
        let mut first = order[left];
        let mut last = first;
        while let Some(mut group) = stack.pop_if(|top| top.length > length) {
            first = first.min(group.first);
            last = last.max(group.last);
            left = group.left;
            group.right = right;
            group.first = first;
            group.last = last;
            group.length = group.length.min(last - first);
            if group.length >= minimum {
                result.push(group);
            }
        }
        if length < minimum {
            continue;
        }
        if let Some(top) = stack.last_mut().filter(|top| top.length == length) {
            top.first = top.first.min(first);
            top.last = top.last.max(last);
        } else {
            stack.push(Candidate {
                length,
                left,
                right,
                first,
                last,
            });
        }
    }
    result.sort_unstable_by_key(|c| (Reverse(c.length), c.first, Reverse(c.right - c.left)));
    result
}

pub struct Shared {
    pub block: Group,
    pub members: Vec<usize>,
}

pub fn detect(tokens: &[Token], minimum: usize, overview: bool) -> (Vec<Group>, Vec<Shared>) {
    if tokens.len() / 2 < minimum {
        return (Vec::new(), Vec::new());
    }
    let order = suffix_array(tokens);
    let common = common_prefixes(tokens, &order);
    // Only ranks with a qualifying neighbour can participate in a group.
    let mut pending: BTreeSet<_> = (0..order.len())
        .filter(|&i| common[i] >= minimum || common.get(i + 1).is_some_and(|&n| n >= minimum))
        .collect();
    let mut groups = Vec::new();
    let mut occupied = BTreeMap::new();
    for c in candidates(&order, &common, minimum) {
        let length = c.length;
        // If only one disjoint copy survives,
        // carry it into the next shorter match. This bounds repeated work
        // even for thousands of nested prefixes of the same boilerplate.
        let mut starts = Vec::new();
        while let Some(&rank) = pending.range(c.left..c.right).next() {
            pending.remove(&rank);
            let start = order[rank];
            if occupied
                .range(..start + length)
                .next_back()
                .is_none_or(|(_, &end)| end <= start)
            {
                starts.push((start, rank));
            }
        }
        starts.sort_unstable();
        let mut next = 0;
        starts.retain(|&(start, _)| {
            if start < next {
                return false;
            }
            next = start + length;
            true
        });
        if let [(_, rank)] = starts.as_slice() {
            pending.insert(*rank);
        } else if !starts.is_empty() {
            let starts: Vec<_> = starts.into_iter().map(|(start, _)| start).collect();
            for &start in &starts {
                occupied.insert(start, start + length);
            }
            groups.push(Group { length, starts });
        }
    }
    groups.sort_unstable_by_key(|group| group.starts[0]);
    let shared = if overview {
        shared_blocks(&order, &common, minimum, &groups)
    } else {
        Vec::new()
    };
    (groups, shared)
}

// Suffixes sharing at least the reporting minimum form disjoint runs.
// Take the longest prefix shared by the entire run. Never join separate
// runs through a chain of pairwise matches.
fn shared_blocks(
    order: &[usize],
    common: &[usize],
    minimum: usize,
    groups: &[Group],
) -> Vec<Shared> {
    let mut runs = Vec::new();
    let mut left = 0;
    for right in 1..=order.len() {
        if common.get(right).is_some_and(|&n| n >= minimum) {
            continue;
        }
        if right - left >= 3 {
            let length = *common[left + 1..right].iter().min().unwrap();
            runs.push((right - left, length, left));
        }
        left = right;
    }
    if runs.is_empty() {
        return Vec::new();
    }
    runs.sort_unstable_by_key(|&(count, length, left)| (Reverse(count), Reverse(length), left));
    let mut occupied = BTreeMap::new();
    for (i, g) in groups.iter().enumerate() {
        for &start in &g.starts {
            occupied.insert(start, (start + g.length, Some(i)));
        }
    }
    let mut used = vec![false; groups.len()];
    let mut result = Vec::new();
    'run: for (count, length, left) in runs {
        let mut starts = order[left..left + count].to_vec();
        starts.sort_unstable();
        if starts.windows(2).any(|w| w[0] + length > w[1]) {
            continue;
        }
        let mut members = BTreeMap::new();
        let mut extra = Vec::new();
        for &start in &starts {
            let end = start + length;
            let Some((&base, &(stop, owner))) = occupied
                .range(..end)
                .next_back()
                .filter(|(_, (stop, _))| *stop > start)
            else {
                extra.push(start);
                continue;
            };
            // Only group matches mostly explained by this exact block.
            // A partial overlap or a previously claimed copy is ambiguous.
            let Some(i) = owner else { continue 'run };
            if used[i] || start < base || end > stop || length <= groups[i].length / 2 {
                continue 'run;
            }
            *members.entry(i).or_insert(0usize) += 1;
        }
        if members.is_empty()
            || (members.len() == 1 && extra.is_empty())
            || members.iter().any(|(&i, &n)| n != groups[i].starts.len())
        {
            continue;
        }
        for &i in members.keys() {
            used[i] = true;
        }
        for start in extra {
            occupied.insert(start, (start + length, None));
        }
        result.push(Shared {
            block: Group { length, starts },
            members: members.into_keys().collect(),
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_suffixes(ids: &[usize]) {
        let tokens: Vec<_> = ids
            .iter()
            .map(|&id| Token {
                id,
                start: (1, 1),
                end: (1, 2),
            })
            .collect();
        let mut expected: Vec<_> = (0..ids.len()).collect();
        expected.sort_by_key(|&i| &ids[i..]);
        assert_eq!(suffix_array(&tokens), expected, "{ids:?}");
    }

    #[test]
    fn suffix_sort_matches_lexicographic_order() {
        for len in 0..=8 {
            for mut n in 0..3usize.pow(len) {
                let ids: Vec<_> = (0..len)
                    .map(|_| {
                        let token = [1, 29, usize::MAX][n % 3];
                        n /= 3;
                        token
                    })
                    .collect();
                assert_suffixes(&ids);
            }
        }
        // Exercise long tied prefixes, suffixes ending inside a group,
        // and changes near the beginning and end of runs.
        let mut repeated: Vec<_> = (0..1025).map(|i| i % 7).collect();
        assert_suffixes(&repeated);
        repeated[1] = 100;
        repeated[1023] = 100;
        assert_suffixes(&repeated);
        assert_suffixes(&[1; 1025]);
    }
}
