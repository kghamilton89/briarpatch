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
