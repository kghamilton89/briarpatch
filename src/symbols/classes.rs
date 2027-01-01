//! An opt-in search for isolated declarations in application-owned directories.
//! Every parsed PHP file can veto a candidate, including unreachable files.
mod blade;
mod public_methods;
use super::{
    Kind,
    files::{Reason, Roots},
    private::NamePattern,
};
use crate::{
    composer,
    project::{self, Entry, Outcome},
};
pub use public_methods::{Location as PublicLocation, Names as PublicNames};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use xxhash_rust::xxh3::xxh3_64;

pub(crate) const DB_FACADE: &str = r"illuminate\support\facades\db";
pub(crate) const QUERY_BUILDER: &str = r"illuminate\database\query\builder";

const CONNECTION: &str = r"illuminate\database\connection";
const MANAGER: &str = r"illuminate\database\databasemanager";

fn replaces_database(call: &super::methods::Call) -> bool {
    use super::methods::Receiver;
    let Receiver::Named { name } = &call.receiver else {
        return false;
    };
    call.name
        .iter()
        .chain(call.possible_names.iter().flat_map(|names| names.iter()))
        .any(|method| replaces_database_method(name, method))
}

fn replaces_database_method(name: &str, method: &str) -> bool {
    if name.eq_ignore_ascii_case(DB_FACADE) || name.eq_ignore_ascii_case(MANAGER) {
        [
            "swap",
            "extend",
            "macro",
            "mixin",
            "shouldReceive",
            "partialMock",
            "spy",
        ]
        .iter()
        .any(|m| method.eq_ignore_ascii_case(m))
    } else {
        name.eq_ignore_ascii_case(CONNECTION) && method.eq_ignore_ascii_case("resolverFor")
    }
}

// A test can exercise production queries while a mock is active. Only
// narrow the argument evidence, never assume that the mock is isolated.
fn test_mock(
    call: &super::methods::Call,
    file: &crate::parser::Parsed,
    path: &str,
    composer: &composer::Evidence,
) -> bool {
    use super::methods::{Receiver, ThisContext, Visibility};
    let [ty] = file.types.as_slice() else {
        return false;
    };
    let Some(name) = ty.name.as_deref() else {
        return false;
    };
    call.direct_method
        && matches!(&call.receiver, Receiver::Named { name } if name.eq_ignore_ascii_case(DB_FACADE))
        && call.name.as_deref().is_some_and(|method| {
            ["swap", "shouldReceive", "partialMock", "spy"]
                .iter()
                .any(|m| method.eq_ignore_ascii_case(m))
        })
        && matches!(&call.this_context, ThisContext::Instance(owner) if owner.eq_ignore_ascii_case(name))
        && ty.kind == Kind::Class
        && name.ends_with("Test")
        && ty.relations.iter().any(|r| {
            matches!(r.kind, super::Link::Extends)
                && matches!(
                    r.name.as_deref(),
                    Some(
                        r"PHPUnit\Framework\TestCase"
                            | r"Tests\TestCase"
                            | r"Illuminate\Foundation\Testing\TestCase"
                    )
                )
        })
        && ty.methods.iter().any(|m| {
            Some((m.line, m.column)) == call.caller
                && m.visibility == Visibility::Public
                && !m.is_static
                && m.name.starts_with("test")
        })
        && composer.development_only_class(name, path)
}

pub type Blockers = BTreeMap<&'static str, usize>;

#[derive(Default)]
struct WordCount {
    total: u8,
    outside_tests: u8,
}

#[derive(Default)]
pub struct Evidence {
    // Count the declaration itself. Any second spelling, even in a comment,
    // import, string or unrelated namespace, is enough to withhold a finding.
    words: HashMap<u64, WordCount>,
    // Probe each pair of edge lengths once per class, even for thousands
    // of generated lookups with different prefixes of the same length.
    patterns: HashMap<(usize, usize), HashSet<NamePattern>>,
    pub computed_callback: bool,
    pub dynamic_blockers: Blockers,
    pub container_calls: ContainerCalls,
    pub literal_query_reads: usize,
    pub framework: HashMap<String, usize>,
    pub known_callable_calls: usize,
    pub bounded_method_calls: usize,
    blade: BladeTemplates,
    pub lookup_blockers: Blockers,
    blade_blockers: Blockers,
}

#[derive(Default, Serialize)]
pub struct ContainerCalls {
    pub bounded: usize,
    pub unresolved: usize,
}

