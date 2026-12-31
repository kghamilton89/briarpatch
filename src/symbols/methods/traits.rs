//! Adaptations apply at the importing type, never to the source declaration.
use super::{Candidate, Link, Lookup, Resolution, Search, Visibility};
use crate::symbols::Declaration;
use serde::Serialize;

#[derive(Serialize)]
pub struct Adaptation {
    pub line: u32,
    pub column: u32,
    #[serde(flatten)]
    pub rule: Rule,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Rule {
    Precedence {
        preferred: String,
        method: String,
        excluded: Vec<String>,
    },
    Alias {
        source: Option<String>,
        method: String,
        alias: Option<String>,
        visibility: Option<Visibility>,
        is_final: bool,
    },
    Unsupported,
}

// The qualifier names the directly used trait. The implementation might
// belong to a nested trait and can arrive via more than one direct import.
struct Import<'a> {
    source: &'a str,
    candidate: Candidate,
}

impl Search<'_> {
    pub(super) fn imported(
        &mut self,
        ty: &Declaration,
        name: &str,
    ) -> Result<Option<Candidate>, Lookup> {
        let mut originals = self.providers(ty, name)?;
        let mut aliases = Vec::new();
        for adaptation in &ty.adaptations {
            match &adaptation.rule {
                Rule::Unsupported => return Err(Lookup::TraitAdaptation),
                Rule::Alias {
                    source,
                    method,
                    alias: Some(alias),
                    visibility,
                    ..
                } if alias.eq_ignore_ascii_case(name) => {
                    // A qualified alias can still name an excluded method.
                    // Read the original trait exports before any exclusions.
                    let providers = self.providers(ty, method)?;
                    let index = provider(&providers, source.as_deref())?;
                    let mut candidate = providers[index].candidate;
                    if visibility.is_some() {
                        candidate.visibility_override = *visibility;
                    }
                    aliases.push(candidate);
                }
                Rule::Alias {
                    source,
                    method,
                    alias: None,
                    visibility: Some(visibility),
                    ..
                } if method.eq_ignore_ascii_case(name) => {
                    let index = provider(&originals, source.as_deref())?;
                    originals[index].candidate.visibility_override = Some(*visibility);
                }
                _ => {}
            }
        }
        // Visibility-only rules and named aliases both refer to the full
        // set of imports, regardless of where an insteadof rule is written.
        apply_precedence(ty, name, &mut originals)?;
        let mut matches = originals
            .into_iter()
            .map(|item| item.candidate)
            .chain(aliases);
        let first = matches.next();
        if matches.any(|candidate| Some(candidate) != first) {
            return Err(Lookup::Ambiguous);
        }
        Ok(first)
    }

    fn providers<'a>(
        &mut self,
        ty: &'a Declaration,
        name: &str,
    ) -> Result<Vec<Import<'a>>, Lookup> {
        let mut providers = Vec::new();
        for relation in &ty.relations {
            if !matches!(relation.kind, Link::Uses) {
                continue;
            }
            let (Resolution::Unique { target }, Some(source)) =
                (&relation.resolution, relation.name.as_deref())
            else {
                return Err(Lookup::UnresolvedRelation { parent_of: None });
            };
            match self.find(*target, name) {
                Lookup::NotFound => {}
                Lookup::Candidate(candidate) => providers.push(Import { source, candidate }),
                uncertain => return Err(uncertain),
            }
        }
        Ok(providers)
    }
}

fn provider(items: &[Import], qualifier: Option<&str>) -> Result<usize, Lookup> {
    let mut matched = items
        .iter()
        .enumerate()
        .filter(|(_, item)| qualifier.is_none_or(|q| item.source.eq_ignore_ascii_case(q)));
    let (index, _) = matched.next().ok_or(Lookup::TraitAdaptation)?;
    if matched.next().is_some() {
        return Err(Lookup::Ambiguous);
    }
    Ok(index)
}

fn apply_precedence(
    ty: &Declaration,
    name: &str,
    items: &mut Vec<Import<'_>>,
) -> Result<(), Lookup> {
    for adaptation in &ty.adaptations {
        let Rule::Precedence {
            preferred,
            method,
            excluded,
        } = &adaptation.rule
        else {
            continue;
        };
        if !method.eq_ignore_ascii_case(name) {
            continue;
        }
        provider(items, Some(preferred))?;
        for rejected in excluded {
            if preferred.eq_ignore_ascii_case(rejected) {
                return Err(Lookup::TraitAdaptation);
            }
            let index = provider(items, Some(rejected))?;
            items.remove(index);
        }
    }
    Ok(())
}
