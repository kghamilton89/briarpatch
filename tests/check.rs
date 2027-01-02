use std::{
    fs,
    path::PathBuf,
    process::{self, Command, Output},
};

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("briarpatch-{name}-{}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, path: &str, content: &str) {
        fs::write(self.0.join(path), content).unwrap();
    }

    fn check(&self, expected: i32) -> Output {
        self.run(&[], expected)
    }

    fn json(&self, expected: i32) -> serde_json::Value {
        let output = self.run(&["--format", "json"], expected);
        assert!(output.stderr.is_empty(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn baseline(&self, expected: i32) -> Output {
        self.command("baseline", &[], expected)
    }

    fn against_baseline(&self, expected: i32) -> serde_json::Value {
        let output = self.run(&["--baseline", "--format", "json"], expected);
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn run(&self, args: &[&str], expected: i32) -> Output {
        self.command("check", args, expected)
    }

    fn command(&self, command: &str, args: &[&str], expected: i32) -> Output {
        let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg(command)
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        output
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn sample_project_reports_the_same_outcome_in_text_and_json() {
    let project = Project::new("acceptance");
    project.write(
        "briarpatch.toml",
        include_str!("../examples/php/briarpatch.toml"),
    );
    fs::create_dir(project.0.join("src")).unwrap();
    let path = "src/Permission.php";
    project.write(path, include_str!("../examples/php/src/Permission.php"));
    project.check(0);
    assert_eq!(
        project.json(0),
        serde_json::json!({
            "schema_version": 1, "status": "passed", "parsed": 1, "ignored": 0,
            "findings": [], "errors": []
        })
    );

    let nested = "<?php
function canPublish(bool $verified, bool $blocked): bool
{
    if ($verified) {        // +1
        if (!$blocked) {    // +1 for the decision, +1 for nesting
            return true;
        }
    }
    return false;
}
";
    project.write(path, nested);
    let output = project.check(1);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("Permission.php:2:10: cognitive-complexity in canPublish scored 3 (limit 2)")
    );
    assert!(text.contains("4:5 if +1 (1 decision, 0 nesting)"));
    assert!(text.contains("5:9 if +2 (1 decision, 1 nesting)"));
    assert_eq!(project.check(1).stdout, output.stdout);

    assert_eq!(project.run(&["--report-only"], 0).stdout, output.stdout);
    let json = project.json(1);
    let advisory = project.run(&["--format", "json", "--report-only"], 0);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&advisory.stdout).unwrap(),
        json
    );
    assert_eq!(json["status"], "violations");
    assert_eq!(
        json["findings"],
        serde_json::json!([{
            "rule": "cognitive-complexity", "path": path, "symbol": "canPublish",
            "line": 2, "column": 10, "score": 3, "limit": 2,
            "evidence": [
                {"type":"decision", "line":4, "column":5, "kind":"if", "points":1, "nesting":0},
                {"type":"decision", "line":5, "column":9, "kind":"if", "points":2, "nesting":1}
            ]
        }])
    );

    project.write("Broken.php", &nested.replace("!$blocked)", "!$blocked"));
    let mixed = project.check(2);
    assert!(mixed.stdout.starts_with(b"src/Permission.php:2:10:"));
    // The parser first detects the missing parenthesis at the next return.
    assert!(mixed.stderr.starts_with(b"Broken.php:6:13:"));
    assert!(String::from_utf8_lossy(&mixed.stdout).contains("Violations: 1"));
    let incomplete = project.json(2);
    let advisory = project.run(&["--report-only", "--format", "json"], 2);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&advisory.stdout).unwrap(),
        incomplete
    );
    assert_eq!(incomplete["status"], "incomplete");
    assert_eq!(incomplete["findings"], json["findings"]);
    assert_eq!(incomplete["errors"][0]["path"], "Broken.php");
    assert_eq!(incomplete["errors"][0]["line"], 6);
    assert_eq!(incomplete["errors"][0]["column"], 13);
}

#[test]
fn non_utf8_php_preserves_byte_columns_for_checks_copies_and_errors() {
    let project = Project::new("source-bytes");
    project.write(
        "briarpatch.toml",
        "max_cognitive_complexity = 0\nmax_duplicate_tokens = 2",
    );
    let file = project.0.join("example.php");
    fs::write(&file, b"<?php class \xa9 { function test() { if (true) {} } }\r\n/*\xff\xaa*/ function f() { if (true) {} }").unwrap();
    let report = project.json(1);
    let findings = &report["findings"];
    assert_eq!(findings[0]["column"], 26);
    assert_eq!(findings[0]["evidence"][0]["column"], 35);
    assert_eq!(findings[1]["line"], 2);
    assert_eq!(findings[1]["column"], 17);
    assert_eq!(findings[2]["rule"], "duplication");
    assert_eq!(findings[2]["evidence"][1]["end_column"], 37);

    fs::write(&file, b"<?php /*\xa9*/ echo ;").unwrap();
    assert_eq!(project.json(2)["errors"][0]["column"], 18);
    fs::write(&file, b"<?php __halt_compiler();\0\xff").unwrap();
    assert_eq!(project.json(2)["parsed"], 0);
}

#[test]
fn json_explains_incomplete_checks_before_any_file_is_parsed() {
    let project = Project::new("empty");
    let missing = project.json(2);
    assert_eq!(missing["status"], "incomplete");
    assert_eq!(missing["errors"][0]["path"], "briarpatch.toml");
    project.write("briarpatch.toml", "max_parameters = 1");
    project.write("file.blade.php", "ignored");
    let empty = project.json(2);
    assert_eq!(empty["status"], "incomplete");
    assert_eq!(empty["ignored"], 1);
    assert_eq!(empty["errors"][0]["message"], "No PHP files selected.");
}

#[test]
fn nested_scopes_have_independent_scores_in_source_order() {
    let project = Project::new("scopes");
    project.write("briarpatch.toml", "max_cognitive_complexity = 0");
    project.write(
        "Z.php",
        "<?php enum Status { function ready() { if (true) {} } }",
    );
    project.write(
        "A.php",
        "<?php
class Example {
    public function outer() {
        if (true) {
            $callback = function () { if (true) {} };
            function inner() { if (true) {} }
            if (false) {}
        } elseif (false) {} else if (true) {}
    }
}",
    );
    let stdout = String::from_utf8(project.check(1).stdout).unwrap();
    let scores: Vec<_> = stdout
        .lines()
        .filter_map(|line| {
            line.split_once("cognitive-complexity in ")
                .map(|(_, score)| score)
        })
        .collect();
    // Outer = 1 + 2 + 1 + 1. Neither nested declaration adds to it.
    assert_eq!(
        scores,
        [
            "outer scored 5 (limit 0)",
            "{closure} scored 1 (limit 0)",
            "inner scored 1 (limit 0)",
            "ready scored 1 (limit 0)",
        ]
    );
}

#[test]
fn invalid_policy_cannot_silently_disable_the_check() {
    let project = Project::new("config");
    project.write("valid.php", "<?php function f() {}");
    project.check(2);
    project.write(
        "briarpatch.toml",
        "max_if_complexity = 2\nmax_parameters = 5",
    );
    let migration = String::from_utf8(project.check(2).stderr).unwrap();
    assert!(
        migration.contains("max_if_complexity") && migration.contains("max_cognitive_complexity")
    );
    for invalid in [
        "",
        "max_cognitive_complexity = -1",
        "max_cognitive_complexity = 2.5",
        "max_cognitive_complexity = 2\ntypo = 10",
        "max_cognitive_complexity = 2\nmax_cognitive_complexity = 5",
    ] {
        project.write("briarpatch.toml", invalid);
        assert!(project.check(2).stderr.starts_with(b"briarpatch.toml:"));
    }
}

#[test]
fn function_and_method_limits_are_inclusive_and_independent() {
    let project = Project::new("function-health");
    // Five physical lines, two parameters, depth two, three paths (entry, loop, if).
    let function = "function selectRows($rows, ...$filters) {
    foreach ($rows as $row) {
        if ($row) { return $row; }
    }
}";
    project.write(
        "Rows.php",
        &format!("<?php\n{function}\nclass Rows {{\n    public {function}\n}}")
            .replace('\n', "\r\n"),
    );
    project.write(
        "briarpatch.toml",
        "max_function_lines = 5
max_parameters = 2
max_nesting = 2
max_cyclomatic_complexity = 3",
    );
    project.check(0);

    project.write(
        "briarpatch.toml",
        "max_function_lines = 4
max_parameters = 1
max_nesting = 1
max_cyclomatic_complexity = 2",
    );
    let report = String::from_utf8(project.check(1).stdout).unwrap();
    for rule in [
        "function-lines in selectRows scored 5 (limit 4)",
        "parameters in selectRows scored 2 (limit 1)",
        "nesting in selectRows scored 2 (limit 1)",
        "cyclomatic-complexity in selectRows scored 3 (limit 2)",
    ] {
        assert_eq!(report.matches(rule).count(), 2, "{report}");
    }
    assert!(report.contains("lines 2 through 6 inclusive"));
    assert!(report.contains("lines 8 through 12 inclusive"));
    assert!(report.contains("4:9 deepest control flow"));
    assert!(report.contains("Violations: 8"));
}

#[test]
fn parameter_opt_out_covers_only_empty_fully_promoted_constructors() {
    let project = Project::new("promoted");
    let source = r"<?php
class Point extends BasePoint {
    function __Construct(
        public readonly int $x,
        private int $y = 0,
    ) { /* only data */ }
}";
    project.write("Data.php", source);
    project.write("briarpatch.toml", "max_parameters = 1");
    assert_eq!(project.json(1)["findings"][0]["score"], 2);
    project.baseline(0);

    let config = "max_parameters = 1\nignore_promoted_constructor_parameters = true";
    project.write("briarpatch.toml", config);
    project.check(0);
    assert_eq!(
        project.against_baseline(0)["baseline"]["stale"][0]["rule"],
        "parameters"
    );

    project.write(
        "briarpatch.toml",
        &format!("{config}\nmax_function_lines = 2"),
    );
    let report = project.json(1);
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(report["findings"][0]["rule"], "function-lines");

    project.write("briarpatch.toml", config);
    for changed in [
        source.replace("/* only data */", "parent::__construct();"),
        source.replace("private int", "int"),
        source.replace("private int $y = 0", "private int &$y"),
        source.replace(
            "private int $y = 0",
            "public int $y { set => abs($value); }",
        ),
    ] {
        project.write("Data.php", &changed);
        let report = project.json(1);
        assert_eq!(report["findings"][0]["score"], 2, "{changed}");
    }
}

#[test]
fn path_evidence_counts_alternatives_and_short_circuits_once() {
    let project = Project::new("paths");
    project.write("briarpatch.toml", "max_cyclomatic_complexity = 10");
    project.write(
        "Route.php",
        "<?php
function route($x, $y) {
    try {
        $x ??= $y;
        if ($x && $y) { return $x ?: $y; }
        elseif ($x || $y) { return $x ?? $y; }
        switch ($x) { case 0: break; default: return 1; }
        return match ($y) { 1, 2 => true, default => false };
    } catch (Exception | Error $e) { return false; }
}",
    );
    let report = String::from_utf8(project.check(1).stdout).unwrap();
    let points: Vec<_> = report
        .lines()
        .filter_map(|line| line.trim().strip_suffix(" +1"))
        .map(|line| line.split_once(' ').unwrap().1)
        .collect();
    assert_eq!(
        points,
        [
            "entry",
            "??=",
            "if",
            "&&",
            "ternary",
            "elseif",
            "||",
            "??",
            "case",
            "match condition",
            "match condition",
            "catch"
        ]
    );
    assert!(report.contains("route scored 12"));
}

#[test]
fn nested_callables_reset_depth_and_keep_their_own_paths() {
    let project = Project::new("callables");
    project.write(
        "briarpatch.toml",
        "max_cognitive_complexity = 3
max_nesting = 2
max_parameters = 1
max_cyclomatic_complexity = 3",
    );
    project.write(
        "Inner.php",
        "<?php
function outer($items) {
    foreach ($items as $item) {
        if ($item) {
            $arrow = fn($a, $b) => $a && $b ? $a : ($b ?? 0);
            $callback = function ($a) { while ($a) { if ($a) break; } };
        }
    }
}",
    );
    let report = String::from_utf8(project.check(1).stdout).unwrap();
    assert!(
        report.contains("parameters in {arrow} scored 2"),
        "{report}"
    );
    assert!(report.contains("cyclomatic-complexity in {arrow} scored 4"));
    assert!(report.contains("Violations: 2"), "{report}");
}

#[test]
fn cognitive_points_distinguish_structural_depth_from_flat_costs() {
    let project = Project::new("cognitive");
    project.write("briarpatch.toml", "max_cognitive_complexity = 0");
    project.write(
        "Decisions.php",
        r"<?php
function handle($rows) {
    foreach ($rows as $row) {
        try {
            if ($row) { continue; }
            elseif (!$rows) { return; }
            else if ($rows) { break; }
            else { while ($row) { break 2; } }
        } catch (Exception | Error $e) {
            if ($row) { return; }
        } finally { cleanup(); }
    }
}
function choose($value) {
    switch ($value) {
        case 0: case 1: return 1;
        default: return match ($value) { 2, 3 => 2, default => $value ?: 3 };
    }
}
function flat($user) { return $user?->name ?? 'guest'; }",
    );
    let report = String::from_utf8(project.check(1).stdout).unwrap();
    // foreach 1, if 2, three alternatives 1 each, while 3, break 1,
    // catch 2 and its nested if 3. try and finally add no depth.
    assert!(report.contains("handle scored 15"), "{report}");
    assert!(report.contains("while +3 (1 decision, 2 nesting)"));
    assert!(report.contains("catch +2 (1 decision, 1 nesting)"));
    assert!(report.contains("choose scored 6")); // switch 1, match 2, ternary 3
    assert!(report.contains("Violations: 2"));

    let verbose = String::from_utf8(
        project
            .local(&["--rule", "cognitive-complexity", "--verbose"], 0)
            .stdout,
    )
    .unwrap();
    assert!(
        verbose.contains("15 = 9 decision points + 6 nesting points (40%)"),
        "{verbose}"
    );
    assert!(verbose.contains("6 = 3 decision points + 3 nesting points (50%)"));
    // The +3 ties keep source order. The first +2 wins the final place.
    assert_eq!(verbose.matches("Largest contributions").count(), 1);
    let top = verbose.split_once("Largest contributions").unwrap().1;
    assert_eq!(
        top.lines()
            .skip(1)
            .take(3)
            .map(str::trim)
            .collect::<Vec<_>>(),
        ["8:20 while +3", "10:13 if +3", "5:13 if +2"]
    );
    assert!(top.contains("catch +2 (1 decision, 1 nesting)"));
    assert!(!report.contains("decision points"));
    assert!(!String::from_utf8_lossy(&project.local(&[], 0).stdout).contains("decision points"));

    project.write("briarpatch.toml", "max_cognitive_complexity = 15");
    project.check(0);
    project.write("briarpatch.toml", "max_cognitive_complexity = 14");
    project.check(1);
}

#[test]
fn verbose_breakdown_rounds_nesting_and_separates_nested_callables() {
    let p = Project::new("breakdown");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function handle($a) {
    if ($a) {
        if ($a->active) { if ($a->ready) { save(); } }
        $callback = fn ($row) => $row ? 1 : 0;
    }
    if (!$a) { return; }
}",
    );
    // Outer decisions cost 1 + 2 + 3 + 1. The arrow starts at depth zero.
    let text = String::from_utf8(p.local(&["--verbose"], 0).stdout).unwrap();
    assert!(
        text.contains("7 = 4 decision points + 3 nesting points (43%)"),
        "{text}"
    );
    assert!(text.contains("1 = 1 decision point + 0 nesting points (0%)"));
}

#[test]
fn logical_sequences_follow_source_order_and_stop_at_expression_boundaries() {
    let project = Project::new("logical");
    project.write("briarpatch.toml", "max_cognitive_complexity = 0");
    project.write(
        "Logic.php",
        "<?php
function mixed($a, $b, $c, $d, $e) {
    return $a && ($b && $c) || $d && $e;
}
function separate($a, $b, $c) {
    return pair($a || $b, $b || $c) && !($a && $b);
}
function keywords($a, $b, $c) {
    return ($a and $b and $c) xor ($a or $b);
}",
    );
    let report = String::from_utf8(project.check(1).stdout).unwrap();
    assert!(report.contains("mixed scored 3"), "{report}");
    assert!(report.contains("separate scored 4"));
    assert!(report.contains("keywords scored 3"));
}

#[test]
fn direct_recursion_counts_once_and_respects_scope_and_receiver() {
    let project = Project::new("recursion");
    project.write("briarpatch.toml", "max_cognitive_complexity = 0");
    project.write(
        "Calls.php",
        r"<?php
namespace App;
use App\Tree as Alias;
function repeat() { REPEAT(); \App\repeat(); }
function unrelated() { \unrelated(); unrelated(...); }
class Tree extends Base {
    function walk() { $this->walk(); $this->WALK(); }
    static function descend() { self::descend(); }
    static function visit() { Alias::visit(); }
    function other($obj) {
        $obj->other(); parent::other(); Other::other(); other();
        $callback = fn() => $this->other();
    }
}",
    );
    let report = String::from_utf8(project.check(1).stdout).unwrap();
    for symbol in ["repeat", "walk", "descend", "visit"] {
        assert!(
            report.contains(&format!("in {symbol} scored 1")),
            "{report}"
        );
    }
    assert_eq!(report.matches("direct recursion +1").count(), 4, "{report}");
    assert!(report.contains("Violations: 4"));
}

#[test]
fn baseline_follows_the_symbol_and_only_accepts_the_recorded_ceiling() {
    let project = Project::new("ceilings");
    project.write("briarpatch.toml", "max_parameters = 1");
    let source = r"<?php namespace App; class A { function save($a, $b, $c) {} }";
    project.write("A.php", source);
    project.baseline(0);
    project.check(1); // The file alone never opts a project into baselining.
    fs::rename(project.0.join("A.php"), project.0.join("Moved.php")).unwrap();
    project.write("Moved.php", &source.replace("class A", "\n\nclass A"));
    assert_eq!(project.against_baseline(0)["baseline"]["matched"], 1);

    project.write("Moved.php", &source.replace(", $c", ""));
    assert_eq!(project.against_baseline(0)["baseline"]["matched"], 1);
    project.write("Moved.php", &source.replace("$c", "$c, $d"));
    let worse = project.against_baseline(1);
    assert_eq!(worse["findings"][0]["score"], 4);
    assert_eq!(worse["findings"][0]["previous_score"], 3);
    project.run(&["--baseline", "--report-only"], 0);

    project.write("Moved.php", &source.replace("class A", "class B"));
    let renamed = project.against_baseline(1);
    assert_eq!(renamed["findings"][0]["symbol"], r"App\B::save");
    assert_eq!(renamed["baseline"]["stale"][0]["symbol"], r"App\A::save");
    project.write("Moved.php", source);
    project.write("briarpatch.toml", "max_parameters = 2");
    assert_eq!(
        project.against_baseline(1)["baseline"]["stale"][0]["limit"],
        1
    );
}

#[test]
fn baseline_does_not_guess_between_duplicate_declarations_or_callbacks() {
    let project = Project::new("ambiguous");
    project.write("briarpatch.toml", "max_parameters = 1");
    let source = "<?php function named($a, $b) { return fn($x, $y) => $x + $y; }";
    project.write("Callbacks.php", source);
    project.baseline(0);
    project.write(
        "Callbacks.php",
        &source.replace("return", "$f = fn() => 0; return"),
    );
    assert_eq!(project.against_baseline(0)["baseline"]["matched"], 2);

    project.write("Copy.php", "<?php function NAMED() {}");
    let result = project.against_baseline(1);
    assert_eq!(result["baseline"]["ambiguous"][0]["symbol"], "named");
    assert_eq!(result["findings"][0]["symbol"], "named");
    project.write("Copy.php", source);
    let result = project.against_baseline(1);
    assert_eq!(result["baseline"]["ambiguous"].as_array().unwrap().len(), 2);
    assert_eq!(result["findings"].as_array().unwrap().len(), 4);
}

#[test]
fn incomplete_analysis_and_invalid_snapshots_cannot_hide_violations() {
    let project = Project::new("invalid-baseline");
    project.write("briarpatch.toml", "max_parameters = 1");
    project.write("Valid.php", "<?php function f($a, $b) {}");
    project.write("Broken.php", "<?php function (");
    let snapshot = project.0.join("briarpatch.baseline.json");
    project.baseline(2);
    assert!(!snapshot.exists());

    project.write("Broken.php", "<?php");
    project.against_baseline(2);
    project.baseline(0);
    let original = fs::read(&snapshot).unwrap();
    project.write("Broken.php", "<?php function (");
    let partial = project.against_baseline(2);
    assert_eq!(partial["findings"][0]["symbol"], "f");
    assert!(partial.get("baseline").is_none());

    project.write("Broken.php", "<?php function g($x, $y) {}");
    project.baseline(2);
    assert_eq!(fs::read(&snapshot).unwrap(), original);
    let mut invalid: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let duplicate = invalid["entries"][0].clone();
    invalid["entries"].as_array_mut().unwrap().push(duplicate);
    fs::write(&snapshot, invalid.to_string()).unwrap();
    let result = project.against_baseline(2);
    assert_eq!(result["errors"][0]["path"], "briarpatch.baseline.json");
    assert_eq!(result["findings"].as_array().unwrap().len(), 2);
    project.run(&["--report-only", "--baseline"], 2);
}

const REVIEWED: &str = r#"
max_parameters = 1

[[exceptions]]
symbol = 'App\Reader::read'
rule = "parameters"
max_score = 2
reason = "The interface requires the stream and its encoding."
"#;