#[derive(Default, Serialize)]
pub struct BladeTemplates {
    pub bounded: usize,
    pub unresolved: usize,
}

#[derive(Default, Serialize)]
pub struct Review {
    pub directory: String,
    pub referenced: usize,
    pub uncertain: usize,
    pub candidates: usize,
    pub non_final: usize,
    pub public_methods: PublicNames,
    pub test_only_references: Vec<TestReferences>,
    pub container_calls: ContainerCalls,
    pub framework_calls: usize,
    pub known_callable_calls: usize,
    pub bounded_method_calls: usize,
    pub blade_templates: BladeTemplates,
    pub lookup_blockers: Blockers,
    pub blade_blockers: Blockers,
    pub dynamic_blockers: Blockers,
    pub indirect_markers: Vec<&'static str>,
    pub withheld: Vec<&'static str>,
    #[serde(skip)]
    pub locations: Vec<ClassLocation>,
}

#[derive(Serialize)]
pub struct TestReferences {
    #[serde(flatten)]
    pub declaration: ClassLocation,
    pub references: Vec<TestSite>,
}

#[derive(Serialize)]
pub struct TestSite {
    pub path: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Serialize)]
pub struct ClassLocation {
    #[serde(skip)]
    pub non_final: bool,
    pub path: String,
    pub name: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Default)]
struct References {
    // Every non-test reference adds a key. Only one explicit production
    // construction and no further non-test references leave its value true.
    sole_construction: HashMap<String, bool>,
    test_uses: HashSet<String>,
    test_declarations: HashSet<String>,
    tests: HashMap<String, Vec<TestSite>>,
}

impl References {
    fn record(&mut self, entry: &Entry, file: &crate::parser::Parsed, roots: &Roots) {
        let path = entry
            .path
            .starts_with("tests")
            .then(|| project::relative_path(&entry.path))
            .filter(|p| !roots.contains_key(p));
        if entry.path.starts_with("tests") {
            // A test double may have the same qualified name as the application type.
            self.test_declarations.extend(
                file.types
                    .iter()
                    .filter_map(|ty| ty.name.as_deref().map(str::to_ascii_lowercase)),
            );
        }
        let mut record = |name: &str, line, column, construction: bool| {
            let key = name.to_ascii_lowercase();
            if let Some(path) = &path {
                self.test_uses.insert(key.clone());
                if !self.sole_construction.contains_key(&key) {
                    self.tests.entry(key).or_default().push(TestSite {
                        path: path.clone(),
                        line,
                        column,
                    });
                }
            } else {
                // A reference elsewhere wins regardless of discovery order.
                self.tests.remove(&key);
                self.sole_construction
                    .entry(key)
                    .and_modify(|sole| *sole = false)
                    .or_insert(construction && !entry.path.starts_with("tests"));
            }
        };
        for reference in &file.class_references {
            if let Some(name) = &reference.name {
                record(
                    name,
                    reference.line,
                    reference.column,
                    matches!(reference.kind, super::ClassUse::New),
                );
            }
        }
        for relation in file.types.iter().flat_map(|ty| &ty.relations) {
            if let Some(name) = &relation.name {
                record(name, relation.line, relation.column, false);
            }
        }
    }
}

impl Review {
    pub fn total(&self) -> usize {
        self.referenced + self.uncertain + self.candidates
    }
}

impl Evidence {
    pub fn observe(&mut self, source: &str) {
        self.observe_file(source, false);
    }

