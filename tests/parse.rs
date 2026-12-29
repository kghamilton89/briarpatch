use std::{
    fs,
    path::Path,
    process::{self, Command, Output},
};

fn parse(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("parse")
        .arg(root)
        .arg("--list")
        .output()
        .unwrap()
}

#[test]
fn discovery_and_failures_are_visible_in_the_same_scan() {
    let root = std::env::temp_dir().join(format!("briarpatch-parse-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::create_dir(root.join("vendor")).unwrap();
    fs::write(root.join("vendor/package.php"), "<?php function (").unwrap();
    fs::write(root.join("view.blade.php"), "<?php function (").unwrap();
    fs::write(root.join("src/Example.PHP"), "<?php echo 'ok';").unwrap();
    fs::write(root.join("other.txt"), "<?php function (").unwrap();

    let clean = parse(&root);
    fs::write(root.join("src/Broken.php"), "<?php\r\n/*é*/ echo ;").unwrap();
    fs::write(root.join("Invalid.php"), [0xff]).unwrap();
    let mixed = parse(&root);
    fs::remove_dir_all(&root).unwrap();

    assert!(clean.status.success());
    assert_eq!(
        String::from_utf8(clean.stdout).unwrap(),
        concat!(
            "parsed src/Example.PHP\n",
            "ignored vendor (excluded directory)\n",
            "ignored view.blade.php (Blade template)\n",
            "PHP files parsed: 1, ignored entries: 2, errors: 0\n"
        )
    );
    assert_eq!(mixed.status.code(), Some(2));
    let stderr = String::from_utf8(mixed.stderr).unwrap();
    let mut lines = stderr.lines();
    assert!(lines.next().unwrap().starts_with("Invalid.php:"));
    assert!(lines.next().unwrap().starts_with("src/Broken.php:2:13:"));
    assert!(
        String::from_utf8(mixed.stdout)
            .unwrap()
            .ends_with("PHP files parsed: 1, ignored entries: 2, errors: 2\n")
    );
}

#[test]
fn missing_and_empty_projects_cannot_pass() {
    let root = std::env::temp_dir().join(format!("briarpatch-empty-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let empty = parse(&root);
    fs::remove_dir(&root).unwrap();
    let missing = parse(&root);

    assert_eq!(empty.status.code(), Some(2));
    assert!(
        String::from_utf8(empty.stderr)
            .unwrap()
            .contains("No PHP files selected")
    );
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        String::from_utf8(missing.stdout)
            .unwrap()
            .contains("errors: 1")
    );
}
