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
        let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("check")
            .arg(&self.0)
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
fn equal_limit_passes_nesting_fails_and_incomplete_takes_precedence() {
    let project = Project::new("acceptance");
    project.write("briarpatch.toml", "max_if_complexity = 2");
    let path = "Permission.php";
    project.write(
        path,
        "<?php
function canPublish($verified, $blocked)
{
    if (!$verified) { return false; }
    if ($blocked) { return false; }
    return true;
}",
    );
    project.check(0);

    let nested = "<?php
function canPublish($verified, $blocked)
{
    if ($verified) {
        if (!$blocked) { return true; }
    }
    return false;
}";
    project.write(path, nested);
    let output = project.check(1);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Permission.php:2:10: if-complexity in canPublish scored 3 (limit 2)"));
    assert!(text.contains("4:5 if +1 (1 decision, 0 nesting)"));
    assert!(text.contains("5:9 if +2 (1 decision, 1 nesting)"));
    assert_eq!(project.check(1).stdout, output.stdout);

    project.write("Broken.php", &nested.replace("!$blocked)", "!$blocked"));
    let mixed = project.check(2);
    assert!(mixed.stdout.starts_with(b"Permission.php:2:10:"));
    assert!(mixed.stderr.starts_with(b"Broken.php:5:"));
    assert!(String::from_utf8_lossy(&mixed.stdout).contains("Violations: 1"));
}

#[test]
fn nested_scopes_have_independent_scores_in_source_order() {
    let project = Project::new("scopes");
    project.write("briarpatch.toml", "max_if_complexity = 0");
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
        .filter_map(|line| line.split_once("if-complexity in ").map(|(_, score)| score))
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
    for invalid in [
        "",
        "max_if_complexity = -1",
        "max_if_complexity = 2.5",
        "max_if_complexity = 2\ntypo = 10",
        "max_if_complexity = 2\nmax_if_complexity = 5",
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
        "max_if_complexity = 1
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