#[test]
fn exception_covers_one_rule_on_one_declaration_up_to_its_ceiling() {
    let project = Project::new("reviewed");
    project.write("briarpatch.toml", REVIEWED);
    let source = r"<?php namespace App; class Reader { function read($s, $encoding) {} }";
    project.write("Reader.php", source);
    let applied = project.json(0);
    assert_eq!(applied["status"], "passed");
    assert_eq!(applied["exceptions"][0]["status"], "applied");
    assert_eq!(applied["exceptions"][0]["finding"]["score"], 2);
    assert_eq!(applied["exceptions"][0]["finding"]["path"], "Reader.php");
    assert!(String::from_utf8_lossy(&project.check(0).stdout).contains("The interface requires"));

    project.write(
        "briarpatch.toml",
        &format!("max_function_lines = 0\n{REVIEWED}"),
    );
    project.write("Other.php", &source.replace("Reader", "Other"));
    let scoped = project.json(1);
    // Both length findings and the other class's parameter finding remain active.
    let findings = scoped["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 3);
    assert_eq!(
        findings
            .iter()
            .filter(|v| v["rule"] == "function-lines")
            .count(),
        2
    );
    assert!(
        findings
            .iter()
            .any(|v| v["symbol"] == r"App\Other::read" && v["rule"] == "parameters")
    );

    project.write(
        "Reader.php",
        &source.replace("$encoding", "$encoding, $flags"),
    );
    project.baseline(0);
    let exceeded = project.against_baseline(1);
    assert_eq!(exceeded["baseline"]["matched"], 3);
    assert_eq!(exceeded["exceptions"][0]["status"], "exceeded");
    assert_eq!(exceeded["findings"][0]["score"], 3);
}

#[test]
fn incomplete_or_ambiguous_scans_never_apply_exceptions() {
    let project = Project::new("review-safety");
    project.write("briarpatch.toml", REVIEWED);
    let clean = r"<?php namespace App; class Reader { function read($s) {} }";
    project.write("Reader.php", clean);
    assert_eq!(project.json(0)["exceptions"][0]["status"], "stale");
    project.write(
        "Other.php",
        &clean.replace("read($s)", "READ($s, $encoding)"),
    );
    let ambiguous = project.json(1);
    assert_eq!(ambiguous["exceptions"][0]["status"], "ambiguous");
    assert_eq!(ambiguous["findings"][0]["score"], 2);

    project.write("Reader.php", "<?php function (");
    let partial = project.json(2);
    assert!(partial.get("exceptions").is_none());
    assert_eq!(partial["findings"][0]["score"], 2);

    project.write("Reader.php", "<?php");
    project.write("briarpatch.toml", "max_parameters = 1");
    project.baseline(0);
    project.write("briarpatch.toml", REVIEWED);
    let overlap = project.against_baseline(2);
    assert_eq!(overlap["errors"][0]["path"], "briarpatch.baseline.json");
    assert_eq!(overlap["findings"][0]["score"], 2);
}

#[test]
fn exceptions_require_an_exact_unique_target_and_an_explanation() {
    let project = Project::new("review-config");
    project.write("Reader.php", "<?php");
    for invalid in [
        REVIEWED.replace("The interface requires the stream and its encoding.", "  "),
        REVIEWED.replace("::read", "::*"),
        REVIEWED.replace("\"parameters\"", "\"parameter\""),
        REVIEWED.replace("max_score = 2", "max_score = 0"),
        format!(
            "{REVIEWED}\n[[exceptions]]\nsymbol = 'app\\reader::READ'\nrule = 'parameters'\nmax_score = 4\nreason = 'second'"
        ),
    ] {
        project.write("briarpatch.toml", &invalid);
        assert_eq!(project.json(2)["errors"][0]["path"], "briarpatch.toml");
    }
}

#[test]
fn duplication_groups_exact_ranges_and_respects_the_project_limit() {
    let project = Project::new("duplicate-ranges");
    // Seven tokens: $x, =, trim, (, $s, ), ;
    project.write("c.php", "<?php $x=trim($s);");
    project.write("b.php", "<?php\r\n  $x = /* note */ trim(\r\n$s);\r\n");
    project.write("a.php", "<?php // café\n$x = trim($s);\n");
    project.write("briarpatch.toml", "max_duplicate_tokens = 7");
    assert_eq!(project.json(0)["findings"], serde_json::json!([]));

    project.write("briarpatch.toml", "max_duplicate_tokens = 6");
    let report = project.json(1);
    assert_eq!(
        report["findings"],
        serde_json::json!([{
            "rule":"duplication","symbol":"<project>","path":"a.php","line":2,"column":1,
            "score":7,"limit":6,"evidence":[
                {"type":"copy","path":"a.php","line":2,"column":1,"end_line":2,"end_column":15},
                {"type":"copy","path":"b.php","line":2,"column":3,"end_line":3,"end_column":5},
                {"type":"copy","path":"c.php","line":1,"column":7,"end_line":1,"end_column":19}
            ]
        }])
    );
    let text = String::from_utf8(project.run(&["--report-only"], 0).stdout).unwrap();
    assert!(text.contains("duplication across 3 copies, 7 tokens (limit 6)"));
    assert!(text.contains("copy b.php:2:3-3:5"));
    project.baseline(0);
    assert_eq!(project.against_baseline(1)["findings"], report["findings"]);
    project.write("broken.php", "<?php if (");
    let partial = project.json(2);
    assert_eq!(partial["findings"], report["findings"]);
    assert_eq!(partial["status"], "incomplete");
}

#[test]
fn duplication_preserves_literals_names_and_php_boundaries() {
    let project = Project::new("duplicate-boundaries");
    project.write("briarpatch.toml", "max_duplicate_tokens = 7");
    project.write("a.php", "<?php $x = 'hello world'; $y = 1;");
    project.write("b.php", "<?php $x = 'hello  world'; $y = 1;");
    project.write("c.php", "<?php $x = 'hello world'; $z = 1;");
    project.write("d.php", "<?php $x = 'hello world'; ?>html<?php $y = 1;");
    project.write(
        "e.php",
        "<?php __halt_compiler(); $x = 'hello world'; $y = 1;",
    );
    project.write("f.php", "<?php $x = 'hello world';");
    project.write("g.php", "<?php $y = 1;");
    project.check(0);
    project.write("g.php", "<?php $x = 'hello world'; $y = 1;");
    assert_eq!(project.json(1)["findings"][0]["score"], 8);
}

#[test]
fn duplication_stops_at_imports_but_counts_trait_and_closure_uses() {
    let project = Project::new("duplicate-imports");
    project.write("briarpatch.toml", "max_duplicate_tokens = 6");
    let imports = r"use Lib\{Alpha, Beta as B, function run, const FLAG};
use function Lib\format;
use const Lib\VERSION;";
    // Neither four-token assignment reaches seven tokens on its own.
    for name in ["A", "B"] {
        project.write(
            &format!("{name}.php"),
            &format!("<?php namespace {name};\n$x = 1;\n{imports}\n$y = 2;"),
        );
    }
    project.check(0);

    for name in ["A", "B"] {
        project.write(
            &format!("{name}.php"),
            &format!("<?php namespace {name} {{\n{imports}\n$x = trim($s);\n}}"),
        );
    }
    let report = project.json(1);
    let groups = report["findings"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["line"], 5);
    assert_eq!(groups[0]["column"], 1);
    assert_eq!(groups[0]["score"], 8); // Includes the namespace's closing brace.

    for body in [
        "class NAME { use First, Second, Third; }",
        "$NAME = function () use ($x, $y, $z) {};",
    ] {
        for name in ["A", "B"] {
            project.write(
                &format!("{name}.php"),
                &format!("<?php {}", body.replace("NAME", name)),
            );
        }
        project.check(1);
    }
}

#[test]
fn duplication_prefers_long_disjoint_copies_within_and_between_files() {
    let project = Project::new("duplicate-overlap");
    project.write("briarpatch.toml", "max_duplicate_tokens = 7");
    let repeat = |n| format!("<?php {}", "$x += 1; ".repeat(n));
    project.write("a.php", &repeat(3));
    project.check(0); // Two eight-token windows would overlap.
    project.write("a.php", &repeat(4));
    let report = project.json(1);
    assert_eq!(report["findings"][0]["score"], 8);
    assert_eq!(report["findings"][0]["evidence"][1]["column"], 25);

    for (name, n) in [("b.php", 5), ("c.php", 6), ("d.php", 7)] {
        project.write(name, &repeat(n));
    }
    let report = project.json(1);
    let groups = report["findings"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["score"], 16);
    assert_eq!(groups[1]["score"], 24);
}

#[test]
fn explicit_entry_points_do_not_enable_or_disable_health_checks() {
    let project = Project::new("entry-policy");
    project.write("route.php", "<?php function render($value) {}");
    project.write("briarpatch.toml", "entry_points = ['route.php']");
    project.check(2);
    project.baseline(2);
    project.write(
        "briarpatch.toml",
        "entry_points = ['route.php']\nmax_parameters = 0",
    );
    assert_eq!(project.json(1)["findings"][0]["rule"], "parameters");
    project.baseline(0);
    project.against_baseline(0);
}

impl Project {
    fn local(&self, args: &[&str], code: i32) -> Output {
        let result = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        result
    }
    fn local_json(&self, args: &[&str], code: i32) -> serde_json::Value {
        let mut flags = args.to_vec();
        flags.extend(["--format", "json"]);
        serde_json::from_slice(&self.local(&flags, code).stdout).unwrap()
    }
    fn git(&self, args: &[&str]) {
        let result = Command::new("git")
            .current_dir(&self.0)
            .args([
                "-c",
                "user.name=Briarpatch Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=disabled-hooks",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
}

#[test]
fn first_run_is_read_only_and_matches_the_adopted_policy() {
    let project = Project::new("first-run");
    let source = format!(
        "<?php function example($a,$b,$c,$d,$e,$f,$g,$h) {{ {} }}",
        "if ($a) { $a++; } ".repeat(18)
    );
    project.write("a.php", &source);
    let first = project.local_json(&[], 0);
    assert_eq!(first["configuration"], "suggested");
    assert_eq!(first["status"], "complete");
    assert_eq!(first["settings"]["max_duplicate_tokens"], 99);
    assert_eq!(
        first["findings"][first["start_here"].as_u64().unwrap() as usize]["rule"],
        "cognitive-complexity"
    );
    assert_eq!(first["review"], project.local_json(&["review"], 0));
    assert_eq!(first["review"]["findings"][0]["name"], "example");
    let text = String::from_utf8(project.local(&[], 0).stdout).unwrap();
    assert!(text.contains("Start here") && text.contains("briarpatch init"));
    assert_eq!(fs::read_dir(&project.0).unwrap().count(), 1);
    project.local(&["check"], 2);
    project.local(&["init"], 0);
    assert_eq!(
        project.local_json(&["check"], 1)["findings"],
        first["findings"]
    );
    project.write("briarpatch.toml", "max_parameters = 7");
    project.local(&["init"], 2);
    assert_eq!(
        project.local_json(&[], 0)["findings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let text = String::from_utf8(project.local(&[], 0).stdout).unwrap();
    assert!(text.contains("Duplicate groups: off"));
    project.local(&["baseline"], 0);
    let text = String::from_utf8(project.local(&[], 0).stdout).unwrap();
    assert!(text.contains("check --baseline"));
    project.local(&["baseline"], 2);
    project.local(&["check", "--baseline"], 0);
    project.write("a.php", &source.replace("$h)", "$h,$i)"));
    assert_eq!(
        project.local_json(&["check", "--baseline"], 1)["findings"][0]["previous_score"],
        8
    );
}

#[test]
fn combined_scan_keeps_command_callers_and_refuses_incomplete_inputs() {
    let project = Project::new("combined");
    project.local_json(&[], 2);
    project.write("a.php", "<?php function go() {} $x=trim($s);");
    project.write("b.php", "<?php $x=trim($s);");
    project.write(
        "artisan",
        "#!/usr/bin/env php\n<?php go(); function extra($a,$b) {}",
    );
    project.write(
        "briarpatch.toml",
        "max_parameters=1\nmax_duplicate_tokens=6",
    );
    let combined = project.local_json(&[], 0);
    assert_eq!(combined["findings"], project.json(1)["findings"]);
    assert_eq!(combined["findings"][0]["rule"], "duplication");
    assert_eq!(combined["review"], project.local_json(&["review"], 0));
    project.write("b.php", "<?php if (");
    let bad = project.local_json(&[], 2);
    assert_eq!(bad["status"], "incomplete");
    assert!(bad["start_here"].is_null());
    assert_eq!(bad["review"]["findings"], serde_json::json!([]));
    project.write("briarpatch.toml", "invalid=true");
    assert_eq!(project.local_json(&[], 2)["configuration"], "invalid");
}

#[test]
fn audit_compares_git_blobs_to_working_files_without_saving_a_baseline() {
    let p = Project::new("audit-git");
    p.git(&["init", "-q"]);
    p.write("a.php", "<?php function task($a,$b) {}");
    p.write("skip.blade.php", "<?php if (");
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "fixture"]);
    p.write("briarpatch.toml", "max_parameters=1");
    p.local(&["audit"], 0);
    fs::rename(p.0.join("a.php"), p.0.join("moved.php")).unwrap();
    assert_eq!(p.local_json(&["audit"], 0)["baseline"]["matched"], 1);
    p.write("copy.php", "<?php function task($a,$b) {}");
    assert_eq!(
        p.local_json(&["audit"], 1)["findings"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    p.write("copy.php", "<?php function other($a,$b) {}");
    p.write("moved.php", "<?php function task($a,$b,$c) {}");
    let result = p.local_json(&["audit", "--base", "HEAD"], 1);
    assert_eq!(result["findings"][0]["symbol"], "other");
    assert_eq!(result["findings"][1]["previous_score"], 2);
    assert_eq!(result["audit"]["scope"], "functions");
    assert!(!p.0.join("briarpatch.baseline.json").exists());
    p.local_json(&["audit", "--base", "missing"], 2);
    p.write("moved.php", "<?php if (");
    p.local_json(&["audit"], 2);
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "broken"]);
    p.write("moved.php", "<?php");
    p.local_json(&["audit"], 2);
    p.local_json(&["audit", "--base", "HEAD~1"], 1);
}

#[test]
fn overview_and_audit_skip_only_the_project_phpstan_cache() {
    let p = Project::new("phpstan-cache");
    p.git(&["init", "-q"]);
    p.write("briarpatch.toml", "max_parameters=1");
    for dir in [
        "storage/framework/cache/phpstan/cache",
        "storage/framework/cache/phpstan-tools",
        "src/storage/framework/cache/phpstan",
    ] {
        fs::create_dir_all(p.0.join(dir)).unwrap();
    }
    p.write(
        "storage/framework/cache/phpstan/resultCache.php",
        "<?php if (",
    );
    p.write(
        "storage/framework/cache/phpstan/cache/Container.php",
        "<?php function generated($a,$b) {}",
    );
    let sibling = "storage/framework/cache/phpstan-tools/App.php";
    let nested = "src/storage/framework/cache/phpstan/App.php";
    p.write(sibling, "<?php function app($a) {}");
    p.write(nested, "<?php function nested($a) {}");
    p.git(&["add", "-f", "."]);
    p.git(&["commit", "-qm", "cached files"]);
    let overview = p.local_json(&[], 0);
    assert_eq!(overview["parsed"], 2);
    assert_eq!(overview["callables"], 2);
    p.local_json(&["audit"], 0);
    p.write(sibling, "<?php function app($a,$b) {}");
    p.write(nested, "<?php function nested($a,$b) {}");
    let audit = p.local_json(&["audit"], 1);
    assert_eq!(audit["findings"][0]["path"], nested);
    assert_eq!(audit["findings"][1]["path"], sibling);
}

#[test]
fn audit_reports_lower_scores_without_hiding_new_or_worsened_findings() {
    let p = Project::new("audit-improvements");
    p.git(&["init", "-q"]);
    p.write(
        "briarpatch.toml",
        "max_parameters=1\nmax_nesting=0\nmax_cognitive_complexity=1",
    );
    p.write(
        "old.php",
        "<?php function task($a,$b,$c) { if ($a) { if ($b) run(); } }",
    );
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "base"]);
    assert_eq!(
        p.local_json(&["audit"], 0)["audit"]["improvements"],
        serde_json::json!([])
    );

    fs::rename(p.0.join("old.php"), p.0.join("new.php")).unwrap();
    p.write("new.php", "<?php\nfunction task($a,$b) { run(); }");
    let result = p.local_json(&["audit"], 0);
    let items = &result["audit"]["improvements"];
    assert_eq!(items.as_array().unwrap().len(), 3);
    assert_eq!(
        items[0],
        serde_json::json!({
            "path":"new.php","line":2,"column":10,"symbol":"task",
            "rule":"cognitive-complexity","previous_score":3,"score":0,"limit":1,"resolved":true
        })
    );
    assert_eq!(items[1]["rule"], "parameters");
    assert_eq!(items[1]["resolved"], false);
    assert_eq!(items[1]["score"], 2);
    assert_eq!(items[2]["rule"], "nesting");
    assert_eq!(items[2]["previous_score"], 2);
    assert_eq!(items[2]["score"], 0);
    assert_eq!(result["baseline"]["matched"], 1);
    assert_eq!(result["baseline"]["stale"], serde_json::json!([]));
    let text = String::from_utf8(p.local(&["audit"], 0).stdout).unwrap();
    assert!(text.contains("Resolved cognitive-complexity in task from 3 to 0"));
    assert!(text.contains("Improved parameters in task from 3 to 2"));

    p.write(
        "new.php",
        "<?php function task($a,$b,$c,$d) {} function added($x,$y) {}",
    );
    let mixed = p.local_json(&["audit"], 1);
    assert_eq!(mixed["audit"]["improvements"].as_array().unwrap().len(), 2);
    assert_eq!(mixed["findings"][0]["previous_score"], 3);
    assert_eq!(mixed["findings"][1]["symbol"], "added");
    p.write("bad.php", "<?php if (");
    let partial = p.local_json(&["audit"], 2);
    assert!(partial["audit"].get("improvements").is_none());
    assert_eq!(partial["findings"].as_array().unwrap().len(), 2);
}

#[test]
fn audit_requires_a_unique_measured_match_to_claim_resolution() {
    let p = Project::new("audit-unmatched");
    p.git(&["init", "-q"]);
    p.write(
        "briarpatch.toml",
        "max_parameters=1\nmax_function_lines=1\nexclude_from_function_lines=['skip.php']",
    );
    p.write(
        "before.php",
        "<?php function moved($a,$b) {\n}\nfunction old($a,$b) {} function same($a,$b) {}",
    );
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "base"]);
    p.write(
        "before.php",
        "<?php function renamed() {} function same() {}",
    );
    p.write("skip.php", "<?php function moved($a) {} function SAME() {}");
    let report = p.local_json(&["audit"], 0);
    let items = report["audit"]["improvements"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["symbol"], "moved");
    assert_eq!(items[0]["rule"], "parameters");
    assert_eq!(items[0]["score"], 1);
    assert_eq!(items[0]["resolved"], true);
    assert_eq!(report["baseline"]["ambiguous"][0]["symbol"], "same");
    assert_eq!(report["baseline"]["stale"].as_array().unwrap().len(), 2);
}

#[test]
fn audit_tracks_body_only_closure_edits_without_changing_saved_baselines() {
    let p = Project::new("closure-scores");
    p.git(&["init", "-q"]);
    p.write(
        "briarpatch.toml",
        "max_cognitive_complexity=1\nmax_nesting=0",
    );
    let source = |body: &str| {
        format!(
            "<?php\nclass Cart {{ function save($x) {{ return db(function () use ($x) {{ {body} }}); }} }}"
        )
    };
    p.write("a.php", &source("if ($x) { if (ok()) run(); }"));
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "base"]);
    p.baseline(0);
    fs::rename(p.0.join("a.php"), p.0.join("b.php")).unwrap();
    p.write(
        "b.php",
        &source("if (!$x) return; if (ok()) run();").replace('\n', "\r\n"),
    );
    let improved = p.local_json(&["audit"], 0);
    assert_eq!(improved, p.local_json(&["audit"], 0));
    let items = &improved["audit"]["improvements"];
    assert_eq!(items[0]["path"], "b.php");
    assert_eq!(items[0]["previous_score"], 3);
    assert_eq!(items[0]["score"], 2);
    assert_eq!(items[0]["resolved"], false);
    assert_eq!(items[1]["previous_score"], 2);
    assert_eq!(items[1]["score"], 1);
    assert_eq!(
        p.against_baseline(1)["baseline"]["stale"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    p.write("b.php", &source("run();"));
    let resolved = p.local_json(&["audit"], 0);
    let items = resolved["audit"]["improvements"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|i| i["resolved"] == true && i["score"] == 0)
    );

    p.write(
        "b.php",
        &source("if ($x) { if (ok()) { if (ready()) run(); } }"),
    );
    let worse = p.local_json(&["audit"], 1);
    assert_eq!(worse["findings"][0]["previous_score"], 3);
    assert_eq!(worse["findings"][0]["score"], 6);
    assert_eq!(worse["findings"][1]["previous_score"], 2);
    assert_eq!(worse["audit"]["improvements"], serde_json::json!([]));
}

#[test]
fn audit_does_not_transfer_scores_between_unproven_closure_sites() {
    let p = Project::new("closure-ambiguity");
    p.git(&["init", "-q"]);
    p.write("briarpatch.toml", "max_cognitive_complexity=1");
    let source = "<?php function task($x) { return queue(function () use ($x) { if ($x) { if (ok()) run(); } }); }";
    p.write("a.php", source);
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "base"]);
    let edit = source.replace(
        "if ($x) { if (ok()) run(); }",
        "if (!$x) return; if (ok()) run();",
    );
    for changed in [
        edit.replace("queue(", "other("),
        edit.replace("});", "}, 3);"),
        edit.replace("use ($x)", "use (&$x)"),
        edit.replace("task(", "other("),
        edit.replace("function ()", "function ($arg)"),
        format!("{edit} function TASK() {{}}"),
        edit.replace(
            "return queue",
            "$copy = function () use ($x) { if (!$x) return; if (ok()) run(); }; return queue",
        ),
    ] {
        p.write("a.php", &changed);
        let audit = p.local_json(&["audit"], 1);
        assert!(audit["findings"][0].get("previous_score").is_none());
        assert_eq!(audit["audit"]["improvements"], serde_json::json!([]));
    }
    // Even an unchanged, below-limit sibling prevents a fallback match.
    let siblings = source.replace("return queue", "$other = function () {}; return queue");
    p.write("a.php", &siblings);
    p.git(&["commit", "-qam", "two closures"]);
    p.write(
        "a.php",
        &siblings.replace(
            "if ($x) { if (ok()) run(); }",
            "if (!$x) return; if (ok()) run();",
        ),
    );
    p.local_json(&["audit"], 1);
    // Exact fingerprints continue to work when a sibling is removed.
    p.write("a.php", source);
    p.local_json(&["audit"], 0);
}

#[test]
fn audit_stays_in_project_scope_and_tracks_additions_and_removals() {
    let repo = Project::new("audit-subdir");
    repo.git(&["init", "-q"]);
    repo.write("broken.php", "<?php if (");
    fs::create_dir(repo.0.join("app")).unwrap();
    let app = Project(repo.0.join("app"));
    app.write("briarpatch.toml", "max_parameters=1");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "no PHP in app yet"]);
    app.write("new.php", "<?php function task($a,$b) {}");
    let new = app.local_json(&["audit"], 1);
    assert_eq!(new["findings"][0]["path"], "new.php");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "add function"]);
    app.local_json(&["audit"], 0);
    app.write("new.php", "<?php function replacement($a,$b) {}");
    let rename = app.local_json(&["audit"], 1);
    assert_eq!(rename["findings"][0]["symbol"], "replacement");
    assert_eq!(rename["baseline"]["stale"][0]["symbol"], "task");
    app.write("new.php", "<?php");
    app.local_json(&["audit"], 0);
    app.write("briarpatch.toml", "max_duplicate_tokens=50");
    app.local_json(&["audit"], 2);
}

#[test]
fn overview_bounds_the_shortlist_and_retains_all_evidence() {
    let p = Project::new("ranked");
    p.write("briarpatch.toml", "max_parameters=1\nmax_function_lines=1");
    let mut source = "<?php\n".to_string();
    for i in 0..110 {
        source.push_str(&format!("function long{i}($a,$b,$c) {{\n}}\n"));
    }
    p.write("a.php", &source);
    p.write("ab.php", "<?php function shorter($a,$b) {}");
    let j = p.local_json(&[], 0);
    assert_eq!(j, p.local_json(&[], 0));
    assert_eq!(j["callables"], 111);
    assert_eq!(j["lines"], 222);
    let groups = j["priorities"].as_array().unwrap();
    assert_eq!(groups.len(), 222);
    assert_eq!(groups[0]["findings"].as_array().unwrap().len(), 2);
    assert_eq!(
        j["findings"][groups[1]["findings"][0].as_u64().unwrap() as usize]["path"],
        "ab.php"
    );
    assert!(groups[110]["findings"].is_array());
    assert!(groups[111]["review"].is_number());
    let filtered = p.local_json(&["--rule", "function"], 0);
    assert_eq!(filtered["priorities"].as_array().unwrap().len(), 111);
    assert_eq!(filtered["review"]["findings"], j["review"]["findings"]);
    let render = |args: &[&str]| String::from_utf8(p.local(args, 0).stdout).unwrap();
    let first = render(&[]);
    assert!(first.contains("5 of 222 groups") && first.contains("217 more groups"));
    assert!(!first.contains('\x1b') && first.lines().count() < 30);
    assert!(render(&["--all"]).contains("222 of 222 groups"));
    assert!(render(&["--rule", "function", "--top", "10"]).contains("10 of 111 groups"));
    let one = render(&[
        "--path",
        "./a.php",
        "--rule",
        "parameters",
        "--top",
        "1",
        "--verbose",
    ]);
    assert!(one.contains("1 of 110 groups") && !one.contains("ab.php"));
    assert!(render(&["--quiet"]).is_empty());
    assert!(render(&["--path", "missing.php"]).contains("No groups match"));
    p.write("broken.php", "<?php if (");
    assert!(!p.local(&["--quiet"], 2).stderr.is_empty());
    assert_eq!(p.local_json(&[], 2)["priorities"], serde_json::json!([]));
}