    pub fn observe_file(&mut self, source: &str, test: bool) {
        for word in source.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            if !word.is_empty() {
                // Retain no arbitrary source strings. A collision can only suppress a finding.
                let key = xxh3_64(word.to_ascii_lowercase().as_bytes());
                let count = self.words.entry(key).or_default();
                count.total = count.total.saturating_add(1);
                if !test {
                    count.outside_tests = count.outside_tests.saturating_add(1);
                }
            }
        }
    }

    pub fn computed_class(&mut self, pattern: Option<NamePattern>) {
        match pattern {
            Some(pattern) => {
                self.patterns
                    .entry(pattern.lengths())
                    .or_default()
                    .insert(pattern);
            }
            None => *self.dynamic_blockers.entry("class_operand").or_default() += 1,
        }
    }

    fn possible_target(&self, name: &str) -> bool {
        if self.patterns.is_empty() {
            return false;
        }
        // PHP accepts both spellings of a runtime class name.
        let rooted = format!("\\{name}");
        self.patterns.iter().any(|(&(left, right), patterns)| {
            [name.as_bytes(), rooted.as_bytes()]
                .into_iter()
                .any(|bytes| {
                    bytes.len() >= left + right
                        && NamePattern::new(&bytes[..left], &bytes[bytes.len() - right..])
                            .is_some_and(|key| patterns.contains(&key))
                })
        })
    }

    fn indirect_markers(&self) -> Vec<&'static str> {
        // Indirect lookup can assemble the entire class name at runtime.
        [
            "reflectionclass",
            "reflectionmethod",
            "reflectionproperty",
            "reflectionattribute",
            "is_callable",
            "forward_static_call",
            "forward_static_call_array",
            "spl_autoload_call",
            "method_exists",
            "is_a",
            "is_subclass_of",
            "class_exists",
            "class_alias",
            "unserialize",
            "eval",
            "call_user_func",
            "call_user_func_array",
        ]
        .into_iter()
        .filter(|key| self.words.contains_key(&xxh3_64(key.as_bytes())))
        .collect()
    }

    pub fn review(
        mut self,
        dir: &str,
        entries: &[Entry],
        composer: &composer::Evidence,
        roots: &Roots,
    ) -> Result<Review, String> {
        let mut review = Review {
            directory: dir.into(),
            known_callable_calls: self.known_callable_calls,
            bounded_method_calls: self.bounded_method_calls,
            ..Review::default()
        };
        let mut referenced = References::default();
        let mut selected = false;
        let mut shadowed = HashSet::new();
        let mut test_override = false;
        let mut gaps = false;
        for entry in entries {
            match &entry.outcome {
                Outcome::Parsed(file) => {
                    if self.framework.contains_key(DB_FACADE) && !shadowed.contains(DB_FACADE) {
                        for call in file.calls.iter().filter(|call| replaces_database(call)) {
                            let path = project::relative_path(&entry.path);
                            if roots.contains_key(&path) || !test_mock(call, file, &path, composer)
                            {
                                shadowed.insert(DB_FACADE.to_owned());
                                break;
                            }
                            test_override = true;
                        }
                    }
                    for ty in &file.types {
                        // A local definition or subclass may change the framework contract.
                        for name in ty
                            .name
                            .iter()
                            .chain(ty.relations.iter().filter_map(|r| r.name.as_ref()))
                        {
                            let key = name.to_ascii_lowercase();
                            // DB forwards through the manager and connection before
                            // the builder handles the rest of the chain.
                            if matches!(key.as_str(), QUERY_BUILDER | CONNECTION | MANAGER) {
                                shadowed.insert(DB_FACADE.to_owned());
                            }
                            if self.framework.contains_key(&key) {
                                shadowed.insert(key);
                            }
                        }
                    }
                    selected |= entry.path.parent().is_some_and(|p| p.starts_with(dir));
                    self.computed_callback |= public_methods::indirect(file);
                    referenced.record(entry, file, roots);
                }
                Outcome::Ignored(project::BLADE) if composer.requires_laravel => {}
                Outcome::Ignored(reason) => gaps |= *reason != project::DEPENDENCY_DIR,
                _ => {}
            }
        }
        if !selected {
            return Err(
                "No parsed PHP files under --internal-classes. Check the directory and exclusions."
                    .into(),
            );
        }
        if !composer.project_psr4 {
            return Err("Internal class review requires a Composer project with production PSR-4 autoloading.".into());
        }
        if gaps {
            review
                .withheld
                .push("excluded files, symlinks or templates could contain callers");
        }
        if !roots.values().flatten().any(|r| {
            matches!(
                r,
                Reason::WebConvention
                    | Reason::Configured
                    | Reason::PhpCommand
                    | Reason::ComposerBin
            )
        }) {
            review.withheld.push("no application entry point found");
        }
        if !self.blade_blockers.is_empty() {
            review
                .withheld
                .push("unsupported Blade expressions could contain callers");
        }
        for (name, count) in &self.framework {
            if composer.requires_laravel
                && (!name.starts_with("filament\\") || composer.requires_filament)
                && !shadowed.contains(name)
            {
                if name == DB_FACADE && test_override {
                    self.container_calls.bounded += self.literal_query_reads;
                    let unresolved = count - self.literal_query_reads;
                    if unresolved > 0 {
                        self.lookup_blockers.insert("database_override", unresolved);
                    }
                } else {
                    review.framework_calls += count;
                }
            } else {
                let reason = if name == DB_FACADE && shadowed.contains(name) {
                    "database_override"
                } else {
                    "unconfirmed_framework"
                };
                *self.lookup_blockers.entry(reason).or_default() += count;
            }
        }
        self.container_calls.unresolved = self.lookup_blockers.values().sum();
        self.blade.unresolved = self.blade_blockers.values().sum();
        review.indirect_markers = self.indirect_markers();
        if !self.dynamic_blockers.is_empty()
            || self.container_calls.unresolved > 0
            || !review.indirect_markers.is_empty()
        {
            review
                .withheld
                .push("dynamic class lookup could hide callers");
        }
        review.public_methods = PublicNames::new(&self, !review.withheld.is_empty());
        let mut method_calls =
            public_methods::TestCalls::collect(entries, roots, &review.public_methods);
        for entry in entries {
            let Outcome::Parsed(file) = &entry.outcome else {
                continue;
            };
            let [ty] = file.types.as_slice() else {
                continue;
            };
            let Some(name) = &ty.name else { continue };
            let Some((_, short)) = name.rsplit_once('\\') else {
                continue;
            };
            let path = project::relative_path(&entry.path);
            if !entry.path.starts_with(dir)
                || ty.kind != Kind::Class
                || ty.is_abstract
                || file.generated
                || file.attributed
                || !file.functions.is_empty()
                || !ty.relations.is_empty()
                || !short.is_ascii()
                || roots.contains_key(&path)
                || !composer.production_matches(name, &path)
                || convention(&path, short)
                || ty.methods.iter().any(|m| {
                    m.name.starts_with("__") && !m.name.eq_ignore_ascii_case("__construct")
                })
            {
                continue;
            }
            review.non_final += usize::from(!ty.is_final);
            let words = self
                .words
                .get(&xxh3_64(short.to_ascii_lowercase().as_bytes()));
            let declaration = || ClassLocation {
                non_final: !ty.is_final,
                path: path.clone(),
                name: name.clone(),
                line: ty.line,
                column: ty.column,
            };
            let key = name.to_ascii_lowercase();
            let production = referenced.sole_construction.get(&key);
            if production.is_some() || referenced.tests.contains_key(&key) {
                // Includes named and anonymous subclasses anywhere in the scan.
                review.referenced += 1;
                if let Some(&sole) = production {
                    // One declaration and one explicit construction. Even an
                    // additional import or a comment can close this gate.
                    let direct = ty.is_final && sole && !self.possible_target(name);
                    let scope = public_methods::Scope {
                        alone: direct
                            && !referenced.test_uses.contains(&key)
                            && words.is_some_and(|w| w.total == 2),
                        production: direct
                            && !referenced.test_declarations.contains(&key)
                            && words.is_some_and(|w| w.outside_tests == 2),
                    };
                    review.public_methods.record(
                        &self,
                        &ty.methods,
                        name,
                        &path,
                        scope,
                        &mut method_calls,
                    );
                }
                if !gaps
                    && !referenced.test_declarations.contains(&key)
                    && words.is_some_and(|w| w.outside_tests == 1)
                    && !self.possible_target(name)
                    && let Some(mut references) = referenced.tests.remove(&key)
                {
                    references.sort_by(|a, b| {
                        (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column))
                    });
                    review.test_only_references.push(TestReferences {
                        declaration: declaration(),
                        references,
                    });
                }
            } else if !review.withheld.is_empty()
                || self.possible_target(name)
                || !words.is_some_and(|w| w.total == 1)
            {
                review.uncertain += 1;
            } else {
                review.candidates += 1;
                review.locations.push(declaration());
            }
        }
        review.container_calls = self.container_calls;
        review.blade_templates = self.blade;
        review.dynamic_blockers = self.dynamic_blockers;
        review.lookup_blockers = self.lookup_blockers;
        review.blade_blockers = self.blade_blockers;
        Ok(review)
    }
}

fn convention(path: &str, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "controller",
        "command",
        "listener",
        "job",
        "subscriber",
        "observer",
        "policy",
        "provider",
        "event",
        "middleware",
        "handler",
        "factory",
        "seeder",
        "component",
        "test",
        "migration",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
        || path.split('/').any(|part| {
            matches!(
                part.to_ascii_lowercase().as_str(),
                "http"
                    | "console"
                    | "controllers"
                    | "commands"
                    | "listeners"
                    | "jobs"
                    | "subscribers"
                    | "observers"
                    | "policies"
                    | "providers"
                    | "events"
                    | "middleware"
                    | "handlers"
                    | "models"
                    | "components"
                    | "tests"
                    | "database"
                    | "livewire"
                    | "filament"
            )
        })
}
