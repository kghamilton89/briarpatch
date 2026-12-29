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

fn symbols(root: &Path, code: i32) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("parse")
        .arg(root)
        .arg("--symbols")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn symbols_link_forward_references_and_keep_imports_and_trait_owners_local() {
    let root = std::env::temp_dir().join(format!("briarpatch-types-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("z.php"),
        r"<?php
namespace Lib;
class Base {}
interface Contract {}
trait Helper {}
trait Wrapper { use Helper; }
",
    )
    .unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App {
use Lib\{Base as ParentType, Contract, Wrapper};
class Child extends parenttype implements Contract {
    function create() { return new class extends Child { use \Lib\Helper; }; }
    use Wrapper;
}
interface Local extends namespace\Other, Contract {}
interface Other {}
enum State implements Contract { use Wrapper; case Open; }
}
namespace Next { class Item extends ParentType {} }
",
    )
    .unwrap();
    let result = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let types = result["symbols"].as_array().unwrap();
    assert_eq!(types.len(), 10);
    let links = |index: usize| {
        types[index]["relations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["kind"].as_str().unwrap(), r["target"].as_u64().unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(types[0]["name"], r"App\Child");
    assert_eq!(
        types[0]["relations"][0],
        serde_json::json!({
            "kind":"extends","line":4,"column":21,"name":r"Lib\Base","status":"unique","target":6
        })
    );
    assert_eq!(links(0), [("extends", 6), ("implements", 7), ("uses", 9)]);
    assert!(types[1]["name"].is_null());
    assert_eq!(links(1), [("extends", 0), ("uses", 8)]);
    assert_eq!(links(2), [("extends", 3), ("extends", 7)]);
    assert_eq!(links(4), [("implements", 7), ("uses", 9)]);
    assert_eq!(types[5]["relations"][0]["name"], r"Next\ParentType");
    assert_eq!(types[5]["relations"][0]["status"], "not_indexed");
    assert_eq!(types[6]["path"], "z.php");
    assert_eq!(links(9), [("uses", 8)]);
}

#[test]
fn symbols_do_not_guess_when_the_kind_or_project_is_uncertain() {
    let root = std::env::temp_dir().join(format!("briarpatch-uncertain-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        "<?php class Child extends Base implements Wrong { use T; }",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        "<?php class Base {} class Wrong {} trait T {}",
    )
    .unwrap();
    fs::write(root.join("c.php"), "<?php if ($enabled) { class BASE {} }").unwrap();
    let full = symbols(&root, 0);
    fs::write(root.join("c.php"), "<?php class Broken {").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();
    let links = &full["symbols"][0]["relations"];
    assert_eq!(links[0]["status"], "ambiguous");
    assert_eq!(links[0]["candidates"], 2);
    assert_eq!(links[1]["status"], "incompatible");
    assert_eq!(links[2]["status"], "unique");
    assert_eq!(partial["status"], "incomplete");
    assert_eq!(partial["errors"][0]["path"], "c.php");
    for link in partial["symbols"][0]["relations"].as_array().unwrap() {
        assert_eq!(link["status"], "incomplete");
        assert!(link.get("target").is_none());
    }
}

#[test]
fn psr4_uses_composer_search_order_without_hiding_ambiguous_types() {
    let root = std::env::temp_dir().join(format!("briarpatch-psr4-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{
        "autoload":{"psr-4":{"App\\":"src","App\\Sub\\":["empty","modules"],"":"fallback"}},
        "autoload-dev":{"psr-4":{"App\\Sub\\":"tests"}}
    }"#,
    )
    .unwrap();
    for (path, body) in [
        ("modules/First", r"namespace App\Sub; class First {}"),
        ("tests/First", r"namespace App\Sub; class First {}"),
        ("src/Sub/Second", r"namespace App\Sub; class Second {}"),
        ("tests/Second", r"namespace App\Sub; class Second {}"),
        ("fallback/Third", "class Third {}"),
        (
            "consumer",
            r"class Consumer extends App\Sub\First implements \External {}",
        ),
    ] {
        let path = root.join(path).with_extension("php");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("<?php {body}")).unwrap();
    }
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let map = &report["psr4"];
    let first = &map[r"App\Sub\First"];
    assert_eq!(
        first["production"],
        serde_json::json!({
            "status":"matched","path":"modules/First.php","prefix":r"App\Sub\"
        })
    );
    assert_eq!(first["production"], first["development"]);
    assert_eq!(report["symbols"][0]["relations"][0]["status"], "ambiguous");
    let second = &map[r"App\Sub\Second"];
    assert_eq!(second["production"]["path"], "src/Sub/Second.php");
    assert_eq!(second["development"]["path"], "tests/Second.php");
    assert_eq!(map["Third"]["production"]["path"], "fallback/Third.php");
    assert_eq!(map["External"]["production"]["status"], "not_found");
}

#[test]
fn psr4_stops_at_shadowing_files_and_uninspectable_directories() {
    let root = std::env::temp_dir().join(format!("briarpatch-order-{}", process::id()));
    fs::create_dir(&root).unwrap();
    for dir in ["src", "vendor", "shadow"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    fs::write(
        root.join("composer.json"),
        r#"{
        "autoload":{"psr-4":{
            "App\\":["shadow","src"],"Lib\\":["vendor","src"],"Other\\":["../other","src"]
        }}
    }"#,
    )
    .unwrap();
    fs::write(root.join("shadow/Base.php"), "<?php // no declaration").unwrap();
    fs::write(
        root.join("src/Base.php"),
        r"<?php namespace App; class Base {}
        namespace Lib; class Base {}
        namespace Other; class Base extends \app\Base {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let map = &report["psr4"];
    assert_eq!(map[r"App\Base"]["production"]["status"], "mismatch");
    assert_eq!(map[r"App\Base"]["production"]["path"], "shadow/Base.php");
    assert_eq!(map[r"Lib\Base"]["production"]["status"], "ignored");
    assert_eq!(
        map[r"Other\Base"]["production"]["status"],
        "unsupported_path"
    );
    assert_eq!(map[r"app\Base"]["production"]["status"], "unmapped");
    assert!(map[r"App\Base"].get("development").is_none());
}

#[test]
fn invalid_manifests_and_partial_scans_withhold_psr4_evidence() {
    let root = std::env::temp_dir().join(format!("briarpatch-manifest-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("A.php"), "<?php class A extends B {} class B {}").unwrap();
    assert!(symbols(&root, 0).get("psr4").is_none());
    for manifest in [
        "{",
        r#"{"autoload":{"psr-4":{"App":"src"}}}"#,
        r#"{"autoload-dev":{"psr-4":{"":[42]}}}"#,
    ] {
        fs::write(root.join("composer.json"), manifest).unwrap();
        let report = symbols(&root, 2);
        assert!(report.get("psr4").is_none());
        assert_eq!(report["errors"][0]["path"], "composer.json");
        assert_eq!(report["symbols"][0]["relations"][0]["status"], "incomplete");
    }
    assert!(parse(&root).status.success());
    fs::write(
        root.join("composer.json"),
        r#"{"autoload":{"psr-4":{"":""}}}"#,
    )
    .unwrap();
    fs::write(root.join("Broken.php"), "<?php class {").unwrap();
    assert!(symbols(&root, 2).get("psr4").is_none());
    fs::remove_dir_all(&root).unwrap();
}