#[test]
fn focused_json_keeps_ranked_groups_and_project_context() {
    let p = Project::new("focused-json");
    p.write(
        "briarpatch.toml",
        "max_parameters=1\nmax_cognitive_complexity=1",
    );
    p.write("a.php", "<?php function first($a,$b) {}");
    p.write(
        "b.php",
        "<?php function second($a,$b,$c) { if ($a) { if ($b) run(); } }",
    );
    let full = p.local_json(&[], 0);
    assert!(full.get("selection").is_none());
    let top = p.local_json(&["--top", "1"], 0);
    assert_eq!(top, p.local_json(&["--top", "1"], 0));
    assert_eq!(
        top["selection"],
        serde_json::json!({
            "path":null,"rule":null,"top":1,"matching_groups":4,
            "total_findings":3,"total_review_findings":2
        })
    );
    assert_eq!(top["priorities"].as_array().unwrap().len(), 1);
    assert_eq!(top["findings"].as_array().unwrap().len(), 2);
    assert_eq!(top["findings"][0], full["findings"][1]);
    assert_eq!(top["findings"][1], full["findings"][2]);
    assert_eq!(top["start_here"], top["priorities"][0]["findings"][0]);
    assert_eq!(top["review"]["findings"], serde_json::json!([]));
    assert_eq!(top["review"]["coverage"], full["review"]["coverage"]);
    assert_eq!(top["review"]["uncertain"], full["review"]["uncertain"]);
    assert_eq!(top["parsed"], 2);

    let one = p.local_json(
        &["--path", "./b.php", "--rule", "function", "--top", "1"],
        0,
    );
    assert_eq!(one["selection"]["path"], "b.php");
    assert_eq!(one["selection"]["rule"], "function");
    assert_eq!(one["selection"]["matching_groups"], 1);
    assert_eq!(one["priorities"], serde_json::json!([{"review":0}]));
    assert_eq!(one["review"]["findings"][0], full["review"]["findings"][1]);
    assert!(one["start_here"].is_null());
    assert_eq!(one["findings"], serde_json::json!([]));

    let empty = p.local_json(&["--path", "missing.php"], 0);
    assert_eq!(empty["selection"]["total_findings"], 3);
    assert_eq!(empty["selection"]["matching_groups"], 0);
    assert_eq!(empty["priorities"], serde_json::json!([]));
    assert_eq!(empty["findings"], serde_json::json!([]));
    p.write("broken.php", "<?php if (");
    let broken = p.local_json(&["--path", "a.php"], 2);
    assert_eq!(broken["status"], "incomplete");
    assert_eq!(broken["errors"][0]["path"], "broken.php");
    assert_eq!(broken["priorities"], serde_json::json!([]));
    assert_eq!(broken["findings"], serde_json::json!([]));
}

#[test]
fn preview_config_and_explain_without_project_writes() {
    let p = Project::new("preview");
    p.local(&["config", "validate"], 2);
    p.local(&["config", "show"], 0);
    let preview = p
        .local(&["init", "--functions-only", "--dry-run"], 0)
        .stdout;
    assert!(!String::from_utf8_lossy(&preview).contains("max_duplicate_tokens"));
    for command in [
        "init", "config", "explain", "check", "defer", "baseline", "review", "audit", "parse",
    ] {
        let help = p.local(&[command, "--help"], 0);
        assert!(String::from_utf8_lossy(&help.stdout).contains("https://briarpatch.dev/docs/"));
        assert_eq!(help.stdout, p.local(&["help", command], 0).stdout);
    }
    assert!(
        String::from_utf8_lossy(&p.local(&["explain", "nesting"], 0).stdout)
            .contains("max_nesting")
    );
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 0);
    p.local(&["init", "--functions-only"], 0);
    assert_eq!(fs::read(p.0.join("briarpatch.toml")).unwrap(), preview);
    p.local(&["config", "validate"], 0);
    p.local(&["init"], 2);
    for args in [
        &["--top", "0"][..],
        &["--all", "--top", "2"],
        &["--rule", "invalid"],
        &["--path", "../src"],
        &["--quiet", "--verbose"],
        &["--all", "--format", "json"],
        &["--format", "json", "--quiet"],
        &["--format", "json", "--verbose"],
        &["--similar", "--top", "1", "--format", "json"],
        &["--format", "json", "--similar", "--path", "src"],
    ] {
        assert!(!p.local(args, 2).stderr.is_empty());
    }
}

#[test]
fn duplicates_match_any_copy_and_survive_baselining() {
    let p = Project::new("copies-overview");
    p.write(
        "briarpatch.toml",
        "max_duplicate_tokens=6\nmax_parameters=1",
    );
    for path in ["a.php", "b.php"] {
        p.write(path, "<?php $x=trim($s);");
    }
    let result = String::from_utf8(p.local(&["--path", "b.php"], 0).stdout).unwrap();
    assert!(result.contains("2 copies  b.php:1") && result.contains("a.php:1"));
    let warning = p.local(&["baseline"], 0).stderr;
    assert!(String::from_utf8_lossy(&warning).contains("still enforced: 1"));
    assert_eq!(p.against_baseline(1)["findings"][0]["rule"], "duplication");
}

#[test]
fn website_demo_matches_the_cli() {
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .current_dir("examples/demo")
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::from_str::<serde_json::Value>(include_str!("../site/static/demo.json"))
            .unwrap()
    );
}

#[test]
fn missing_references_lead_and_a_clean_rerun_explains_scope() {
    let p = Project::new("missing-priority");
    p.write(
        "a.php",
        "<?php class Cart {} Cart::price(); function fee($a,$b) {}",
    );
    p.write("briarpatch.toml", "max_parameters=1");
    let result = p.local_json(&[], 0);
    assert_eq!(result["review"]["findings"][0]["kind"], "missing_method");
    assert_eq!(
        result["priorities"],
        serde_json::json!([{"review":0},{"findings":[0]},{"review":1}])
    );
    assert_eq!(result["start_here"], 0);
    let first = p.local_json(&["--top", "1"], 0);
    assert!(first["start_here"].is_null());
    assert_eq!(first["priorities"], serde_json::json!([{"review":0}]));
    assert_eq!(first["findings"], serde_json::json!([]));
    let mixed = p.local_json(&["--top", "2"], 0);
    assert_eq!(mixed["start_here"], 0);
    assert_eq!(mixed["review"]["findings"].as_array().unwrap().len(), 1);
    p.write(
        "a.php",
        "<?php class Cart { public static function price() {} } Cart::price();",
    );
    let clean = String::from_utf8(p.local(&[], 0).stdout).unwrap();
    assert!(
        clean.contains("No findings from enabled checks")
            && clean.contains("Duplicate groups: off")
    );
    assert!(!clean.contains("Start here"));
}

#[test]
fn explicit_scope_keeps_source_errors_visible_and_survives_adoption() {
    let p = Project::new("stub-scope");
    fs::create_dir_all(p.0.join("build/stubs")).unwrap();
    fs::create_dir_all(p.0.join("build/stubs-live")).unwrap();
    p.write(
        "build/stubs/api.php",
        "<?php class Api { function get() {} function get($id) {} }",
    );
    p.write("build/stubs-live/main.php", "<?php function active($x) {}");
    let full = p.local(&[], 2);
    assert!(String::from_utf8_lossy(&full.stderr).contains("briarpatch --exclude build/stubs"));
    let scoped = p.local_json(&["--exclude", "build/stubs"], 0);
    assert_eq!(scoped["parsed"], 1);
    assert_eq!(
        scoped["review"]["excluded"],
        serde_json::json!(["build/stubs"])
    );
    assert_eq!(
        scoped["review"]["findings"][0]["path"],
        "build/stubs-live/main.php"
    );
    assert!(!p.0.join("briarpatch.toml").exists());
    p.local(&["--path", "build/stubs-live"], 2);
    p.local(&["init", "--exclude", "build/stubs"], 0);
    let adopted = p.local_json(&[], 0);
    assert_eq!(adopted["settings"], scoped["settings"]);
    assert_eq!(adopted["review"], scoped["review"]);
    assert_eq!(p.local_json(&["review"], 0), scoped["review"]);
    assert_eq!(
        p.local_json(&["check"], 0)["excluded"],
        scoped["review"]["excluded"]
    );
    let list = p.local(&["parse", ".", "--list"], 0);
    assert!(
        String::from_utf8_lossy(&list.stdout).contains("ignored build/stubs (project exclusion)")
    );
    p.local(&["parse", ".", "--symbols"], 0);
    p.local(&["parse", ".", "--private-methods"], 0);
    p.local(&["baseline"], 0);
    p.local(&["check", "--baseline"], 0);
    let empty = p.local_json(&["--exclude", "build/stubs-live"], 2);
    assert_eq!(empty["parsed"], 0);
    assert!(
        empty["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("No PHP files")
    );
    p.write("build/stubs-live/main.php", "<?php if (");
    let broken = p.local_json(&[], 2);
    assert_eq!(broken["errors"][0]["path"], "build/stubs-live/main.php");
    assert_eq!(broken["priorities"], serde_json::json!([]));
    p.local(&["check", "--baseline"], 2);
}

#[test]
fn exclusions_apply_to_both_audit_trees_without_masking_regressions() {
    let p = Project::new("audit-scope");
    p.git(&["init", "-q"]);
    fs::create_dir(p.0.join("stubs")).unwrap();
    p.write("stubs/broken.php", "<?php if (");
    p.write("bad.php", "<?php function (");
    p.write("stubs.php", "<?php function cart($a,$b) {}");
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "fixture"]);
    p.local(&["audit"], 2);
    p.write(
        "briarpatch.toml",
        "max_parameters=1\nexclude=['stubs','bad.php']",
    );
    p.write("stubs/untracked.php", "<?php if (");
    let result = p.local_json(&["audit"], 0);
    assert_eq!(result["baseline"]["matched"], 1);
    p.write("stubs.php", "<?php function cart($a,$b,$c) {}");
    let changed = p.local_json(&["audit"], 1);
    assert_eq!(changed["findings"][0]["path"], "stubs.php");
    assert_eq!(changed["findings"][0]["previous_score"], 2);
    p.write("bad.php", "<?php");
    p.write("briarpatch.toml", "max_parameters=1\nexclude=['stubs']");
    assert!(
        p.local_json(&["audit"], 2)["errors"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with(":bad.php")
    );
}

#[test]
fn exclusions_are_literal_and_cannot_hide_entry_points() {
    let p = Project::new("exclude-validation");
    p.write("index.php", "<?php");
    for path in [
        "",
        ".",
        "..",
        "a//b",
        "../vendor",
        "src/",
        "/bad",
        "*.php",
        "src\\bad",
        "x:y",
        "--all",
        "a\nb",
    ] {
        p.local(&["--exclude", path], 2);
        p.local(&["init", "--exclude", path], 2);
    }
    assert!(!p.0.join("briarpatch.toml").exists());
    let args = ["--exclude", "src/a b", "--exclude", "with\"quote.php"];
    let mut init = vec!["init"];
    init.extend(args);
    let actual = p.local_json(&args, 0);
    p.local(&init, 0);
    p.local(&["config", "validate"], 0);
    assert_eq!(actual["settings"], p.local_json(&[], 0)["settings"]);
    for bad in [
        "['../foo']",
        "['/tmp']",
        "['*']",
        "['src','src']",
        "['src']",
        "['src/main.php']",
    ] {
        p.write(
            "briarpatch.toml",
            &format!("max_parameters=1\nentry_points=['src/main.php']\nexclude={bad}"),
        );
        p.local(&["config", "validate"], 2);
        p.local(&["parse", "."], 2);
        p.local_json(&["review"], 2);
        p.local_json(&[], 2);
    }
    p.write(
        "briarpatch.toml",
        "max_parameters=1\nentry_points=['index.php']",
    );
    p.local_json(&["--exclude", "index.php"], 2);
}

#[test]
fn excluded_callers_and_duplicate_copies_leave_the_selected_scope() {
    let p = Project::new("excluded-evidence");
    p.write("briarpatch.toml", "max_duplicate_tokens=6");
    p.write("main.php", "<?php function go() {} $x=trim($s);");
    p.write("other.php", "<?php $x=trim($s);");
    p.write("cli", "#!/usr/bin/env php\n<?php go();");
    let all = p.local_json(&[], 0);
    assert_eq!(all["findings"][0]["rule"], "duplication");
    assert_eq!(all["review"]["findings"], serde_json::json!([]));
    let limited = p.local_json(&["--exclude", "other.php", "--exclude", "cli"], 0);
    assert_eq!(limited["findings"], serde_json::json!([]));
    assert_eq!(limited["review"]["findings"][0]["name"], "go");
    assert_eq!(
        limited["review"]["excluded"],
        serde_json::json!(["cli", "other.php"])
    );
    assert_eq!(all, p.local_json(&[], 0));
}

#[test]
fn ranking_recognises_support_code_without_hiding_source_or_changing_checks() {
    let p = Project::new("support-ranking");
    for dir in [
        "tests",
        "lib/Fixtures",
        "pkg/composer",
        "src/Testing",
        "src/composer",
    ] {
        fs::create_dir_all(p.0.join(dir)).unwrap();
    }
    p.write("briarpatch.toml", "max_parameters=1");
    p.write(
        "tests/Data.php",
        "<?php class Cases { function cases($a,$b,$c,$d,$e,$f) {} }",
    );
    p.write(
        "lib/Fixtures/Orders.php",
        "<?php class Orders { function setup($a,$b,$c,$d,$e) {} }",
    );
    p.write(
        "generated.php",
        "<?php /** @generated */ class Code { function run($a,$b,$c,$d,$e,$f,$g) {} }",
    );
    p.write("pkg/composer/ClassLoader.php",r"<?php namespace Composer\Autoload; class ClassLoader { function load($a,$b,$c,$d,$e,$f,$g,$h) {} }");
    p.write(
        "src/composer/ClassLoader.php",
        r"<?php namespace App; class ClassLoader { function load($a,$b,$c) {} }",
    );
    p.write(
        "src/Testing/TestCase.php",
        r"<?php class TestCase { function build($a,$b) { return '@generated'; } }",
    );
    p.write("tests/broken.php", "<?php class Order {} Order::missing();");
    let report = p.local_json(&[], 0);
    assert_eq!(report["findings"], p.json(1)["findings"]);
    assert_eq!(report["review"], p.local_json(&["review"], 0));
    let order = report["priorities"].as_array().unwrap();
    assert_eq!(order.len(), 7);
    assert_eq!(order[0]["review"], 0);
    let path = |i: usize| {
        report["findings"][order[i]["findings"][0].as_u64().unwrap() as usize]["path"]
            .as_str()
            .unwrap()
    };
    assert_eq!(path(1), "src/composer/ClassLoader.php");
    assert_eq!(path(2), "src/Testing/TestCase.php");
    assert_eq!(path(3), "tests/Data.php");
    assert_eq!(path(4), "lib/Fixtures/Orders.php");
    assert_eq!(path(5), "pkg/composer/ClassLoader.php");
    assert_eq!(path(6), "generated.php");
    assert_eq!(report, p.local_json(&[], 0));
    p.write("generated.php","<?php // the @generated marker is absent\n class Code { function run($a,$b,$c,$d,$e,$f,$g) {} }");
    let changed = p.local_json(&[], 0);
    assert_eq!(
        changed["findings"][changed["start_here"].as_u64().unwrap() as usize]["path"],
        "generated.php"
    );
}

#[test]
fn duplicate_rank_uses_the_best_matching_copy_and_keeps_source_order() {
    let p = Project::new("support-copies");
    for dir in ["fixtures", "src"] {
        fs::create_dir(p.0.join(dir)).unwrap();
    }
    p.write("briarpatch.toml", "max_duplicate_tokens=6");
    p.write("fixtures/data.php", "<?php $x=trim($s);");
    p.write("src/data.php", "<?php $x=trim($s);");
    let report = p.local_json(&[], 0);
    assert_eq!(report["findings"], p.json(1)["findings"]);
    assert_eq!(report["findings"][0]["path"], "fixtures/data.php");
    assert_eq!(report["priorities"][0]["primary_copy"], 1);
    let text = String::from_utf8(p.local(&[], 0).stdout).unwrap();
    assert!(text.contains("2 copies  src/data.php:1") && text.contains("↳ fixtures/data.php:1"));
    let filtered = String::from_utf8(p.local(&["--path", "fixtures"], 0).stdout).unwrap();
    assert!(filtered.contains("2 copies  fixtures/data.php:1"));
}

#[test]
fn starter_separates_nested_bodies_and_property_only_constructors() {
    let p = Project::new("starter-quality");
    let props = (1..=8)
        .map(|i| format!("public int $x{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    p.write(
        "Data.php",
        &format!("<?php class Data {{ function __construct({props}) {{}} }}"),
    );
    let body = "    // callback body\n".repeat(81);
    p.write(
        "Job.php",
        &format!("<?php function runJob() {{\n  return wrap(function () {{\n{body}  }});\n}}"),
    );
    let j = p.local_json(&[], 0);
    assert_eq!(j["findings"].as_array().unwrap().len(), 1);
    assert_eq!(j["findings"][0]["score"], 83);
    p.local(&["init"], 0);
    assert_eq!(p.json(1)["findings"], j["findings"]);
    p.write("briarpatch.toml", "max_function_lines=80\nmax_parameters=7");
    assert_eq!(p.json(1)["findings"].as_array().unwrap().len(), 3);
    p.write(
        "Data.php",
        &format!("<?php class Data {{ function __construct({props}) {{ validate(); }} }}"),
    );
    p.write(
        "briarpatch.toml",
        "max_function_lines=3
max_parameters=7
ignore_nested_callable_lines=true
ignore_promoted_constructor_parameters=true",
    );
    let j = p.json(1);
    assert_eq!(j["findings"][0]["rule"], "parameters");
    assert_eq!(j["findings"][1]["score"], 4);
    assert_eq!(j["findings"][1]["evidence"][0]["nested_lines"], 81);
    p.baseline(0);
    p.against_baseline(0);
    p.write(
        "Job.php",
        "<?php function runJob() {\n  return fn() =>\n    fn() =>\n      one() +\n      two();\n}",
    );
    let j = p.json(1);
    assert_eq!(j["findings"][1]["score"], 4);
    assert_eq!(j["findings"][1]["evidence"][0]["nested_lines"], 2);
}

#[test]
fn route_registration_lowers_only_the_length_group_and_filters_label_project_totals() {
    let p = Project::new("registration");
    p.write("briarpatch.toml", "max_function_lines=1");
    fs::create_dir(p.0.join("routes")).unwrap();
    p.write(
        "routes/web.php",
        r"<?php use Illuminate\Support\Facades\Route as R;
R::middleware('web')->group(function () {
    R::get('/a', 'A')->name('a');
    R::post('/b', 'B');
    R::get('/c', 'C');
});
R::get('/handle', function () {
    return handle();
});",
    );
    let j = p.local_json(&[], 0);
    assert_eq!(j["findings"].as_array().unwrap().len(), 2);
    assert_eq!(j["priorities"][0]["findings"][0], 1);
    assert_eq!(j["priorities"][1]["source"], "route_registration");
    assert_eq!(p.json(1)["findings"], j["findings"]);
    let out = p.local(&["--path", "missing"], 0);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Function findings: 2") && text.contains("before filtering"));
    assert!(text.contains("No groups match"));
    p.write("briarpatch.toml", "max_function_lines=1\nmax_parameters=0");
    p.write(
        "routes/web.php",
        r"<?php use Illuminate\Support\Facades\Route;
Route::group([], function ($arg) {
    Route::get('/a', 'A');
});",
    );
    let filtered = p.local(&["--rule", "function-lines"], 0);
    assert!(!String::from_utf8_lossy(&filtered.stdout).contains("route registration"));
    for body in ["R::get('/a', 'A'); handle();", "Other::get('/a', 'A');"] {
        p.write(
            "routes/web.php",
            &format!(
                r"<?php use Illuminate\Support\Facades\Route as R;
R::group([], function () {{
    {body}
}});"
            ),
        );
        assert!(
            p.local_json(&[], 0)["priorities"][0]
                .get("source")
                .is_none()
        );
    }
}

#[test]
fn rule_exclusions_preserve_other_checks_and_apply_to_both_audit_trees() {
    let p = Project::new("rule-scope");
    fs::create_dir(p.0.join("history")).unwrap();
    let code = "<?php function run($x,$y) {\n return $x + $y;\n}";
    p.write("history/a.php", code);
    p.write("history-live.php", &code.replace("run", "live"));
    p.write(
        "briarpatch.toml",
        "max_duplicate_tokens=4\nmax_function_lines=1\nmax_parameters=1",
    );
    assert!(
        p.json(1)["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["rule"] == "duplication")
    );
    p.git(&["init", "-q"]);
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "fixture"]);
    let settings = "max_duplicate_tokens=4
max_function_lines=1
max_parameters=1
exclude_from_duplication=['history']
exclude_from_function_lines=['history/a.php']";
    p.write("briarpatch.toml", settings);
    let j = p.json(1);
    assert_eq!(j["parsed"], 2);
    assert_eq!(j["findings"].as_array().unwrap().len(), 3);
    assert_eq!(j["findings"], p.local_json(&[], 0)["findings"]);
    p.write(
        "history/a.php",
        &code
            .replace("$x,$y", "$x,$y,$z")
            .replace(" return", "\n return"),
    );
    let audit = p.local_json(&["audit"], 1);
    assert_eq!(audit["findings"].as_array().unwrap().len(), 1);
    assert_eq!(audit["findings"][0]["previous_score"], 2);
    // A move into scope cannot inherit a length allowance from an excluded base file.
    fs::rename(p.0.join("history/a.php"), p.0.join("moved.php")).unwrap();
    let moved = p.local_json(&["audit"], 1);
    let length = moved["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["rule"] == "function-lines")
        .unwrap();
    assert_eq!(length["path"], "moved.php");
    assert!(length.get("previous_score").is_none());
    p.write("history/a.php", "<?php if (");
    p.check(2);
    for invalid in ["['../history']", "['history','history']"] {
        p.write(
            "briarpatch.toml",
            &format!("max_parameters=1\nexclude_from_duplication={invalid}"),
        );
        p.local(&["config", "validate"], 2);
    }
}

#[test]
fn overview_prioritises_nested_logic_over_flat_path_counts_without_changing_scores() {
    let p = Project::new("flow-priority");
    p.write(
        "a.php",
        "<?php function guards($a) {
    if ($a || $a || $a || $a || $a || $a || $a || $a || $a || $a) return;
    if (!$a) return;
}",
    );
    p.write(
        "b.php",
        "<?php function nested($a) {
    if ($a) { if ($a) { if ($a) return; } }
}",
    );
    p.write(
        "c.php",
        "<?php function fallback($a) {
    return $a ?? $a ?? $a ?? $a ?? $a ?? $a ?? $a ?? $a ?? $a;
}",
    );
    p.write(
        "briarpatch.toml",
        "max_cognitive_complexity=2\nmax_cyclomatic_complexity=2",
    );
    let report = p.local_json(&[], 0);
    let fs = &report["findings"];
    assert_eq!(fs, &p.json(1)["findings"]);
    // Guards score 3 for reading and 12 for paths. Nesting costs 1+2+3,
    // with only four paths. The coalescing chain has no cognitive finding.
    assert_eq!(
        fs.as_array()
            .unwrap()
            .iter()
            .map(|f| f["score"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [3, 12, 6, 4, 9]
    );
    let groups = &report["priorities"];
    assert_eq!(groups[0]["findings"], serde_json::json!([2, 3]));
    assert_eq!(groups[1]["findings"], serde_json::json!([0, 1]));
    assert_eq!(groups[2]["findings"], serde_json::json!([4]));
    assert_eq!(report["start_here"], 2);
    let render = |args: &[&str]| String::from_utf8(p.local(args, 0).stdout).unwrap();
    let text = render(&["--verbose", "--top", "1"]);
    assert!(text.contains("nested  b.php") && text.contains("Ranked by Cognitive complexity"));
    let paths = render(&["--rule", "cyclomatic-complexity", "--top", "1"]);
    assert!(paths.contains("guards  a.php"));
    assert!(text.contains("tiebreaker"));
    assert!(!paths.contains("tiebreaker"));
    p.write("briarpatch.toml", "max_cyclomatic_complexity=2");
    assert_eq!(p.local_json(&[], 0)["start_here"], 0);
}

#[test]
fn overview_json_is_repeatable_across_processes_and_file_creation_orders() {
    let first = Project::new("overview-first");
    let second = Project::new("overview-second");
    let populate = |project: &Project, names: [&str; 3]| {
        project.write(
            "briarpatch.toml",
            "max_cognitive_complexity=1\nmax_cyclomatic_complexity=1\nmax_duplicate_tokens=12",
        );
        for name in names {
            project.write(
                &format!("{name}.php"),
                &format!(
                    "<?php function {name}($a, $b) {{
    if ($a) {{
        if ($b) save($a, $b);
    }}
}}"
                ),
            );
        }
    };
    populate(&first, ["alpha", "bravo", "gamma"]);
    populate(&second, ["gamma", "bravo", "alpha"]);

    // Compare the wire output before JSON parsing can hide changes in key order.
    let scan = |p: &Project| String::from_utf8(p.local(&["--format", "json"], 0).stdout).unwrap();
    let output = scan(&first);
    assert_eq!(output, scan(&first));
    assert_eq!(output, scan(&second));

    // Guard against a consistently empty report or a stable but incorrect tie break.
    let report: serde_json::Value = serde_json::from_str(&output).unwrap();
    let findings = &report["findings"];
    let groups = &report["priorities"];
    for (rank, path) in ["alpha.php", "bravo.php", "gamma.php"].iter().enumerate() {
        let index = groups[rank]["findings"][0].as_u64().unwrap() as usize;
        assert_eq!(findings[index]["path"], *path);
        assert_eq!(findings[index]["rule"], "cognitive-complexity");
        assert_eq!(findings[index]["evidence"][1]["line"], 3);
        assert_eq!(findings[index]["evidence"][1]["points"], 2);
    }
    let duplicate = findings
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["rule"] == "duplication")
        .unwrap();
    assert_eq!(duplicate["evidence"].as_array().unwrap().len(), 3);
    assert_eq!(report["review"]["findings"].as_array().unwrap().len(), 3);
}

