use std::{
    fs,
    path::Path,
    process::{self, Command},
};

fn review(root: &Path, vendor: bool, code: i32) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_briarpatch"));
    command.arg("review").arg(root);
    if vendor {
        command.arg("--with-vendor");
    }
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn vendor_review_uses_inherited_methods_without_reviewing_the_dependency() {
    let root = std::env::temp_dir().join(format!("briarpatch-vendor-{}", process::id()));
    let src = root.join("vendor/acme/library/src");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(root.join("vendor/composer")).unwrap();
    fs::write(root.join("vendor/composer/installed.json"), r#"{"packages":[
        {"name":"acme/library","install-path":"../acme/library","autoload":{"psr-4":{"Lib\\":"src/"}}}
    ]}"#).unwrap();
    fs::write(root.join("vendor/autoload.php"), "<?php function (").unwrap();
    fs::write(src.join("Unrelated.php"), "<?php function (").unwrap();
    fs::write(
        src.join("Base.php"),
        r"<?php namespace Lib;
        class Base extends RootType { use Helpers; private function unused() { self::bad(); } }
        function foreign() {}",
    )
    .unwrap();
    fs::write(
        src.join("RootType.php"),
        "<?php namespace Lib; class RootType { static function kept() {} }",
    )
    .unwrap();
    let helpers = src.join("Helpers.php");
    fs::write(
        &helpers,
        "<?php namespace Lib; trait Helpers { function helper() {} }",
    )
    .unwrap();
    fs::write(
        root.join("app.php"),
        r"<?php
use Lib\Base as ParentType;
final class Child extends ParentType {
    function run() {
        parent::kept();
        $this->helper();
        self::gone();
        array_map([$this, 'removed'], []);
    }
}
Child::kept();
Child::oldName();
$callback = Child::oldName(...);
\Lib\Base::vendorOnly();",
    )
    .unwrap();

    let default = review(&root, false, 0);
    assert!(!default.contains("No declaration found"), "{default}");
    let result = review(&root, true, 0);
    let json = |options: &[&str], code| {
        let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .args(options)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(output.stderr.is_empty());
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let file = root.join("review output.json");
    let both = || {
        Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .args(["--with-vendor", "--json-report"])
            .arg(&file)
            .output()
            .unwrap()
    };
    let combined = both();
    assert!(combined.status.success());
    assert_eq!(combined.stdout, result.as_bytes());
    let saved = fs::read(&file).unwrap();
    assert_eq!(both().status.code(), Some(2));
    assert_eq!(fs::read(&file).unwrap(), saved);
    let flags = ["--with-vendor", "--format", "json"];
    let report = json(&flags, 0);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
        report
    );
    assert_eq!(report, json(&["--format", "json", "--with-vendor"], 0));
    assert_eq!(report["parsed"], 1);
    assert_eq!(report["dependency_types"], 3);
    assert_eq!(
        report["coverage"],
        json(&["--format", "json"], 0)["coverage"]
    );
    assert_eq!(report["coverage"]["unreviewed"]["classes"], 1);
    assert_eq!(report["coverage"]["unreviewed"]["public_methods"], 1);
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 4);
    assert_eq!(
        findings[1],
        serde_json::json!({
            "kind":"missing_method","path":"app.php","line":8,"column":19,
            "class":"Child","name":"removed","origin":"$this callback"
        })
    );
    let sites: Vec<_> = result
        .lines()
        .filter(|l| l.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            "app.php:7:15: No declaration found for Child::gone (self:: call).",
            "app.php:8:19: No declaration found for Child::removed ($this callback).",
            "app.php:12:8: No declaration found for Child::oldName (named static call).",
            "app.php:13:20: No declaration found for Child::oldName (named static callable).",
        ]
    );
    assert!(!result.contains("foreign") && !result.contains("unused"));
    assert!(result.contains("PHP files parsed: 1"), "{result}");

    fs::write(
        &helpers,
        "<?php namespace Lib; trait Helpers { function __call($method, $args) {} }",
    )
    .unwrap();
    assert!(!review(&root, true, 0).contains("No declaration found"));
    fs::write(&helpers, "<?php namespace Lib; trait Different {}").unwrap();
    assert!(!review(&root, true, 0).contains("No declaration found"));
    fs::write(&helpers, "<?php function (").unwrap();
    assert!(review(&root, true, 2).contains("review withheld"));
    let incomplete = json(&flags, 2);
    assert_eq!(incomplete["status"], "incomplete");
    assert_eq!(incomplete["findings"], serde_json::json!([]));
    assert!(incomplete.get("dependency_types").is_none());
    assert_eq!(review(&root, false, 0), default);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn ambiguous_or_unsafe_composer_paths_cannot_supply_a_parent() {
    let root = std::env::temp_dir().join(format!("briarpatch-vendor-paths-{}", process::id()));
    let package = root.join("vendor/acme/example");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::create_dir_all(root.join("vendor/composer")).unwrap();
    fs::write(
        root.join("app.php"),
        r"<?php class Child extends Lib\Base {} Child::gone();",
    )
    .unwrap();
    let installed = root.join("vendor/composer/installed.json");
    assert!(review(&root, true, 2).contains("review withheld"));
    fs::write(&installed, "{").unwrap();
    assert!(review(&root, true, 2).contains("review withheld"));

    let manifest = |path: &str| {
        serde_json::json!({
            "name":"acme/example", "install-path":"../acme/example",
            "autoload":{"psr-4":{"Lib\\":path}}
        })
    };
    let parent = r"<?php namespace Lib; class Base {}";
    fs::write(package.join("src/Base.php"), parent).unwrap();
    fs::write(package.parent().unwrap().join("Base.php"), parent).unwrap();
    for packages in [
        vec![manifest("src"), manifest("other")],
        vec![manifest("..")],
        vec![manifest("SRC")],
    ] {
        fs::write(
            &installed,
            serde_json::json!({"packages":packages}).to_string(),
        )
        .unwrap();
        assert!(!review(&root, true, 0).contains("No declaration found"));
    }
    fs::write(
        &installed,
        serde_json::json!({"packages":[manifest("src")]}).to_string(),
    )
    .unwrap();
    assert!(review(&root, true, 0).contains("Child::gone"));
    #[cfg(unix)]
    {
        fs::rename(package.join("src"), package.join("real")).unwrap();
        std::os::unix::fs::symlink("real", package.join("src")).unwrap();
        assert!(!review(&root, true, 0).contains("No declaration found"));
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn configured_vendor_directory_is_used_for_both_discovery_and_lookup() {
    let root = std::env::temp_dir().join(format!("briarpatch-vendor-dir-{}", process::id()));
    let deps = root.join("libraries/deps");
    fs::create_dir_all(deps.join("composer")).unwrap();
    fs::create_dir_all(deps.join("acme/lib/src")).unwrap();
    fs::create_dir_all(root.join("vendor/composer")).unwrap();
    fs::write(
        root.join("vendor/composer/installed.json"),
        r#"{"packages":[]}"#,
    )
    .unwrap();
    fs::write(
        deps.join("composer/installed.json"),
        r#"{"packages":[
        {"name":"acme/lib","install-path":"../acme/lib","autoload":{"psr-4":{"Lib\\":"src/"}}}
    ]}"#,
    )
    .unwrap();
    fs::write(
        deps.join("acme/lib/src/Base.php"),
        r"<?php namespace Lib; class Base { static function kept() {} }",
    )
    .unwrap();
    fs::write(deps.join("unrelated.php"), "<?php function (").unwrap();
    fs::write(
        root.join("libraries/app.php"),
        r"<?php class Child extends Lib\Base {} Child::kept(); Child::gone();",
    )
    .unwrap();

    let configure = |dir: &str| {
        fs::write(
            root.join("composer.json"),
            serde_json::json!({"config":{"vendor-dir":dir}}).to_string(),
        )
        .unwrap();
    };
    configure("./libraries/deps/");
    let result = review(&root, true, 0);
    assert!(
        result.contains("Child::gone") && !result.contains("Child::kept"),
        "{result}"
    );
    assert!(result.contains("PHP files parsed: 1"), "{result}");
    assert!(review(&root, false, 2).contains("review withheld"));

    fs::rename(&deps, root.join("libraries/vendor")).unwrap();
    configure("libraries/vendor");
    assert_eq!(review(&root, true, 0), result);
    assert!(!review(&root, false, 0).contains("Child::gone"));
    for dir in [
        "",
        ".",
        "/vendor",
        "libraries/../vendor",
        "missing",
        "libraries/VENDOR",
    ] {
        configure(dir);
        assert!(review(&root, true, 2).contains("review withheld"), "{dir}");
        assert!(!review(&root, false, 0).contains("Child::gone"));
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("libraries", root.join("alias")).unwrap();
        configure("alias/vendor");
        assert!(review(&root, true, 2).contains("review withheld"));
    }
    fs::remove_dir_all(&root).unwrap();
}