#[test]
fn ranking_rewards_independent_findings_and_retains_source_order_for_ties() {
    let p = Project::new("priority-ties");
    p.write(
        "briarpatch.toml",
        "max_cognitive_complexity=1\nmax_cyclomatic_complexity=1\nmax_parameters=1",
    );
    for (name, args, extra) in [
        ("a", "$a", "|| $a || $a || $a"),
        ("b", "$a,$b", "|| $a"),
        ("c", "$a,$b", "|| $a"),
        ("d", "$a,$b", "|| $a || $a"),
    ] {
        p.write(
            &format!("{name}.php"),
            &format!("<?php function {name}({args}) {{ if ($a {extra}) return; }}"),
        );
    }
    let j = p.local_json(&[], 0);
    let names = j["priorities"]
        .as_array()
        .unwrap()
        .iter()
        .take(4)
        .map(|g| {
            let i = g["findings"][0].as_u64().unwrap() as usize;
            j["findings"][i]["symbol"].as_str().unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(names, ["d", "b", "c", "a"]);
    assert_eq!(j, p.local_json(&[], 0));
}

#[test]
fn migration_priority_keeps_application_copies_first_and_checks_intact() {
    let p = Project::new("migration-priority");
    fs::create_dir_all(p.0.join("db/Migrations")).unwrap();
    p.write(
        "briarpatch.toml",
        "max_duplicate_tokens=6\nmax_parameters=1",
    );
    p.write(
        "db/Migrations/old.php",
        "<?php function old($a,$b,$c,$d,$e,$f) {} $x=trim($s);",
    );
    p.write("live.php", "<?php $x=trim($s);");
    p.write("migrations.php", "<?php function live($a,$b) {}");
    let j = p.local_json(&[], 0);
    assert_eq!(j["findings"], p.json(1)["findings"]);
    let groups = &j["priorities"];
    let item = |i: usize| &j["findings"][groups[i]["findings"][0].as_u64().unwrap() as usize];
    assert_eq!(item(0)["path"], "migrations.php");
    assert_eq!(item(1)["rule"], "duplication");
    assert_eq!(groups[1]["primary_copy"], 1);
    assert_eq!(groups[2]["source"], "migration");
    let output = String::from_utf8(p.local(&["--path", "db"], 0).stdout).unwrap();
    assert!(output.contains("db/Migrations/old.php") && output.contains(" · migration"));
}

#[test]
fn first_index_explains_the_rank_without_reordering_the_evidence() {
    let p = Project::new("priority-reason");
    p.write(
        "briarpatch.toml",
        "max_cognitive_complexity=2\nmax_nesting=0\nmax_parameters=1",
    );
    p.write(
        "code.php",
        "<?php function checkIt($a,$b,$c) { if ($a) { if ($b) return; } }",
    );
    let j = p.local_json(&[], 0);
    // Nesting and arity have equal excess. Prefer the control flow signal.
    assert_eq!(j["findings"], p.json(1)["findings"]);
    assert_eq!(j["findings"][0]["rule"], "cognitive-complexity");
    assert_eq!(j["priorities"][0]["findings"][0], j["start_here"]);
    assert_eq!(
        j["findings"][j["start_here"].as_u64().unwrap() as usize]["rule"],
        "nesting"
    );
}

#[test]
fn unused_coverage_distinguishes_unreviewed_declarations_from_zero_candidates() {
    let p = Project::new("unused-coverage");
    p.write(
        "app.php",
        r"<?php
function active() {}
active();
interface Contract { public function dispatch(); }
trait Helpers { private function helper() {} }
enum State { case Ready; }
abstract class Worker {
    abstract protected function execute();
    private function __clone() {}
    public function dispatch() { $this->send(); }
    protected function prepare() {}
    private function send() {}
}
$other = new class { private function local() {} };
",
    );
    p.write(
        "excluded.php",
        "<?php class Excluded { function skipped() {} }",
    );
    p.write(
        "briarpatch.toml",
        "max_parameters=5\nexclude=['excluded.php']",
    );
    let review = p.local_json(&["review"], 0);
    assert_eq!(review["findings"], serde_json::json!([]));
    assert_eq!(
        review["coverage"],
        serde_json::json!({
            "functions":{"referenced":1,"uncertain":0,"candidates":0},
            "private_methods":{"referenced":1,"uncertain":0,"candidates":0},
            "unreviewed":{"classes":2,"interfaces":1,"traits":1,"enums":1,
                "public_methods":1,"protected_methods":1,"private_methods":3,"methods_without_body":2}
        })
    );
    assert_eq!(p.local_json(&[], 0)["review"], review);
    for args in [&[][..], &["review"][..]] {
        let text = String::from_utf8(p.local(args, 0).stdout).unwrap();
        assert!(text.contains("Unused-code review") && text.contains("Outside review"));
        assert!(
            text.contains("1 public") && text.contains("1 protected") && text.contains("3 private")
        );
    }
    p.write("bad.php", "<?php if (");
    for args in [&[][..], &["review"][..]] {
        let text = String::from_utf8(p.local(args, 2).stdout).unwrap();
        assert!(!text.contains("Unused-code review"));
    }
    assert_eq!(
        p.local_json(&[], 2)["review"].get("coverage"),
        Some(&serde_json::Value::Null)
    );
}

fn internal_project(name: &str) -> Project {
    let p = Project::new(name);
    fs::create_dir_all(p.0.join("src/Internal")).unwrap();
    p.write(
        "composer.json",
        r#"{"type":"project","autoload":{"psr-4":{"App\\":"src/"}}}"#,
    );
    p.write("index.php", "<?php echo 1;");
    p.write(
        "src/Internal/OldRate.php",
        "<?php namespace App\\Internal;\nfinal class OldRate { public function cost() {} }",
    );
    p
}

const CLASS_REVIEW: &[&str] = &["review", "--internal-classes", "src/Internal"];

#[test]
fn internal_class_review_requires_a_lone_declaration() {
    let p = internal_project("internal-class");
    let ordinary = p.local_json(&["review"], 0);
    assert_eq!(ordinary["coverage"]["unreviewed"]["classes"], 1);
    assert!(ordinary["findings"].as_array().unwrap().is_empty());
    let report = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(report["coverage"]["classes"]["candidates"], 1);
    assert_eq!(report["coverage"]["unreviewed"]["classes"], 0);
    assert_eq!(
        report["findings"][0],
        serde_json::json!({
            "kind":"class","path":"src/Internal/OldRate.php","line":2,"column":13,
            "name":"App\\Internal\\OldRate","reason":"no_reference_found"
        })
    );
    for caller in [
        r"use App\Internal\OldRate as Alias; new Alias();",
        r"function cost(\App\Internal\OldRate $r) {}",
        r"register(\App\Internal\OldRate::class);",
        r"class Child extends \App\Internal\OldRate {}",
        r"new ReflectionClass('App\Internal\OldRate');",
        r"return ['handler' => 'app\\internal\\oldrate'];",
        r"use App\Internal\OldRate;",
        r"new $class();",
        r"$class::run();",
        r"new ReflectionClass($type);",
        r"$container->get('Old' . 'Rate');",
        r"app($class);",
        r"$callback();",
        r"// OldRate",
        r"#[\App\Internal\OldRate] class Target {}",
        r"new \App\Internal\OLDRATE();",
    ] {
        p.write("consumer.php", &format!("<?php {caller}"));
        let r = p.local_json(CLASS_REVIEW, 0);
        assert_eq!(r["coverage"]["classes"]["candidates"], 0, "{caller}");
        assert!(
            r["findings"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f["kind"] != "class"),
            "{caller}"
        );
    }
    p.write("consumer.php", "<?php");
    let out = p.local(
        &[
            "review",
            "--internal-classes",
            "src/Internal",
            "--json-report",
            "saved.json",
        ],
        0,
    );
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains(r"App\Internal\OldRate")
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(p.0.join("saved.json")).unwrap()).unwrap();
    assert_eq!(saved["findings"], report["findings"]);
}

#[test]
fn internal_class_scope_fails_closed_and_keeps_uncertainty_visible() {
    let p = internal_project("internal-gaps");
    for invalid in ["../src", "/src", "src/../src", "--format"] {
        p.local(&["review", "--internal-classes", invalid], 2);
    }
    p.local(
        &[
            "review",
            "--internal-classes",
            "src",
            "--internal-classes",
            "src",
        ],
        2,
    );
    for invalid in ["missing", "src/Internal/OldRate.php"] {
        assert!(p.local_json(&["review", "--internal-classes", invalid], 2)["coverage"].is_null());
    }
    fs::rename(p.0.join("index.php"), p.0.join("start.php")).unwrap();
    let review = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone();
    assert_eq!(review()["uncertain"], 1);
    p.write("briarpatch.toml", "entry_points=['start.php']");
    assert_eq!(review()["candidates"], 1);
    p.write("briarpatch.toml", "entry_points=['missing.php']");
    assert!(p.local_json(CLASS_REVIEW, 2)["coverage"].is_null());
    p.write("briarpatch.toml", "exclude=['caller.php']");
    p.write("caller.php", r"<?php new App\Internal\OldRate();");
    p.write("dynamic.php", "<?php new $class();");
    let withheld = review();
    assert_eq!(withheld["withheld"].as_array().unwrap().len(), 3);
    assert_eq!(withheld["uncertain"], 1);
    assert_eq!(withheld["candidates"], 0);
    p.write("briarpatch.toml", "entry_points=['start.php']");
    assert_eq!(review()["referenced"], 1);
    p.write("caller.php", "<?php");
    p.write("dynamic.php", "<?php");
    p.write("view.blade.php", "{{ $x }}");
    assert_eq!(review()["uncertain"], 1);
    fs::remove_file(p.0.join("view.blade.php")).unwrap();
    p.write("composer.json",r#"{"type":"project","autoload":{"psr-4":{"App\\":"src/"}},"scripts":{"run":"App\\Internal\\OldRate::run"}}"#);
    assert_eq!(review()["uncertain"], 1);
    p.write(
        "composer.json",
        r#"{"type":"library","autoload":{"psr-4":{"App\\":"src/"}}}"#,
    );
    assert!(p.local_json(CLASS_REVIEW, 2)["coverage"].is_null());
    p.write(
        "composer.json",
        r#"{"type":"project","autoload":{"psr-4":{"App\\":"src/"}}}"#,
    );
    p.write("broken.php", "<?php if (");
    let broken = p.local_json(CLASS_REVIEW, 2);
    assert!(broken["coverage"].is_null());
    assert_eq!(broken["findings"], serde_json::json!([]));
}

#[test]
fn internal_classes_omit_framework_hooks_and_keep_cycles_off_the_list() {
    let p = internal_project("internal-hooks");
    for (name, code) in [
        ("OldRate", "abstract class OldRate {}"),
        ("Listener", "class Listener {}"),
        ("Worker", "#[Hook] final class Worker {}"),
        ("Parented", "class Parented extends Base {}"),
        ("Service", "final class Service implements Contract {}"),
        ("Shared", "class Shared { use Helpers; }"),
        (
            "Invoked",
            "final class Invoked { public function __invoke() {} }",
        ),
        ("Mismatch", "final class Other {}"),
        ("Pair", "final class Pair {} interface Marker {}"),
        (
            "First",
            "final class First { public function run(Second $s) {} }",
        ),
        (
            "Second",
            "final class Second { public function run(First $f) {} }",
        ),
    ] {
        p.write(
            &format!("src/Internal/{name}.php"),
            &format!(r"<?php namespace App\Internal; {code}"),
        );
    }
    p.write(
        "src/Outside.php",
        r"<?php namespace App; final class Outside {}",
    );
    let r = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(r["coverage"]["classes"]["referenced"], 2);
    assert_eq!(r["coverage"]["classes"]["uncertain"], 0);
    assert_eq!(r["coverage"]["classes"]["candidates"], 0);
    assert_eq!(r["coverage"]["unreviewed"]["classes"], 10);
    p.write(
        "src/Internal/First.php",
        r"<?php namespace App\Internal; final class First {}",
    );
    let r = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(r["coverage"]["classes"]["candidates"], 1);
    assert_eq!(r["findings"][0]["name"], r"App\Internal\Second");
}

#[test]
fn internal_class_review_respects_custom_vendor_and_incomplete_lookup() {
    let p = internal_project("internal-vendor");
    p.write("composer.json",r#"{"type":"project","config":{"vendor-dir":"deps"},"autoload":{"psr-4":{"App\\":"src/"}}}"#);
    fs::create_dir_all(p.0.join("deps/composer")).unwrap();
    p.write("deps/broken.php", "<?php if (");
    let plain = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(plain["coverage"]["classes"]["candidates"], 1);
    let args = [
        "review",
        "--with-vendor",
        "--internal-classes",
        "src/Internal",
    ];
    let broken = p.local_json(&args, 2);
    assert!(broken["coverage"].is_null());
    assert_eq!(broken["findings"], serde_json::json!([]));
    p.write("deps/composer/installed.json", r#"{"packages":[]}"#);
    let linked = p.local_json(&args, 0);
    assert_eq!(linked["coverage"], plain["coverage"]);
    assert_eq!(linked["findings"], plain["findings"]);
}

#[test]
fn bounded_class_lookups_keep_only_plausible_targets_off_the_list() {
    let p = internal_project("bounded-lookups");
    p.write(
        "src/Internal/Spare.php",
        r"<?php namespace App\Internal; final class Spare {}",
    );
    for (caller, referenced) in [
        (r"use App\Internal\OldRate as Alias; app(Alias::class);", 1),
        (r"app()->make(\App\Internal\OldRate::class);", 1),
        (r"new ('App\\Internal\\Old' . $x . 'Rate')();", 0),
        (
            r"new ('App\\Internal\\Old' . $x)(); new ('App\\Internal\\Foo' . $y)();",
            0,
        ),
        (r"resolve(\App\Internal\OldRate::class);", 1),
        (r"$container?->get(\App\Internal\OldRate::class);", 1),
        (r"Container::make(\App\Internal\OldRate::class);", 1),
        (r"$container->makeWith('App\Internal\OldRate');", 0),
        (r#"app("App\\Internal\\Old\x52ate");"#, 0),
        (r"new ('App\\Internal\\Old' . $suffix)();", 0),
        (r"new ('\\APP\\INTERNAL\\OLD' . $suffix)();", 0),
        (r#"new ("App\\Internal\\Old{$suffix}")();"#, 0),
        (r"($prefix . 'Rate')::cost();", 0),
        (r"new ('App\\Internal\\O' . $middle . 'ate')();", 0),
    ] {
        p.write("caller.php", &format!("<?php {caller}"));
        let r = p.local_json(CLASS_REVIEW, 0);
        let counts = &r["coverage"]["classes"];
        assert_eq!(counts["withheld"], serde_json::json!([]), "{caller}");
        assert_eq!(counts["referenced"], referenced, "{caller}");
        assert_eq!(counts["uncertain"], 1 - referenced, "{caller}");
        assert_eq!(counts["candidates"], 1, "{caller}");
        assert_eq!(r["findings"][0]["name"], r"App\Internal\Spare", "{caller}");
    }
    p.write(
        "caller.php",
        r"<?php $query->get(); Factory::make(); app(); new ('Other\\' . $kind)();",
    );
    let r = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(r["coverage"]["classes"]["candidates"], 2);
    assert_eq!(
        r["coverage"]["classes"]["container_calls"],
        serde_json::json!({"bounded":3,"unresolved":0})
    );
    p.write("unresolved.php", r"<?php $container->get($id);");
    let r = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(
        r["coverage"]["classes"]["container_calls"],
        serde_json::json!({"bounded":3,"unresolved":1})
    );
    assert_eq!(r["coverage"]["classes"]["uncertain"], 2);
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("bounded 3 · unresolved 1"));
}

#[test]
fn an_unknown_lookup_still_vetoes_every_candidate() {
    let p = internal_project("unknown-lookups");
    p.write(
        "bounded.php",
        r"<?php $query->get(); app(\App\Elsewhere::class);",
    );
    for caller in [
        r"new $class();",
        r"new ($a . $b)();",
        r"new (trim($class))();",
        r"$container->get($id);",
        r"$container?->get(...$args);",
        r"Container::make(service: $service);",
        r"app(...$arguments);",
        r"app('some.alias');",
        r"resolve($class);",
        r"app('Old' . 'Rate');",
        r"app(\Other::class, $args);",
        r"app($obj::class);",
        r"$container->$method();",
        r"$fn();",
        r"new ReflectionClass($type);",
    ] {
        p.write("unknown.php", &format!("<?php {caller}"));
        let r = p.local_json(CLASS_REVIEW, 0);
        let c = &r["coverage"]["classes"];
        assert_eq!(c["candidates"], 0, "{caller}");
        assert_eq!(c["uncertain"], 1, "{caller}");
        assert_eq!(c["withheld"].as_array().unwrap().len(), 1, "{caller}");
    }
}

fn laravel_internal(name: &str) -> Project {
    let p = internal_project(name);
    p.write("composer.json",r#"{"type":"project","require":{"laravel/framework":"^13","filament/filament":"^5"},"autoload":{"psr-4":{"App\\":"src/"}}}"#);
    p
}

#[test]
fn blade_protects_visible_class_names_and_withholds_unknown_callers() {
    let p = laravel_internal("blade-class");
    p.write(
        "src/Internal/Spare.php",
        r"<?php namespace App\Internal; final class Spare {}",
    );
    let file = "view.blade.php";
    p.write(file, "<p>{{ $title }}</p>");
    let ordinary = p.local_json(&["review"], 0);
    let review = || p.local_json(CLASS_REVIEW, 0);
    let r = review();
    assert_eq!(r["coverage"]["classes"]["candidates"], 2);
    assert_eq!(r["ignored"], ordinary["ignored"]);
    assert_eq!(r["parsed"], ordinary["parsed"]);
    for source in [
        r"{{ \App\Internal\OldRate::class }}",
        r"@inject('rate', 'App\Internal\OldRate') <p>{{ $rate }}</p>",
        r"{{ app(\App\Internal\OldRate::class) }}",
    ] {
        p.write(file, source);
        let r = review();
        assert_eq!(r["coverage"]["classes"]["uncertain"], 1, "{source}");
        assert_eq!(r["coverage"]["classes"]["candidates"], 1, "{source}");
        assert_eq!(r["findings"][0]["name"], r"App\Internal\Spare");
        assert_eq!(p.local_json(&["review"], 0), ordinary);
    }
    p.write("other.blade.php", "<p>Static</p>");
    for source in [
        r"{{ app($name) }}",
        r"@inject('rate',$service)",
        r"@inject('rate', 'billing')",
        r"{{ app(Rate::class) }}",
        r"@php new $type(); @endphp",
        r"<x-alert />",
        r"<livewire:foo/>",
        r"<?php new $type();",
        r"{{ $title",
        r"{!! $markup !!}",
        r"@custom($name)",
        r"{{ $title }}{{ $name::run() }}",
    ] {
        p.write(file, source);
        let r = review();
        let c = &r["coverage"]["classes"];
        assert_eq!(c["candidates"], 0, "{source}");
        assert_eq!(
            c["blade_templates"],
            serde_json::json!({"bounded":1,"unresolved":1})
        );
        assert!(!c["withheld"].as_array().unwrap().is_empty());
    }
}

#[test]
fn laravel_data_operations_require_known_receivers_and_keep_nested_lookups() {
    let p = laravel_internal("laravel-data");
    let review = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone();
    for caller in [
        r"use Illuminate\Support\Collection as Bag; function run(Bag $bag){ $bag->get($key); }",
        r"(new \Illuminate\Database\Query\Builder($db))->get($columns);",
        r"function run(\Illuminate\Database\Eloquent\Builder $q){ $q->get(['name']); }",
        r"function run(\Illuminate\Database\Eloquent\Factories\Factory $f){ $f->make($attrs); }",
        r"\Illuminate\Support\Facades\Validator::make($data,$rules);",
        r"\Illuminate\Support\Facades\Route::get('/foo', [\App\Http\Other::class,'show']);",
        r"use Filament\Tables\Columns\TextColumn as Field; Field::make('label');",
    ] {
        p.write("calls.php", &format!("<?php {caller}"));
        let c = review();
        assert_eq!(c["candidates"], 1, "{caller}");
        assert_eq!(c["framework_calls"], 1, "{caller}");
        assert_eq!(c["container_calls"]["unresolved"], 0);
    }
    for caller in [
        r"$container->get($key);",
        r"\Illuminate\Support\Facades\Route::get('/foo',[$handler,'run']);",
        r"\Illuminate\Support\Facades\Route::get('/foo',fn()=>app($class));",
        r"\Illuminate\Support\Facades\Cache::get(...$args);",
        r"\Illuminate\Support\Facades\Validator::make(data: $data,rules: $rules);",
        r"function run(\App\Collection $bag){ $bag->get($key); }",
        r"function run(\Illuminate\Support\Collection $bag){ $bag = $container; $bag->get($key); }",
        r"\Illuminate\Support\Facades\Route::get('/foo', $action);",
        r"class A { function route(){\Illuminate\Support\Facades\Route::get('/foo', static::class);} }",
        r"\Illuminate\Support\Facades\Validator::make(app($id),$rules);",
        r"\Filament\Tables\Columns\TextColumn::make($field);",
        r"\App\TextColumn::make('label');",
        r"\Illuminate\Container\Container::getInstance()->make($id);",
    ] {
        p.write("calls.php", &format!("<?php {caller}"));
        assert_eq!(review()["candidates"], 0, "{caller}");
    }
    p.write(
        "calls.php",
        r"<?php \Illuminate\Support\Facades\Validator::make($data,$rules);",
    );
    p.write(
        "override.php",
        r"<?php namespace Illuminate\Support\Facades; class Validator {}",
    );
    assert_eq!(review()["candidates"], 0);
    p.write(
        "override.php",
        r"<?php class Custom extends \Illuminate\Support\Facades\Validator {}",
    );
    assert_eq!(review()["candidates"], 0);
    p.write("override.php", "<?php");
    p.write(
        "calls.php",
        r"<?php \Filament\Tables\Columns\TextColumn::make('label');",
    );
    p.write("composer.json",r#"{"type":"project","require":{"laravel/framework":"^13"},"autoload":{"psr-4":{"App\\":"src/"}}}"#);
    assert_eq!(review()["candidates"], 0);
    p.write(
        "calls.php",
        r"<?php \Illuminate\Support\Facades\Validator::make($data,$rules);",
    );
    p.write(
        "composer.json",
        r#"{"type":"project","autoload":{"psr-4":{"App\\":"src/"}}}"#,
    );
    assert_eq!(review()["candidates"], 0);
}

#[test]
fn template_and_framework_evidence_share_the_project_scope() {
    let p = laravel_internal("blade-scope");
    p.write(
        "index.php",
        r"<?php \Illuminate\Support\Facades\Cache::get($key);",
    );
    p.write("page.BLADE.PHP", r"{{ $title }}");
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("Recognised framework calls · 1"));
    assert!(text.contains("Blade templates · bounded 1 · unresolved 0"));
    let review = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone();
    assert_eq!(review()["candidates"], 1);
    fs::write(p.0.join("page.BLADE.PHP"), [0xff]).unwrap();
    assert_eq!(review()["blade_templates"]["unresolved"], 1);
    p.write("briarpatch.toml", "exclude=['page.BLADE.PHP']");
    let excluded = review();
    assert_eq!(
        excluded["blade_templates"],
        serde_json::json!({"bounded":0,"unresolved":0})
    );
    assert_eq!(excluded["candidates"], 0);
}

#[test]
fn blade_control_flow_preserves_callers_and_rejects_unknown_expressions() {
    let p = laravel_internal("blade-flow");
    p.write(
        "src/Internal/Spare.php",
        r"<?php namespace App\Internal; final class Spare {}",
    );
    let review = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone();
    let view = "flow.blade.php";
    let source = r"@if ($account?->enabled)
        @foreach ($account->rates as $key => $rate)
          @if (!$rate->hidden) {{ $rate?->label }} @elseif($flag)
          {{ \App\Internal\OldRate::class }} @else {{ $key }} @endif
        @endforeach
        @else @unless($disabled) {{ $fallback }} @endunless @endif";
    p.write(view, source);
    let c = review();
    assert_eq!(c["candidates"], 1, "{c}");
    assert_eq!(c["uncertain"], 1);
    p.write(
        view,
        &source.replace(r"\App\Internal\OldRate::class", "$value"),
    );
    assert_eq!(review()["candidates"], 2);
    p.write(
        view,
        r"@extends('layouts.main')
        @section('title', 'Monthly rates')
        @section('body')
        @isset($data['account'])
          @foreach($data['account']->rates as $rate)
            {{-- The name is optional --}}
            {{ $rate[0]['label'] }} {{ $rate['owner']?->name }}
          @endforeach
        @else @yield('fallback') @endisset
        @endsection",
    );
    assert_eq!(review()["candidates"], 2);
    for bad in [
        "@foreach ($items as $item) {{ $item->run() }} @endforeach",
        "@if (app($id)) @endif",
        "@if ($x) @else @else @endif",
        "@if ($x) @else @elseif ($y) @endif",
        "@if ($x) @endforeach",
        "@if ($x) @foreach ($items as $item) @endif @endforeach",
        "@foreach ($items as $item) @php new $type(); @endphp @endforeach",
        "@foreach ($items as $row->field) @endforeach",
        "@endif",
        "@if ($condition)",
        "@if ($x) @endif($fn())",
        "@section('title', app($service))",
        "@section('title', 'text'.app($id).'more')",
        "@extends($layout)",
        "{{ $data[$class] }}",
        "{{ $data['key']->run() }}",
        "{{ $data['key' . $suffix] }}",
        "{{-- broken }}",
        "{{-- comment --}} {{ app($id) }}",
        "@if ($condition) @endifExtra",
        "{{ $x->$method }}",
        "{{ $x?->foo::class }}",
        "@foreach (resolve($key) as $v) @endforeach",
    ] {
        p.write(view, bad);
        assert_eq!(review()["candidates"], 0, "{bad}");
    }
}

#[test]
fn unresolved_class_blockers_are_counted_once_and_ranked() {
    let p = laravel_internal("blocker-counts");
    p.write("one.blade.php", "{{ $a->run() }} @custom($name)");
    p.write("two.blade.php", "{{ $b->run() }}");
    p.write("three.blade.php", "@custom($name)");
    p.write(
        "calls.php",
        r"<?php $a->get($key); $b->get($id); app($id); \App\Collection::make($value);",
    );
    p.write(
        "dynamic.php",
        r"<?php new $type(); $fn(); $object->$method(); class_exists($type); // class_exists",
    );
    let c = &p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"];
    assert_eq!(
        c["blade_blockers"],
        serde_json::json!({"echo":2,"directive":1})
    );
    assert_eq!(
        c["lookup_blockers"],
        serde_json::json!({"instance_get":2,"helper":1,"static_make":1})
    );
    assert_eq!(
        c["dynamic_blockers"],
        serde_json::json!({"class_operand":1,"function":1,"method":1})
    );
    assert_eq!(c["indirect_markers"], serde_json::json!(["class_exists"]));
    assert_eq!(c["container_calls"]["unresolved"], 4);
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("echo 2 · directive 1"), "{text}");
    assert!(
        text.contains("instance get 2 · helper 1 · static make 1"),
        "{text}"
    );
}

#[test]
fn framework_class_review_checks_literal_routes_and_accessor_callbacks() {
    let p = laravel_internal("laravel-ops");
    let review = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone();
    for caller in [
        r"Route::get('/rates', ['uses'=>'RateController@index', 'as'=>'rates']);",
        r"Route::get('/rates', 'RateController@index');",
        r"Attribute::make(get: static fn ($value) => $value, set: fn ($v) => $v);",
        r"\Filament\Actions\Testing\TestAction::make('save');",
        r"\Filament\Forms\Components\Textarea::make('notes');",
        r"\Filament\Schemas\Components\Grid::make(2);",
        r"Attribute::make(set: function($v){return $v;});",
    ] {
        p.write("use.php",&format!(r"<?php use Illuminate\Support\Facades\Route; use Illuminate\Database\Eloquent\Casts\Attribute; {caller}"));
        let c = review();
        assert_eq!(c["framework_calls"], 1, "{caller}");
        assert_eq!(c["candidates"], 1, "{caller}");
    }
    for caller in [
        r"Route::get('/rates',['uses'=>$action]);",
        r"Route::get('/rates',['uses'=>'RateController@index', 'as'=>'rates','other'=>$x]);",
        r"Route::get('/rates','Rate@show');",
        r"Route::get('/rates','RateController@' . $action);",
        r"Attribute::make(get: $fn);",
        r"Attribute::make(get: fn()=>app($key));",
        r"Attribute::make(other: fn()=>1);",
        r"Route::get('/rates',['uses'=>'RateController@index', 'as'=>$dynamic]);",
        r"Route::get('/rates',['uses'=>'RateController@index', 'uses'=>'OtherController@index']);",
        r"\App\Textarea::make('notes');",
    ] {
        p.write("use.php",&format!(r"<?php use Illuminate\Support\Facades\Route; use Illuminate\Database\Eloquent\Casts\Attribute; {caller}"));
        assert_eq!(review()["candidates"], 0, "{caller}");
    }
}

#[test]
fn known_local_callable_invocations_preserve_the_target_and_release_unrelated_classes() {
    let p = internal_project("known-local-calls");
    p.write(
        "src/Internal/Spare.php",
        r"<?php namespace App\Internal; final class Spare {}",
    );
    for body in [
        r"$run = static fn() => new Rate(); $run();",
        r"$run = function() { return Rate::cost(); }; $run();",
        r"$run = [Rate::class, 'cost']; $run();",
        r"$run = Rate::cost(...); $run();",
        r"(static fn() => new Rate())();",
    ] {
        for owner in [
            format!("function task() {{ {body} }}"),
            format!("class Worker {{ public function task() {{ {body} }} }}"),
            format!("register(function () {{ {body} }});"),
        ] {
            p.write(
                "caller.php",
                &format!(r"<?php use App\Internal\OldRate as Rate; {owner}"),
            );
            let r = p.local_json(CLASS_REVIEW, 0);
            let c = &r["coverage"]["classes"];
            assert_eq!(c["referenced"], 1, "{owner}: {c}");
            assert_eq!(c["candidates"], 1, "{owner}: {c}");
            assert_eq!(c["known_callable_calls"], 1);
            assert_eq!(c["dynamic_blockers"], serde_json::json!({}));
            assert_eq!(
                r["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|f| f["kind"] == "class")
                    .unwrap()["name"],
                r"App\Internal\Spare"
            );
        }
    }
    p.write(
        "caller.php",
        r"<?php function example(){ $work=fn()=>1; $work(); $work(); }",
    );
    let r = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(r["coverage"]["classes"]["known_callable_calls"], 2);
    assert_eq!(r["coverage"]["classes"]["candidates"], 2);
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("Known callable invocations · 2"));
    let plain = p.local_json(&["review"], 0);
    assert!(plain["coverage"].get("classes").is_none());
}

#[test]
fn callable_aliases_escapes_and_unknown_scopes_still_withhold_class_candidates() {
    let p = internal_project("unknown-local-calls");
    for body in [
        r"$run(); $run=fn()=>1;",
        r"if ($x) { $run=fn()=>1; } $run();",
        r"$run=fn()=>1; $run=$x; $run();",
        r"$run=fn()=>1; while ($x) { $run(); $run=$x; }",
        r"$run=fn()=>1; mutate($run); $run();",
        r"$run=fn()=>1; $alias=&$run; $run();",
        r"$run=fn()=>1; $run(); $alias=&$run;",
        r"$run=fn()=>1; $set=function() use (&$run) { $run='app'; }; $run();",
        r"$run=fn()=>1; extract($data); $run();",
        r"$run=fn()=>1; $$key=$x; $run();",
        r"$run=fn()=>1; include 'setup.php'; $run();",
        r"$run=fn()=>1; foreach ($values as &$run) {} $run();",
        r"$run=fn()=>1; try {} catch (Exception $run) {} $run();",
        r"$run=fn()=>1; $inner=function ($run) { $run(); }; $inner();",
        r"$run=[Handler::class,$method]; $run();",
        r"$run=[$class,'run']; $run();",
        r"$run=[Container::class,'make']; $run($id);",
        r"$run=Container::get(...); $run($id);",
        r"$run='app'; $run($id);",
        r"$run=fn()=> $unknown(); $run();",
        r"$run=fn()=>1; $run($unknown());",
        r"$run=fn()=>1; $run(); $GLOBALS['run']();",
    ] {
        p.write("caller.php", &format!("<?php function task() {{ {body} }}"));
        let c = &p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"];
        assert_eq!(c["candidates"], 0, "{body}: {c}");
        assert!(
            c["dynamic_blockers"]["function"].as_u64().unwrap_or(0) > 0,
            "{body}: {c}"
        );
    }
    for source in [
        r"$run=fn()=>1; $run();",
        r"function task(Closure $run){$run();}",
        r"function task(callable $run){$run();}",
        r"function task(&$run){$run=fn()=>1; $run();}",
        r"register(function () use (&$run){$run=fn()=>1; $run();});",
        r"function task(){ $run=fn()=>app($id); $run(); }",
        r"function task(){ $run=fn()=>1; $run(new $type()); }",
    ] {
        p.write("caller.php", &format!("<?php {source}"));
        let c = &p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"];
        assert_eq!(c["candidates"], 0, "{source}: {c}");
    }
}

#[test]
fn class_callables_follow_stable_value_captures_only() {
    let p = internal_project("captured-class-calls");
    for target in ["static fn()=>1", "[Handler::class,'run']"] {
        let body = format!(
            "$run={target}; $proxy=function() use ($run) {{ return $run(); }}; $arrow=fn()=> $run(); $proxy(); $arrow();"
        );
        p.write("caller.php", &format!("<?php function task() {{ {body} }}"));
        let c = &p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"];
        assert_eq!(c["known_callable_calls"], 4, "{body}: {c}");
        assert_eq!(c["candidates"], 1);
    }
    for body in [
        "$run=fn()=>1; $proxy=function() use ($run){$run=$other; $run();}; $proxy();",
        "$run=fn()=>1; $proxy=fn($run)=>$run(); $proxy($other);",
        "$run=fn()=>1; $proxy=fn()=>$run(); mutate($run);",
        "$run=fn()=>1; $proxy=function()use(&$run){$run();};",
        "$proxy=fn()=>$run(); $run=fn()=>1;",
    ] {
        p.write("caller.php", &format!("<?php function task() {{ {body} }}"));
        let c = &p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"];
        assert_eq!(c["dynamic_blockers"]["function"], 1, "{body}: {c}");
        assert_eq!(c["candidates"], 0);
    }
}

#[test]
fn framework_defaults_and_components_require_matching_receivers_and_arguments() {
    let p = laravel_internal("framework-receivers");
    let review = |caller: &str| {
        p.write("use.php", &format!(r"<?php use Illuminate\Support\Facades\Cache as Store; use Filament\Schemas\Components as UI; {caller}"));
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone()
    };
    for caller in [
        "Store::get($key, false);",
        "Store::get($key, fn()=>1);",
        r"function read(\Illuminate\Support\Collection $items){$items->get($key, []);}",
        r"function read(\Illuminate\Cache\Repository $cache){$cache->get($key, null);}",
        r"UI\Group::make([]);",
        r"UI\Group::make(fn()=>[]);",
        r"UI\Grid::make(['sm'=>2]);",
        r"UI\Livewire::make(\App\Widget::class,['id'=>1]);",
        r"UI\EmbeddedSchema::make('form');",
        r"UI\Tabs\Tab::make('Details');",
        r"\Filament\Widgets\StatsOverviewWidget\Stat::make('Count', $value);",
        r"\Filament\Forms\Components\Toggle::make('enabled');",
        r"\Filament\Forms\Components\Hidden::make('id');",
        r"\Filament\Infolists\Components\ViewEntry::make('detail');",
        r"\Filament\Tables\Filters\Filter::make('active');",
    ] {
        let c = review(caller);
        assert_eq!(c["framework_calls"], 1, "{caller}: {c}");
        assert_eq!(c["candidates"], 1, "{caller}");
    }
    for caller in [
        "Store::get($key, $callback);",
        "Store::get($key, default: 1);",
        "Store::get($key, ...$args);",
        "Store::get($key, 1, 2);",
        "Store::get($key, fn()=>app($id));",
        r"function read(\Illuminate\Support\Collection $items){$items=$other; $items->get($key, []);}",
        r"function read(\Illuminate\Container\Container $items){$items->get($key, []);}",
        r"class Example {function read(){$this->get($key, null);}}",
        r"\App\Group::make([]);",
        r"UI\Group::make([app($id)]);",
        r"UI\Group::make($fields);",
        r"UI\Grid::make('columns');",
        r"UI\Livewire::make($class,[]);",
        r"UI\Livewire::make('name',[]);",
        r"UI\Livewire::make(\App\Widget::class,$params);",
        r"\Filament\Widgets\StatsOverviewWidget\Stat::make('Count');",
        r"\Filament\Forms\Components\Toggle::make($field);",
    ] {
        let c = review(caller);
        assert_eq!(c["container_calls"]["unresolved"], 1, "{caller}: {c}");
        assert_eq!(c["candidates"], 0, "{caller}");
    }
    let c = review(r"UI\Group::make([UI\Livewire::make(\App\Internal\OldRate::class,[])]);");
    assert_eq!(c["framework_calls"], 2);
    assert_eq!(c["referenced"], 1);
    assert_eq!(c["candidates"], 0);
    p.write(
        "override.php",
        r"<?php class Custom extends \Filament\Schemas\Components\Group {}",
    );
    let c = review(r"UI\Group::make([]);");
    assert_eq!(c["lookup_blockers"]["unconfirmed_framework"], 1);
    assert_eq!(c["candidates"], 0);
}

#[test]
fn query_reads_require_an_unbroken_builder_chain() {
    let p = laravel_internal("query-chain");
    let review = |caller: &str| {
        p.write("use.php", &format!(r"<?php use Illuminate\Support\Facades\DB as Data; use Illuminate\Database\Query\Builder as Query; {caller}"));
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone()
    };
    for caller in [
        "Data::table('items')->get(['id']);",
        "Data::query()->from('items')->where('id', 1)->orderBy('id')->limit(2)->get($cols);",
        r"\Illuminate\Support\Facades\DB::table('items')->leftJoin('t','t.id','=','items.id')->whereIn('t.id',$ids)->groupBy('id')->get(['id']);",
        "function run(Query $q){ ($q->whereNull('deleted'))->orderByDesc('id')->get($cols); }",
        "function run(){ $q=new Query($db); $q->select('id')->distinct()->get($cols); }",
    ] {
        let c = review(caller);
        assert_eq!(c["framework_calls"], 1, "{caller}: {c}");
        assert_eq!(c["candidates"], 1, "{caller}");
    }
    for caller in [
        r"\App\DB::table('items')->where('id', 1)->get($cols);",
        r"\App\Item::query()->where('id', 1)->get($cols);",
        "Data::table('items')->when($test, $callback)->get($cols);",
        "Data::table('items')->custom()->where('id',1)->get($cols);",
        "Data::table('items')->first()->get($cols);",
        "Data::table('items')->$method()->get($cols);",
        "Data::table('items')->where(...$args)->get($cols);",
        "Data::table(table:'items')->get($cols);",
        "Data::table('items')->orderBy()->get($cols);",
        "Data::table('items')->addSelect()->get($cols);",
        "Data::table('items')->get(...$args);",
        "Data::table('items')->get($a,$b);",
        "Data::select('items')->get($cols);",
        "function run(Query $q){ $q=$other; $q->whereNull('id')->get($cols); }",
        "function run(Query $q){ mutate($q); $q->whereNull('id')->get($cols); }",
        "function run($q){ $q->whereNull('id')->get($cols); }",
    ] {
        let c = review(caller);
        assert_eq!(c["lookup_blockers"]["instance_get"], 1, "{caller}: {c}");
        assert_eq!(c["candidates"], 0, "{caller}");
    }
    let c = review("Data::table('items')->where('id',app($key))->get($cols);");
    assert_eq!(c["framework_calls"], 1);
    assert_eq!(c["lookup_blockers"]["helper"], 1);
    assert_eq!(c["candidates"], 0);
    let c = review(r"Data::table('items')->get('App\\Internal\\OldRate');");
    assert_eq!(c["container_calls"]["bounded"], 1);
    assert_eq!(c["framework_calls"], 0);
    assert_eq!(c["candidates"], 0);
    let caller = "Data::table('items')->whereNull('id')->get($cols);";
    for shadow in [
        r"\Illuminate\Support\Facades\DB::shouldReceive('table');",
        r"\Illuminate\Support\Facades\DB::{$flag ? 'spy' : 'partialMock'}();",
        r"use Illuminate\Support\Facades\DB as Store; Store::swap($custom);",
        r"\Illuminate\Support\Facades\DB::extend('custom', $callback);",
        r"\Illuminate\Database\DatabaseManager::macro('table', $callback);",
        r"\Illuminate\Database\Connection::resolverFor('mysql', $callback);",
        r"namespace Illuminate\Support\Facades; class DB {}",
        r"new class extends \Illuminate\Database\Query\Builder {};",
        r"class Custom extends \Illuminate\Database\Query\Builder {}",
        r"class Custom extends \Illuminate\Database\Connection {}",
        r"class Custom extends \Illuminate\Database\DatabaseManager {}",
    ] {
        p.write("shadow.php", &format!("<?php {shadow}"));
        let c = review(caller);
        assert_eq!(
            c["lookup_blockers"]["database_override"], 1,
            "{shadow}: {c}"
        );
        assert_eq!(c["candidates"], 0);
    }
    p.write("shadow.php", "<?php");
    p.write(
        "composer.json",
        r#"{"type":"project","autoload":{"psr-4":{"App\\":"src/"}}}"#,
    );
    let c = review(caller);
    assert_eq!(c["lookup_blockers"]["unconfirmed_framework"], 1);
    assert_eq!(c["candidates"], 0);
}

#[test]
fn development_mocks_only_bound_literal_query_columns() {
    let p = laravel_internal("dev-query-mock");
    fs::create_dir(p.0.join("tests")).unwrap();
    let manifest = r#"{"type":"project","require":{"laravel/framework":"^13"},"autoload":{"psr-4":{"App\\":"src/"}},"autoload-dev":{"psr-4":{"Tests\\":"tests/"}}}"#;
    p.write("composer.json", manifest);
    let test = r"<?php namespace Tests; use Illuminate\Support\Facades\DB as Store;
        class ReadTest extends \PHPUnit\Framework\TestCase {
            public function testRead(){ Store::swap($mock); }
        }";
    let review = |columns: &str| {
        p.write("read.php", &format!(r"<?php \Illuminate\Support\Facades\DB::table('items')->whereNull('deleted')->get({columns});"));
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone()
    };
    p.write("tests/ReadTest.php", test);
    for columns in ["['id']", "['items.id','name']"] {
        let c = review(columns);
        assert_eq!(c["candidates"], 1, "{c}");
        assert_eq!(c["container_calls"]["bounded"], 1);
        assert_eq!(c["framework_calls"], 0);
    }
    for columns in [
        "$cols",
        "[$name]",
        "['id', ...$rest]",
        "['key'=>'id']",
        "['*']",
        "['App\\\\Internal\\\\OldRate']",
        "[]",
    ] {
        let c = review(columns);
        assert_eq!(
            c["lookup_blockers"]["database_override"], 1,
            "{columns}: {c}"
        );
        assert_eq!(c["candidates"], 0);
    }
    assert_eq!(review(r#"["Old\x52ate"]"#)["candidates"], 0);
    p.write(
        "tests/ReadTest.php",
        &test.replace(
            "Store::swap($mock);",
            r"Store::shouldReceive('connection'); new \App\Internal\OldRate();",
        ),
    );
    let c = review("['id']");
    assert_eq!(c["referenced"], 1);
    assert_eq!(c["container_calls"]["unresolved"], 0);
    for other in [
        test.replace("testRead", "helper"),
        test.replace("Store::swap($mock)", "Store::extend('custom',$callback)"),
        test.replace(
            "Store::swap($mock)",
            "register(function(){Store::swap($mock);})",
        ),
        test.replace("extends \\PHPUnit\\Framework\\TestCase", ""),
        format!("{test} Store::swap($mock);"),
    ] {
        p.write("tests/ReadTest.php", &other);
        assert_eq!(
            review("['id']")["lookup_blockers"]["database_override"],
            1,
            "{other}"
        );
    }
    p.write("tests/ReadTest.php", test);
    p.write(
        "override.php",
        r"<?php \Illuminate\Support\Facades\DB::swap($other);",
    );
    assert_eq!(review("['id']")["candidates"], 0);
    p.write(
        "override.php",
        r"<?php class Custom extends \Illuminate\Database\Query\Builder {}",
    );
    assert_eq!(review("['id']")["candidates"], 0);
    p.write("override.php", "<?php");
    p.write(
        "second.php",
        r"<?php \Illuminate\Support\Facades\DB::query()->from('items')->get($columns);",
    );
    let c = review("['id']");
    assert_eq!(c["lookup_blockers"]["database_override"], 1);
    assert_eq!(c["container_calls"]["bounded"], 1);
    assert_eq!(c["candidates"], 0);
    p.write("second.php", "<?php");
    p.write(
        "z.php",
        r"<?php \Illuminate\Support\Facades\DB::swap($custom);",
    );
    assert_eq!(review("['id']")["candidates"], 0);
    p.write("z.php", "<?php");
    for extra in [
        r#""classmap":["tests/"]"#,
        r#""classmap":["tests/?eadTest.php"]"#,
        r#""files":["tests/ReadTest.php"]"#,
        r#""psr-0":{"Tests\\":"tests/"}"#,
    ] {
        p.write(
            "composer.json",
            &manifest.replacen(r#""psr-4":"#, &format!(r#"{extra},"psr-4":"#), 1),
        );
        assert_eq!(review("['id']")["candidates"], 0, "{extra}");
    }
    p.write(
        "composer.json",
        &manifest.replace(r#""App\\":"src/""#, r#""App\\":"src/","Tests\\":"tests/""#),
    );
    assert_eq!(review("['id']")["candidates"], 0);
}

#[test]
fn anonymous_construction_keeps_nested_class_evidence_without_a_dynamic_lookup() {
    let p = internal_project("anonymous-construction");
    p.write(
        "src/Internal/Spare.php",
        r"<?php namespace App\Internal; final class Spare {}",
    );
    p.write("caller.php", "<?php new class {};");
    let plain = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(plain["coverage"]["classes"]["candidates"], 2);
    let review = |expr: &str| {
        p.write(
            "caller.php",
            &format!(r"<?php use App\Internal\OldRate as Rate; {expr};"),
        );
        p.local_json(CLASS_REVIEW, 0)
    };
    for expr in [
        "new class(new Rate()) { public function __construct($rate) {} }",
        "new class { public function price(Rate $rate) {} }",
        "new #[Rate] class {}",
        "new class { public function create() { return new class {
            public function rate() { return new Rate(); }
        }; } }",
    ] {
        let r = review(expr);
        let c = &r["coverage"]["classes"];
        assert_eq!(c["dynamic_blockers"], serde_json::json!({}), "{expr}: {c}");
        assert_eq!(c["referenced"], 1, "{expr}");
        assert_eq!(c["candidates"], 1, "{expr}");
        assert_eq!(r["findings"][0]["name"], r"App\Internal\Spare");
    }
    for expr in [
        "new class(new $type()) {}",
        "new class { public function run() { return new $type(); } }",
        "new class {}; new $type()",
    ] {
        let r = review(expr);
        let c = &r["coverage"]["classes"];
        assert_eq!(c["dynamic_blockers"]["class_operand"], 1, "{expr}: {c}");
        assert_eq!(c["candidates"], 0);
    }
    let r = review("new class(app($id)) {}");
    let c = &r["coverage"]["classes"];
    assert_eq!(c["lookup_blockers"]["helper"], 1);
    assert_eq!(c["candidates"], 0);
}

#[test]
fn test_only_references_are_separate_from_unused_class_candidates() {
    let p = internal_project("test-references");
    fs::create_dir_all(p.0.join("tests/uat")).unwrap();
    p.write(
        "src/Internal/Service.php",
        r"<?php namespace App\Internal; class Service {}",
    );
    p.write(
        "tests/Feature.php",
        "<?php use App\\Internal\\OldRate as Alias;\nnew Alias();\nnew \\App\\Internal\\Service();",
    );
    p.write(
        "tests/uat/run.php",
        "<?php\napp(\\App\\Internal\\OLDRATE::class);",
    );
    let r = p.local_json(CLASS_REVIEW, 0);
    let c = &r["coverage"]["classes"];
    let rows = &c["test_only_references"];
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(rows[0]["name"], r"App\Internal\OldRate");
    assert_eq!(rows[0]["path"], "src/Internal/OldRate.php");
    assert_eq!(rows[0]["line"], 2);
    assert_eq!(
        rows[0]["references"],
        serde_json::json!([
            {"path":"tests/Feature.php","line":2,"column":5},
            {"path":"tests/uat/run.php","line":2,"column":5}
        ])
    );
    assert_eq!(rows[1]["name"], r"App\Internal\Service");
    assert_eq!(c["referenced"], 2);
    assert_eq!(c["non_final"], 1);
    assert_eq!(c["candidates"], 0);
    assert_eq!(r["coverage"]["unreviewed"]["classes"], 0);
    assert_eq!(r["findings"], serde_json::json!([]));
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("Direct PHP references only under tests/"));
    assert!(text.contains("tests/Feature.php:2:5"));
    assert!(text.contains("tests/uat/run.php:2:5"));
    assert!(!text.contains("no class reference found"));
    assert!(
        p.local_json(&["review"], 0)["coverage"]
            .get("classes")
            .is_none()
    );
    p.write("tests/uat/run.php", "<?php");
    p.write("tests/Feature.php", "<?php");
    let r = p.local_json(CLASS_REVIEW, 0);
    let c = &r["coverage"]["classes"];
    assert_eq!(c["test_only_references"], serde_json::json!([]));
    assert_eq!(c["candidates"], 2);
    assert_eq!(r["findings"][1]["non_final"], true);
    assert_eq!(r["findings"][0]["name"], r"App\Internal\OldRate");
}

#[test]
fn other_caller_evidence_suppresses_test_only_hints() {
    let p = internal_project("test-reference-guards");
    fs::create_dir(p.0.join("tests")).unwrap();
    p.write("tests/check.php", r"<?php new \App\Internal\OldRate();");
    let review = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone();
    for caller in [
        r"new \App\Internal\OldRate();",
        r"use App\Internal\OldRate;",
        r"function cost(\App\Internal\OLDRATE $r) {}",
        r"class Child extends \App\Internal\OldRate {}",
        r#"app("App\\Internal\\Old\x52ate");"#,
        r"new ('App\\Internal\\Old'.$suffix)();",
        r"// OldRate",
    ] {
        p.write("z.php", &format!("<?php {caller}"));
        let c = review();
        assert_eq!(c["test_only_references"], serde_json::json!([]), "{caller}");
        assert_eq!(c["referenced"], 1);
    }
    p.write("z.php", "<?php new $unknown();");
    let c = review();
    assert_eq!(c["test_only_references"].as_array().unwrap().len(), 1);
    assert_eq!(c["candidates"], 0);
    p.write("a.php", r"<?php new \App\Internal\OldRate();");
    assert_eq!(review()["test_only_references"], serde_json::json!([]));
    p.write("a.php", "<?php");
    p.write(
        "tests/Double.php",
        r"<?php namespace App\Internal; class OldRate {}",
    );
    assert_eq!(review()["test_only_references"], serde_json::json!([]));
    p.write("tests/Double.php", "<?php");
    assert_eq!(
        review()["test_only_references"].as_array().unwrap().len(),
        1
    );
    p.write("briarpatch.toml", "exclude=['z.php']");
    assert_eq!(review()["test_only_references"], serde_json::json!([]));
    p.write("briarpatch.toml", "entry_points=['tests/check.php']");
    assert_eq!(review()["test_only_references"], serde_json::json!([]));
    p.write("tests/check.php", "<?php class {");
    assert!(p.local_json(CLASS_REVIEW, 2)["coverage"].is_null());
}

#[test]
fn test_reference_summary_is_bounded_and_respects_the_requested_directory() {
    let p = internal_project("test-references-summary");
    fs::create_dir(p.0.join("tests")).unwrap();
    let mut calls = String::from(r"<?php new \App\External();");
    p.write(
        "src/External.php",
        r"<?php namespace App; class External {}",
    );
    for i in 0..6 {
        p.write(
            &format!("src/Internal/Item{i}.php"),
            &format!(r"<?php namespace App\Internal; class Item{i} {{}}"),
        );
        calls.push_str(&format!(r" new \App\Internal\Item{i}();"));
    }
    for i in 0..4 {
        p.write(&format!("tests/Suite{i}.php"), &calls);
    }
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("Item4.php") && !text.contains("Item5.php"));
    assert!(text.contains("Suite2.php") && !text.contains("Suite3.php"));
    assert!(text.contains("--format json"));
    let r = p.local_json(CLASS_REVIEW, 0);
    let rows = r["coverage"]["classes"]["test_only_references"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[5]["references"][3]["path"], "tests/Suite3.php");
    assert_eq!(r["coverage"]["classes"]["candidates"], 1);
    assert_eq!(r["findings"][0]["name"], r"App\Internal\OldRate");
}

#[test]
fn non_final_internal_classes_keep_subclass_and_indirect_use_evidence() {
    let p = internal_project("non-final-internal");
    p.write(
        "src/Internal/OldRate.php",
        "<?php namespace App\\Internal;\nclass OldRate {}",
    );
    let review = || p.local_json(CLASS_REVIEW, 0);
    let r = review();
    assert_eq!(r["coverage"]["classes"]["candidates"], 1);
    assert_eq!(r["coverage"]["classes"]["non_final"], 1);
    assert_eq!(r["coverage"]["unreviewed"]["classes"], 0);
    assert_eq!(
        r["findings"][0],
        serde_json::json!({
            "kind":"class","path":"src/Internal/OldRate.php","line":2,"column":7,
            "name":"App\\Internal\\OldRate","reason":"no_reference_found","non_final":true
        })
    );
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains(r"App\Internal\OldRate · non-final"));
    let plain = p.local_json(&["review"], 0);
    assert_eq!(plain["coverage"]["unreviewed"]["classes"], 1);
    assert_eq!(plain["findings"], serde_json::json!([]));

    for caller in [
        r"use App\Internal\OldRate as Base; class Discount extends Base {}",
        r"new class extends \App\Internal\OLDRATE {};",
        r"abstract class Base extends \App\Internal\OldRate {}",
        r"function apply(\App\Internal\OldRate $rate) {}",
    ] {
        p.write("external.php", &format!("<?php {caller}"));
        let c = &review()["coverage"]["classes"];
        assert_eq!(c["referenced"], 1, "{caller}");
        assert_eq!(c["non_final"], 1);
        assert_eq!(c["candidates"], 0);
    }
    for caller in [
        r"new $type();",
        r"new ('App\\Internal\\Old'.$suffix)();",
        r"return ['handler'=>'App\\Internal\\OldRate'];",
        r"new ReflectionClass($type);",
    ] {
        p.write("external.php", &format!("<?php {caller}"));
        let c = &review()["coverage"]["classes"];
        assert_eq!(c["uncertain"], 1, "{caller}");
        assert_eq!(c["candidates"], 0);
    }
    p.write("briarpatch.toml", "exclude=['external.php']");
    assert_eq!(review()["coverage"]["classes"]["uncertain"], 1);
}

#[test]
fn public_method_evidence_is_opt_in_and_never_a_finding() {
    let p = internal_project("public-method");
    p.write(
        "index.php",
        r"<?php $rate = new \App\Internal\OldRate(); $rate->current();",
    );
    p.write(
        "src/Internal/OldRate.php",
        r"<?php namespace App\Internal;
final class OldRate {
    public function __construct() {}
    public function current() {}
    public function cost() {}
    protected function helper() {}
}",
    );
    let ordinary = p.local_json(&["review"], 0);
    let report = p.local_json(CLASS_REVIEW, 0);
    assert_eq!(ordinary["findings"], report["findings"]);
    assert_eq!(report["coverage"]["unreviewed"]["public_methods"], 3);
    let methods = &report["coverage"]["classes"]["public_methods"];
    assert_eq!(methods["examined"], 2);
    assert_eq!(methods["other_mentions"], 1);
    assert_eq!(
        methods["locations"],
        serde_json::json!([{"class":r"App\Internal\OldRate","name":"cost","path":"src/Internal/OldRate.php","line":5,"column":21}])
    );
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("OldRate::cost"));
    assert!(text.contains("verify external callers"));
}

#[test]
fn public_method_evidence_withholds_ambiguous_names() {
    let p = internal_project("public-guards");
    let review = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"]["public_methods"].clone();
    assert_eq!(review()["examined"], 0);
    p.write("index.php", r"<?php $x = new \App\Internal\OldRate();");
    fs::create_dir(p.0.join("tests")).unwrap();
    for caller in [
        r"$x->CoSt();",
        r"$unknown?->cost();",
        r"$x->cost(...);",
        r"return [$x,'cost'];",
        r#"return [$x,"c\x6fst"];"#,
        r"return [$x,'co'.'st'];",
        r"$x->$method();",
        r"get_class_methods($x);",
        r"new ReflectionObject($x);",
        r"array_map($cb, $xs);",
        r#"register($x, "c\x6fst");"#,
        r"// cost",
        r"class Other { function cost() {} }",
        r"register(\App\Internal\OldRate::class);",
    ] {
        p.write("tests/Caller.php", &format!("<?php {caller}"));
        let m = review();
        assert_eq!(m["locations"], serde_json::json!([]), "{caller} {m}");
    }
    p.write("tests/Caller.php", "<?php echo 1;");
    p.write(
        "index.php",
        r"<?php use App\Internal\OldRate as R; $x = new R(); register(R::class);",
    );
    assert_eq!(review()["locations"], serde_json::json!([]));
    p.write("index.php", r"<?php $x = new \App\Internal\OldRate();");
    p.write("briarpatch.toml", "exclude=['tests/Caller.php']");
    assert_eq!(review()["locations"], serde_json::json!([]));
    p.write("briarpatch.toml", "");
    assert_eq!(review()["locations"].as_array().unwrap().len(), 1);
    p.write(
        "src/Internal/OldRate.php",
        r"<?php namespace App\Internal; class OldRate { public function cost() {} }",
    );
    assert_eq!(review()["locations"], serde_json::json!([]));
    p.write("broken.php", "<?php if (");
    assert!(p.local_json(CLASS_REVIEW, 2)["coverage"].is_null());
}

#[test]
fn public_method_test_calls_require_exact_receivers_and_no_other_mentions() {
    let p = internal_project("public-test-calls");
    fs::create_dir(p.0.join("tests")).unwrap();
    p.write("index.php", r"<?php new \App\Internal\OldRate();");
    let calls = || p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"]["public_methods"].clone();
    let test = r"<?php use App\Internal\OldRate as R;
(new R())->CoSt();";
    p.write("tests/B.php", test);
    p.write("tests/A.php", test);
    let m = calls();
    assert_eq!(m["other_mentions"], 1);
    assert_eq!(m["locations"], serde_json::json!([]));
    let rows = &m["test_only_references"];
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["class"], r"App\Internal\OldRate");
    assert_eq!(rows[0]["name"], "cost");
    assert_eq!(rows[0]["path"], "src/Internal/OldRate.php");
    assert_eq!(rows[0]["line"], 2);
    assert_eq!(
        rows[0]["references"],
        serde_json::json!([
            {"path":"tests/A.php","line":2,"column":12},
            {"path":"tests/B.php","line":2,"column":12}
        ])
    );
    assert_eq!(
        p.local_json(CLASS_REVIEW, 0)["findings"],
        serde_json::json!([])
    );
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("Public method calls observed only under tests/"));
    assert!(text.contains("OldRate::cost"));
    assert!(text.contains("tests/A.php:2:12"));
    let hidden = || assert_eq!(calls()["test_only_references"], serde_json::json!([]));
    for veto in [
        r"$rate->COST();",
        r"// cost",
        r"register('cost');",
        r"$rate->$method();",
        r"return [$rate, 'co'.'st'];",
        r"new \App\Internal\OldRate();",
    ] {
        p.write("extra.php", &format!("<?php {veto}"));
        hidden();
    }
    p.write("extra.php", "<?php");
    p.write("briarpatch.toml", "exclude=['extra.php']");
    hidden();
    p.write("briarpatch.toml", "");
    for ambiguous in [
        r"$unknown->cost();",
        r"(new Other())->cost();",
        r"// cost",
        r"namespace App\Internal; class OldRate {}",
    ] {
        p.write("tests/A.php", &format!("<?php {ambiguous}"));
        hidden();
    }
    p.write("tests/A.php", "<?php");
    assert_eq!(
        calls()["test_only_references"][0]["references"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    p.write("tests/B.php", "<?php");
    hidden();
    assert_eq!(calls()["locations"].as_array().unwrap().len(), 1);
}

#[test]
fn public_method_test_calls_skip_entry_points_and_unstable_locals() {
    let p = internal_project("public-test-local");
    fs::create_dir(p.0.join("tests")).unwrap();
    p.write("index.php", r"<?php new \App\Internal\OldRate();");
    let rows = || {
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"]["public_methods"]["test_only_references"].clone()
    };
    let test = r"<?php function example() {
    $rate = new \App\Internal\OldRate();
    $rate->cost();
}";
    p.write("tests/RateTest.php", test);
    assert_eq!(rows()[0]["references"][0]["line"], 3);
    p.write("briarpatch.toml", "entry_points=['tests/RateTest.php']");
    assert_eq!(rows(), serde_json::json!([]));
    p.write("briarpatch.toml", "");
    p.write(
        "tests/RateTest.php",
        &test.replace("$rate->", "$rate = other(); $rate->"),
    );
    assert_eq!(rows(), serde_json::json!([]));
    p.write(
        "tests/RateTest.php",
        &test.replace("$rate->cost();", &"$rate->cost();".repeat(254)),
    );
    assert_eq!(rows(), serde_json::json!([]));
    p.write("tests/RateTest.php", test);
    p.write(
        "extra.php",
        "<?php require 'tests/RateTest.php'; example();",
    );
    assert_eq!(rows(), serde_json::json!([]));
}

#[test]
fn internal_class_review_bounds_only_literal_method_choices() {
    let p = internal_project("ternary-methods");
    let review = |expr: &str| {
        p.write("index.php", &format!("<?php {expr};"));
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone()
    };
    let bounded = review(r"$notice->body()->{$ok ? 'success' : 'warning'}()->send()");
    assert_eq!(bounded["candidates"], 1);
    assert_eq!(bounded["dynamic_blockers"], serde_json::json!({}));
    assert_eq!(bounded["bounded_method_calls"], 1);
    let text = String::from_utf8(p.local(CLASS_REVIEW, 0).stdout).unwrap();
    assert!(text.contains("Calls limited to literal method names · 1"));
    for expr in [
        r"$x->{$ok ? 'success' : $other}()",
        r"$x->{$ok ? $other : 'success'}()",
        r"$x->{$other ?: 'warning'}()",
        r"$x->{$ok ? 'success' : 'bad-name'}()",
        r"$x->{$ok ? 'success' : 'warning'}($argument)",
        r"$x->{$ok ? 'success' : 'warning'}(); $x->$method()",
        r"$x->{$obj->$method() ? 'success' : 'warning'}()",
        r"$x->{$ok ? 'make' : 'get'}($type)",
        r"$x->{$ok ? 'get' : 'show'}()",
        r"$x->{$ok ? 'getMethods' : 'show'}()",
        r"$x->{$ok ? 'show' : ($more ? 'one' : 'two')}()",
    ] {
        let c = review(expr);
        assert_eq!(c["dynamic_blockers"]["method"], 1, "{expr}: {c}");
        assert_eq!(c["candidates"], 0, "{expr}");
    }
    assert_eq!(
        review(r#"$x->{$ok ? "Old\x52ate" : 'warning'}()"#)["candidates"],
        0
    );
}

#[test]
fn literal_foreach_registration_keeps_nested_dispatch_evidence() {
    let p = laravel_internal("loop-registration");
    let review = |body: &str| {
        let source = format!(
            r"<?php trait Hooks {{
            protected static function bootHooks() {{
                foreach (['saved','deleted'] as $event) {{ {body} }}
            }}
        }}"
        );
        p.write("Hooks.php", &source);
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone()
    };
    let c = review("static::$event(fn (self $row) => app(Cache::class)->refresh($row->id));");
    assert_eq!(c["bounded_method_calls"], 1);
    assert_eq!(c["dynamic_blockers"], serde_json::json!({}));
    assert_eq!(c["candidates"], 1);
    let c = review("static::$event(fn ($row) => $row->$method());");
    assert_eq!(c["dynamic_blockers"]["method"], 1);
    assert_eq!(c["bounded_method_calls"], 1);
    assert_eq!(c["candidates"], 0);
    for body in [
        "static::$event($callback);",
        "static::{$ok ? 'saved' : 'deleted'}(fn () => null);",
        "static::$event(callback: fn () => null);",
        "static::$event(fn () => null, true);",
        "$obj->$event(fn () => null);",
        "$event = other(); static::$event(fn () => null);",
        "static::$event(fn () => app($id));",
    ] {
        assert_eq!(review(body)["candidates"], 0, "{body}");
    }
}

#[test]
fn literal_foreach_lists_withhold_the_entire_call_beyond_limits() {
    let p = internal_project("loop-limits");
    let review = |items: &str| {
        let source = format!(
            "<?php function run($obj) {{ foreach ([{items}] as $name) {{ $obj->$name(); }} }}"
        );
        p.write("index.php", &source);
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone()
    };
    for (count, expected) in [(16, 1), (17, 0)] {
        let list = (0..count)
            .map(|i| format!("'action{i}'"))
            .collect::<Vec<_>>()
            .join(",");
        let c = review(&list);
        assert_eq!(c["bounded_method_calls"], expected);
        assert_eq!(c["candidates"], expected);
    }
    for (len, expected) in [(508, 1), (509, 0)] {
        let c = review(&format!("'{}'", "a".repeat(len)));
        assert_eq!(c["bounded_method_calls"], expected);
        assert_eq!(c["candidates"], expected);
    }
    for list in [
        "'invoke', 'getMethods'",
        "'refresh','make'",
        "'skip', 'OldRate'",
    ] {
        assert_eq!(review(list)["candidates"], 0);
    }
}

#[test]
fn overview_identifies_the_nearest_named_callback_owner() {
    let p = Project::new("callback-context");
    p.write("briarpatch.toml", "max_parameters=1");
    p.write(
        "a.php",
        r"<?php
namespace App;
class Job {
    function run() {
        return function ($a, $b) { return fn($c, $d) => $c; };
    }
    function other() {
        return new class { function map() { return fn($x, $y) => $x; } };
    }
}
function build() { return function ($a, $b) {}; }
$outside = fn($x, $y) => $x;
function normal($a, $b) {}
",
    );
    let j = p.local_json(&[], 0);
    let groups = j["priorities"].as_array().unwrap();
    let findings = j["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 6);
    for (i, owner) in [
        Some("Job::run"),
        Some("Job::run"),
        Some("map"),
        Some("build"),
        None,
        None,
    ]
    .into_iter()
    .enumerate()
    {
        let group = groups.iter().find(|g| g["findings"][0] == i).unwrap();
        assert_eq!(group["enclosing_symbol"].as_str(), owner);
    }
    assert_eq!(findings[0]["symbol"], "{closure}");
    assert_eq!(findings[1]["symbol"], "{arrow}");
    assert_eq!(j["findings"], p.json(1)["findings"]);
    let text = String::from_utf8(p.local(&["--all"], 0).stdout).unwrap();
    assert!(text.contains("{closure} in Job::run  a.php:5"));
    assert!(text.contains("{arrow} in Job::run  a.php:5"));
    assert!(text.contains("{arrow}  a.php:12"));
}

#[test]
fn overview_links_only_copies_inside_two_complex_bodies() {
    let p = Project::new("complex-copies");
    p.write(
        "briarpatch.toml",
        "max_duplicate_tokens=10\nmax_cyclomatic_complexity=1\nmax_cognitive_complexity=1",
    );
    for (name, value) in [("create", "1"), ("update", "2")] {
        p.write(
            &format!("{name}.php"),
            &format!(
                "<?php
function rules() {{ return [1,2,3,4,5,6,7,8]; }} function {name}($x) {{
    $a = {value};
    if ($x) {{ if ($a) {{ save($x, fn($v) => trim($v)); }} }}
    return {value};
}}"
            ),
        );
    }
    let j = p.local_json(&[], 0);
    let fs = &j["findings"];
    assert_eq!(*fs, p.json(1)["findings"]);
    let group = j["priorities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| {
            g["findings"].as_array().is_some_and(|ids| {
                ids.len() == 2 && fs[ids[0].as_u64().unwrap() as usize]["symbol"] == "update"
            })
        })
        .unwrap();
    let link = &group["related_duplication"];
    let copies = &fs[link["finding"].as_u64().unwrap() as usize]["evidence"];
    assert_eq!(copies[link["copy"].as_u64().unwrap() as usize]["line"], 3);
    assert_eq!(
        copies[link["other_copy"].as_u64().unwrap() as usize]["path"],
        "create.php"
    );
    let focused = p.local_json(
        &["--path", "update.php", "--rule", "cognitive-complexity"],
        0,
    );
    let selected = &focused["priorities"][0];
    let related = &selected["related_duplication"];
    let item = |id: &serde_json::Value| &focused["findings"][id.as_u64().unwrap() as usize];
    assert_eq!(focused["findings"].as_array().unwrap().len(), 3);
    assert_eq!(item(&focused["start_here"])["symbol"], "update");
    assert_eq!(
        item(&selected["findings"][0])["rule"],
        "cognitive-complexity"
    );
    assert_eq!(item(&related["other_finding"])["symbol"], "create");
    assert_eq!(item(&related["finding"])["evidence"], *copies);
    assert_eq!(related["other_copy"], link["other_copy"]);
    let both = p.local_json(&["--rule", "cognitive-complexity"], 0);
    assert_eq!(both["priorities"].as_array().unwrap().len(), 2);
    assert_eq!(both["findings"].as_array().unwrap().len(), 3);
    let text = String::from_utf8(p.local(&["--path", "update.php", "--all"], 0).stdout).unwrap();
    assert!(
        text.contains("Shared code with create  create.php:3"),
        "{text}"
    );
    assert_eq!(text.matches("Shared code").count(), 1);
    let paths = String::from_utf8(
        p.local(&["--rule", "cyclomatic-complexity", "--all"], 0)
            .stdout,
    )
    .unwrap();
    assert_eq!(paths.matches("Shared code").count(), 2);
    p.write("create.php", "<?php function create($x) { return 1; }");
    let changed = p.local_json(&[], 0);
    assert!(
        changed["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g.get("related_duplication").is_none())
    );
}

#[test]
fn shared_callback_code_does_not_link_enclosing_functions() {
    let p = Project::new("nested-copies");
    p.write(
        "briarpatch.toml",
        "max_duplicate_tokens=10\nmax_cyclomatic_complexity=1",
    );
    for (name, value) in [("first", "1"), ("second", "2")] {
        p.write(&format!("{name}.php"), &format!("<?php function {name}($x) {{ if ($x) return {value}; return function ($a) {{ $b = {value}; if ($a) {{ save($a, $b); audit($b); }} return {value}; }}; }}"));
    }
    let j = p.local_json(&[], 0);
    let linked: Vec<_> = j["priorities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g.get("related_duplication").is_some())
        .collect();
    assert_eq!(linked.len(), 2);
    for g in linked {
        let f = &j["findings"][g["findings"][0].as_u64().unwrap() as usize];
        assert_eq!(f["symbol"], "{closure}");
    }
    // A below-limit callback still owns its code, even on the same line.
    for (name, value) in [("first", "1"), ("second", "2")] {
        p.write(&format!("{name}.php"), &format!("<?php function {name}($x) {{ if ($x) return {value}; return function ($a) {{ $b = {value}; save($a, $b); audit($b); return {value}; }}; }}"));
    }
    let j = p.local_json(&[], 0);
    assert!(
        j["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["rule"] == "duplication")
    );
    assert!(
        j["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g.get("related_duplication").is_none())
    );
}

#[test]
fn anonymous_class_members_do_not_share_the_outer_callable_scope() {
    let p = internal_project("anonymous-callable-scope");
    let review = |body: &str| {
        p.write("caller.php", &format!("<?php function task() {{ {body} }}"));
        p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"].clone()
    };
    for body in [
        "new class {}; $run = fn() => 1; $run();",
        "$run = fn() => 1; new class { function work() { $run = other(); } }; $run();",
        "$run = fn() => 1; register(function () use ($run) { new class {}; $run(); });",
        "$run = fn() => 1; new class($run()) {};",
    ] {
        let c = review(body);
        assert_eq!(c["known_callable_calls"], 1, "{body}: {c}");
        assert_eq!(c["dynamic_blockers"], serde_json::json!({}), "{body}");
        assert_eq!(c["candidates"], 1, "{body}");
    }
    let nested = review(
        r"$run = fn() => 1; new class { function work() { new \App\Internal\OldRate(); } }; $run();",
    );
    assert_eq!(nested["known_callable_calls"], 1);
    assert_eq!(nested["referenced"], 1);
    assert_eq!(nested["candidates"], 0);
    for body in [
        "$run = fn() => 1; new class { function work($run) { $run(); } }; $run();",
        "$run = fn() => 1; new class($unknown()) {}; $run();",
    ] {
        let c = review(body);
        assert_eq!(c["known_callable_calls"], 1, "{body}: {c}");
        assert_eq!(c["dynamic_blockers"]["function"], 1, "{body}");
        assert_eq!(c["candidates"], 0, "{body}");
    }
}

#[test]
fn anonymous_constructor_arguments_can_invalidate_an_outer_callable() {
    let p = internal_project("anonymous-callable-escapes");
    for body in [
        "new class($run) { function __construct(&$cb) { $cb = 'app'; } }; $run();",
        "new class(($alias =& $run)) {}; $run();",
        "new class($run = other()) {}; $run();",
        "new class(function () use (&$run) {}) {}; $run();",
        "new class {}; $run(); $run = other();",
        "$run(); new class($run) {};",
        "register(function () use ($run) { new class($run) {}; $run(); });",
    ] {
        p.write(
            "caller.php",
            &format!("<?php function task() {{ $run = fn() => 1; {body} }}"),
        );
        let c = &p.local_json(CLASS_REVIEW, 0)["coverage"]["classes"];
        assert_eq!(c["known_callable_calls"], 0, "{body}: {c}");
        assert_eq!(c["dynamic_blockers"]["function"], 1, "{body}");
        assert_eq!(c["candidates"], 0, "{body}");
    }
}

#[test]
fn cognitive_priority_changes_navigation_only() {
    let p = Project::new("priority-bands");
    let config = "max_cognitive_complexity=15\nmax_parameters=1\n";
    p.write("briarpatch.toml", config);
    // Each independent if adds exactly one cognitive point.
    for n in [15, 16, 24, 25, 29, 30, 39, 40] {
        let args = if n == 30 { "$x,$y,$z,$k,$a,$b" } else { "$x" };
        p.write(
            &format!("f{n}.php"),
            &format!(
                "<?php function f{n}({args}) {{ {} }}",
                "if ($x) go();".repeat(n)
            ),
        );
    }
    p.write(
        "args.php",
        "<?php function many($a,$b,$c,$d,$e,$f,$g,$h) {}",
    );
    let flat = String::from_utf8(p.local(&["--top", "1", "--verbose"], 0).stdout).unwrap();
    assert!(flat.contains("40 = 40 decision points + 0 nesting points (0%)"));
    assert!(!flat.contains("Largest contributions"));
    let other = p.local(&["--rule", "parameters", "--verbose"], 0);
    assert!(!String::from_utf8_lossy(&other.stdout).contains("decision points"));
    let before = p.json(1);
    let overview = p.local_json(&[], 0);
    assert_eq!(overview["findings"], before["findings"]);
    let order = |j: &serde_json::Value| {
        j["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|g| {
                let i = g["findings"][0].as_u64()? as usize;
                let f = &j["findings"][i];
                Some((
                    f["symbol"].as_str().unwrap().to_owned(),
                    g["cognitive_priority"].as_str().unwrap_or("").to_owned(),
                ))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order(&overview),
        [
            ("f40", "critical"),
            ("f39", "review"),
            ("f30", "review"),
            ("many", ""),
            ("f29", "high"),
            ("f25", "high"),
            ("f24", ""),
            ("f16", "")
        ]
        .map(|(s, b)| (s.to_owned(), b.to_owned()))
    );
    let lead = overview["start_here"].as_u64().unwrap() as usize;
    assert_eq!(overview["findings"][lead]["score"], 40);
    let text = String::from_utf8(p.local(&["--all"], 0).stdout).unwrap();
    assert!(
        text.contains("40/15 · critical")
            && text.contains("30/15 · review for refactoring")
            && text.contains("25/15 · high"),
        "{text}"
    );
    let filtered = String::from_utf8(p.local(&["--rule", "parameters"], 0).stdout).unwrap();
    assert!(!filtered.contains("review for refactoring"));
    p.baseline(0);
    p.write(
        "briarpatch.toml",
        &format!("{config}[cognitive_priority]\nhigh=16\nreview=24\ncritical=39"),
    );
    let custom = p.local_json(&[], 0);
    assert_eq!(order(&custom)[1].1, "critical");
    assert_eq!(order(&custom)[5].1, "review");
    assert_eq!(custom["findings"], before["findings"]);
    assert_eq!(p.json(1), before);
    p.against_baseline(0);
    p.write("briarpatch.toml", "max_cognitive_complexity=39");
    assert_eq!(order(&p.local_json(&[], 0)).len(), 1);
    for invalid in ["high=0", "high=30", "review=41", "critical=30", "typo=5"] {
        p.write(
            "briarpatch.toml",
            &format!("{config}[cognitive_priority]\n{invalid}"),
        );
        p.local(&["config", "validate"], 2);
    }
}

#[test]
fn standalone_test_priority_needs_both_filename_and_base_class() {
    let p = Project::new("standalone-test");
    p.write("briarpatch.toml", "max_cognitive_complexity=1");
    for (name, base) in [
        ("BrowserTest", "Tests\\TestCase"),
        ("UnitTest", "PHPUnit\\Framework\\TestCase"),
        ("BillingTest", "App\\Model"),
        ("Worker", "Tests\\TestCase"),
    ] {
        let body = "if ($x) go();".repeat(40);
        let source = format!(
            "<?php use {base} as Base; class {name} extends Base {{ function run($x) {{ {body} }} }}"
        );
        p.write(&format!("{name}.php"), &source);
    }
    let j = p.local_json(&[], 0);
    let groups = j["priorities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g.get("findings").is_some())
        .collect::<Vec<_>>();
    let sources = groups
        .iter()
        .map(|g| {
            let i = g["findings"][0].as_u64().unwrap() as usize;
            (
                j["findings"][i]["path"].as_str().unwrap(),
                g["source"].as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sources,
        [
            ("BillingTest.php", None),
            ("Worker.php", None),
            ("BrowserTest.php", Some("test")),
            ("UnitTest.php", Some("test")),
        ]
    );
}

#[test]
fn starter_keeps_handlers_and_nontrivial_constructors_visible() {
    let p = Project::new("declaration-lines");
    let padding = "// comment\n".repeat(81);
    p.write(
        "app.php",
        &format!(
            r"<?php
use Illuminate\Support\Facades\Route as R;
class Simple {{ function __construct(public int $id) {{
{padding}}} }}
class Active {{ function __construct(public int $id) {{
{padding}validate(); }} }}
R::group([], function () {{
{padding}R::get('/a', function () {{
{padding}return handle(); }})->whereUuid('id')->can('read');
}});
R::group([], function () {{
{padding}R::get('/b', 'B'); boot(); }});
Other::group([], function () {{
{padding}Other::get('/a', 'A'); }});
"
        ),
    );
    let j = p.local_json(&[], 0);
    let lines = |j: &serde_json::Value| {
        j["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule"] == "function-lines")
            .map(|f| f["line"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(lines(&j), [86, 251, 335, 418]);
    p.local(&["init"], 0);
    assert_eq!(lines(&p.json(1)), lines(&j));
    p.write(
        "briarpatch.toml",
        "max_function_lines=80\nignore_nested_callable_lines=true",
    );
    assert_eq!(lines(&p.json(1)).len(), 6);
}

#[test]
fn starter_limits_migration_exclusions_to_confirmed_laravel_files() {
    let p = Project::new("migration-defaults");
    fs::create_dir_all(p.0.join("backend/database/migrations")).unwrap();
    let code = format!(
        r"<?php
declare(strict_types=1);
use Illuminate\Database\Migrations\Migration as Base;
return new class extends Base {{
    function up() {{
        {}
    }}
    function down() {{
        {}
    }}
    function helper() {{
        {}
    }}
}};",
        "if (ready()) apply();\n".repeat(83),
        "// rollback\n".repeat(82),
        "// work\n".repeat(82)
    );
    let path = "backend/database/migrations/one.php";
    p.write(path, &code);
    p.write("backend/database/migrations/two.php", &code);
    let j = p.local_json(&[], 0);
    let count = |j: &serde_json::Value, rule: &str| {
        j["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule"] == rule)
            .count()
    };
    assert_eq!(count(&j, "duplication"), 0);
    assert_eq!(count(&j, "function-lines"), 2);
    assert_eq!(count(&j, "cognitive-complexity"), 2);
    for f in j["findings"].as_array().unwrap() {
        if f["rule"] == "function-lines" {
            assert_eq!(f["symbol"], "helper");
        }
    }
    p.local(&["init"], 0);
    assert_eq!(j["findings"], p.json(1)["findings"]);
    p.write("outside.php", &code);
    p.write(path, &code.replace("Illuminate", "Custom"));
    let other = p.json(1);
    assert_eq!(count(&other, "function-lines"), 7);
    assert!(count(&other, "duplication") > 0);
    p.write(
        "briarpatch.toml",
        "max_function_lines=80\nmax_duplicate_tokens=99",
    );
    assert_eq!(count(&p.json(1), "function-lines"), 9);
    p.write(path, "<?php function broken(");
    p.check(2);
}

#[test]
fn migration_helpers_keep_copy_locations_and_length_regressions() {
    let p = Project::new("migration-helpers");
    fs::create_dir_all(p.0.join("database/migrations")).unwrap();
    p.write(
        "briarpatch.toml",
        "ignore_laravel_migration_boilerplate=true\nmax_duplicate_tokens=20\nmax_function_lines=2",
    );
    let file = "database/migrations/one.php";
    let source = r"<?php
return new class extends \Illuminate\Database\Migrations\Migration {
    public function up() {
        create_first(); create_second(); create_third(); create_fourth();
    }
    private function shared() { one(); two(); three(); four(); five(); six(); }
};";
    p.write(file, source);
    p.write("database/migrations/two.php", source);
    let j = p.json(1);
    let fs = j["findings"].as_array().unwrap();
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0]["rule"], "duplication");
    assert_eq!(fs[0]["evidence"][0]["line"], 6);
    p.git(&["init", "-q"]);
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "fixture"]);
    p.write(
        file,
        &source
            .replace("one();", "\none();\n")
            .replace("create_first();", "\ncreate_first();"),
    );
    let audit = p.local_json(&["audit"], 1);
    assert_eq!(audit["findings"].as_array().unwrap().len(), 1);
    assert!(
        audit["findings"][0]["symbol"]
            .as_str()
            .unwrap()
            .contains("shared")
    );
}

#[test]
fn overview_groups_exact_shared_blocks_without_changing_checks() {
    let p = Project::new("shared-block");
    p.write("briarpatch.toml", "max_duplicate_tokens=12");
    for i in 0..9 {
        let pair = i / 2;
        p.write(
            &format!("f{i}.php"),
            &format!(
                "<?php\nleft{pair}();\nload(); validate(); save(); publish();\nright{pair}();"
            ),
        );
    }
    let raw = p.json(1);
    let j = p.local_json(&[], 0);
    assert_eq!(j["findings"], raw["findings"]);
    assert_eq!(j["findings"].as_array().unwrap().len(), 4);
    let groups = j["priorities"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    let group = &groups[0];
    assert_eq!(group["findings"].as_array().unwrap().len(), 4);
    let common = &group["shared_block"];
    assert_eq!(common["evidence"].as_array().unwrap().len(), 9);
    assert_eq!(common["evidence"][8]["path"], "f8.php");
    assert_eq!(common["evidence"][8]["line"], 2);
    assert_eq!(common["score"], 19);
    let selected = p.local_json(&["--path", "f8.php"], 0);
    assert_eq!(selected["findings"], raw["findings"]);
    assert_eq!(selected["priorities"][0]["shared_block"]["primary_copy"], 8);
    let text = String::from_utf8(p.local(&["--path", "f8.php", "--verbose"], 0).stdout).unwrap();
    assert!(
        text.contains("9 copies  f8.php:2") && text.contains("19 shared tokens"),
        "{text}"
    );
    assert!(text.contains("copy f7.php:2:"));
    p.write(
        "f8.php",
        "<?php left8(); load(); validate(); changed(); publish(); right8();",
    );
    let changed = p.local_json(&[], 0);
    assert_eq!(
        changed["priorities"][0]["shared_block"]["evidence"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert_eq!(changed["findings"], raw["findings"]);
}

#[test]
fn shared_blocks_respect_copy_scope_and_do_not_join_unrelated_pairs() {
    let p = Project::new("shared-scope");
    p.write("briarpatch.toml", "max_duplicate_tokens=12");
    fs::create_dir(p.0.join("tests")).unwrap();
    // Two pairs have a common block. Another pair shares only a few tokens.
    for (file, side) in [
        ("tests/a", "one"),
        ("tests/b", "one"),
        ("z", "two"),
        ("zz", "two"),
    ] {
        p.write(
            &format!("{file}.php"),
            &format!("<?php {side}(); load(); save(); ship(); finish(); {side}();"),
        );
    }
    for file in ["c.php", "d.php"] {
        p.write(file, "<?php unrelated(); load(); save(); stop(); close();");
    }
    let j = p.local_json(&[], 0);
    let groups = j["priorities"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    let shared = groups.iter().find_map(|g| g.get("shared_block")).unwrap();
    assert_eq!(shared["primary_copy"], 2);
    assert_eq!(shared["evidence"].as_array().unwrap().len(), 4);
    let text = String::from_utf8(p.local(&["--path", "tests", "--all"], 0).stdout).unwrap();
    assert!(
        text.contains("4 copies  tests/a.php") && !text.contains("c.php"),
        "{text}"
    );
    let other = String::from_utf8(p.local(&["--path", "c.php", "--all"], 0).stdout).unwrap();
    assert!(!other.contains("shared tokens"));
}

#[test]
fn defer_uses_the_report_location_and_preserves_a_reviewed_ceiling() {
    let p = Project::new("defer");
    let source = r"<?php namespace App; class Reader { function read($s,$encoding) {} }";
    p.write("Reader.php", source);
    let config = "# team settings\nmax_parameters=1";
    p.write("briarpatch.toml", config);
    let reason = r#"Required by the "stream" interface in App\IO"#;
    let args = ["defer", "Reader.php:1", reason, "--until", "2096-02-29"];
    let mut preview = args.to_vec();
    preview.push("--dry-run");
    let dry = p.local(&preview, 0);
    let output = String::from_utf8(p.local(&["check"], 1).stdout).unwrap();
    let location = output.split_whitespace().next().unwrap();
    assert!(location.starts_with("Reader.php:1:"));
    preview[1] = location;
    assert_eq!(p.local(&preview, 0).stdout, dry.stdout);
    preview[1] = "Reader.php:1:999";
    p.local(&preview, 2);
    assert_eq!(
        fs::read_to_string(p.0.join("briarpatch.toml")).unwrap(),
        config
    );
    p.local(&args, 0);
    let saved = fs::read_to_string(p.0.join("briarpatch.toml")).unwrap();
    assert_eq!(
        saved,
        format!("{config}{}", String::from_utf8(dry.stdout).unwrap())
    );
    let j = p.json(0);
    let e = &j["exceptions"][0];
    assert_eq!(e["symbol"], r"App\Reader::read");
    assert_eq!(e["reason"], reason);
    assert_eq!(e["max_score"], 2);
    assert_eq!(e["until"], "2096-02-29");
    assert_eq!(e["status"], "applied");
    assert_eq!(p.local_json(&[], 0)["findings"], serde_json::json!([]));
    p.local(&args, 2);
    p.write(
        "Reader.php",
        &source.replace("$encoding", "$encoding,$flags"),
    );
    assert_eq!(p.json(1)["exceptions"][0]["status"], "exceeded");
    p.local(&args, 2);
    assert_eq!(
        fs::read_to_string(p.0.join("briarpatch.toml")).unwrap(),
        saved
    );
}

#[test]
fn defer_is_one_step_without_config_and_rejects_ambiguous_decisions() {
    let p = Project::new("defer-init");
    let source = "<?php function demo($a,$b,$c,$d,$e,$f,$g,$h) {}";
    p.write("demo.php", source);
    for value in ["2000-01-01", "2099-02-29", "not-a-date"] {
        p.local(&["defer", "demo", "API", "--until", value], 2);
    }
    assert!(!p.0.join("briarpatch.toml").exists());
    p.local(&["defer", "demo", "API"], 0);
    assert!(p.json(0)["exceptions"][0].get("until").is_none());
    let config = "max_parameters=1\nmax_function_lines=0\n";
    p.write("briarpatch.toml", config);
    let args = ["defer", "demo.php:1", "API", "--rule", "parameters"];
    p.local(&args[..3], 2);
    p.write("bad.php", "<?php function (");
    p.local(&args, 2);
    p.write("bad.php", "<?php function DEMO() {}");
    p.local(&args, 2);
    p.write("bad.php", "<?php");
    p.local(&args, 0);
    assert_eq!(p.json(1)["findings"][0]["rule"], "function-lines");
    p.write("briarpatch.toml", config);
    p.baseline(0);
    p.local(&args, 2);
    assert_eq!(
        fs::read_to_string(p.0.join("briarpatch.toml")).unwrap(),
        config
    );
}

#[test]
fn expired_deferrals_restore_active_findings_including_audit() {
    let p = Project::new("expired");
    p.write(
        "Reader.php",
        r"<?php namespace App; class Reader { function read($s,$encoding) {} }",
    );
    p.write(
        "briarpatch.toml",
        &format!("{REVIEWED}until = '2000-02-29'\n"),
    );
    p.git(&["init", "-q"]);
    p.git(&["add", "."]);
    p.git(&["commit", "-qm", "fixture"]);
    p.baseline(0);
    assert!(String::from_utf8_lossy(&p.local(&[], 0).stdout).contains("expired exception"));
    for j in [
        p.json(1),
        p.local_json(&[], 0),
        p.against_baseline(1),
        p.local_json(&["audit"], 1),
    ] {
        assert_eq!(j["exceptions"][0]["status"], "expired");
        assert_eq!(j["findings"][0]["score"], 2);
    }
    p.write(
        "briarpatch.toml",
        &format!("{REVIEWED}until = '2100-02-29'\n"),
    );
    p.local(&["config", "validate"], 2);
}

#[test]
fn focused_hints_match_the_leading_rule_and_can_be_previewed() {
    let p = Project::new("focused-hints");
    p.write("briarpatch.toml", "max_parameters=1\nmax_function_lines=0");
    p.write(
        "Reader.php",
        "<?php\nclass Reader { function read($a,$b) {} }",
    );
    let render = |args: &[&str]| String::from_utf8(p.local(args, 0).stdout).unwrap();
    assert!(!render(&[]).contains("briarpatch defer"));
    let focus = ["--rule", "parameters"];
    let text = render(&focus);
    assert!(text.contains("Explain  briarpatch explain parameters"));
    assert!(text.contains(r#"Defer    briarpatch defer Reader.php:2 "reason" --rule parameters"#));
    let args = ["defer", "Reader.php:2", "API", "--rule", "parameters"];
    assert!(render(&[&args[..], &["--dry-run"]].concat()).contains("Reader::read"));
    assert!(!render(&["--rule", "parameters", "--exclude", "build"]).contains("briarpatch defer"));
    p.baseline(0);
    assert!(!render(&focus).contains("briarpatch defer"));
}

#[test]
fn verbose_hints_do_not_offer_ambiguous_or_already_reviewed_deferrals() {
    let p = Project::new("safe-hints");
    p.write("briarpatch.toml", "max_parameters=1");
    p.write(
        "a.php",
        "<?php function first($a,$b,$c) {}\nfunction second($a,$b) {}",
    );
    let verbose = || String::from_utf8(p.local(&["--verbose"], 0).stdout).unwrap();
    let text = verbose();
    assert_eq!(text.matches("briarpatch explain ").count(), 1);
    assert_eq!(text.matches("briarpatch defer ").count(), 1);
    assert!(text.contains("defer a.php:1 \"reason\"\n"));
    p.write("b.php", "<?php function FIRST() {}");
    assert!(!verbose().contains("briarpatch defer"));
    p.write("b.php", "<?php");
    p.local(&["defer", "a.php:1", "Public API"], 0);
    p.write("a.php", "<?php function first($a,$b,$c,$d) {}");
    assert!(!verbose().contains("briarpatch defer"));
}

#[test]
fn focused_hints_avoid_unsafe_paths_callbacks_and_same_line_matches() {
    let p = Project::new("unsupported-hints");
    p.write("briarpatch.toml", "max_parameters=1");
    p.write("space here.php", "<?php function first($a,$b) {}");
    p.write("callback.php", "<?php $callback = function ($a,$b) {};");
    p.write(
        "same.php",
        "<?php function one($a,$b) {} function two($a,$b) {}",
    );
    for path in ["space here.php", "callback.php", "same.php"] {
        let text = String::from_utf8(p.local(&["--path", path, "--verbose"], 0).stdout).unwrap();
        assert!(text.contains("briarpatch explain parameters"));
        assert!(!text.contains("briarpatch defer"));
    }
    let review =
        String::from_utf8(p.local(&["--rule", "function", "--verbose"], 0).stdout).unwrap();
    assert!(review.contains("briarpatch explain function"));
    assert!(!review.contains("briarpatch defer"));
}

#[test]
fn config_upgrade_previews_and_applies_only_missing_starter_options() {
    let p = Project::new("upgrade");
    let path = p.0.join("briarpatch.toml");
    let original = "# Keep our limits\r\nmax_parameters=1\r\nmax_function_lines=70\r\nexclude=['build']\r\n[cognitive_priority]\r\nreview=31\r\n[[exceptions]]\r\nsymbol='read'\r\nrule='parameters'\r\nmax_score=2\r\nreason='Contract'";
    p.write("briarpatch.toml", original);
    p.write(
        "a.php",
        r"<?php
        class A { function __construct(public int $x, public int $y) {} }
        function read($a,$b) {}",
    );
    let show = || String::from_utf8(p.local(&["config", "show"], 0).stdout).unwrap();
    let preview = || String::from_utf8(p.local(&["config", "upgrade"], 0).stdout).unwrap();
    let apply = ["config", "upgrade", "--apply"];
    assert!(show().contains("briarpatch config upgrade"));
    let plan = preview();
    assert!(plan.contains("5") && plan.contains("config upgrade --apply"));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(p.json(1)["findings"].as_array().unwrap().len(), 1);
    p.local(&apply, 0);
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.ends_with(original));
    assert!(!saved.replace("\r\n", "").contains('\n'));
    for line in include_str!("../src/starter.toml")
        .lines()
        .filter(|l| l.starts_with("ignore_"))
    {
        assert!(saved.contains(line) && plan.contains(line));
    }
    assert_eq!(p.json(0)["exceptions"][0]["status"], "applied");
    assert!(!show().contains("config upgrade"));
    assert!(preview().contains("up to date"));
    p.local(&apply, 0);
    assert_eq!(fs::read_to_string(path).unwrap(), saved);
}

#[test]
fn config_upgrade_respects_explicit_false_quoted_keys_and_disabled_rules() {
    let p = Project::new("upgrade-choices");
    let original = "max_parameters=0\nmax_duplicate_tokens=150\n'ignore_promoted_constructor_parameters' = false\n# ignore_laravel_migration_boilerplate = false\n";
    p.write("briarpatch.toml", original);
    p.local(&["config", "upgrade", "--apply"], 0);
    let saved = fs::read_to_string(p.0.join("briarpatch.toml")).unwrap();
    assert_eq!(
        saved,
        format!("ignore_laravel_migration_boilerplate = true\n\n{original}")
    );
    p.write(
        "a.php",
        "<?php class A { function __construct(public int $x) {} }",
    );
    assert_eq!(p.json(1)["findings"][0]["rule"], "parameters");
}

#[test]
fn config_upgrade_refuses_missing_invalid_or_ambiguous_input() {
    let p = Project::new("upgrade-invalid");
    let apply = ["config", "upgrade", "--apply"];
    p.local(&apply, 2);
    let path = p.0.join("briarpatch.toml");
    assert!(!path.exists());
    for text in [
        "# no limits",
        "max_parameters=-1",
        "max_parameters=2\nunknown=true",
    ] {
        p.write("briarpatch.toml", text);
        p.local(&apply, 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    p.write("briarpatch.toml", "max_parameters=1");
    p.local(&["config", "upgrade", "--apply", "extra"], 2);
    assert_eq!(fs::read_to_string(&path).unwrap(), "max_parameters=1");
    #[cfg(unix)]
    {
        fs::rename(&path, p.0.join("other.toml")).unwrap();
        std::os::unix::fs::symlink("other.toml", &path).unwrap();
        p.local(&apply, 2);
        assert_eq!(fs::read_to_string(path).unwrap(), "max_parameters=1");
    }
}

#[test]
fn config_upgrade_preserves_byte_order_mark_and_file_mode() {
    let p = Project::new("upgrade-mode");
    let path = p.0.join("briarpatch.toml");
    p.write("briarpatch.toml", "\u{feff}max_parameters = 2\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    p.local(&["config", "upgrade", "--apply"], 0);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "\u{feff}ignore_promoted_constructor_parameters = true\n\nmax_parameters = 2\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn parameter_usage_follows_the_method_location_across_files_and_filters() {
    let p = Project::new("parameter-usage");
    p.write("briarpatch.toml", "max_parameters=1\nmax_function_lines=0");
    p.write(
        "Service.php",
        r"<?php
class Service { public function send($a,$b=null,$c=null,$d=null) {} }
class Other { public function send($a,$b) {} }",
    );
    p.write(
        "Calls.php",
        r"<?php
function post(Service $s, Other $o, $unknown, $args) {
    $s->send(1, b:2, c:3);
    $s?->send(1, 2, d:4);
    $s->send(...$args);
    $ref = $s->send(...);
    $unknown->send(1,2,3,4);
    $o->send(a:1,b:2);
}",
    );
    let j = p.local_json(&[], 0);
    let groups = j["priorities"].as_array().unwrap();
    let at = |line: u64| {
        groups
            .iter()
            .find(|g| {
                g["findings"].as_array().is_some_and(|ids| {
                    ids.iter().any(|id| {
                        let f = &j["findings"][id.as_u64().unwrap() as usize];
                        f["path"] == "Service.php" && f["line"] == line
                    })
                })
            })
            .unwrap()
    };
    let usage = &at(2)["parameter_usage"];
    assert_eq!(usage["calls"], 2);
    assert_eq!(usage["positional"], serde_json::json!({"min":1,"max":2}));
    assert_eq!(usage["named"], serde_json::json!({"min":1,"max":2}));
    assert_eq!(usage["example"]["path"], "Calls.php");
    assert_eq!(usage["example"]["line"], 4);
    let other = &at(3)["parameter_usage"];
    assert_eq!(other["calls"], 1);
    assert_eq!(other["positional"]["max"], 0);
    let text =
        String::from_utf8(p.local(&["--path", "Service.php", "--verbose"], 0).stdout).unwrap();
    assert!(
        text.contains("2 linked calls · 1–2 positional · 1–2 named"),
        "{text}"
    );
    assert!(text.contains("Calls.php:4"));
    let length = p.local(&["--rule", "function-lines"], 0);
    assert!(!String::from_utf8_lossy(&length.stdout).contains("linked call"));
    let excluded = p.local_json(&["--exclude", "Calls.php"], 0);
    assert!(
        excluded["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g.get("parameter_usage").is_none())
    );
    assert_eq!(p.json(1)["findings"], j["findings"]);
}

#[test]
fn parameter_usage_excludes_ambiguous_calls_and_first_class_callables() {
    let p = Project::new("argument-controls");
    p.write("briarpatch.toml", "max_parameters=1");
    p.write(
        "a.php",
        r"<?php
class A { public static function send($a=null,$b=null) {} }
class B extends A {}
B::send();
B::send(1,2);
A::send(...);
A::send(...$args);",
    );
    let usage = || p.local_json(&[], 0)["priorities"][0]["parameter_usage"].clone();
    let linked = usage();
    assert_eq!(linked["calls"], 2);
    assert_eq!(linked["positional"], serde_json::json!({"min":0,"max":2}));
    assert_eq!(linked["named"]["max"], 0);
    p.write("b.php", "<?php class B {}");
    assert!(usage().is_null());
}

#[test]
fn parameter_usage_keeps_test_and_fixture_calls_out_of_project_ranges() {
    let p = Project::new("usage-scope");
    p.write("briarpatch.toml", "max_parameters=1");
    p.write(
        "Api.php",
        "<?php class Api { public static function fetch($a=null,$b=null) {} }",
    );
    p.write("App.php", "<?php Api::fetch(1, b:2);");
    fs::create_dir_all(p.0.join("package/tests")).unwrap();
    fs::create_dir_all(p.0.join("Fixtures")).unwrap();
    p.write("package/tests/a.php", "<?php Api::fetch();");
    p.write("Fixtures/b.php", "<?php Api::fetch(1,2);");
    p.write("ApiTest.php",r"<?php class ApiTest extends \PHPUnit\Framework\TestCase { function testApi() { Api::fetch(a:1,b:2); } }");
    let usage = || p.local_json(&[], 0)["priorities"][0]["parameter_usage"].clone();
    let summary = usage();
    assert_eq!(summary["calls"], 1);
    assert_eq!(summary["positional"], serde_json::json!({"min":1,"max":1}));
    assert_eq!(summary["named"], serde_json::json!({"min":1,"max":1}));
    assert_eq!(summary["example"]["path"], "App.php");
    p.write("App.php", "<?php");
    assert!(usage().is_null());
}

fn similar_body(name: &str, model: &str, value: &str, extra: &str) -> String {
    let mut source = format!("<?php\nfunction {name}($row) {{\n");
    for i in 0..10 {
        if i == 5 {
            source.push_str(extra);
        }
        source.push_str(&format!(
            "    $row = {model}::read($row, '{value}', {i});\n"
        ));
    }
    source + "    return $row;\n}"
}

#[test]
fn similar_is_opt_in_and_locates_substitutions_without_exposing_literals() {
    let p = Project::new("similar");
    p.write(
        "a.php",
        &similar_body("first", "FirstModel", "hidden_a", ""),
    );
    p.write(
        "b.php",
        &similar_body("second", "SecondModel", "hidden_b", "").replace("$row", "$item"),
    );
    let j = p.local_json(&["--similar"], 0);
    assert_eq!(j["kind"], "similar");
    assert_eq!(j["comparisons"].as_array().unwrap().len(), 1);
    let pair = &j["comparisons"][0];
    assert_eq!(pair["left"]["path"], "a.php");
    assert_eq!(pair["right"]["line"], 2);
    assert_eq!(pair["changes"].as_array().unwrap().len(), 3);
    assert!(!j.to_string().contains("hidden_"));
    let text = String::from_utf8(p.local(&["--similar", "--path", "b.php"], 0).stdout).unwrap();
    for word in [
        "a.php:2",
        "b.php:2",
        "FirstModel",
        "SecondModel",
        "$row",
        "$item",
        "literal",
    ] {
        assert!(text.contains(word), "{text}");
    }
    assert!(!text.contains("hidden_"));
    assert!(p.local_json(&[], 0).get("comparisons").is_none());
    assert_eq!(
        p.local_json(&["--similar", "--exclude", "a.php"], 0)["comparisons"],
        serde_json::json!([])
    );
    p.write(
        "briarpatch.toml",
        "max_parameters=5\nexclude_from_duplication=['b.php']",
    );
    assert_eq!(
        p.local_json(&["--similar"], 0)["comparisons"],
        serde_json::json!([])
    );
    p.write("bad.php", "<?php function (");
    let broken = p.local_json(&["--similar"], 2);
    assert_eq!(broken["status"], "incomplete");
    assert_eq!(broken["comparisons"], serde_json::json!([]));
}

#[test]
fn similar_suppresses_exact_pairs_and_preserves_operators_and_repeated_names() {
    let p = Project::new("similar-controls");
    let one = similar_body("first", "FirstModel", "one", "");
    p.write("one.php", &one);
    let empty = || {
        assert_eq!(
            p.local_json(&["--similar"], 0)["comparisons"],
            serde_json::json!([])
        )
    };
    p.write("two.php", &one.replace("first", "second"));
    empty();
    p.write("two.php", &one.replacen("$row =", "$row +=", 1));
    empty();
    p.write("two.php", &one.replacen("FirstModel", "Different", 1));
    empty();
    p.write("two.php", &one.replace("FirstModel", "SecondModel"));
    p.write("briarpatch.toml", "max_duplicate_tokens=6");
    empty();
    p.local(&["--similar", "--rule", "parameters"], 2);
}

#[test]
fn similar_reports_one_interior_insertion_and_skips_ambiguous_edges() {
    let p = Project::new("similar-guard");
    let body = |name, extra| similar_body(name, "Records", "label", extra);
    p.write("a.php", &body("a", ""));
    p.write("b.php", &body("b", "    if (!$row) { return null; }\n"));
    let pairs = || p.local_json(&["--similar"], 0)["comparisons"].clone();
    let j = pairs();
    assert_eq!(j[0]["changes"][0]["kind"], "insertion");
    assert_eq!(j[0]["changes"][0]["line"], 8);
    assert_eq!(j[0]["changes"][0]["end_line"], 8);
    p.write(
        "c.php",
        &body("c", "    if (!$row) { throw new Exception(); }\n"),
    );
    assert_eq!(pairs(), serde_json::json!([]));
}

#[test]
fn similar_uses_one_representative_and_keeps_focused_output_bounded() {
    let p = Project::new("similar-groups");
    for i in 0..8 {
        p.write(
            &format!("v{i}.php"),
            &similar_body("load", &format!("Model{i}"), "label", ""),
        );
    }
    let scan = || p.local_json(&["--similar"], 0);
    let j = scan();
    assert_eq!(j, scan());
    assert_eq!(j["comparisons"].as_array().unwrap().len(), 7);
    let render = |args: &[&str]| String::from_utf8(p.local(args, 0).stdout).unwrap();
    assert!(render(&["--similar"]).contains("5 of 7 comparisons"));
    let focus = render(&["--similar", "--path", "v7.php", "--top", "1"]);
    assert!(focus.contains("1 of 7 comparisons") && focus.contains("v7.php:2"));
    assert!(render(&["--similar", "--all"]).contains("7 of 7 comparisons"));
    assert!(render(&["--similar", "--help"]).contains("#similar-bodies"));
    assert!(render(&["--similar", "--quiet"]).is_empty());
}

#[test]
fn cognitive_hotspot_selects_innermost_majority_and_excludes_callbacks() {
    let p = Project::new("hotspot");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function handle($items) {
    if (!$items) return;
    foreach ($items as $item) {
        if ($item) {
            while (ready()) consume();
            register(function () { if (ok()) work(); });
        }
    }
}",
    );
    let j = p.local_json(&[], 0);
    // Guard +1, foreach +1, if +2, while +3. The callback scores separately.
    assert_eq!(
        j["priorities"][0]["cognitive_hotspot"],
        serde_json::json!({
            "kind":"if","line":5,"column":9,"end_line":8,"end_column":10,"points":5
        })
    );
    assert_eq!(
        j["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g.get("cognitive_hotspot").is_some())
            .count(),
        1
    );
    assert_eq!(p.json(1)["findings"], j["findings"]);
    let text = String::from_utf8(p.local(&["--verbose"], 0).stdout).unwrap();
    assert!(
        text.contains("Hotspot  lines 5–8 · if · 5/7 points (71%)"),
        "{text}"
    );
    assert!(
        !String::from_utf8(p.local(&[], 0).stdout)
            .unwrap()
            .contains("Hotspot")
    );
}

#[test]
fn cognitive_hotspot_omits_ties_whole_scores_and_single_decisions() {
    let p = Project::new("no-hotspot");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function tied() {
    if (a()) { if (b()) work(); }
    if (c()) { if (d()) work(); }
}
function whole() { if (a()) { if (b()) work(); } }
function flat() { if (a()) return; if (b()) return; if (c()) work(); }",
    );
    let j = p.local_json(&[], 0);
    let groups = j["priorities"].as_array().unwrap();
    assert_eq!(
        j["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule"] == "cognitive-complexity")
            .count(),
        3
    );
    assert!(groups.iter().all(|g| g.get("cognitive_hotspot").is_none()));
}

#[test]
fn loop_guard_explains_the_nesting_removed_by_continue() {
    let p = Project::new("loop-guard");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    let source = r"<?php
function handle($items) {
    foreach ($items as $item) {
        if (eligible($item)) {
            if (ready() && safe()) work();
            while (waiting()) pause();
            register(function () { if (ok()) work(); });
        }
    }
}";
    p.write("a.php", source);
    let j = p.local_json(&[], 0);
    let group = &j["priorities"][0];
    assert_eq!(
        group["loop_guard"],
        serde_json::json!({"line":4,"column":9,"nested_decisions":2})
    );
    assert_eq!(p.json(1)["findings"], j["findings"]);
    let score = |j: &serde_json::Value| {
        j["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["rule"] == "cognitive-complexity" && f["line"] == 2)
            .unwrap()["score"]
            .as_u64()
            .unwrap()
    };
    // foreach +1, if +2, inner if +3, && +1, while +3.
    assert_eq!(score(&j), 10);
    let text = |args: &[&str]| String::from_utf8(p.local(args, 0).stdout).unwrap();
    assert!(
        text(&["--verbose"]).contains(
            "Try  4:9 · Invert the if and continue early to move 2 decisions up one level."
        )
    );
    assert!(!text(&[]).contains("continue early"));
    p.write(
        "a.php",
        &source
            .replace("if (eligible($item)) {", "if (!eligible($item)) continue;")
            .replace("        }\n    }", "    }"),
    );
    let flat = p.local_json(&[], 0);
    assert_eq!(score(&flat), 8);
    assert!(flat["priorities"][0].get("loop_guard").is_none());
}

#[test]
fn loop_guard_requires_a_final_if_with_no_alternative_and_nested_control_flow() {
    let p = Project::new("skip-loop-guard");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function skip($items) {
    foreach ($items as $x) { if (a()) { if (b()) work(); } finish(); }
    while (a()) { if (b()) { if (c()) work(); } else stop(); }
    for (;;) { if (b()) { if (c()) work(); } elseif (d()) stop(); }
    do { if (a() ? b() : c()) { register(function () { if (d()) work(); }); } } while (ok());
    foreach ($items as $x) { if (a()) { work(b() && c()); } }
    if (a()) { if (b()) work(); }
}",
    );
    let j = p.local_json(&[], 0);
    assert!(
        j["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g.get("loop_guard").is_none())
    );
}

#[test]
fn loop_guard_prefers_more_nested_decisions_then_source_order() {
    let p = Project::new("rank-loop-guard");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function handle() {
    while (a()) { if (b()) { if (c()) work(); } }
    for (;;) { if (a()) { if (b()) work(); if (c()) stop(); } }
    do { if (d()) { if (e()) work(); if (f()) stop(); } } while (ok());
}",
    );
    let j = p.local_json(&[], 0);
    assert_eq!(
        j["priorities"][0]["loop_guard"],
        serde_json::json!({"line":4,"column":16,"nested_decisions":2})
    );
}

#[test]
fn else_after_return_counts_only_nesting_in_the_same_callable() {
    let p = Project::new("else-return");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    let source = r"<?php
function handle($ok) {
    if (!$ok) {
        logFailure();
        return;
    } else {
        if (ready() && safe()) work();
        register(function () { if (ok()) work(); });
    }
}";
    p.write("a.php", source);
    let j = p.local_json(&[], 0);
    assert_eq!(
        j["priorities"][0]["redundant_else"],
        serde_json::json!({
            "line":6,"column":7,"exit":"return","nested_decisions":1
        })
    );
    assert_eq!(p.json(1)["findings"], j["findings"]);
    let text = |args: &[&str]| String::from_utf8(p.local(args, 0).stdout).unwrap();
    // if +1, else +1, nested if +2, && +1.
    let before = text(&["--verbose"]);
    assert!(before.contains("Cognitive score  5 ="));
    assert!(
        before.contains("Try  6:7 · Drop the else after return and move its body up one level.")
    );
    assert!(!text(&[]).contains("Drop the else"));
    p.write(
        "a.php",
        &source.replace("} else {", "}").replace("    }\n}", "}"),
    );
    let after = text(&["--verbose"]);
    assert!(after.contains("Cognitive score  3 ="));
    assert!(!after.contains("Drop the else"));
}

#[test]
fn else_after_throw_can_remove_a_single_point() {
    let p = Project::new("else-throw");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function handle() {
    if (bad()) { throw new Exception(); } else { work(); }
}",
    );
    let j = p.local_json(&[], 0);
    assert_eq!(j["priorities"][0]["redundant_else"]["exit"], "throw");
    assert_eq!(j["priorities"][0]["redundant_else"]["nested_decisions"], 0);
}

#[test]
fn else_guidance_skips_fallthrough_chains_and_unbraced_parents() {
    let p = Project::new("else-skip");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function skip() {
    if (a()) { if (b()) return; } else { work(); }
    if (a()) { register(function () { return; }); } else { work(); }
    if (a()) { ready() || throw new Exception(); } else { work(); }
    if (a()) { return; } elseif (b()) { work(); } else { stop(); }
    if (a()) { return; } else if (b()) { work(); } else { stop(); }
    if (a()) if (b()) { return; } else { work(); }
    if (a()): return; else: work(); endif;
}",
    );
    let j = p.local_json(&[], 0);
    assert!(
        j["priorities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g.get("redundant_else").is_none())
    );
}

#[test]
fn guidance_ranks_else_and_loop_guards_together() {
    let p = Project::new("else-and-loop");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    let source = r"<?php
function handle() {
    while (a()) { if (b()) { if (c()) work(); } }
    if (bad()) return false; else { if (ready()) work(); }
}";
    p.write("a.php", source);
    let j = p.local_json(&[], 0);
    let group = &j["priorities"][0];
    assert_eq!(group["redundant_else"]["line"], 4);
    assert!(group.get("loop_guard").is_none());
    // With no nested if in the else, both changes remove one point.
    p.write("a.php", &source.replace("if (ready()) ", ""));
    let j = p.local_json(&[], 0);
    let group = &j["priorities"][0];
    assert_eq!(group["loop_guard"]["line"], 3);
    assert!(group.get("redundant_else").is_none());
}

#[test]
fn early_return_flattens_only_the_final_if_body() {
    let p = Project::new("early-return");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    let source = r"<?php
class Handler {
    function run(): void {
        if (ready()) {
            while (waiting()) pause();
            if (safe() && active()) work();
            register(function () { if (x()) work(); });
        }
    }
}";
    p.write("a.php", source);
    let j = p.local_json(&[], 0);
    assert_eq!(
        j["priorities"][0]["early_return"],
        serde_json::json!({
            "line":4,"column":9,"nested_decisions":2
        })
    );
    assert_eq!(p.json(1)["findings"], j["findings"]);
    let text = |args: &[&str]| String::from_utf8(p.local(args, 0).stdout).unwrap();
    // if +1, while +2, inner if +2, && +1.
    let before = text(&["--verbose"]);
    assert!(before.contains("Cognitive score  6 ="));
    assert!(
        before.contains(
            "Try  4:9 · Invert the if and return early to move 2 decisions up one level."
        )
    );
    assert!(!text(&[]).contains("return early"));
    p.write(
        "a.php",
        &source
            .replace("if (ready()) {", "if (!ready()) return;")
            .replace("        }\n    }", "    }"),
    );
    let after = text(&["--verbose"]);
    assert!(after.contains("Cognitive score  4 ="));
    assert!(!after.contains("return early"));
}

#[test]
fn early_return_belongs_to_the_callable_that_can_fall_through() {
    let p = Project::new("return-closure");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function outer(): int {
    if (ok()) {
        register(function () {
            if (a()) { if (b()) work(); }
        });
    }
    return 1;
}
function other() {
    if (ready()) { while (waiting()) pause(); }
}",
    );
    let j = p.local_json(&[], 0);
    let mut lines: Vec<_> = j["priorities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|g| g["early_return"]["line"].as_u64())
        .collect();
    lines.sort();
    assert_eq!(lines, [5, 11]);
}

#[test]
fn early_return_skips_value_contracts_and_nonterminal_conditions() {
    let p = Project::new("skip-early-return");
    p.write("briarpatch.toml", "max_cognitive_complexity = 0");
    p.write(
        "a.php",
        r"<?php
function typed(): ?int { if (a()) { if (b()) return 1; } }
function neverReturns(): never { if (a()) { if (b()) throw new Exception(); } }
function mixedValue(): mixed { if (a()) { if (b()) return 1; } }
function &reference() { if (a()) { if (b()) work(); } }
function fallback() { if (a()) { if (b()) work(); } return false; }
function chain() { if (a()) { if (b()) work(); } elseif (c()) work(); }
function alternate() { if (a()) { if (b()) work(); } else work(); }
function nested() { while (a()) { if (b()) { if (c()) work(); } } }
function callback() { if (a() ? b() : c()) { register(function () { if (d()) work(); }); } }
function flat() { if (a()) { work(b() && c()); } }",
    );
    let j = p.local_json(&[], 0);
    let groups = j["priorities"].as_array().unwrap();
    assert!(groups.iter().all(|g| g.get("early_return").is_none()));
    assert!(groups.iter().any(|g| g.get("loop_guard").is_some()));
}
