use std::{
    fs,
    path::Path,
    process::{self, Command, Output},
};

fn parse(root: &Path) -> Output {
    parse_with(root, "--list")
}

fn parse_with(root: &Path, flag: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("parse")
        .arg(root)
        .arg(flag)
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
    let output = parse_with(root, "--symbols");
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn review_json(root: &Path, code: i32) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(root)
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn raw_php_names_link_across_files_without_aliasing_unicode_or_paths() {
    let root = std::env::temp_dir().join(format!("briarpatch-bytes-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a.php"), b"<?php class \xa9 {} class \xaa {}").unwrap();
    fs::write(root.join("⟦A9⟧.php"), "<?php class © {} class ⟦A9⟧ {}").unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{"autoload":{"psr-4":{"":""}},"autoload-dev":{"psr-4":{"App\\":"src/"}}}"#,
    )
    .unwrap();
    fs::write(
        root.join("run"),
        [
            b"#!/usr/bin/env php\n<?php new \xa9(); new \xaa(); ".as_slice(),
            "new ©(); new ⟦A9⟧();\n".as_bytes(),
            b"require __DIR__ . '/\xa9.php';\n",
            "require __DIR__ . '/⟦A9⟧.php';".as_bytes(),
            b"new App\\\xa9();",
        ]
        .concat(),
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let refs = &report["class_references"];
    for (i, name) in ["⟦A9⟧", "⟦AA⟧", "©", "⟦⟦A9⟧"].iter().enumerate() {
        assert_eq!(refs[i]["status"], "unique");
        let target = refs[i]["target"].as_u64().unwrap() as usize;
        assert_eq!(report["symbols"][target]["name"], *name);
    }
    assert_eq!(refs[1]["column"], 20);
    assert_eq!(refs[3]["column"], 39);
    assert_eq!(report["file_includes"][0]["status"], "dynamic");
    assert_eq!(report["file_includes"][1]["target"], "⟦A9⟧.php");
    assert_eq!(
        report["psr4"]["⟦A9⟧"]["production"]["status"],
        "unsupported_path"
    );
    assert_eq!(report["psr4"]["⟦⟦A9⟧"]["production"]["status"], "matched");
    assert_eq!(
        report["psr4"][r"App\⟦A9⟧"]["development"]["prefix"],
        "App\\"
    );
}

#[test]
fn string_escapes_link_to_byte_names_without_hiding_unrelated_methods() {
    let root = std::env::temp_dir().join(format!("briarpatch-escaped-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("calls.php"),
        b"<?php class Worker {
            private function \xa9() {}
            private function \xab() {}
            public function run() { call_user_func([$this, \"\\xA9\"]); }
        }
        function \xaa() {}
        call_user_func(\"\\xAA\");",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let methods = &report["symbols"][0]["methods"];
    assert_eq!(methods[0]["private_review"]["reachability"], "entry_path");
    assert_eq!(methods[1]["private_review"]["status"], "no_reference_found");
    assert_eq!(
        report["functions"][0]["function_review"]["status"],
        "referenced"
    );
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
fn invalid_manifests_and_partial_scans_withhold_composer_evidence() {
    let root = std::env::temp_dir().join(format!("briarpatch-manifest-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("A.php"), "<?php class A extends B {} class B {}").unwrap();
    assert!(symbols(&root, 0).get("psr4").is_none());
    for manifest in [
        "{",
        r#"{"autoload":{"files":"init.php"}}"#,
        r#"{"autoload":{"classmap":[1]}}"#,
        r#"{"autoload-dev":{"exclude-from-classmap":[null]}}"#,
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
        r#"{"autoload":{"psr-4":{"":""},"classmap":["."],"files":["A.php"]}}"#,
    )
    .unwrap();
    fs::write(root.join("Broken.php"), "<?php class {").unwrap();
    let incomplete = symbols(&root, 2);
    assert!(incomplete.get("psr4").is_none());
    assert!(incomplete.get("autoload").is_none());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn composer_classmaps_preserve_conflicts_and_keep_eager_files_independent() {
    let root = std::env::temp_dir().join(format!("briarpatch-classmap-{}", process::id()));
    fs::create_dir(&root).unwrap();
    for (path, body) in [
        (
            "mod/a/src/One.php",
            "namespace App; class A {} interface I {}",
        ),
        ("mod/b/src/Two.php", "namespace App; class A {}"),
        ("mod/b/src/Fixtures/Nested.php", "class Fixture {}"),
        ("mod/b/src/FixturesExtra.php", "trait Visible {}"),
        ("mod/b/src/Skip.php", "class Skipped {}"),
        ("mod/b/extra/src/Other.php", "class Other {}"),
        ("mod/.hidden/src/Hidden.php", "class Hidden {}"),
        ("mod/a/src/.hidden.php", "class PrivateHelper {}"),
        ("init.php", "function init() {}"),
        ("tests.php", "enum Example {}"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("<?php {body}")).unwrap();
    }
    fs::write(
        root.join("composer.json"),
        r#"{
        "autoload":{
            "classmap":["mod/*/src/","mod/a/src/One.php"],
            "exclude-from-classmap":["/mod/**/Fixtures/","mod/*/src/Skip.php"],
            "files":["init.php","mod/b/src/Skip.php","init.php"]
        },
        "autoload-dev":{
            "classmap":["tests.php"],
            "exclude-from-classmap":["mod/b"],
            "files":["init.php","tests.php"]
        }
    }"#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    assert!(report.get("psr4").is_none());
    let prod = &report["autoload"]["production"];
    let dev = &report["autoload"]["development"];
    assert_eq!(
        prod["classmap"],
        serde_json::json!({
            "App\\A":["mod/a/src/One.php", "mod/b/src/Two.php"],
            "App\\I":["mod/a/src/One.php"],
            "Visible":["mod/b/src/FixturesExtra.php"]
        })
    );
    assert_eq!(
        prod["files"],
        serde_json::json!([
            {"status":"matched","path":"init.php"},
            {"status":"matched","path":"mod/b/src/Skip.php"}
        ])
    );
    assert_eq!(
        dev["classmap"],
        serde_json::json!({
            "App\\A":["mod/a/src/One.php"],
            "App\\I":["mod/a/src/One.php"],
            "Example":["tests.php"]
        })
    );
    assert_eq!(dev["files"].as_array().unwrap().len(), 3);
    assert_eq!(dev["files"][2]["path"], "tests.php");
}

#[test]
fn composer_manifests_cannot_extend_the_scan_or_hide_uncertainty() {
    let root = std::env::temp_dir().join(format!("briarpatch-includes-{}", process::id()));
    fs::create_dir_all(root.join("src/vendor")).unwrap();
    fs::write(root.join("src/Example.php"), "<?php class Example {}").unwrap();
    fs::write(root.join("src/vendor/Bad.php"), "<?php class {").unwrap();
    fs::write(root.join("extra.inc"), "<?php class {").unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{
        "autoload":{
            "psr-4":{"":"src"},
            "classmap":["src", "src/*/hidden", "../outside", "absent", "src/Example.php/"],
            "files":["src/vendor/Bad.php", "/private/init.php", "missing.php", "extra.inc"]
        },
        "autoload-dev":{"exclude-from-classmap":["../outside"]}
    }"#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(report["parsed"], 1);
    assert_eq!(report["psr4"]["Example"]["production"]["status"], "matched");
    let prod = &report["autoload"]["production"];
    assert_eq!(
        prod["sources"],
        serde_json::json!([
            {"status":"partial","path":"src"},
            {"status":"ignored","path":"src/*/hidden"},
            {"status":"unsupported_path"},
            {"status":"not_found","path":"absent"},
            {"status":"not_found","path":"src/Example.php/"}
        ])
    );
    assert_eq!(
        prod["files"],
        serde_json::json!([
            {"status":"ignored","path":"src/vendor/Bad.php"},
            {"status":"unsupported_path"},
            {"status":"not_found","path":"missing.php"},
            {"status":"unsupported_path","path":"extra.inc"}
        ])
    );
    let dev = &report["autoload"]["development"];
    assert_eq!(dev["sources"][0]["status"], "unsupported_exclusion");
    assert_eq!(dev["classmap"], serde_json::json!({}));
    assert_eq!(prod["files"], dev["files"]);
}

#[test]
fn scoped_calls_follow_local_trait_and_parent_precedence_across_files() {
    let root = std::env::temp_dir().join(format!("briarpatch-methods-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App;
use Lib\Child as Alias;
Alias::render();
Alias::inherited();
Alias::own();
Alias::hidden();
",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php
namespace Lib;
class Child extends Middle {
    use Wrapper;
    public static function own() {
        self::RENDER();
        parent::render();
    }
}
trait Wrapper { use Helper; }
trait Helper {
    public static function render() {}
    public static function own() {}
}
class Middle extends Base {}
class Base {
    public static function render() {}
    protected static function inherited() {}
    private static function hidden() {}
}
",
    )
    .unwrap();
    let result = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let calls = result["static_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 6);
    assert_eq!(
        calls[0],
        serde_json::json!({
            "path":"a.php", "line":4, "column":8, "name":"render",
            "receiver":{"kind":"named","name":r"Lib\Child"},
            "status":"candidate", "target":2, "method":0
        })
    );
    assert_eq!(
        result["symbols"][2]["methods"][0],
        serde_json::json!({
            "name":"render", "line":12, "column":28,
            "visibility":"public", "is_static":true, "has_body":true
        })
    );
    for (i, owner, method) in [(1, 4, 1), (2, 0, 0), (4, 2, 0), (5, 4, 0)] {
        assert_eq!(calls[i]["status"], "candidate");
        assert_eq!(calls[i]["target"], owner);
        assert_eq!(calls[i]["method"], method);
    }
    assert_eq!(calls[3]["status"], "private_parent");
    assert!(calls[3].get("target").is_none());
}

#[test]
fn uncertain_calls_never_fall_through_to_a_plausible_parent() {
    let root = std::env::temp_dir().join(format!("briarpatch-uncertain-call-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
class Base { public static function run() {} }
trait A { public static function run() {} }
trait B { public static function run() {} }
class Conflict extends Base { use A, B; }
class Adapted extends Base { use A, B { A::run insteadof B; B::run as alternate; } }
class Missing extends Base { use External; }
class Loop extends Loop {}
abstract class Contract { abstract public static function run(); }
class Caller extends Base {
    function test() {
        static::run();
        self::$method();
        $type::run();
        $nested = new class { function test() { self::run(); } };
        self::run();
    }
}
Conflict::run();
Adapted::alternate();
Missing::run();
Loop::run();
Contract::run();
Unknown::run();
Base::missing();
",
    )
    .unwrap();
    let result = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php class {").unwrap();
    let incomplete = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();
    let calls = result["static_calls"].as_array().unwrap();
    let expected = [
        "dynamic",
        "dynamic",
        "dynamic",
        "unknown_scope",
        "candidate",
        "ambiguous",
        "candidate",
        "unresolved_relation",
        "limit_reached",
        "no_body",
        "not_indexed",
        "not_found",
    ];
    assert_eq!(calls.len(), expected.len());
    for (call, status) in calls.iter().zip(expected) {
        assert_eq!(call["status"], status, "{call}");
        assert_eq!(call.get("target").is_some(), status == "candidate");
    }
    assert_eq!(calls[4]["target"], 0);
    assert_eq!(calls[6]["target"], 2);
    assert_eq!(calls[6]["method"], 0);
    assert_eq!(incomplete["symbols"][0]["methods"][0]["name"], "run");
    let withheld = incomplete["static_calls"].as_array().unwrap();
    assert_eq!(withheld.len(), calls.len());
    assert!(
        withheld
            .iter()
            .all(|c| c["status"] == "incomplete" && c.get("target").is_none())
    );
}

#[test]
fn trait_rules_preserve_nested_origins_and_keep_visibility_local() {
    let root = std::env::temp_dir().join(format!("briarpatch-adaptations-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
namespace Lib;
trait Inner { public static function run() {} }
trait Wrapper { use Inner; }
trait Other { private static function run() {} }
namespace App;
use Lib\{Wrapper as First, Other};
class Base { public static function fallback() {} }
class Worker extends Base {
    use First, Other {
        Other::run as public alternate;
        First::RUN insteadof Other;
        First::run as private;
    }
    public static function invoke() { self::run(); }
}
class Child extends Worker {}
class Independent { use First { run as copy; } }
Child::alternate();
Child::run();
Child::fallback();
Independent::copy();
Independent::run();
",
    )
    .unwrap();
    let result = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let worker = &result["symbols"][4];
    assert_eq!(worker["trait_adaptations"], true);
    assert_eq!(
        worker["adaptations"][1],
        serde_json::json!({
            "kind":"precedence", "line":12, "column":9,
            "method":"RUN","preferred":r"Lib\Wrapper","excluded":[r"Lib\Other"]
        })
    );
    let calls = result["static_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 6);
    for (i, owner) in [(0, 0), (1, 2), (3, 3), (4, 0), (5, 0)] {
        assert_eq!(calls[i]["status"], "candidate", "{}", calls[i]);
        assert_eq!(calls[i]["target"], owner);
        assert_eq!(calls[i]["method"], 0);
    }
    assert_eq!(calls[0]["visibility_override"], "private");
    assert_eq!(calls[1]["visibility_override"], "public");
    assert_eq!(calls[2]["status"], "private_parent");
    assert!(calls[5].get("visibility_override").is_none());
    assert_eq!(result["symbols"][2]["methods"][0]["visibility"], "private");
}

#[test]
fn partial_or_inconsistent_trait_rules_cannot_select_a_parent_or_drop_a_conflict() {
    let root = std::env::temp_dir().join(format!("briarpatch-trait-conflict-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
trait A { public static function run() {} }
trait B { public static function run() {} }
trait C { public static function run() {} }
class Base {
    public static function run() {}
    public static function alternate() {}
}
class Partial extends Base { use A, B, C { A::run insteadof B; } }
class Missing extends Base { use A { B::run as alternate; } }
class Conflict extends Base { use A, B { run as alternate; } }
class Fixed extends Base { use A, B, C { A::run insteadof B, C; } }
Partial::run();
Missing::alternate();
Conflict::alternate();
Fixed::run();
",
    )
    .unwrap();
    let result = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let calls = &result["static_calls"];
    for (i, status) in ["ambiguous", "trait_adaptation", "ambiguous"]
        .iter()
        .enumerate()
    {
        assert_eq!(calls[i]["status"], *status);
        assert!(calls[i].get("target").is_none());
    }
    assert_eq!(calls[3]["target"], 0);
}

#[test]
fn instance_calls_use_the_receiver_scope_and_preserve_the_operator() {
    let root = std::env::temp_dir().join(format!("briarpatch-instance-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App;
use Lib\Worker as Job;
(new Job())->execute();
(new Job())?->inherited();
",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php
namespace Lib;
trait Task { public function run() {} }
class Base { public function inherited() {} }
class Worker extends Base {
    use Task { run as execute; }
    public function start() {
        ($this)?->EXECUTE();
        (new self())->start();
        $this->inherited();
        self::boot();
    }
    static function boot() {}
}
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php class {").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let calls = report["instance_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 5);
    assert_eq!(
        calls[0],
        serde_json::json!({
            "path":"a.php","line":4,"column":14,"operator":"->","name":"execute",
            "receiver":{"kind":"named","name":r"Lib\Worker"},
            "status":"candidate","target":0,"method":0
        })
    );
    assert_eq!(calls[2]["operator"], "?->");
    assert_eq!(
        calls[2]["receiver"],
        serde_json::json!({"kind":"this","scope":r"Lib\Worker"})
    );
    for (call, target) in calls.iter().zip([0, 1, 0, 2, 1]) {
        assert_eq!(call["target"], target);
        assert_eq!(call["method"], 0);
    }
    let scoped = report["static_calls"].as_array().unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0]["name"], "boot");
    assert!(scoped[0].get("operator").is_none());
    let withheld = partial["instance_calls"].as_array().unwrap();
    assert_eq!(withheld.len(), calls.len());
    assert!(
        withheld
            .iter()
            .all(|call| call["status"] == "incomplete" && call.get("target").is_none())
    );
}

#[test]
fn instance_calls_do_not_leak_this_or_infer_receivers_from_method_names() {
    let root = std::env::temp_dir().join(format!("briarpatch-this-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
class Example {
    function run() {}
    function check($other, $name) {
        $this->run()->run();
        $this->$name();
        $other?->run();
        $this->service->run();
        (new static())->run();
        $callable = $this->run(...);
        $arrow = static fn() => $this->run();
        $closure = static function() { $this->run(); };
        function nested() { $this->run(); }
        new class { function method() { $this->run(); } };
        $bound = fn() => $this->run();
    }
    static function unbound() { $this->run(); }
}
trait Shared { function check() { $this->run(); } }
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let calls = report["instance_calls"].as_array().unwrap();
    let expected = [
        "candidate",
        "dynamic",
        "dynamic",
        "dynamic",
        "dynamic",
        "dynamic",
        "unknown_scope",
        "unknown_scope",
        "unknown_scope",
        "unknown_scope",
        "candidate",
        "unknown_scope",
        "unknown_scope",
    ];
    assert_eq!(calls.len(), expected.len());
    for (call, status) in calls.iter().zip(expected) {
        assert_eq!(call["status"], status, "{call}");
        assert_eq!(call.get("target").is_some(), status == "candidate");
    }
    assert!(calls[2]["name"].is_null());
    assert_eq!(calls[3]["operator"], "?->");
    assert!(report.get("static_calls").is_none());
}

#[test]
fn property_receivers_use_the_declaring_class_and_support_promotion() {
    let root = std::env::temp_dir().join(format!("briarpatch-properties-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("calls.php"),
        r"<?php
namespace App;
use Lib\Invoice as Bill;
class Service {
    function run() {
        $this->bill->send();
        $later = $this->bill->send(...);
        $arrow = fn() => $this->backup?->send();
        call_user_func([$this->bill, 'printBill']);
        $nested = new class { function run() { $this->bill->send(); } };
        ($this?->bill)->send()->next();
    }
    private function send() {}
    private ?Bill $backup;
    function __construct(private readonly Bill $bill) {}
}
class Other {
    private Task $bill;
    function run() { $this->bill->send(); }
}
class Task { function send() {} }
namespace Lib;
class Invoice { function send() {} function printBill() {} }
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php if (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let calls = report["instance_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 6);
    for site in [
        &calls[0],
        &calls[1],
        &calls[3],
        &report["callable_references"][0],
    ] {
        assert_eq!(site["receiver"]["kind"], "property");
        assert_eq!(site["receiver"]["name"], r"Lib\Invoice");
        assert_eq!(site["target"], 4);
        assert_eq!(site["method"], 0);
    }
    let callback = &report["callback_arguments"][0];
    assert_eq!(callback["receiver"]["kind"], "property");
    assert_eq!(callback["target"], 4);
    assert_eq!(callback["method"], 1);
    assert_eq!(calls[0]["line"], 6);
    assert_eq!(calls[0]["column"], 22);
    assert_eq!(calls[1]["operator"], "?->");
    assert_eq!(calls[2]["status"], "dynamic");
    assert_eq!(calls[4]["status"], "dynamic");
    assert_eq!(calls[5]["target"], 3);
    assert_eq!(
        report["symbols"][0]["methods"][1]["private_review"]["reason"],
        "possible_name"
    );
    assert_eq!(partial["instance_calls"][0]["status"], "incomplete");
    assert!(partial["instance_calls"][0].get("target").is_none());
}

#[test]
fn property_receivers_require_an_instance_and_a_single_local_type() {
    let root = std::env::temp_dir().join(format!("briarpatch-property-scope-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("cases.php"),
        r"<?php
class Job { function run() {} }
class Base { protected Job $inherited; }
class Service extends Base {
    private Job $job;
    private static Job $shared;
    private Job|Other $union;
    private Job $hooked { get => new Job(); }
    function __construct(Job $ordinary, private Job &$alias) {}
    function check($other, $name) {
        $other->job->run();
        $this->Job->run();
        $this->$name->run();
        $this->nested->job->run();
        $this->shared->run();
        $this->union->run();
        $this->hooked->run();
        $this->ordinary->run();
        $this->alias->run();
        $this->inherited->run();
        $closure = static fn() => $this->job->run();
    }
    static function test() { $this->job->run(); }
}
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let calls = report["instance_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 12);
    for call in calls {
        assert_eq!(call["status"], "dynamic", "{call}");
        assert!(call.get("target").is_none());
    }
}

#[test]
fn parameter_receivers_keep_declared_types_local_to_each_callable() {
    let root = std::env::temp_dir().join(format!("briarpatch-parameter-sites-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("calls.php"),
        r"<?php
namespace App;
use Lib\Invoice as Bill;
class Service {
    function run(?Bill $item) {
        $item?->send();
        $later = $item->send(...);
        $arrow = fn(Other $item) => $item->send();
        $closure = function ($item) { $item->other(); };
        ($item)->send()->other();
    }
    private function send() {}
}
class Other { function send() {} }
function notify(Bill $item) { $item->send(); }
$callback = function (Bill $item) { $item->send(); };
",
    )
    .unwrap();
    fs::write(
        root.join("types.php"),
        r"<?php namespace Lib;
class Base { function send() {} }
class Invoice extends Base {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php if (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let calls = report["instance_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 7);
    for site in [
        &calls[0],
        &calls[3],
        &calls[5],
        &calls[6],
        &report["callable_references"][0],
    ] {
        assert_eq!(site["receiver"]["kind"], "parameter");
        assert_eq!(site["receiver"]["name"], r"Lib\Invoice");
        assert_eq!(site["target"], 2); // Lib\Base declares the method.
        assert_eq!(site["method"], 0);
    }
    assert_eq!(calls[0]["operator"], "?->");
    assert_eq!(calls[1]["target"], 1); // The arrow shadows the parameter.
    assert_eq!(calls[2]["status"], "dynamic");
    assert_eq!(calls[4]["status"], "dynamic");
    assert_eq!(
        report["symbols"][0]["methods"][1]["private_review"]["reason"],
        "possible_name"
    );
    assert_eq!(partial["instance_calls"][0]["status"], "incomplete");
    assert!(partial["instance_calls"][0].get("target").is_none());
}

#[test]
fn parameter_receivers_with_uncertain_bindings_stay_dynamic() {
    let root = std::env::temp_dir().join(format!("briarpatch-parameter-writes-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut source = String::from("<?php class Job { function run() {} }");
    let cases = [
        ("Job &$j", "$j->run();"),
        ("Job ...$j", "$j->run();"),
        ("Job|Other $j", "$j->run();"),
        (
            "Job $j",
            "do { $j->run(); $j = nextJob(); } while ($again);",
        ),
        ("Job $j", "update($j); $j->run();"),
        ("Job $j", "$j->run($j);"),
        ("Job $j", "$j->run($j = nextJob());"),
        ("Job $j", "extract($data); $j->run();"),
        ("Job $j", "try {} catch (Error $j) {} $j->run();"),
        ("Job $j", "$change = function () use (&$j) {}; $j->run();"),
        ("Job $j", "return fn() => $j->run();"),
    ];
    for (i, (param, body)) in cases.iter().enumerate() {
        source.push_str(&format!("\nfunction work{i}({param}) {{ {body} }}"));
    }
    fs::write(root.join("cases.php"), source).unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let calls = report["instance_calls"].as_array().unwrap();
    assert_eq!(calls.len(), cases.len());
    for (call, (_, body)) in calls.iter().zip(cases) {
        assert_eq!(call["status"], "dynamic", "{body}");
        assert!(call.get("target").is_none());
    }
}

#[test]
fn callable_creation_uses_method_lookup_without_counting_invocations() {
    let root = std::env::temp_dir().join(format!("briarpatch-method-refs-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
trait Tasks { function work() {} }
class Base { static function boot() {} }
class Runner extends Base {
    use Tasks { work as execute; }
    function callbacks($method, $args) {
        self::boot(...$args);
        return [$this->execute(...), parent::boot(...), static::boot(...),
                $this->$method(...), $this->factory()->work(...), $method(...)];
    }
}
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let calls = report["static_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["line"], 7);
    let calls = report["instance_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["name"], "factory");
    let refs = report["callable_references"].as_array().unwrap();
    assert_eq!(refs.len(), 6);
    assert_eq!(refs[0]["kind"], "instance_method");
    assert_eq!(refs[0]["target"], 0);
    assert_eq!(refs[0]["method"], 0);
    assert_eq!(refs[0]["name"], "execute");
    assert_eq!(refs[1]["kind"], "scoped_method");
    assert_eq!(refs[1]["target"], 1);
    assert_eq!(refs[1]["method"], 0);
    for site in &refs[2..5] {
        assert_eq!(site["status"], "dynamic");
        assert!(site.get("target").is_none());
    }
    assert_eq!(refs[5]["kind"], "dynamic");
}

#[test]
fn function_calls_and_references_keep_fallback_order_and_withhold_targets_on_failure() {
    let root = std::env::temp_dir().join(format!("briarpatch-function-refs-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App;
use function Lib\help as assist;
$a = assist(...);
$b = \Lib\HELP(...);
$c = work(...);
$d = missing(...);
$e = Worker::send(...);
assist(...$args);
\Lib\HELP();
work();
missing();
",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php
namespace Lib { function help() {} }
namespace App {
    if ($enabled) { function work() {} } else { function WORK() {} }
    class Worker { static function send() {} }
}
namespace { function work() {} }
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php function (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(report["functions"][0]["name"], r"Lib\help");
    assert_eq!(report["functions"][0]["path"], "b.php");
    let refs = report["callable_references"].as_array().unwrap();
    assert_eq!(refs.len(), 5);
    assert_eq!(refs[0]["line"], 4);
    assert_eq!(refs[0]["column"], 6);
    for site in &refs[..2] {
        assert_eq!(site["names"].as_array().unwrap().len(), 1);
        assert_eq!(site["names"][0]["target"], 0);
    }
    assert_eq!(
        refs[2]["names"],
        serde_json::json!([
            {"name": r"App\work", "status": "ambiguous", "candidates": 2},
            {"name": "work", "status": "unique", "target": 3}
        ])
    );
    assert_eq!(refs[3]["names"][0]["status"], "not_indexed");
    assert_eq!(refs[4]["status"], "candidate");
    let calls = report["function_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0]["line"], 9);
    for (call, reference) in calls.iter().zip(refs) {
        assert_eq!(call["names"], reference["names"]);
    }
    let functions = &report["functions"];
    for (i, expected) in ["referenced", "uncertain", "uncertain", "referenced"]
        .iter()
        .enumerate()
    {
        let review = &functions[i]["function_review"];
        assert_eq!(review["status"], *expected);
        if *expected == "uncertain" {
            assert_eq!(review["reason"], "ambiguous_declaration");
        }
    }
    let mut declarations = functions.clone();
    for declaration in declarations.as_array_mut().unwrap() {
        declaration
            .as_object_mut()
            .unwrap()
            .remove("function_review");
    }
    assert_eq!(partial["functions"], declarations);
    let pending = &partial["callable_references"];
    let pending_calls = partial["function_calls"].as_array().unwrap();
    assert_eq!(pending_calls.len(), calls.len());
    for site in pending_calls
        .iter()
        .chain(&pending.as_array().unwrap()[..4])
    {
        for name in site["names"].as_array().unwrap() {
            assert_eq!(name["status"], "incomplete");
            assert!(name.get("target").is_none());
        }
    }
    assert_eq!(pending[4]["status"], "incomplete");
    assert!(pending[4].get("target").is_none());
}

#[test]
fn drupal_function_hints_require_project_file_and_name_evidence() {
    let root = std::env::temp_dir().join(format!("briarpatch-hooks-{}", process::id()));
    fs::create_dir_all(root.join("themes/sea_glass")).unwrap();
    fs::write(
        root.join("cart.api.php"),
        r"<?php
function hook_cart_load() {}
function callback_cart_save() {}
function cart_helper() {}
function hook_cart_used() {}
hook_cart_used();
",
    )
    .unwrap();
    fs::write(
        root.join("cart.post_update.php"),
        r"<?php
function cart_post_update_rebuild_index() {}
function cart_removed_post_updates() {}
function cart_remove_post_updates() {}
function cart_post_update_() {}
function other_post_update_rebuild_index() {}
",
    )
    .unwrap();
    fs::write(
        root.join("themes/sea_glass/theme-settings.php"),
        r"<?php
function sea_glass_form_system_theme_settings_alter() {}
function other_form_system_theme_settings_alter() {}
",
    )
    .unwrap();
    fs::write(
        root.join("helpers.php"),
        r"<?php
function hook_other() {}
function cart_post_update_elsewhere() {}
",
    )
    .unwrap();
    fs::write(
        root.join("other.api.php"),
        r"<?php namespace App; function hook_example() {}",
    )
    .unwrap();

    let kernel = root.join("core/lib/Drupal/Core/DrupalKernel.php");
    fs::create_dir_all(kernel.parent().unwrap()).unwrap();
    fs::write(&kernel, r"<?php namespace Vendor; class DrupalKernel {}").unwrap();
    let plain = symbols(&root, 0);
    fs::write(
        &kernel,
        r"<?php namespace Drupal\Core; class DrupalKernel {}",
    )
    .unwrap();
    let core = symbols(&root, 0);
    fs::remove_file(kernel).unwrap();
    fs::write(root.join("composer.json"), r#"{"type":"drupal-module"}"#).unwrap();
    let module = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(module["functions"], core["functions"]);
    assert_eq!(module["functions"].as_array().unwrap().len(), 14);
    assert_eq!(plain["functions"].as_array().unwrap().len(), 14);
    for f in plain["functions"].as_array().unwrap() {
        if f["name"] != "hook_cart_used" {
            assert_eq!(f["function_review"]["status"], "no_reference_found", "{f}");
        }
    }
    for f in module["functions"].as_array().unwrap() {
        let review = &f["function_review"];
        match f["name"].as_str().unwrap() {
            "hook_cart_load" | "callback_cart_save" => {
                assert_eq!(review["reason"], "drupal_example")
            }
            "cart_post_update_rebuild_index"
            | "cart_removed_post_updates"
            | "sea_glass_form_system_theme_settings_alter" => {
                assert_eq!(review["reason"], "drupal_hook")
            }
            "hook_cart_used" => assert_eq!(review["status"], "referenced"),
            _ => assert_eq!(review["status"], "no_reference_found", "{f}"),
        }
    }
}

#[test]
fn guarded_strings_withhold_only_the_names_the_list_can_build() {
    let root = std::env::temp_dir().join(format!("briarpatch-guarded-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace Jobs;
function file_report() {}
function archive() {}
function retry() {}
function typo() {}
function wrong_key() {}
function exact() {}
function wrong_branch() {}
function stale() {}
",
    )
    .unwrap();
    let source = r"<?php
use function str_replace as normalize;
$jobs = ['stale'];
$jobs = ['file-report', 'retry'];
$old = array('archive');
$jobs = array_merge($jobs, $old);
if ($ready && in_array($_POST['task'], $jobs, true)) {
    register($event, '\\Jobs\\' . normalize('-', '_', $_POST['task']));
}
if (in_array($_GET['name'], ['exact', 'wrong_key'], true))
    register('\\Jobs\\' . $_GET['different']);
if (in_array($name, ['exact'], true))
    register('\\Jobs\\' . $name);
if (in_array($name, ['wrong-key'], true))
    register('\\Jobs\\' . normalize('-', '_', $other));
if (in_array($name, ['wrong-branch'], true) || $admin)
    register('\\Jobs\\' . normalize('-', '_', $name));
Jobs\retry();
";
    let runner = root.join("run.php");
    fs::write(&runner, source).unwrap();
    let before = symbols(&root, 0);
    fs::write(&runner, source.replace("'file-report', ", "")).unwrap();
    let after = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    for report in [&before, &after] {
        let functions = report["functions"].as_array().unwrap();
        let review =
            |name: &str| &functions.iter().find(|f| f["name"] == name).unwrap()["function_review"];
        assert_eq!(review(r"Jobs\exact")["reason"], "possible_name");
        assert_eq!(review(r"Jobs\archive")["reason"], "possible_name");
        assert_eq!(review(r"Jobs\retry")["status"], "referenced");
        for name in [
            r"Jobs\typo",
            r"Jobs\wrong_key",
            r"Jobs\wrong_branch",
            r"Jobs\stale",
        ] {
            assert_eq!(review(name)["status"], "no_reference_found", "{name}");
        }
    }
    assert_eq!(
        before["functions"][0]["function_review"]["reason"],
        "possible_name"
    );
    assert_eq!(
        after["functions"][0]["function_review"]["status"],
        "no_reference_found"
    );
}

#[test]
fn project_review_keeps_indirect_calls_and_autoloaded_helpers_off_the_list() {
    let root = std::env::temp_dir().join(format!("briarpatch-project-review-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App;
function spare() {}
function otherSpare() {}
require_once __DIR__ . '/a.php';
function direct() {}
function factory() {}
function filter() {}
function stored() {}
#[Listener] function event() {}
class Receipt { private function legacy() {} }
",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php
use function App\factory as make;
$fn = make(...);
array_filter([], 'App\filter');
$stored = '\App\STORED';
require_once __DIR__ . '/a.php';
include __DIR__ . '/helpers.php';
include 'a.php';
if ($enabled) include __DIR__ . '/a.php';
",
    )
    .unwrap();
    fs::write(
        root.join("run"),
        "#!/usr/bin/env php\r\n<?php App\\direct();",
    )
    .unwrap();
    fs::write(
        root.join("archive"),
        b"#!/usr/bin/php\n<?php __HALT_COMPILER();\x00\xff",
    )
    .unwrap();
    fs::write(root.join("other"), "#!/bin/sh\n<?php App\\spare();").unwrap();
    fs::write(root.join("helpers.php"), "<?php function render() {}").unwrap();
    fs::write(root.join("dev.php"), "<?php function fixture() {}").unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{
        "autoload": {"files": ["./helpers.php"]},
        "autoload-dev": {"files": ["dev.php"]}
    }"#,
    )
    .unwrap();
    let review = || {
        Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap()
    };
    let report = symbols(&root, 0);
    let complete = review();
    let json = review_json(&root, 0);
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["advisory"], true);
    assert_eq!(json["status"], "complete");
    assert!(json.get("symbols").is_none());
    assert_eq!(json["uncertain"]["functions"], 4);
    assert_eq!(
        json["coverage"]["functions"],
        serde_json::json!({"referenced":3,"uncertain":4,"candidates":2})
    );
    let findings = json["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 3);
    assert_eq!(
        findings[0],
        serde_json::json!({
            "kind":"function", "path":"a.php", "line":3, "column":10,
            "name":r"App\spare", "reason":"no_reference_found"
        })
    );
    assert_eq!(findings[2]["kind"], "private_method");
    assert_eq!(findings[2]["name"], "legacy");
    assert_eq!(json["possible_file_loads"].as_array().unwrap().len(), 2);
    assert_eq!(json["possible_file_loads"][0]["target"], "a.php");
    fs::write(root.join("run"), "#!/usr/bin/php\n<?php function (").unwrap();
    let partial = review();
    let json = review_json(&root, 2);
    assert_eq!(json["status"], "incomplete");
    assert_eq!(json["errors"][0]["path"], "run");
    assert_eq!(json["findings"], serde_json::json!([]));
    assert_eq!(json["possible_file_loads"], serde_json::json!([]));
    assert!(json["uncertain"].is_null());
    let plain = parse(&root);
    fs::remove_dir_all(&root).unwrap();

    let functions = report["functions"].as_array().unwrap();
    let status =
        |name: &str| &functions.iter().find(|f| f["name"] == name).unwrap()["function_review"];
    for name in [r"App\direct", r"App\factory", r"App\filter"] {
        assert_eq!(status(name)["status"], "referenced");
    }
    assert_eq!(status(r"App\stored")["reason"], "possible_name");
    assert_eq!(status(r"App\event")["reason"], "attribute");
    for name in ["render", "fixture"] {
        assert_eq!(status(name)["reason"], "autoload_file");
    }
    assert_eq!(status(r"App\spare")["status"], "no_reference_found");
    assert!(complete.status.success());
    let text = String::from_utf8(complete.stdout).unwrap();
    assert!(text.contains(r"a.php:3:10: App\spare()"));
    assert!(text.contains("Named functions for review (advisory): 2, uncertain: 4"));
    let loads: Vec<_> = text
        .lines()
        .filter(|line| line.contains("Possible file load"))
        .collect();
    assert_eq!(
        loads,
        [
            "  Possible file load at b.php:6:1 — require_once a.php",
            "  Possible file load at b.php:9:15 — include a.php",
        ]
    );
    assert!(text.contains(r"App\Receipt::legacy"));
    assert!(plain.status.success());
    assert_eq!(partial.status.code(), Some(2));
    let text = String::from_utf8(partial.stdout).unwrap();
    assert!(text.contains("review withheld"));
    assert!(!text.contains("App"));
    assert!(!text.contains("Possible file load"));
}

#[test]
fn namespace_callbacks_use_the_runtime_name_and_keep_data_as_a_hint() {
    let root = std::env::temp_dir().join(format!("briarpatch-ns-callback-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("definitions.php"),
        r"<?php
namespace Csv\Tools {
    function escape() {}
    function stored() {}
    function clean() {}
    function unused() {}
}
namespace Other { function escape() {} }
namespace { function escape() {} function globalHandler() {} }
",
    )
    .unwrap();
    fs::write(
        root.join("uses.php"),
        r"<?php
namespace Csv\Tools {
    use function Other\escape;
    array_map(__NAMESPACE__ . '\escape', $rows);
    $name = __NAMESPACE__ . '\stored';
    class Writer {
        function write($rows) {
            $cb = (__NAMESPACE__) . ('\clean');
            \array_map($cb, $rows);
        }
    }
    array_map(__NAMESPACE__ . $suffix, $rows);
}
namespace {
    array_map(__NAMESPACE__ . '\globalHandler', []);
    class Job {
        private function work() {}
        public function job() { return __NAMESPACE__ . 'work'; }
    }
}
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let functions = report["functions"].as_array().unwrap();
    let review =
        |name: &str| &functions.iter().find(|f| f["name"] == name).unwrap()["function_review"];
    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 4);
    for (i, name) in [
        (0, r"Csv\Tools\escape"),
        (1, r"Csv\Tools\clean"),
        (3, "globalHandler"),
    ] {
        assert_eq!(sites[i]["form"], "expression");
        assert_eq!(sites[i]["name"], name);
        assert_eq!(review(name)["status"], "referenced");
    }
    assert_eq!(sites[0]["line"], 4);
    assert_eq!(sites[0]["column"], 15);
    assert_eq!(sites[2]["kind"], "dynamic");
    assert_eq!(
        report["symbols"][1]["methods"][0]["private_review"]["reason"],
        "possible_name"
    );
    assert_eq!(review(r"Csv\Tools\stored")["reason"], "possible_name");
    for name in [r"Csv\Tools\unused", r"Other\escape", "escape"] {
        assert_eq!(review(name)["status"], "no_reference_found");
    }
}

#[test]
fn literal_callbacks_distinguish_runtime_strings_from_imported_names() {
    let root = std::env::temp_dir().join(format!("briarpatch-callbacks-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App;
use Lib\Worker as Job;
use function array_map as map;
use function Lib\help as assist;
class Runner extends Job {
    function run($rows, $other) {
        map([Job::class, 'send'], $rows);
        array_filter(callback: [$this, 'check'], array: $rows);
        usort($rows, [$other, 'check']);
        map(['Job', 'send'], $rows);
        map('Lib\Worker::send', $rows);
        \call_user_func('assist');
        call_user_func_array('\Lib\HELP', $rows);
    }
}
",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php
namespace Lib;
function help() {}
class Worker {
    public static function send() {}
    public function check() {}
}
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php function (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 7);
    let imported = &sites[0];
    assert_eq!(imported["builtin"], "array_map");
    assert!(imported.get("namespace_candidate").is_none());
    assert_eq!(imported["form"], "array");
    assert_eq!(imported["line"], 8);
    assert_eq!(imported["column"], 13);
    assert_eq!(imported["receiver"]["name"], r"Lib\Worker");
    assert_eq!(imported["target"], 1);
    assert_eq!(imported["method"], 0);
    assert_eq!(sites[1]["namespace_candidate"], r"App\array_filter");
    assert_eq!(sites[1]["target"], 1);
    assert_eq!(sites[1]["method"], 1);
    assert_eq!(sites[2]["status"], "dynamic");
    assert_eq!(sites[3]["receiver"]["name"], "Job");
    assert_eq!(sites[3]["status"], "not_indexed");
    assert_eq!(sites[4]["form"], "string");
    assert_eq!(sites[4]["target"], 1);
    assert_eq!(sites[4]["method"], 0);
    assert_eq!(sites[5]["status"], "not_indexed");
    assert_eq!(sites[6]["kind"], "function");
    assert_eq!(sites[6]["target"], 0);
    let pending = partial["callback_arguments"].as_array().unwrap();
    assert_eq!(pending.len(), sites.len());
    for site in pending {
        assert_eq!(site["status"], "incomplete");
        assert!(site.get("target").is_none());
    }
}

#[test]
fn callbacks_retain_indirect_uses_but_exclude_data_and_shadowed_builtins() {
    let root = std::env::temp_dir().join(format!("briarpatch-callback-data-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App;
use function Custom\sortRows as usort;
array_map('ordinary', $rows);
usort($rows, 'ordinary');
$svc->array_map('ordinary', $rows);
store(['Example', 'send']);
array_filter(['Example', 'send']);
\array_map(null, ['Example', 'send']);
\array_map(['k' => 'Example', 'send'], $rows);
\array_map([...$args, 'send'], $rows);
\array_map('not a name', $rows);
\array_map('Bad::call::name', $rows);
\array_map([Worker::class, $method], $rows);
array_filter(...$args);
\array_map((trim(...)), $rows);
\array_map('trim', $rows);
array_map($handler, $rows);
array_filter(callback: ($handler), array: $rows);
call_user_func($obj->handler);
\array_map(fn ($value) => $value, $rows);
array_filter($rows, (function ($value) { return $value; }));
class Worker { static function send() {} }
",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php namespace App; function ARRAY_MAP($label, $items) {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 6, "{sites:?}");
    assert_eq!(sites[1]["receiver"]["name"], r"App\Worker");
    assert!(sites[1]["name"].is_null());
    assert_eq!(sites[1]["status"], "dynamic");
    assert!(sites[1].get("target").is_none());
    assert_eq!(sites[3]["name"], "trim");
    assert_eq!(sites[3]["line"], 17);
    for (i, line, form) in [
        (0, 11, "array"),
        (2, 15, "unpack"),
        (4, 19, "expression"),
        (5, 20, "expression"),
    ] {
        assert_eq!(sites[i]["kind"], "dynamic");
        assert_eq!(sites[i]["line"], line);
        assert_eq!(sites[i]["form"], form);
        assert!(sites[i].get("target").is_none());
    }
}

#[test]
fn function_calls_preserve_nested_names_without_guessing_dynamic_targets() {
    let root = std::env::temp_dir().join(format!("briarpatch-function-calls-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
namespace Lib;
function send() {}
namespace App;
use Lib as Mail;
function run() {}
$handler(Mail\send());
namespace\run();
$object->run();
Runner::run();
$send = Mail\send(...);
$send();
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let calls = report["function_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 4);
    for site in [&calls[0], &calls[3]] {
        assert_eq!(site["kind"], "dynamic");
        assert!(site.get("names").is_none());
        assert!(site.get("target").is_none());
    }
    assert_eq!(calls[1]["path"], "example.php");
    assert_eq!(calls[1]["line"], 7);
    assert_eq!(calls[1]["column"], 10);
    assert_eq!(
        calls[1]["names"],
        serde_json::json!([
            {"name": r"Lib\send", "status": "unique", "target": 0}
        ])
    );
    assert_eq!(
        calls[2]["names"],
        serde_json::json!([
            {"name": r"App\run", "status": "unique", "target": 1}
        ])
    );
    assert_eq!(report["callable_references"][0]["names"], calls[1]["names"]);
}

#[test]
fn private_review_separates_missing_references_from_uncertain_uses() {
    let root = std::env::temp_dir().join(format!("briarpatch-private-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        include_str!("fixtures/private-methods.php"),
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php class Incomplete {").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let mut actual = Vec::new();
    for ty in report["symbols"].as_array().unwrap() {
        for method in ty["methods"].as_array().unwrap() {
            if let Some(review) = method.get("private_review") {
                actual.push((
                    format!(
                        "{}::{}",
                        ty["name"].as_str().unwrap(),
                        method["name"].as_str().unwrap()
                    ),
                    match review["status"].as_str().unwrap() {
                        "uncertain" => review["reason"].as_str().unwrap(),
                        status => status,
                    },
                ));
            }
        }
    }
    let expected = [
        ("Formatter::prepare", "referenced"),
        ("Formatter::boot", "referenced"),
        ("Formatter::clean", "referenced"),
        ("Formatter::printRow", "referenced"),
        ("Formatter::label", "referenced"),
        ("Formatter::discarded", "no_reference_found"),
        ("Formatter::legacy", "no_reference_found"),
        ("Other::discarded", "referenced"),
        ("Unresolved::candidate", "dynamic_dispatch"),
        ("Stored::handler", "dynamic_dispatch"),
        ("UnknownReceiver::save", "possible_name"),
        ("Hooks::event", "possible_name"),
        ("Hooks::listener", "attribute"),
        ("Consumer::delegate", "trait_use"),
        ("Coincidence::archive", "possible_name"),
    ];
    assert_eq!(
        actual,
        expected.map(|(name, result)| (format!("Example\\{name}"), result))
    );
    assert_eq!(report["findings"], serde_json::json!([]));
    for ty in partial["symbols"].as_array().unwrap() {
        for method in ty["methods"].as_array().unwrap() {
            assert!(method.get("private_review").is_none());
        }
    }
}

#[test]
fn private_cycles_and_chains_need_a_path_from_outside() {
    let root = std::env::temp_dir().join(format!("briarpatch-paths-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let file = root.join("graph.php");
    let source = r"<?php
class Example {
    private function countdown($n) { if ($n) $this->countdown($n - 1); }
    private function start() { $this->left(); $this->left(); }
    private function left() { return self::right(...); }
    private static function right() { return (new Example())->left(); }
    private function tail() { return fn() => $this->start(); }
    public function run() { }
}";
    fs::write(&file, source).unwrap();
    let isolated = symbols(&root, 0);
    let linked = source.replace("run() { }", "run() { $this->tail(); }");
    fs::write(&file, linked).unwrap();
    let connected = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let methods = &isolated["symbols"][0]["methods"];
    assert_eq!(methods[4]["private_review"]["status"], "no_reference_found");
    for (index, callers) in [vec![0], vec![4], vec![1, 3], vec![2]].iter().enumerate() {
        let review = &methods[index]["private_review"];
        assert_eq!(review["status"], "referenced");
        assert_eq!(review["reachability"], "no_entry_path");
        assert_eq!(review["private_callers"], serde_json::json!(callers));
    }
    let linked = &connected["symbols"][0]["methods"];
    assert_eq!(linked[0]["private_review"]["reachability"], "no_entry_path");
    for i in 1..=4 {
        assert_eq!(linked[i]["private_review"]["reachability"], "entry_path");
    }
    assert_eq!(isolated["findings"], serde_json::json!([]));
}

#[test]
fn private_method_report_lists_only_candidates_from_complete_scans() {
    let root = std::env::temp_dir().join(format!("briarpatch-review-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("Invoice.php"),
        r"<?php
namespace App;
class Invoice {
    private function prepare() { $this->format(); $this->format(); }
    private function format() {}
    private function retry() { $this->retry(); }
    public function send() { $this->deliver(); }
    private function deliver() {}
    #[Listener] private function event() { $this->notify(); }
    private function notify() {}
    private function hook() {}
    public function bind() { return 'hook'; }
}",
    )
    .unwrap();
    let complete = parse_with(&root, "--private-methods");
    let review = review_json(&root, 0);
    let candidates = review["findings"].as_array().unwrap();
    assert_eq!(candidates.len(), 3);
    assert_eq!(candidates[1]["reason"], "no_entry_path");
    assert_eq!(
        candidates[1]["private_callers"],
        serde_json::json!([
            {"name":"prepare", "line":4, "column":22,
             "first_reference":{"kind":"call","line":4,"column":41}}
        ])
    );
    assert_eq!(candidates[2]["reason"], "only_self_reference");
    assert_eq!(review["uncertain"]["private_methods"], 3);
    assert_eq!(
        review["coverage"]["private_methods"],
        serde_json::json!({"referenced":1,"uncertain":3,"candidates":3})
    );
    // The scanner collects calls before callables, regardless of source order.
    let path = root.join("Invoice.php");
    let source = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        source.replacen("$this->format();", "$this->format(...);", 1),
    )
    .unwrap();
    let earlier = review_json(&root, 0);
    assert_eq!(
        earlier["findings"][1]["private_callers"][0]["first_reference"],
        serde_json::json!({"line":4,"column":41,"kind":"callable"})
    );
    fs::write(root.join("Broken.php"), "<?php function (").unwrap();
    let partial = parse_with(&root, "--private-methods");
    fs::remove_dir_all(&root).unwrap();

    assert!(complete.status.success());
    let text = String::from_utf8(complete.stdout).unwrap();
    assert!(text.contains(r"Invoice.php:4:22: App\Invoice::prepare — No recognised reference."));
    assert!(text.contains(r"Invoice.php:5:22: App\Invoice::format — No entry path"));
    assert_eq!(
        text.matches("Referenced by prepare (declared at 4:22) — call at Invoice.php:4:41")
            .count(),
        1
    );
    assert!(text.contains(r"App\Invoice::retry — Only referenced by itself."));
    assert!(text.contains("(advisory): 3, uncertain: 3"));
    assert_eq!(text.matches(r"App\Invoice::").count(), 3);

    assert_eq!(partial.status.code(), Some(2));
    assert!(
        String::from_utf8(partial.stderr)
            .unwrap()
            .contains("Broken.php")
    );
    let text = String::from_utf8(partial.stdout).unwrap();
    assert!(text.contains("review withheld"));
    assert!(!text.contains("Invoice"));
    assert!(!text.contains("advisory"));
}

#[test]
fn uncertain_private_entries_protect_their_callees_but_known_paths_win() {
    let root = std::env::temp_dir().join(format!("briarpatch-hooks-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("hooks.php"),
        r"<?php
class Hooks {
    #[Listener]
    private function event() { $this->dispatch(); }
    private function dispatch() { $this->event(); $this->save(); }
    private function save() { $this->flush(); array_map([$this, 'format'], []); }
    private function flush() {}
    private function format($value) { return $value; }
    protected function run() { $this->flush(); }
}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let methods = &report["symbols"][0]["methods"];
    for (i, reason) in ["attribute", "uncertain_caller", "uncertain_caller"]
        .iter()
        .enumerate()
    {
        let review = &methods[i]["private_review"];
        assert_eq!(review["reachability"], "uncertain");
        assert_eq!(review["reason"], *reason);
    }
    assert_eq!(methods[3]["private_review"]["reachability"], "entry_path");
    assert!(methods[3]["private_review"].get("reason").is_none());
    let callback = &methods[4]["private_review"];
    assert_eq!(callback["reachability"], "uncertain");
    assert_eq!(callback["private_callers"], serde_json::json!([2]));
}

#[test]
fn literal_dispatch_and_indexed_callbacks_keep_their_private_targets() {
    let root = std::env::temp_dir().join(format!("briarpatch-indexed-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
class Example {
    public function run($args) {
        $this->{'LOAD'}();
        self::{'boot'}();
        $cb = $this->{'format'}(...);
        Closure::{'fromCallable'}([1 => 'save', 0 => $this]);
        array_filter(...$args, callback: ['0' => $this, 'check']);
        array_filter([], array(__CLASS__, 'keep'));
    }
    private function load() {}
    private static function boot() {}
    private function format() {}
    private function save() {}
    private function check($value) {}
    private function isolated() { $this->{'isolated'}(); }
    private function unused() {}
    private static function keep($value) {}
}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php class {").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    for (field, index, target) in [
        ("instance_calls", 0, 1),
        ("static_calls", 0, 2),
        ("callable_references", 0, 3),
        ("callback_arguments", 0, 4),
        ("callback_arguments", 1, 5),
        ("callback_arguments", 2, 8),
    ] {
        let site = &report[field][index];
        assert_eq!(site["method"], target, "{site:?}");
        assert_eq!(site["target"], 0);
        assert_eq!(
            report["symbols"][0]["methods"][target]["private_review"]["reachability"],
            "entry_path"
        );
        assert_eq!(partial[field][index]["status"], "incomplete");
        assert!(partial[field][index].get("target").is_none());
    }
    let methods = &report["symbols"][0]["methods"];
    assert_eq!(
        methods[6]["private_review"]["reachability"],
        "no_entry_path"
    );
    assert_eq!(methods[7]["private_review"]["status"], "no_reference_found");
}

#[test]
fn conditional_callbacks_trace_each_branch_and_keep_unknown_alternatives() {
    let root = std::env::temp_dir().join(format!("briarpatch-choice-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("choice.php"),
        r"<?php namespace App;
class Choice {
    function run($flag, $args, $unknown) {
        call_user_func_array(($flag
            ? [$this, 'left']
            : [$this, 'right']), $args);
        array_map($flag ? 'ignored' : $unknown, $args);
    }
    private function left() {}
    private function right() {}
    private function spare() {}
}
class Fallback {
    function run($flag, $cb) {
        \Closure::fromCallable(callback: $flag ? [$this, 'known'] : ($cb ?: 'trim'));
    }
    private function known() {}
    private function spare() {}
}
function array_map(...$data) {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 5, "{sites:?}");
    let choice = &report["symbols"][0]["methods"];
    for (index, site) in sites[..2].iter().enumerate() {
        assert_eq!(site["line"], 5 + index);
        assert_eq!(site["column"], 15);
        assert_eq!(site["method"], index + 1);
        assert_eq!(
            choice[index + 1]["private_review"]["reachability"],
            "entry_path"
        );
    }
    assert_eq!(choice[3]["private_review"]["status"], "no_reference_found");
    assert_eq!(sites[2]["name"], "known");
    assert_eq!(sites[3]["kind"], "dynamic");
    assert_eq!(sites[4]["name"], "trim");
    let fallback = &report["symbols"][1]["methods"];
    assert_eq!(fallback[1]["private_review"]["reachability"], "entry_path");
    assert_eq!(fallback[2]["private_review"]["reason"], "dynamic_dispatch");
}

#[test]
fn named_functions_trace_local_callbacks_only_in_their_own_scope() {
    let root = std::env::temp_dir().join(format!("briarpatch-function-callback-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("functions.php"),
        r"<?php namespace Csv;
function escape($value) {}
function render($rows) {
    foreach ($rows as $row) {
        $cb = __NAMESPACE__ . '\escape';
        array_map($cb, $row);
        $cb = [Formatter::class, 'format'];
        array_map($cb, $row);
    }
}
class Formatter { public static function format($value) {} }
function unsafe($row) {
    $cb = 'trim';
    mutate($cb);
    array_map($cb, $row);
}
function shared(&$cb, $rows) {
    $cb = 'trim';
    array_map($cb, $rows);
}
$cb = 'trim';
array_map($cb, $rows);
$run = function () use (&$cb) {
    $cb = 'trim';
    array_map($cb, []);
};
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 6);
    assert_eq!(sites[0]["name"], r"Csv\escape");
    assert_eq!(sites[0]["line"], 6);
    assert_eq!(sites[0]["column"], 19);
    assert_eq!(
        report["functions"][0]["function_review"]["status"],
        "referenced"
    );
    assert_eq!(sites[1]["receiver"]["name"], r"Csv\Formatter");
    assert_eq!(sites[1]["method"], 0);
    for site in &sites[2..] {
        assert_eq!(site["kind"], "dynamic", "{site:?}");
    }
}

#[test]
fn local_callbacks_require_a_stable_assignment_and_known_consumers() {
    let root = std::env::temp_dir().join(format!("briarpatch-local-callbacks-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut source = String::from(
        r"<?php namespace App;
use function uasort as sortRows;
class Example {
    public function run($rows) {
        $sort = [self::class, 'compare'];
        sortRows($rows, $sort);
        $cb = [$this, 'clean'];
        foreach ($rows as $row) {
            array_map($cb, $row);
            array_map(array: $row, callback: ($cb));
        }
        $text = 'trim';
        array_map($text, $rows);
    }
    private static function compare($a, $b) {}
    private function clean($value) {}
    private function spare() {}
}
",
    );
    let cases = [
        "if ($ok) { $cb = 'trim'; } array_map($cb, $row);",
        "if ($ok) { $cb = 'trim'; } else { array_map($cb, $row); }",
        "foreach ($row as $item) { $cb = 'trim'; } array_map($cb, $row);",
        "do { $cb = 'trim'; } while (array_map($cb, $row));",
        "while ($ok) { array_map($cb, $row); $cb = 'trim'; }",
        "if ($ok) { $cb = 'trim'; array_map($cb, $row); } else { $cb = 'strval'; }",
        "foreach ($row as $item) { $cb = 'trim'; array_map($cb, $row); $cb = $other; }",
        "$alias =& $cb; if ($ok) { $cb = 'trim'; array_map($cb, $row); }",
        "if ($ok) { $cb = 'trim'; $f = function () use (&$cb) {}; array_map($cb, $row); }",
        "if ($ok) { goto skip; $cb = 'trim'; skip: array_map($cb, $row); }",
        "if ($ok) $cb = [$this, 'clean']; array_map($cb, $row);",
        "$cb = 'trim'; $cb = $other; array_map($cb, $row);",
        "$cb = 'trim'; $cb[1] = $other; array_map($cb, $row);",
        "$cb = 'trim'; $alias =& $cb; array_map($cb, $row);",
        "$cb = 'trim'; mutate($cb); array_map($cb, $row);",
        "$cb = 'trim'; $f = function () use (&$cb) {}; array_map($cb, $row);",
        "$cb = 'trim'; extract($row); array_map($cb, $row);",
        "$cb = 'trim'; $$key = $other; array_map($cb, $row);",
        "$cb = 'trim'; array_filter($row, $cb); array_map($cb, $row);",
        "$cb = 'trim'; foreach ($row as $cb) {} array_map($cb, $row);",
        "$cb = [$this, $method]; array_map($cb, $row);",
        "$cb = 'trim'; try {} catch (Error $cb) {} array_map($cb, $row);",
        "$cb = 'trim'; if ($ok) { $cb = 'strval'; } array_map($cb, $row);",
        "$cb = 'trim'; $alias =& $cb; $cb = 'strval'; array_map($cb, $row);",
        "$cb = 'trim'; $cb = [$this, array_map($cb, $row)];",
        "$cb = 'trim'; array_filter($row, $cb); $cb = 'strval'; array_map($cb, $row);",
        "$cb = 'trim'; do { array_map($cb, $row); $cb = $other; } while ($ok);",
    ];
    for (i, body) in cases.iter().enumerate() {
        source.push_str(&format!(
            "class Risk{i} {{ function run($row) {{ {body} }}
             private function spare() {{}} }}\n"
        ));
    }
    fs::write(root.join("cases.php"), source).unwrap();
    fs::write(
        root.join("shadow.php"),
        "<?php namespace App; function array_filter($rows, &$callback) {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 4 + cases.len());
    assert_eq!(sites[3]["name"], "trim");
    for (i, method) in [1_usize, 2, 2].into_iter().enumerate() {
        assert_eq!(sites[i]["method"], method, "{:?}", sites[i]);
        assert_eq!(sites[i]["line"], [6, 9, 10][i]);
        assert_eq!(sites[i]["form"], "expression");
        assert_eq!(
            report["symbols"][0]["methods"][method]["private_review"]["reachability"],
            "entry_path"
        );
    }
    assert_eq!(
        report["symbols"][0]["methods"][3]["private_review"]["status"],
        "no_reference_found"
    );
    for (i, body) in cases.iter().enumerate() {
        assert_eq!(sites[i + 4]["kind"], "dynamic", "{body}");
        assert_eq!(
            report["symbols"][i + 1]["methods"][1]["private_review"]["reason"],
            "dynamic_dispatch",
            "{body}"
        );
    }
}

#[test]
fn reusing_a_callback_variable_selects_the_latest_assignment_in_the_same_block() {
    let root = std::env::temp_dir().join(format!("briarpatch-reuse-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php namespace App;
class Sheet {
    function sort($rows, $cols) {
        $cb = [self::class, 'byRow'];
        uksort($rows, $cb);
        foreach ($rows as $row) { uksort($row, $cb); }
        $cb = [self::class, 'byColumn'];
        uksort($cols, $cb);
        foreach ($cols as $col) {
            $filter = 'trim';
            $filter = 'strval';
            array_map($filter, $col);
        }
    }
    private static function byRow($a, $b) {}
    private static function byColumn($a, $b) {}
    private static function spare() {}
}";
    fs::write(root.join("cases.php"), source).unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 4);
    for (site, (line, name)) in
        sites
            .iter()
            .zip([(5, "byRow"), (6, "byRow"), (8, "byColumn"), (12, "strval")])
    {
        assert_eq!(site["name"], name, "{site}");
        assert_eq!(site["line"], line);
    }
    let methods = &report["symbols"][0]["methods"];
    for i in [1, 2] {
        assert_eq!(methods[i]["private_review"]["reachability"], "entry_path");
    }
    assert_eq!(methods[3]["private_review"]["status"], "no_reference_found");
}

#[test]
fn nested_callback_assignments_reach_later_calls_in_their_block() {
    let root = std::env::temp_dir().join(format!("briarpatch-block-callbacks-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php
class Example {
    function run($rows, $flag) {
        if ($flag) {
            if ($rows) {
                $cb = [$this, 'clean'];
                array_map($cb, $rows);
            }
        } elseif ($rows) {
            $filter = 'strlen';
            array_filter($rows, $filter);
        } else {
            foreach ($rows as $row) {
                $sort = array($this, 'compare');
                usort($row, $sort);
                if ($flag) { usort($row, $sort); }
            }
        }
    }
    private function clean($value) {}
    private function compare($a, $b) {}
    private function spare() {}
}";
    fs::write(root.join("cases.php"), source).unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 4);
    for (site, (line, name)) in sites.iter().zip([
        (7, "clean"),
        (11, "strlen"),
        (15, "compare"),
        (16, "compare"),
    ]) {
        assert_eq!(site["name"], name, "{site}");
        assert_eq!(site["line"], line);
        assert_eq!(site["form"], "expression");
    }
    let methods = &report["symbols"][0]["methods"];
    for i in [1, 2] {
        assert_eq!(methods[i]["private_review"]["reachability"], "entry_path");
    }
    assert_eq!(methods[3]["private_review"]["status"], "no_reference_found");
}

#[test]
fn callback_tables_link_possible_methods_without_closing_dynamic_dispatch() {
    let root = std::env::temp_dir().join(format!("briarpatch-tables-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php namespace App;
class Router {
    private array $routes;
    public function send($key) {
        call_user_func($this->routes[$key]);
        array_map($this->unused[$key], []);
    }
    function setup($keys, $unknown) {
        $rows = [
            'a' => [[$this, 'label'], [$this, 'save']],
            'b' => [null, [$this, 'load']],
            'c' => [null, [$this, 'save']],
        ];
        foreach ($keys as $key) {
            $this->routes[$key] = $rows[$key][1];
        }
        $this->routes['other'] = $unknown;
        $this->unused['x'] = [$this, 'unused'];
    }
    private function save() {}
    private function load() {}
    private function label() {}
    private function unused() {}
    private function spare() {}
}
class Other {
    public function run($key) {
        call_user_func($this->routes[$key]);
    }
    private function save() {}
}";
    fs::write(root.join("routes.php"), source).unwrap();
    fs::write(
        root.join("local.php"),
        "<?php namespace App; function array_map($data, $rows) {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php class {").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 4, "{sites:?}");
    assert_eq!(sites[0]["kind"], "dynamic");
    assert_eq!(sites[3]["kind"], "dynamic");
    let methods = &report["symbols"][0]["methods"];
    for (i, name) in ["save", "load"].into_iter().enumerate() {
        let site = &sites[i + 1];
        assert_eq!(site["name"], name);
        assert_eq!(site["line"], 5);
        assert_eq!(site["table_entry"]["line"], 10 + i);
        assert_eq!(site["method"], 2 + i);
        assert_eq!(
            methods[i + 2]["private_review"]["reachability"],
            "entry_path"
        );
        assert_eq!(partial["callback_arguments"][i + 1]["status"], "incomplete");
    }
    for i in 4..=6 {
        assert_eq!(methods[i]["private_review"]["status"], "uncertain");
    }
    assert_eq!(
        report["symbols"][1]["methods"][1]["private_review"]["status"],
        "uncertain"
    );
}

#[test]
fn private_review_only_narrows_tables_with_known_writes() {
    let root = std::env::temp_dir().join(format!("briarpatch-table-writes-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let fixture = r"
class Router {
    use Extra;
    private array $routes;
    function run($key) {
        foreach ($this->routes as $id => $callback) {
            if ($id === $key && isset($this->routes[$key])) {
                \call_user_func_array($this->routes[$key], []);
            }
        }
    }
    function setup($keys, $unknown) {
        $rows = [
            'a' => [1, [$this, 'save']],
            'b' => [2, [$this, 'load']],
        ];
        $this->routes = [];
        $this->routes[0] = [$this, 'reset'];
        foreach ($keys as $key) {
            if (isset($rows[$key])) {
                $this->routes[$rows[$key][0]] = $rows[$key][1];
            }
        }
        // extra
    }
    private function save() {}
    private function load() {}
    private function reset() {}
    private function spare() {}
}";
    fs::write(
        root.join("extra.php"),
        "<?php namespace App;
        trait Extra { function init() { $this->other = []; } }
        trait Writer { function init($value) { $this->routes[] = $value; } }
        trait Nested { use Writer; }
        trait Promoted { function __construct(private array $routes) {} }",
    )
    .unwrap();
    let uncertain = [
        ("use Extra;", "use Nested;"),
        ("use Extra;", "use Promoted;"),
        ("use Extra;", "use Missing;"),
        ("=> $callback", "=> [&$receiver, &$name]"),
        ("private array", "public array"),
        ("$routes;", "$routes = ['x' => 'unknown'];"),
        ("// extra", "$this->routes[] = $unknown;"),
        ("// extra", "$this->{$unknown} = [];"),
        ("// extra", "$alias =& $this->routes[0];"),
        ("// extra", "mutate($this->routes);"),
        ("// extra", "$this->routes[0][1] = $unknown;"),
        ("// extra", "$rows[$key][1] = $unknown;"),
        ("// extra", "mutate($rows);"),
        ("[$this, 'load']", "$unknown"),
        ("[$this, 'load']", "[$this, 'load'], 1 => $unknown"),
        ("[$this, 'load']", "[$this, 'load'], ...$unknown"),
        ("$rows = [", "$alias =& $rows; $rows = ["),
        ("// extra", "$other->routes[] = $unknown;"),
        ("// extra", "include 'populate.php';"),
        (
            "// extra",
            "$write = function () { $this->routes[] = input(); };",
        ),
        ("\\call_user_func_array", "call_user_func_array"),
        ("[$this, 'reset']", "[$this, &$unknown]"),
        ("=> $callback", "=> &$callback"),
    ];
    let mut source = format!("<?php namespace App;{fixture}");
    for (index, (from, to)) in uncertain.iter().enumerate() {
        let case = fixture.replace(from, to);
        assert_ne!(case, fixture);
        source.push_str(&case.replace("class Router", &format!("class Variant{index}")));
    }
    fs::write(root.join("router.php"), source).unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let types = report["symbols"].as_array().unwrap();
    let methods = |name: &str| &types.iter().find(|ty| ty["name"] == name).unwrap()["methods"];
    let original = methods("App\\Router");
    for i in 2..=4 {
        assert_eq!(original[i]["private_review"]["reachability"], "entry_path");
    }
    assert_eq!(report["callback_arguments"][0]["kind"], "dynamic");
    assert_eq!(
        original[5]["private_review"]["status"],
        "no_reference_found"
    );
    for (index, (_, change)) in uncertain.iter().enumerate() {
        let variant = methods(&format!("App\\Variant{index}"));
        assert_eq!(
            variant[5]["private_review"]["status"], "uncertain",
            "{change}"
        );
    }
}

#[test]
fn callback_table_reads_keep_their_own_assignment_and_scope() {
    let root = std::env::temp_dir().join(format!("briarpatch-table-reads-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("local.php"),
        r"<?php
class Example {
    function run($key) {
        $map = [[$this, 'first']];
        call_user_func($map[$key]);
        $map = [[$this, 'second']];
        call_user_func($map[$key]);
        $f = fn($map) => call_user_func($map[$key]);
        $map = loadMap();
        call_user_func($map[$key]);
    }
    private function first() {}
    private function second() {}
}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let sites = report["callback_arguments"].as_array().unwrap();
    let links: Vec<_> = sites
        .iter()
        .filter(|s| s.get("table_entry").is_some())
        .map(|s| (&s["line"], &s["name"]))
        .collect();
    assert_eq!(
        serde_json::json!(links),
        serde_json::json!([[5, "first"], [7, "second"]])
    );
}

#[test]
fn indirect_callbacks_only_guard_local_private_methods() {
    let root = std::env::temp_dir().join(format!("briarpatch-indirect-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut source = String::from(r"<?php namespace App; ");
    let cases = [
        (
            "Pair",
            "call_user_func([0 => $this, 1 => $name]);",
            "uncertain",
        ),
        (
            "Overwritten",
            "call_user_func($key ? 'trim' : [0 => null, 0 => $this, 1 => $name]);",
            "uncertain",
        ),
        ("Args", "call_user_func(...$args);", "uncertain"),
        (
            "UnpackedChoice",
            "call_user_func(...($key ? ['trim'] : [$name]));",
            "uncertain",
        ),
        (
            "Spread",
            "array_filter([], [$this, ...$args]);",
            "uncertain",
        ),
        (
            "Keyed",
            "array_filter([], [$key => $this, 1 => $name]);",
            "uncertain",
        ),
        ("Late", "return [static::class, $name];", "uncertain"),
        ("Stored", "return [Stored::class, $name];", "uncertain"),
        ("Magic", "return [__CLASS__, $name];", "uncertain"),
        ("Packed", "return [$this, ...$args];", "uncertain"),
        ("Shadow", "array_map(...$args);", "no_reference_found"),
        (
            "External",
            "return [Other::class, $name];",
            "no_reference_found",
        ),
    ];
    for (name, body, _) in cases {
        source.push_str(&format!(
            "class {name} {{
            function run($args, $key, $name) {{ {body} }}
            private function hidden() {{}}
        }}\n"
        ));
    }
    fs::write(root.join("a.php"), source).unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php namespace App; function array_map(...$args) {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["callback_arguments"].as_array().unwrap();
    assert_eq!(sites.len(), 7);
    assert!(sites.iter().all(|s| s.get("target").is_none()));
    for (i, (_, body, expected)) in cases.iter().enumerate() {
        let review = &report["symbols"][i]["methods"][1]["private_review"];
        assert_eq!(review["status"], *expected, "{body}");
        if *expected == "uncertain" {
            assert_eq!(review["reason"], "dynamic_dispatch", "{body}");
        }
    }
}

#[test]
fn included_self_calls_follow_the_including_method_and_only_its_class() {
    let root = std::env::temp_dir().join(format!("briarpatch-template-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("panel.php"),
        r"<?php
class Panel {
    public static function render() { include __DIR__ . '/view.php'; }
    private static function tabs() { self::details(); }
    private static function details() {}
    private static function unrelated() {}
}
class Archive {
    private static function render() { require_once __DIR__ . '/view.php'; }
    private static function tabs() {}
}
class Other { private static function tabs() {} }
",
    )
    .unwrap();
    fs::write(
        root.join("view.php"),
        r"<?php
include_once __DIR__ . '/part.php';
function separate() { require __DIR__ . '/other.php'; }
class Widget { public static function run() { self::unrelated(); } }
",
    )
    .unwrap();
    fs::write(root.join("other.php"), "<?php self::unrelated();").unwrap();
    fs::write(
        root.join("part.php"),
        "<?php require __DIR__ . '/tabs.php'; include_once __DIR__ . '/view.php';",
    )
    .unwrap();
    let tabs = root.join("tabs.php");
    fs::write(&tabs, "<?php self::TABS();").unwrap();
    let advisory = review_json(&root, 0);
    let tabs_review = advisory["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["class"] == "Archive" && f["name"] == "tabs")
        .unwrap();
    let caller = &tabs_review["private_callers"][0];
    assert_eq!(caller["name"], "render");
    assert!(caller.get("first_reference").is_none());
    let report = symbols(&root, 0);
    fs::write(&tabs, "<?php").unwrap();
    let removed = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let review =
        |ty: usize, method: usize| &report["symbols"][ty]["methods"][method]["private_review"];
    assert_eq!(review(0, 1)["reachability"], "entry_path");
    assert_eq!(review(0, 2)["reachability"], "entry_path");
    assert_eq!(review(0, 3)["status"], "no_reference_found");
    assert_eq!(review(1, 0)["status"], "no_reference_found");
    assert_eq!(review(1, 1)["reachability"], "no_entry_path");
    assert_eq!(review(1, 1)["private_callers"], serde_json::json!([0]));
    assert_eq!(review(2, 0)["status"], "no_reference_found");
    for ty in [0, 1] {
        assert_eq!(
            removed["symbols"][ty]["methods"][1]["private_review"]["status"],
            "no_reference_found"
        );
    }
}

#[test]
fn bound_closures_guard_only_matching_private_calls_across_files() {
    let root = std::env::temp_dir().join(format!("briarpatch-bound-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let adapters = r"<?php namespace App;
use Closure as Binder;
use Lib\Item as Record;
Binder::bind(static function () {
    $item = new Record();
    $item->UNPACK();
}, null, Record::class);
Binder::bind(newScope: Record::class, closure: static function ($items, $key) {
    foreach ($items as $item) $key($item->pack());
}, newThis: null);
(static fn($item) => $item?->read())->bindTo(null, 'Lib\Item');
";
    fs::write(root.join("a.php"), adapters).unwrap();
    fs::write(
        root.join("z.php"),
        r"<?php namespace Lib;
class Item {
    private function unpack() { $this->decode(); }
    private function decode() {}
    private function pack() {}
    private function read() {}
    private function spare() {}
}
class Other { private function pack() {} }
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(
        root.join("a.php"),
        adapters.replace("->pack()", "->missing()"),
    )
    .unwrap();
    let removed = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let methods = &report["symbols"][0]["methods"];
    for i in [0, 2, 3] {
        assert_eq!(methods[i]["private_review"]["reason"], "bound_closure");
    }
    assert_eq!(methods[1]["private_review"]["reason"], "uncertain_caller");
    assert_eq!(methods[4]["private_review"]["status"], "no_reference_found");
    assert_eq!(
        report["symbols"][1]["methods"][0]["private_review"]["status"],
        "no_reference_found"
    );
    assert_eq!(
        removed["symbols"][0]["methods"][2]["private_review"]["status"],
        "no_reference_found"
    );
    assert_eq!(report["instance_calls"][0]["line"], 6);
    assert_eq!(report["instance_calls"][0]["status"], "dynamic");
    assert!(report["instance_calls"][0].get("target").is_none());
}

#[test]
fn closure_call_uses_the_supplied_object_for_private_hints() {
    let root = std::env::temp_dir().join(format!("briarpatch-closure-call-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("report.php"),
        r"<?php namespace Lib;
class Report {
    private function entry() { $this->detail(); }
    private function detail() {}
    private function parameter() {}
    private function property() {}
    private function spare() {}
    private function sibling() {}
}
",
    )
    .unwrap();
    let file = root.join("sender.php");
    let source = r"<?php namespace App;
use Lib\Report as Target;
class Sender extends Target {
    private function entry() {}
    private function sibling() {}
    private function childOnly() {}
    public function __construct(private Target $report) {}
    public function send(Target $item) {
        (function ($x) { $this->entry(); })->call(new Target(), $this->sibling());
        (fn() => $this->childOnly())->call($item);
        (fn() => $this->parameter())->CALL(newThis: $item);
        (fn() => $this->property())?->call($this->report);
        (static fn() => $this->spare())->call(new Target());
        (fn() => $this->spare())->call(Target::class);
        $this->call(new Target());
    }
}";
    fs::write(&file, source).unwrap();
    let report = symbols(&root, 0);
    fs::write(
        file,
        source
            .replace("new Target(),", "$unknown,")
            .replace("($this->report);", "($unknown);")
            .replace(
                "(fn() => $this->parameter()",
                "$item = other(); (fn() => $this->parameter()",
            ),
    )
    .unwrap();
    let changed = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let target = &report["symbols"][0]["methods"];
    let sender = &report["symbols"][1]["methods"];
    for i in [0, 2, 3] {
        assert_eq!(target[i]["private_review"]["reason"], "bound_closure");
        assert_eq!(
            changed["symbols"][0]["methods"][i]["private_review"]["status"],
            "no_reference_found"
        );
    }
    assert_eq!(target[1]["private_review"]["reason"], "uncertain_caller");
    for i in [4, 5] {
        assert_eq!(target[i]["private_review"]["status"], "no_reference_found");
    }
    assert_eq!(sender[0]["private_review"]["status"], "no_reference_found");
    assert_eq!(sender[1]["private_review"]["reachability"], "entry_path");
    // The supplied Target can itself be a Sender.
    assert_eq!(sender[2]["private_review"]["reason"], "possible_name");
}

#[test]
fn stored_closure_call_keeps_both_the_temporary_and_original_receiver() {
    let root = std::env::temp_dir().join(format!("briarpatch-stored-call-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("report.php"),
        r"<?php namespace Lib;
class Report {
    private function entry() { $this->detail(); }
    private function detail() {}
    private function typed() {}
    private function spare() {}
}
",
    )
    .unwrap();
    let file = root.join("sender.php");
    let source = r"<?php namespace App;
use Lib\Report as Target;
class Sender {
    private function entry() {}
    public function send() {
        $run = function () { $this->entry(); };
        $run->call(new Target());
        $run();
    }
}
function inspect(Target $report) {
    $run = fn() => $this->typed();
    return $run?->CALL(newThis: $report);
}
$run = fn() => $this->spare();
$run = other();
$run->call(new Target());
$run = fn() => $this->spare();
consume($run);
$run->call(new Target());
$run = fn() => $this->spare();
$other->call(new Target());
";
    fs::write(&file, source).unwrap();
    let report = symbols(&root, 0);
    fs::write(
        &file,
        source
            .replace("$run->call(new Target());", "$run();")
            .replace(
                "$run = fn() => $this->typed();",
                "$report = other(); $run = fn() => $this->typed();",
            ),
    )
    .unwrap();
    let changed = symbols(&root, 0);
    let copied = source
        .replacen("$run->call", "$copy = $run; $copy->call", 1)
        .replace("return $run?", "$a = $run; $b = ($a); return $b?");
    fs::write(&file, copied).unwrap();
    let via_copy = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(via_copy["symbols"], report["symbols"]);
    let target = &report["symbols"][0]["methods"];
    for i in [0, 2] {
        assert_eq!(target[i]["private_review"]["reason"], "bound_closure");
        assert_eq!(
            changed["symbols"][0]["methods"][i]["private_review"]["status"],
            "no_reference_found"
        );
    }
    assert_eq!(target[1]["private_review"]["reason"], "uncertain_caller");
    assert_eq!(target[3]["private_review"]["status"], "no_reference_found");
    assert_eq!(
        report["symbols"][1]["methods"][0]["private_review"]["reachability"],
        "entry_path"
    );
}

#[test]
fn bound_scope_stays_inside_the_literal_and_respects_namespace_resolution() {
    let root = std::env::temp_dir().join(format!("briarpatch-bound-site-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("scope.php"),
        r"<?php namespace App;
class Target {
    private function getKey() {}
    private function putKey() {}
    private function spare() {}
    private function local() {}
}
class Sender {
    private function getKey() {}
    private function local() {}
    public function send($other) {
        \Closure::bind(function ($item, $id) {
            $item->{'get' . $id}();
            $this->local();
            function nested($item) { $item->spare(); }
        }, $other->putKey(), Target::class);
        $other->spare();
        Closure::bind(fn() => $other->spare(), null, Target::class);
    }
}
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let target = &report["symbols"][0]["methods"];
    assert_eq!(target[0]["private_review"]["reason"], "bound_closure");
    assert_eq!(target[3]["private_review"]["reason"], "bound_closure");
    assert_eq!(
        report["symbols"][1]["methods"][1]["private_review"]["status"],
        "no_reference_found"
    );
    for i in [1, 2] {
        assert_eq!(target[i]["private_review"]["status"], "no_reference_found");
    }
    assert_eq!(
        report["symbols"][1]["methods"][0]["private_review"]["status"],
        "no_reference_found"
    );
}

#[test]
fn enumerating_methods_keeps_possible_private_targets_off_the_review_list() {
    let root = std::env::temp_dir().join(format!("briarpatch-enumeration-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("services.php"),
        r"<?php
namespace App;
final class Report {
    private function entry() { $this->detail(); }
    private function detail() {}
}
class Filtered { private function secret() {} }
class Variable { private function secret() {} }
class Exposed { private static function secret() {} }
class Other { private function secret() {} }
",
    )
    .unwrap();
    fs::write(
        root.join("inspect.php"),
        r"<?php
namespace App;
use ReflectionClass as Inspect;
use ReflectionMethod as Flags;
foreach ((new Inspect(Report::class))->getMethods() as $method) {
    $method->invoke(new Report());
}
(new Inspect(Filtered::class))->getMethods(filter: Flags::IS_PUBLIC | Flags::IS_PROTECTED);
(new \ReflectionObject(new Variable()))->getMethods($filter);
(new Inspect(Exposed::class))->GETMETHODS(Flags::IS_PUBLIC | Flags::IS_STATIC);
(new ReflectionClass(Other::class))->getMethods();
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["reflected_methods"].as_array().unwrap();
    assert_eq!(sites.len(), 3);
    assert!(sites.iter().all(|site| site["name"].is_null()));
    assert_eq!(sites[0]["class"], r"App\Report");
    assert_eq!(sites[0]["path"], "inspect.php");
    assert_eq!(sites[0]["line"], 5);
    let review =
        |ty: usize, method: usize| &report["symbols"][ty]["methods"][method]["private_review"];
    assert_eq!(review(0, 0)["reason"], "reflection");
    assert_eq!(review(0, 1)["reachability"], "uncertain");
    assert_eq!(review(1, 0)["status"], "no_reference_found");
    assert_eq!(review(2, 0)["reason"], "reflection");
    assert_eq!(review(3, 0)["reason"], "reflection");
    assert_eq!(review(4, 0)["status"], "no_reference_found");
}

#[test]
fn reflection_wrappers_give_review_locations_without_claiming_a_target() {
    let root = std::env::temp_dir().join(format!("briarpatch-wrapper-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php
use Support\Access as Probe;
class Alpha { private function refresh() {} private function stop() {} }
class Beta { private function refresh() {} private function stop() {} }
function test($service) {
    $p = Probe::wrap($service->get());
    @$p->stop();
    Probe::wrap(new Alpha())->REFRESH();
    $service->refresh();
    $p = Probe::wrap(new Beta());
    $p = $service;
    $p->refresh();
    Probe::wrap($service)->wrap($service);
    (new Ordinary($service))->stop();
    Probe::missing($service)->stop();
    (new Probe(new Alpha()))?->stop();
}
class Ordinary { function __call($method, $args) { return $this->invoke($method); } }
";
    fs::write(root.join("a.php"), source).unwrap();
    let wrapper = r"<?php namespace Support;
use ReflectionClass as Inspector;
class Access {
    public static function wrap($object) { return new self($object); }
    public function __construct(private $object) {}
    public function __call($name, $args) {
        $method = (new Inspector($this->object))->getMethod($name);
        return $method->invokeArgs($this->object, $args);
    }
}";
    fs::write(root.join("z.php"), wrapper).unwrap();
    let report = symbols(&root, 0);
    let review = review_json(&root, 0);
    assert!(review["findings"].as_array().unwrap().iter().any(|item| {
        let hint = &item["possible_wrapper"];
        hint["wrapper"] == r"Support\Access" && hint["path"] == "a.php" && hint["line"] == 16
    }));
    let text = parse_with(&root, "--private-methods");
    fs::write(root.join("broken.php"), "<?php function (").unwrap();
    let incomplete = symbols(&root, 2);
    fs::write(root.join("broken.php"), wrapper).unwrap();
    let duplicate = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php").unwrap();
    fs::write(root.join("z.php"), wrapper.replace("invokeArgs", "inspect")).unwrap();
    let inspection = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["possible_wrapper_calls"].as_array().unwrap();
    assert_eq!(sites.len(), 3, "{sites:?}");
    assert_eq!(sites[0]["wrapper"], r"Support\Access");
    assert_eq!(sites[0]["name"], "stop");
    assert_eq!(sites[0]["line"], 7);
    assert_eq!(sites[0]["column"], 10);
    assert!(sites[0].get("argument_class").is_none());
    assert_eq!(sites[1]["argument_class"], "Alpha");
    assert_eq!(sites[1]["line"], 8);
    assert_eq!(sites[2]["argument_class"], "Alpha");
    assert_eq!(sites[2]["line"], 16);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert_eq!(
        text.matches("Possible reflection wrapper").count(),
        3,
        "{text}"
    );
    assert!(text.contains(r"Support\Access at a.php:16:"), "{text}");
    assert!(text.contains(r"Support\Access at a.php:8:"), "{text}");
    assert!(text.contains(r"Support\Access at a.php:7:10"), "{text}");
    assert!(text.contains("(advisory): 4, uncertain: 0"));
    for other in [incomplete, duplicate, inspection] {
        assert!(other.get("possible_wrapper_calls").is_none());
    }
}

#[test]
fn stored_reflectors_protect_only_adjacent_lookups_and_their_callees() {
    let root = std::env::temp_dir().join(format!("briarpatch-stored-reflection-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("report.php"),
        r"<?php
namespace App;
final class Report {
    private function entry() { $this->detail(); }
    private function detail() {}
    private function spare() {}
}
class Plugin { private function hook() {} }
class Worker { private function work() {} }
",
    )
    .unwrap();
    let file = root.join("inspect.php");
    let source = r"<?php
namespace Test;
use ReflectionClass as Reader;
use App\Report as Target;
$reader = new Reader(Target::class);
$reader->getMethod(name: 'entry')->invoke(new Target());
$reader = new \ReflectionObject(new \App\Plugin());
foreach ($reader->getMethods() as $method) {}
$reader = new Reader(Target::class);
$public = $reader->getMethods(\ReflectionMethod::IS_PUBLIC);
$reader = new Reader(Target::class);
$other->getMethod('spare');
$reader = new Reader(Target::class);
$reader = other();
$reader->getMethod('spare');
$reader = new Reader(\App\Worker::class);
$method = $reader->getMethod($name);
";
    fs::write(&file, source).unwrap();
    let report = symbols(&root, 0);
    let copied = source.replace(
        "$reader->getMethod(name:",
        "$a = $reader;\n$b = $a;\n$b->getMethod(name:",
    );
    fs::write(&file, &copied).unwrap();
    let via_copy = symbols(&root, 0);
    assert_eq!(via_copy["reflected_methods"][0]["line"], 8);
    assert_eq!(via_copy["symbols"], report["symbols"]);
    for interrupted in ["$b = &$a;", "$b = $other;", "$b = $a; $b = other();"] {
        fs::write(&file, copied.replace("$b = $a;", interrupted)).unwrap();
        assert_eq!(
            symbols(&root, 0)["reflected_methods"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    fs::write(
        file,
        source.replace(
            "$reader->getMethod(name: 'entry')->invoke(new Target());",
            "",
        ),
    )
    .unwrap();
    let removed = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["reflected_methods"].as_array().unwrap();
    assert_eq!(sites.len(), 3);
    assert_eq!(sites[0]["path"], "inspect.php");
    assert_eq!(sites[0]["line"], 6);
    assert_eq!(sites[0]["column"], 1);
    assert_eq!(sites[0]["name"], "entry");
    assert_eq!(sites[1]["class"], r"App\Plugin");
    assert!(sites[1]["name"].is_null());
    assert_eq!(sites[2]["class"], r"App\Worker");
    assert_eq!(sites[2]["column"], 11);
    assert!(sites[2]["name"].is_null());
    let methods = &report["symbols"][0]["methods"];
    assert_eq!(methods[0]["private_review"]["reason"], "reflection");
    assert_eq!(methods[1]["private_review"]["reason"], "uncertain_caller");
    assert_eq!(methods[2]["private_review"]["status"], "no_reference_found");
    let original = &removed["symbols"][0]["methods"];
    assert_eq!(
        original[0]["private_review"]["status"],
        "no_reference_found"
    );
    assert_eq!(
        original[1]["private_review"]["reachability"],
        "no_entry_path"
    );
}

#[test]
fn private_reflection_guards_only_the_inspected_class_and_propagates_uncertainty() {
    let root = std::env::temp_dir().join(format!("briarpatch-reflection-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php
namespace App;
use ReflectionMethod as Inspect;
use Lib\Service as Target;
new Inspect(method: 'RUN', objectOrMethod: Target::class);
new ReflectionMethod(Target::class, $unknown);
new Inspect($unknown, $method);
(new \ReflectionClass('Lib\Plugin'))->getMethod($method);
",
    )
    .unwrap();
    fs::write(
        root.join("b.php"),
        r"<?php
namespace Lib;
class Service {
    private function run() { $this->helper(); }
    private function helper() {}
    private function other() {}
}
class Plugin {
    public function entry() { $this->used(); }
    private function used() {}
    private function hidden() {}
}
class Local {
    public function entry($name) { return (new \ReflectionMethod($this, $name))->invoke($this); }
    private function hidden() {}
}
class Unrelated { private function hidden() {} }
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php class Incomplete {").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let sites = report["reflected_methods"].as_array().unwrap();
    assert_eq!(sites.len(), 3);
    assert_eq!(sites[0]["class"], r"Lib\Service");
    assert_eq!(sites[0]["name"], "RUN");
    assert_eq!(sites[0]["path"], "a.php");
    assert_eq!(sites[0]["line"], 5);
    assert_eq!(sites[1]["class"], r"Lib\Plugin");
    assert!(sites[1]["name"].is_null());
    let review =
        |ty: usize, method: usize| &report["symbols"][ty]["methods"][method]["private_review"];
    assert_eq!(review(0, 0)["reason"], "reflection");
    assert_eq!(review(0, 1)["reason"], "uncertain_caller");
    assert_eq!(review(0, 2)["status"], "no_reference_found");
    assert_eq!(review(1, 1)["reachability"], "entry_path");
    assert_eq!(review(1, 2)["reason"], "reflection");
    assert_eq!(review(2, 1)["reason"], "reflection");
    assert_eq!(review(3, 0)["status"], "no_reference_found");
    assert!(
        partial["symbols"][0]["methods"][0]
            .get("private_review")
            .is_none()
    );
}

#[test]
fn private_callable_inputs_require_closed_callers_and_unchanged_parameters() {
    let root = std::env::temp_dir().join(format!("briarpatch-inputs-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php
class Converter {
    public function run($item, $other) {
        $this->map($item, static fn($v) => $v);
        $this->map($item, function ($v) { return !$v; });
    }
    private function map($item, callable $cb) {
        foreach ($item as $value) { $this->apply($value, $cb); }
        return $this->apply($item, $cb);
    }
    private function apply($item, callable $fn) {
        return $fn($item);
    }
    private function spare() {}
}";
    let scan = |php: &str| {
        fs::write(root.join("converter.php"), php).unwrap();
        symbols(&root, 0)["symbols"][0]["methods"][3]["private_review"].take()
    };
    assert_eq!(scan(source)["status"], "no_reference_found");
    assert_eq!(
        scan(&source.replace("static fn($v) => $v", "fn($v) => $this->spare()"))["reachability"],
        "entry_path"
    );
    for (from, to) in [
        ("static fn($v) => $v", "$other"),
        ("static fn($v) => $v", "...$other"),
        ("$this->apply($item, $cb)", "$this->apply($item, $item)"),
        ("$this->apply($item, $cb)", "$this->apply($item, $cb())"),
        ("foreach", "$this->map($item, $cb); foreach"),
        ("foreach", "$cb = getCallback(); foreach"),
        ("return $fn", "mutate($fn); return $fn"),
        ("return $fn", "$other(); return $fn"),
        ("callable $fn", "callable &$fn"),
        ("private function map", "public function map"),
        ("private function apply", "public function apply"),
        ("foreach", "$this->apply(...); foreach"),
        ("foreach", "echo 'map'; foreach"),
        (
            "foreach",
            "new \\ReflectionMethod(self::class, 'apply'); foreach",
        ),
    ] {
        assert_eq!(
            scan(&source.replace(from, to))["reason"],
            "dynamic_dispatch",
            "{to}"
        );
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn dynamic_callbacks_need_a_possible_path_to_their_caller() {
    let root = std::env::temp_dir().join(format!("briarpatch-dispatch-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let file = root.join("worker.php");
    for call in ["$fn()", "call_user_func($fn)"] {
        let scan = |entry: &str| {
            let code = format!(
                r"<?php
class Worker {{
    public function run($fn) {{ {entry}; }}
    private function start($fn) {{ $this->apply($fn); }}
    private function apply($fn) {{ {call}; }}
    private function spare() {{}}
}}"
            );
            fs::write(&file, code).unwrap();
            symbols(&root, 0)["symbols"][0]["methods"].take()
        };

        let isolated = scan("$this->oldName($fn)");
        assert_eq!(
            isolated[1]["private_review"]["status"],
            "no_reference_found"
        );
        let helper = &isolated[2]["private_review"];
        assert_eq!(helper["reachability"], "no_entry_path");
        assert_eq!(helper["private_callers"], serde_json::json!([1]));
        assert_eq!(
            isolated[3]["private_review"]["status"],
            "no_reference_found"
        );

        let connected = scan("$this->start($fn)");
        assert_eq!(connected[2]["private_review"]["reachability"], "entry_path");
        let hinted = scan("echo 'start'");
        assert_eq!(hinted[1]["private_review"]["reason"], "possible_name");
        for methods in [connected, hinted, scan(call)] {
            assert_eq!(methods[3]["private_review"]["reason"], "dynamic_dispatch");
        }
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn private_review_follows_nested_trait_hints_without_inventing_call_targets() {
    let root = std::env::temp_dir().join(format!("briarpatch-trait-hints-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("consumer.php"),
        r"<?php
        namespace App;
        use Lib\OuterTrait as Actions;
        class Consumer {
            use Actions;
            private function run() { $this->downstream(); }
            private function downstream() {}
            private static function boot() {}
            private function handle() {}
            private function required() {}
            private function spare() {}
            private function cycle() { $this->cycle(); }
        }
    ",
    )
    .unwrap();
    fs::write(
        root.join("traits.php"),
        r"<?php
        namespace Lib;
        trait OuterTrait { use InnerTrait; }
        trait InnerTrait {
            abstract private function required();
            public function entry() {
                $this->RUN();
                call_user_func([__CLASS__, 'boot']);
                return [self::boot(...), [$this, 'handle']];
            }
        }
        trait Unrelated { public function entry() { $this->spare(); } }
    ",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let methods = &report["symbols"][0]["methods"];
    let callback = &report["callback_arguments"][0];
    assert_eq!(callback["status"], "unknown_scope");
    assert!(callback["receiver"]["scope"].is_null());
    let review = |i: usize| &methods[i]["private_review"];
    for i in [0, 2, 3, 4] {
        assert_eq!(review(i)["status"], "uncertain");
        assert_eq!(review(i)["reason"], "trait_use");
    }
    assert_eq!(review(1)["reason"], "uncertain_caller");
    assert_eq!(review(5)["status"], "no_reference_found");
    assert_eq!(review(6)["reachability"], "no_entry_path");
}

#[test]
fn private_review_checks_every_trait_variant_without_resolving_the_import() {
    let root = std::env::temp_dir().join(format!("briarpatch-trait-variants-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("consumer.php"),
        r"<?php
        class Handler {
            use Writer;
            private function legacy() {}
            private function current() { $this->helper(); }
            private function helper() {}
            private function inspected() {}
            private function spare() {}
        }
        new ReflectionMethod(Writer::class, 'inspected');
    ",
    )
    .unwrap();
    fs::write(
        root.join("traits.php"),
        r"<?php
        if (VERSION < 3) {
            trait Writer { function write() { $this->legacy(); } }
        } else {
            trait Writer { use Modern; }
        }
        trait Modern { function write() { $this->current(); } }
    ",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let handler = &report["symbols"][0];
    assert_eq!(handler["relations"][0]["status"], "ambiguous");
    let review = |i: usize| &handler["methods"][i]["private_review"];
    assert_eq!(review(4)["status"], "no_reference_found");
    for i in [0, 1, 3] {
        assert_eq!(review(i)["reason"], "trait_use");
    }
    assert_eq!(review(2)["reason"], "uncertain_caller");
}

#[test]
fn private_review_withholds_all_names_when_trait_evidence_is_incomplete() {
    let root = std::env::temp_dir().join(format!("briarpatch-trait-unknown-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("example.php"),
        r"<?php
        class Partial { use Wrapper; private function spare() {} }
        class Ambiguous { use Duplicate; private function spare() {} }
        class Recursive { use Cycle; private function spare() {} }
        class Adapted { use Plain { entry as other; } private function spare() {} }
        class DynamicCall { use Dispatch; private function spare() {} }
        class DynamicCallback { use Callback; private function spare() {} }
        class Inspected { use Inspect; private function spare() {} }
        class StoredPair { use Store; private static function spare() {} }
        trait Store { public function entry($name) { return [StoredPair::class, $name]; } }
        trait Wrapper { use Missing; }
        trait Duplicate {}
        class Duplicate {}
        trait Cycle { use Cycle; }
        trait Plain { public function entry() {} }
        trait Dispatch {}
        trait Dispatch { public function entry($name) { $this->$name(); } }
        trait Callback { public function entry($cb) { call_user_func($cb); } }
        trait Inspect { public function entry($name) { new ReflectionMethod($this, $name); } }
    ",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    for ty in &report["symbols"].as_array().unwrap()[..8] {
        let review = &ty["methods"][0]["private_review"];
        assert_eq!(review["reason"], "trait_use", "{}", ty["name"]);
    }
}

#[test]
fn private_review_distinguishes_direct_closure_calls_from_rebindable_callbacks() {
    let root = std::env::temp_dir().join(format!("briarpatch-closure-calls-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut source = String::from(
        r"<?php namespace App; use Closure as Handler; use function extract as unpackLocals;",
    );
    let cases = [
        ("Handler $next", "$next(1); return $next(2);", true),
        (r"\Closure $next", "return $next();", true),
        ("Closure $next", "return $next();", false), // App\Closure
        ("?Handler $cb = null", "if ($cb) return $cb();", true),
        (r"\Closure|null $cb", "if (null !== $cb) $cb();", true),
        ("null|Handler $cb", "if (!$cb) return; $cb();", true),
        ("?Handler $cb", "$cb ??= fn() => true; $cb();", true),
        ("?Handler $cb", "$cb ??= function () {}; $cb();", true),
        ("?Handler $cb", "$cb ??= replacement(); $cb();", false),
        (
            "?Handler $cb",
            "$cb ??= function () use (&$cb) {}; $cb();",
            false,
        ),
        ("?Handler $cb", "if ($cb) change($cb); $cb();", false),
        ("?Handler $cb", "if ($ok) {} elseif ($cb) $cb();", true),
        (
            "?Handler $cb",
            "if ($ok) {} elseif (change($cb)) $cb();",
            false,
        ),
        (
            "?Handler $cb",
            "if ($cb) {} else $cb = replacement(); $cb();",
            false,
        ),
        (
            "?Handler $cb",
            "if ($cb === null) return; $cb(); $other();",
            false,
        ),
        ("?Handler &$cb", "if ($cb) $cb();", false),
        ("?Closure $cb", "if ($cb) $cb();", false),
        ("Handler|array|null $cb", "if ($cb) $cb();", false),
        ("?callable $cb", "$cb ??= fn() => true; $cb();", false),
        ("callable $next", "return $next();", false),
        ("Handler &$next", "return $next();", false),
        ("Handler $next", "$next = replacement(); $next();", false),
        (
            "Handler $next",
            "do { $next(); $next = replacement(); } while ($again);",
            false,
        ),
        ("Handler $next", "change($next); $next();", false),
        ("Handler $next", "unpackLocals($data); $next();", false),
        ("Handler $next", "$$key = replacement(); $next();", false),
        ("Handler $next", "include 'local.php'; $next();", false),
        (
            "Handler $next",
            "return function ($next) { $next(); };",
            false,
        ),
        ("Handler $next", "$next(); $other();", false),
        ("Handler $next", "$next(); $this->$name();", false),
        ("", "$f = static fn($x) => $x; return $f(1);", true),
        ("", "$f = function () {}; $f(); $f();", true),
        (
            "Handler $next",
            "try { $next(); } catch (Error $e) {}",
            true,
        ),
        (
            "Handler $next",
            "try {} catch (Error $next) {} $next();",
            false,
        ),
        (
            "",
            "$f = fn() => 1; try {} finally { $f = replacement(); } $f();",
            false,
        ),
        ("", "$_ENV = fn() => 1; replaceGlobal(); $_ENV();", false),
        ("", "$f = fn() => 1; $f = replacement(); $f();", false),
        ("", "$f = fn() => 1; change($f); $f();", false),
        ("", "$f = fn() => 1; unpackLocals($data); $f();", false),
        (
            "",
            "$f = fn() => 1; $g = function () use (&$f) {}; $f();",
            false,
        ),
        ("", "$f = fn() => 1; return fn($f) => $f();", false),
        (
            "",
            "$f = fn() => 1; return fn($x) => $f($x) <=> $f(2);",
            true,
        ),
        ("Handler $f", "return static fn() => $f();", true),
        ("Handler $f", "return function () use ($f) { $f(); };", true),
        ("Handler $f", "return function () { $f(); };", false),
        (
            "Handler $f",
            "return function () use (&$f) { $f(); };",
            false,
        ),
        ("Handler $f", "return fn() => change($f) && $f();", false),
        (
            "Handler $f",
            "return fn() => unpackLocals([]) && $f();",
            false,
        ),
        (
            "Handler $f",
            "return fn() => ($f = replacement()) && $f();",
            false,
        ),
        ("Handler $f", "return fn() => fn($f) => $f();", false),
        ("Handler $f", "$g = fn() => $f(); change($f);", false),
        ("", "$g = fn() => $f(); $f = fn() => 1;", false),
        ("", "$f = fn() => $f();", false),
        (
            "",
            "$f = fn() => 1; return function () use ($f) { change($f); $f(); };",
            false,
        ),
        ("", "$f = fn() => 1; $f(); $other();", false),
        ("callable $f", "if ($ok) $f = fn() => 1; $f();", false),
        ("callable $f", "$f(); $f = fn() => 1;", false),
    ];
    for (i, (param, body, _)) in cases.iter().enumerate() {
        source.push_str(&format!(
            "\nclass Sample{i} {{ function run({param}) {{ {body} }} private function hidden() {{}} }}"
        ));
    }
    source.push_str(
        "class Connected { function run() { $f = fn() => $this->hidden(); $f(); return fn() => $f(); }
         private function hidden() {} private function spare() {} }",
    );
    fs::write(root.join("cases.php"), source).unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    for (i, (param, body, isolated)) in cases.iter().enumerate() {
        let review = &report["symbols"][i]["methods"][1]["private_review"];
        if *isolated {
            assert_eq!(review["status"], "no_reference_found", "{param}: {body}");
        } else {
            assert_eq!(review["reason"], "dynamic_dispatch", "{param}: {body}");
        }
    }
    let connected = &report["symbols"][cases.len()]["methods"];
    assert_eq!(connected[1]["private_review"]["reachability"], "entry_path");
    assert_eq!(
        connected[2]["private_review"]["status"],
        "no_reference_found"
    );
    // A closure still has no known target in the public symbol report.
    for i in 0..3 {
        assert_eq!(report["function_calls"][i]["kind"], "dynamic");
        assert!(report["function_calls"][i].get("target").is_none());
    }
}

#[test]
fn private_review_follows_local_closures_returned_by_private_methods() {
    let root = std::env::temp_dir().join(format!("briarpatch-factories-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut source = String::from("<?php namespace App;\n");
    let cases = [
        (
            "self::BUILD()",
            "private static",
            "if ($ok) return static function () { return 1; };",
            true,
        ),
        ("$this->build()", "private", "", true),
        ("static::build()", "private static", "", false),
        ("Other::build()", "private static", "", false),
        ("$other->build()", "private", "", false),
        ("$this->build()", "protected", "", false),
        (
            "self::build()",
            "private static",
            "if ($ok) return replacement();",
            false,
        ),
        (
            "self::build()",
            "private static",
            "try {} finally { return replacement(); }",
            false,
        ),
        ("self::build()", "private static", "yield 1;", false),
        ("self::build(); change($f)", "private static", "", false),
        (
            "self::build(); $f = replacement()",
            "private static",
            "",
            false,
        ),
        ("self::build()", "private", "", false),
    ];
    for (i, (call, modifiers, branch, _)) in cases.iter().enumerate() {
        source.push_str(&format!(
            "class Sample{i} {{
                public function run() {{ $f = {call}; $f(); $f(); }}
                {modifiers} function build() {{ {branch} return fn() => self::live(); }}
                private static function live() {{}}
                private static function spare() {{}}
            }}\n"
        ));
    }
    fs::write(root.join("cases.php"), source).unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    for (i, (_, _, _, isolated)) in cases.iter().enumerate() {
        let methods = &report["symbols"][i]["methods"];
        let spare = &methods[3]["private_review"];
        if *isolated {
            assert_eq!(spare["status"], "no_reference_found", "case {i}");
            assert_eq!(methods[2]["private_review"]["reachability"], "entry_path");
        } else {
            assert_eq!(spare["reason"], "dynamic_dispatch", "case {i}");
        }
    }
}

#[test]
fn private_review_limits_computed_calls_to_names_that_fit_both_literals() {
    let root = std::env::temp_dir().join(format!("briarpatch-computed-names-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("names.php"),
        r#"<?php
        class Query {
            function dispatch($key) { $this->{"\x67et{$key}Rows"}(); }
            private function GETactiveROWS() { $this->format(); }
            private function format() {}
            private function getRows() {}
            private function getColumn() {}
            private function countRows() {}
        }
        trait Actions {
            function action($key) { return self::{'on' . ucfirst($key) . 'Done'}(...); }
        }
        class Handler {
            use Actions;
            private static function onSaveDone() {}
            private static function onSave() {}
            private static function saveDone() {}
        }
        class MixedCalls {
            function run($key) { $this?->{'run' . $key}(); $this->{$key}(); }
            private function spare() {}
        }
    "#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let review = |ty: usize, i: usize| &report["symbols"][ty]["methods"][i]["private_review"];
    assert_eq!(review(0, 1)["reason"], "dynamic_dispatch");
    assert_eq!(review(0, 2)["reason"], "uncertain_caller");
    assert_eq!(review(0, 3)["reason"], "dynamic_dispatch");
    assert_eq!(review(2, 0)["reason"], "trait_use");
    for (ty, i) in [(0, 4), (0, 5), (2, 1), (2, 2)] {
        assert_eq!(review(ty, i)["status"], "no_reference_found");
    }
    assert_eq!(review(3, 1)["reason"], "dynamic_dispatch");
    for call in [
        &report["instance_calls"][0],
        &report["callable_references"][0],
    ] {
        assert_eq!(call["status"], "dynamic");
        assert!(call["name"].is_null());
        assert!(call.get("target").is_none());
    }
}

#[test]
fn private_review_follows_fixed_name_parts_only_for_stable_local_dispatch() {
    let root = std::env::temp_dir().join(format!("briarpatch-local-names-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("names.php"),
        r#"<?php
        class Query {
            function dispatch($keys, $handlers) {
                foreach ($keys as $key) {
                    $name = "get{$key}Rows";
                    if (isset($handlers[$name])) { $this->{$name}(); }
                }
            }
            private function GETactiveROWS() { $this->format(); }
            private function format() {}
            private function getColumn() {}
            private function countRows() {}
        }
        class Hooks {
            function bind($key) {
                $method = 'on' . ucfirst($key);
                self::{$method}();
                return self::$method(...);
            }
            private static function onSave() {}
            private static function spare() {}
        }
        class Escaped {
            function run($key) {
                $method = 'get' . $key;
                while (ready()) {
                    $this->$method();
                    change($method);
                }
            }
            private function spare() {}
        }
        class Skipped {
            function run($key) {
                if ($key) { $method = 'get' . $key; }
                $this->$method();
            }
            private function spare() {}
        }
        class Aliased {
            function run($key) {
                $alias =& $method;
                $method = 'get' . $key;
                $alias = $key;
                $this->$method();
            }
            private function spare() {}
        }
        class Reassigned {
            function run($key) {
                $method = 'get' . $key;
                if ($key) { $method = $key; }
                $this->$method();
            }
            private function spare() {}
        }
    "#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let review = |ty: usize, i: usize| &report["symbols"][ty]["methods"][i]["private_review"];
    assert_eq!(review(0, 1)["reason"], "dynamic_dispatch");
    assert_eq!(review(0, 2)["reason"], "uncertain_caller");
    assert_eq!(review(1, 1)["reason"], "dynamic_dispatch");
    for (ty, i) in [(0, 3), (0, 4), (1, 2)] {
        assert_eq!(review(ty, i)["status"], "no_reference_found");
    }
    for ty in 2..=5 {
        assert_eq!(review(ty, 1)["reason"], "dynamic_dispatch");
    }
    assert_eq!(report["instance_calls"][0]["status"], "dynamic");
    assert_eq!(report["callable_references"][0]["status"], "dynamic");
}

#[test]
fn private_review_keeps_method_prefixes_only_through_builtin_existence_checks() {
    let root = std::env::temp_dir().join(format!("briarpatch-method-check-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let handler = |guard: &str| {
        format!(
            r"
        function apply($field, $key) {{
            $name = 'set' . ucfirst($key);
            if ({guard}) {{ $field->{{ $name }}(); }}
        }}
        private function setTitle() {{}}
        private function spare() {{}}
    "
        )
    };
    let unqualified = handler("method_exists($field, $name)");
    let qualified = handler(r"\method_exists($field, $name)");
    let changed = handler(r"\method_exists(change($name), $name)");
    fs::write(
        root.join("handlers.php"),
        format!(
            r"<?php
            namespace App;
            class Handler {{ {unqualified} }}
            namespace Custom;
            class Shadowed {{ {unqualified} }}
            class Qualified {{ {qualified} }}
            class Changed {{ {changed} }}
            ",
        ),
    )
    .unwrap();
    fs::write(
        root.join("override.php"),
        r"<?php namespace Custom; function METHOD_EXISTS($object, &$name) { $name = 'spare'; return true; }",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let review = |ty: usize, i: usize| &report["symbols"][ty]["methods"][i]["private_review"];
    for ty in [0, 2] {
        assert_eq!(review(ty, 1)["reason"], "dynamic_dispatch");
        assert_eq!(review(ty, 2)["status"], "no_reference_found");
    }
    for ty in [1, 3] {
        assert_eq!(review(ty, 2)["reason"], "dynamic_dispatch");
    }
    assert_eq!(report["instance_calls"][0]["status"], "dynamic");
}

#[test]
fn eager_includes_protect_helpers_through_cycles_without_invoking_php() {
    let root = std::env::temp_dir().join(format!("briarpatch-eager-links-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{"autoload":{"files":["start.php"]}}"#,
    )
    .unwrap();
    fs::write(
        root.join("start.php"),
        r"<?php
require_once (__DIR__ . '/src/' . 'boot.php');
",
    )
    .unwrap();
    fs::write(
        root.join("src/boot.php"),
        r"<?php
if ($flag) include_once __DIR__ . '/../helpers.php';
require __DIR__ . '/../start.php';
",
    )
    .unwrap();
    fs::write(
        root.join("helpers.php"),
        r"<?php
function render() {}
function known() {}
known();
",
    )
    .unwrap();
    fs::write(root.join("unrelated.php"), "<?php function spare() {}").unwrap();

    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php function (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let links = report["file_includes"].as_array().unwrap();
    assert_eq!(links.len(), 3);
    assert_eq!(links[0]["kind"], "include_once");
    assert_eq!(links[0]["target"], "helpers.php");
    assert_eq!(links[1]["target"], "start.php");
    assert_eq!(
        links[2],
        serde_json::json!({
            "path": "start.php", "line": 2, "column": 1, "kind": "require_once",
            "status": "matched", "target": "src/boot.php"
        })
    );
    let functions = &report["functions"];
    assert_eq!(
        functions[0]["function_review"]["reason"],
        "autoload_include"
    );
    assert_eq!(functions[1]["function_review"]["status"], "referenced");
    assert_eq!(
        functions[2]["function_review"]["status"],
        "no_reference_found"
    );
    let withheld = partial["file_includes"].as_array().unwrap();
    assert_eq!(withheld.len(), links.len());
    assert!(
        withheld
            .iter()
            .all(|link| link["status"] == "incomplete" && link.get("target").is_none())
    );
}

#[test]
fn includes_only_match_anchored_paths_inside_the_scan() {
    let root = std::env::temp_dir().join(format!("briarpatch-path-links-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("vendor")).unwrap();
    fs::write(root.join("helpers.php"), "<?php function spare() {}").unwrap();
    fs::write(
        root.join("start.php"),
        r"<?php
include 'helpers.php';
include $file;
require __DIR__ . '/../outside.php';
require __DIR__ . '/missing/../helpers.php';
require __DIR__ . '/vendor/autoload.php';
include __DIR__ . '/missing.php';
require __DIR__ . '/./helpers.php';
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let links = report["file_includes"].as_array().unwrap();
    let statuses: Vec<_> = links
        .iter()
        .map(|link| link["status"].as_str().unwrap())
        .collect();
    assert_eq!(
        statuses,
        [
            "unanchored",
            "dynamic",
            "unsupported_path",
            "unsupported_path",
            "ignored",
            "not_indexed",
            "matched"
        ]
    );
    assert!(links[..6].iter().all(|link| link.get("target").is_none()));
    assert_eq!(links[6]["target"], "helpers.php");
    assert_eq!(
        report["functions"][0]["function_review"]["status"],
        "no_reference_found"
    );
    assert!(!report.to_string().contains("outside.php"));
}

#[test]
fn class_references_link_aliased_uses_to_files_without_counting_imports() {
    let root = std::env::temp_dir().join(format!("briarpatch-class-uses-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{"autoload":{"psr-4":{"Lib\\":"src/"}}}"#,
    )
    .unwrap();
    fs::write(
        root.join("src/Invoice.php"),
        "<?php namespace Lib; class Invoice {}",
    )
    .unwrap();
    fs::write(
        root.join("run.php"),
        r"<?php
namespace App;
use Lib\{Invoice as Bill, Unused};
#[Tag(Bill::class)]
function printBill(Bill|int $x): ?Bill {
    try {
        $other = new Bill();
        if ($x instanceof Bill) Bill::send();
        $fn = Bill::send(...);
        echo Bill::LABEL, Bill::$value;
        Bill::$method();
        echo Bill::{$constant};
    } catch (Bill|\Exception $e) {}
    echo Bill;
    return null;
}
",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    let refs = report["class_references"].as_array().unwrap();
    let kinds: Vec<_> = refs.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "attribute",
            "class_name",
            "type_hint",
            "type_hint",
            "new",
            "instanceof",
            "static_call",
            "static_callable",
            "class_constant",
            "static_property",
            "static_call",
            "class_constant",
            "catch",
            "catch",
        ]
    );
    assert_eq!(refs[0]["name"], r"App\Tag");
    assert_eq!(
        report["psr4"][r"App\Tag"]["production"]["status"],
        "unmapped"
    );
    assert_eq!(refs[4]["line"], 7);
    assert_eq!(refs[4]["column"], 22);
    for site in &refs[1..13] {
        assert_eq!(site["path"], "run.php");
        assert_eq!(site["name"], r"Lib\Invoice");
        assert_eq!(site["status"], "unique");
        let target = site["target"].as_u64().unwrap() as usize;
        assert_eq!(report["symbols"][target]["path"], "src/Invoice.php");
    }
    assert_eq!(refs[13]["name"], "Exception");
    assert_eq!(refs[13]["status"], "not_indexed");
}

#[test]
fn class_references_withhold_ambiguous_dynamic_and_incomplete_targets() {
    let root = std::env::temp_dir().join(format!("briarpatch-class-unknown-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("run.php"),
        r"<?php
interface Contract {}
class Service {}
new Service();
new Contract();
new $type();
new UniqueName();
",
    )
    .unwrap();
    fs::write(
        root.join("types.php"),
        "<?php class SERVICE {} class UniqueName {}",
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php function (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let refs = report["class_references"].as_array().unwrap();
    assert_eq!(refs[0]["status"], "ambiguous");
    assert_eq!(refs[0]["candidates"], 2);
    assert_eq!(refs[1]["status"], "incompatible");
    assert_eq!(refs[2]["status"], "unresolved");
    assert!(refs[..3].iter().all(|r| r.get("target").is_none()));
    assert_eq!(refs[3]["status"], "unique");
    let withheld = partial["class_references"].as_array().unwrap();
    assert_eq!(withheld.len(), refs.len());
    assert!(
        withheld
            .iter()
            .all(|r| r["status"] == "incomplete" && r.get("target").is_none())
    );
}

#[test]
fn file_paths_trace_shortest_routes_and_keep_unknown_files_unclassified() {
    let root = std::env::temp_dir().join(format!("briarpatch-file-paths-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("public")).unwrap();
    fs::create_dir(root.join("docs")).unwrap();
    for (path, php) in [
        (
            "public/index.php",
            "<?php\nrequire __DIR__ . '/../boot.php';\nnew Invoice();\nnew Duplicate();\nnew $dynamic();",
        ),
        (
            "boot.php",
            "<?php new Invoice(); require __DIR__ . '/public/index.php';",
        ),
        ("invoice.php", "<?php class Invoice extends BaseInvoice {}"),
        (
            "base.php",
            "<?php class BaseInvoice { function charge() { settle(); } }",
        ),
        (
            "helpers.php",
            "<?php function settle() { array_map('convert', []); }",
        ),
        ("format.php", "<?php function convert() { new Invoice(); }"),
        ("one.php", "<?php class Duplicate {}"),
        ("two.php", "<?php class DUPLICATE {}"),
        ("docs/index.php", "<?php new Unconnected();"),
        ("unused.php", "<?php class Unconnected {}"),
    ] {
        fs::write(root.join(path), php).unwrap();
    }
    let report = symbols(&root, 0);
    assert_eq!(report, symbols(&root, 0));
    fs::write(root.join("bad.php"), "<?php function (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let paths = &report["file_reachability"];
    assert_eq!(paths.as_object().unwrap().len(), 6);
    assert_eq!(paths["public/index.php"]["reasons"][0], "web_convention");
    assert_eq!(paths["boot.php"]["via"], "include");
    assert_eq!(
        paths["invoice.php"],
        serde_json::json!({
            "kind":"reference", "from":"public/index.php", "via":"class_reference", "line":3, "column":5
        })
    );
    assert_eq!(paths["base.php"]["via"], "relation");
    assert_eq!(paths["helpers.php"]["from"], "base.php");
    assert_eq!(paths["helpers.php"]["via"], "function_reference");
    assert_eq!(paths["format.php"]["via"], "callback");
    assert!(partial.get("file_reachability").is_none());
}

#[test]
fn file_paths_only_start_at_discovered_commands_and_matched_manifest_files() {
    let root = std::env::temp_dir().join(format!("briarpatch-file-roots-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("vendor")).unwrap();
    fs::write(root.join("cli"), "#!/usr/bin/env php\n<?php run();").unwrap();
    fs::write(root.join("start.php"), "<?php function run() {}").unwrap();
    fs::write(root.join("dev.php"), "<?php").unwrap();
    fs::write(root.join("vendor/tool.php"), "<?php").unwrap();
    let manifest = root.join("composer.json");
    fs::write(
        &manifest,
        r#"{
        "bin": ["./cli","vendor/tool.php","missing.php","../secret.php","run.sh"],
        "autoload": {"files":["start.php"]},
        "autoload-dev": {"files":["dev.php"]}
    }"#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    fs::write(&manifest, r#"{"bin":"dev.php"}"#).unwrap();
    let single = symbols(&root, 0);
    fs::write(&manifest, r#"{"bin":["cli",false]}"#).unwrap();
    let invalid = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    let paths = &report["file_reachability"];
    assert_eq!(paths.as_object().unwrap().len(), 3);
    assert_eq!(
        paths["cli"]["reasons"],
        serde_json::json!(["composer_bin", "php_command"])
    );
    assert_eq!(paths["start.php"]["reasons"][0], "composer_autoload");
    assert_eq!(paths["dev.php"]["reasons"][0], "composer_autoload_dev");
    assert_eq!(
        report["composer_bin"],
        serde_json::json!([
            {"status":"matched","path":"cli"},
            {"status":"ignored","path":"vendor/tool.php"},
            {"status":"not_found","path":"missing.php"},
            {"status":"unsupported_path"},
            {"status":"unsupported_path","path":"run.sh"}
        ])
    );
    assert_eq!(
        single["file_reachability"]["dev.php"]["reasons"][0],
        "composer_bin"
    );
    assert_eq!(single["file_reachability"]["start.php"]["from"], "cli");
    assert_eq!(invalid["errors"][0]["path"], "composer.json");
    assert!(invalid.get("file_reachability").is_none());
}

#[test]
fn configured_files_extend_default_roots_and_trace_routes_without_autoloading_them() {
    let root = std::env::temp_dir().join(format!("briarpatch-routes-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("routes")).unwrap();
    fs::write(
        root.join("index.php"),
        "<?php require base_path('routes/web.php');",
    )
    .unwrap();
    fs::write(
        root.join("routes/web.php"),
        "<?php register([Home::class, 'show']); function spare() {}",
    )
    .unwrap();
    fs::write(
        root.join("Home.php"),
        "<?php class Home { function show() {} }",
    )
    .unwrap();
    fs::write(root.join("cli"), "#!/usr/bin/env php\n<?php").unwrap();
    let default = symbols(&root, 0);
    fs::write(
        root.join("briarpatch.toml"),
        r#"entry_points = ["routes/web.php", "cli"]"#,
    )
    .unwrap();
    let explicit = symbols(&root, 0);
    fs::rename(root.join("routes/web.php"), root.join("routes/site.php")).unwrap();
    let stale = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    assert!(default["file_reachability"].get("Home.php").is_none());
    let paths = &explicit["file_reachability"];
    assert_eq!(
        paths["routes/web.php"]["reasons"],
        serde_json::json!(["configured"])
    );
    assert_eq!(paths["Home.php"]["from"], "routes/web.php");
    assert_eq!(paths["index.php"]["reasons"][0], "web_convention");
    assert_eq!(
        paths["cli"]["reasons"],
        serde_json::json!(["php_command", "configured"])
    );
    assert_eq!(explicit["functions"], default["functions"]);
    assert_eq!(explicit["file_includes"][0]["status"], "dynamic");

    assert_eq!(stale["errors"][0]["path"], "briarpatch.toml");
    assert!(
        stale["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("routes/web.php")
    );
    assert!(stale.get("file_reachability").is_none());
    assert_eq!(stale["class_references"][0]["status"], "incomplete");
}

#[test]
fn entry_points_reject_unsafe_paths_and_cannot_expand_discovery() {
    let root = std::env::temp_dir().join(format!("briarpatch-root-errors-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("vendor")).unwrap();
    fs::write(root.join("index.php"), "<?php").unwrap();
    fs::write(root.join("vendor/script.php"), "<?php").unwrap();
    fs::write(root.join("view.blade.php"), "<?php").unwrap();
    let config = root.join("briarpatch.toml");
    for invalid in [
        "['/index.php']",
        "['../index.php']",
        "['a/../index.php']",
        "['./index.php']",
        r"['C:\index.php']",
        "['*.php']",
        "['']",
        "['index.php', 'index.php']",
        "'index.php'",
        "['index.php', 'vendor/script.php']",
        "['view.blade.php']",
    ] {
        fs::write(&config, format!("entry_points = {invalid}")).unwrap();
        let report = symbols(&root, 2);
        assert_eq!(report["errors"][0]["path"], "briarpatch.toml");
        assert!(report.get("file_reachability").is_none());
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn laravel_provider_routes_require_a_reachable_caller_and_an_unshadowed_helper() {
    let root = std::env::temp_dir().join(format!("briarpatch-route-provider-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("routes")).unwrap();
    let manifest = root.join("composer.json");
    fs::write(
        &manifest,
        r#"{"require-dev":{"laravel/framework":"^13.0"}}"#,
    )
    .unwrap();
    fs::write(root.join("index.php"), r"<?php new App\Provider();").unwrap();
    fs::write(
        root.join("provider.php"),
        r"<?php
namespace App;
class Provider {
    function boot() {
        require base_path('routes/web.php');
        include_once \base_path(path: 'routes/api.php');
        require base_path($route);
        require base_path('routes/../index.php');
        require base_path('routes/missing.php');
    }
}
namespace Other;
use function Custom\base_path;
require base_path('routes/other.php');
",
    )
    .unwrap();
    fs::write(
        root.join("detached.php"),
        "<?php require base_path('routes/other.php');",
    )
    .unwrap();
    fs::write(
        root.join("routes/web.php"),
        "<?php register([Home::class, 'show']);",
    )
    .unwrap();
    fs::write(root.join("Home.php"), "<?php class Home {}").unwrap();
    fs::write(root.join("routes/api.php"), "<?php").unwrap();
    fs::write(root.join("routes/other.php"), "<?php").unwrap();

    let dev = symbols(&root, 0);
    fs::write(&manifest, r#"{"require":{"laravel/framework":"^13.0"}}"#).unwrap();
    let live = symbols(&root, 0);
    let shadow = root.join("z.php");
    fs::write(&shadow, "<?php namespace App; function BASE_PATH($path) {}").unwrap();
    let local = symbols(&root, 0);
    fs::write(&shadow, "<?php function base_path($path) {}").unwrap();
    let global = symbols(&root, 0);
    fs::write(&shadow, "<?php function (").unwrap();
    let incomplete = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    for report in [&dev, &global, &incomplete] {
        assert!(report.get("laravel_routes").is_none());
        assert!(report["file_reachability"].get("routes/web.php").is_none());
    }
    let routes = live["laravel_routes"].as_array().unwrap();
    assert_eq!(routes.len(), 3);
    assert_eq!(
        routes[1],
        serde_json::json!({
            "kind":"base_path", "path":"provider.php", "line":5, "column":9, "target":"routes/web.php"
        })
    );
    let paths = &live["file_reachability"];
    assert_eq!(paths["routes/web.php"]["via"], "laravel_route");
    assert_eq!(paths["Home.php"]["from"], "routes/web.php");
    assert!(paths.get("routes/other.php").is_none());
    assert_eq!(dev["file_includes"], live["file_includes"]);
    assert!(local["file_reachability"].get("routes/web.php").is_none());
    assert_eq!(
        local["file_reachability"]["routes/api.php"]["from"],
        "provider.php"
    );
}

#[test]
fn laravel_bootstrap_traces_named_route_files_only_on_the_application_builder() {
    let root = std::env::temp_dir().join(format!("briarpatch-route-builder-{}", process::id()));
    fs::create_dir(&root).unwrap();
    for dir in ["bootstrap", "public", "routes"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^12.0"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("public/index.php"),
        "<?php require __DIR__.'/../bootstrap/app.php';",
    )
    .unwrap();
    for file in ["web", "api", "commands", "channels", "unused"] {
        fs::write(root.join(format!("routes/{file}.php")), "<?php").unwrap();
    }
    let bootstrap = root.join("bootstrap/app.php");
    let source = r"<?php
use Illuminate\Foundation\Application as App;
Other::configure()->withRouting(web: __DIR__.'/../routes/unused.php');
App::configure()->withRouting(using: fn() => null, web: __DIR__.'/../routes/unused.php');
return App::configure(basePath: dirname(__DIR__))
    ->withRouting(
        web: __DIR__.'/../routes/web.php',
        /* routing callback */
        api: __DIR__.'/../routes/' . 'api.php',
        commands: __DIR__.'/../routes/commands.php',
        channels: __DIR__.'/../routes/channels.php',
        health: __DIR__.'/../routes/unused.php',
    )->create();
";
    fs::write(&bootstrap, source).unwrap();
    let report = symbols(&root, 0);
    let with_callback = |value: &str| {
        let custom = source.replace("/* routing callback */", &format!("using: {value},"));
        fs::write(&bootstrap, custom).unwrap();
        symbols(&root, 0)
    };
    let routed = with_callback("static function () {}");
    let explicit_default = with_callback("null");
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(explicit_default["laravel_routes"], report["laravel_routes"]);
    let routes = report["laravel_routes"].as_array().unwrap();
    assert_eq!(routes.len(), 4);
    for (site, kind) in routes.iter().zip(["web", "api", "commands", "channels"]) {
        assert_eq!(site["kind"], kind);
        let target = format!("routes/{kind}.php");
        assert_eq!(site["target"], target);
        assert_eq!(
            report["file_reachability"][target]["from"],
            "bootstrap/app.php"
        );
    }
    assert!(
        report["file_reachability"]
            .get("routes/unused.php")
            .is_none()
    );

    let sites = routed["laravel_routes"].as_array().unwrap();
    assert_eq!(sites, &routes[2..]);
    let paths = &routed["file_reachability"];
    assert_eq!(paths["routes/commands.php"]["from"], "bootstrap/app.php");
    assert_eq!(paths["routes/channels.php"]["from"], "bootstrap/app.php");
    assert!(paths.get("routes/web.php").is_none());
    assert!(paths.get("routes/api.php").is_none());
}

#[test]
fn laravel_provider_files_depend_on_how_the_application_is_started() {
    let root = std::env::temp_dir().join(format!("briarpatch-provider-list-{}", process::id()));
    for dir in ["bootstrap", "config"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let app = root.join("bootstrap/app.php");
    let list = root.join("bootstrap/providers.php");
    let config = root.join("config/app.php");
    fs::write(
        root.join("index.php"),
        "<?php require __DIR__.'/bootstrap/app.php';",
    )
    .unwrap();
    fs::write(
        &app,
        r"<?php use Illuminate\Foundation\Application as App; return App::configure()->create();",
    )
    .unwrap();
    fs::write(&list, "<?php return [Modern::class];").unwrap();
    fs::write(&config, "<?php return ['providers' => [Legacy::class]];").unwrap();
    fs::write(root.join("modern.php"), "<?php class Modern {}").unwrap();
    fs::write(root.join("legacy.php"), "<?php class Legacy {}").unwrap();
    let paths = || symbols(&root, 0)["file_reachability"].take();
    let unrelated = paths();
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^12.0"}}"#,
    )
    .unwrap();
    let builder = paths();
    fs::write(
        &app,
        r"<?php return new \Illuminate\Foundation\Application();",
    )
    .unwrap();
    let constructor = paths();
    fs::write(&app, "<?php return Other::configure();").unwrap();
    let wrong_class = paths();
    fs::write(
        &app,
        r"<?php return \Illuminate\Foundation\Application::configure();",
    )
    .unwrap();
    fs::write(root.join("index.php"), "<?php").unwrap();
    let disconnected = paths();
    fs::write(
        root.join("index.php"),
        "<?php require __DIR__.'/bootstrap/app.php';",
    )
    .unwrap();
    fs::write(
        &list,
        "<?php function providers() {return [Modern::class];}",
    )
    .unwrap();
    fs::write(
        &config,
        "<?php return ['nested' => ['providers' => [Legacy::class]]];",
    )
    .unwrap();
    let nested = paths();
    fs::remove_dir_all(&root).unwrap();

    for trace in [unrelated, wrong_class, disconnected, nested] {
        assert!(trace.get("bootstrap/providers.php").is_none());
        assert!(trace.get("config/app.php").is_none());
    }
    assert_eq!(
        builder["bootstrap/providers.php"]["via"],
        "laravel_providers"
    );
    assert_eq!(builder["modern.php"]["from"], "bootstrap/providers.php");
    assert_eq!(builder["config/app.php"]["via"], "laravel_config");
    assert_eq!(constructor["legacy.php"]["from"], "config/app.php");
    assert!(constructor.get("bootstrap/providers.php").is_none());
}

#[test]
fn laravel_custom_config_connects_routes_only_while_the_provider_is_registered() {
    let root = std::env::temp_dir().join(format!("briarpatch-custom-config-{}", process::id()));
    for dir in ["bootstrap", "config", "app/Settings", "routes"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^13.0"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("index.php"),
        "<?php require __DIR__.'/bootstrap/app.php';",
    )
    .unwrap();
    fs::write(
        root.join("bootstrap/app.php"),
        "<?php return new Project();",
    )
    .unwrap();
    let class = root.join("Project.php");
    let source = r"<?php
use Illuminate\Foundation\Application;
class Project extends Application {
    public function configPath($path = '') {
        return $this->basePath . DIRECTORY_SEPARATOR . 'app' . '/Settings'
            . ($path ? '/' . $path : $path);
    }
}";
    fs::write(&class, source).unwrap();
    let config = root.join("app/Settings/app.php");
    let registered = "<?php return ['providers' => defaults()->merge([Routes::class])->toArray()];";
    fs::write(&config, registered).unwrap();
    fs::write(root.join("config/app.php"), registered).unwrap();
    fs::write(
        root.join("Routes.php"),
        "<?php class Routes {function boot() {require base_path('routes/web.php');}}",
    )
    .unwrap();
    fs::write(root.join("routes/web.php"), "<?php").unwrap();
    let paths = || symbols(&root, 0)["file_reachability"].take();
    let live = paths();
    fs::write(&config, "<?php return ['providers'=>[]];").unwrap();
    let removed = paths();
    fs::write(&config, registered).unwrap();
    fs::write(&class, source.replace("'/Settings'", "getenv('DIR')")).unwrap();
    let dynamic = paths();
    fs::write(
        &class,
        source.replace("extends Application", "extends Other"),
    )
    .unwrap();
    let unrelated = paths();
    fs::write(&class, source).unwrap();
    fs::write(root.join("duplicate.php"), "<?php class Project {}").unwrap();
    let ambiguous = paths();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(live["app/Settings/app.php"]["from"], "bootstrap/app.php");
    assert_eq!(live["Routes.php"]["from"], "app/Settings/app.php");
    assert_eq!(live["routes/web.php"]["from"], "Routes.php");
    assert!(live.get("config/app.php").is_none());
    assert_eq!(removed["app/Settings/app.php"]["via"], "laravel_config");
    for trace in [removed, dynamic, unrelated, ambiguous] {
        assert!(trace.get("config/app.php").is_none());
        assert!(trace.get("routes/web.php").is_none());
    }
}

#[test]
fn laravel_actions_link_controller_methods_without_inventing_calls() {
    let root = std::env::temp_dir().join(format!("briarpatch-actions-{}", process::id()));
    fs::create_dir_all(root.join("routes")).unwrap();
    let entry = root.join("routes/web.php");
    let source = r"<?php
use Illuminate\Support\Facades\Route as R;
use App\Invoices as Bills;
R::get('/bills', [Bills::class, 'index'])->name('bills');
R::domain($host)->prefix('v1')->middleware('auth')->post('/send', [Bills::class, 'send']);
R::match(['get', 'put'], '/one', [Bills::class, 'missing']);
R::fallback(Bills::class);
R::delete('/other', [Bills::class, $method]);
Other::get('/', [Bills::class, 'index']);
R::get('/')->post('/', [Bills::class, 'index']);
R::view('/', [Bills::class, 'index']);
R::get('/', ...[Bills::class, 'index']);
R::get('/', [$class, 'index']);
R::get('/', [Bills::OTHER, 'index']);
R::get('/', ['uses' => Bills::class, 'label' => 'index']);
R::get('/', ['Bills', 'index']);
R::get('/', $class);
R::get(uri: '/', action: [Bills::class, 'index']);
R::prefix('v1')->fallback(Bills::class);
R::get('/', [Bills::class, ...$args]);
R::get('/', fn() => [Bills::class, 'index']);
";
    fs::write(&entry, source).unwrap();
    fs::write(
        root.join("Controllers.php"),
        r"<?php namespace App;
class Base { public function index() {} }
class Invoices extends Base {
    public function send() {}
    public function __invoke() {}
}",
    )
    .unwrap();
    let plain = symbols(&root, 0);
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^12.0"}}"#,
    )
    .unwrap();
    let live = symbols(&root, 0);
    fs::write(&entry, source.replace("Route as R", "Other as R")).unwrap();
    let removed = symbols(&root, 0);
    fs::write(&entry, source).unwrap();
    fs::write(
        root.join("Duplicate.php"),
        "<?php namespace App; class Invoices {}",
    )
    .unwrap();
    let duplicate = symbols(&root, 0);
    fs::write(root.join("broken.php"), "<?php if (").unwrap();
    let partial = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();

    for report in [plain, removed, partial] {
        assert!(report.get("laravel_actions").is_none());
    }
    assert!(live.get("callback_arguments").is_none());
    assert!(live.get("laravel_routes").is_none());
    assert!(live["file_reachability"].get("Controllers.php").is_none());
    let actions = live["laravel_actions"].as_array().unwrap();
    assert_eq!(actions.len(), 6);
    assert_eq!(actions[0]["path"], "routes/web.php");
    assert_eq!(actions[0]["line"], 4);
    assert_eq!(actions[0]["column"], 18);
    assert_eq!(actions[0]["receiver"]["name"], r"App\Invoices");
    assert_eq!(actions[0]["name"], "index");
    assert_eq!(actions[0]["target"], 0); // Inherited from Base.
    assert_eq!(actions[1]["target"], 1);
    assert_eq!(actions[1]["method"], 0);
    assert_eq!(actions[2]["status"], "not_found");
    assert_eq!(actions[3]["name"], "__invoke");
    assert_eq!(actions[3]["method"], 1);
    assert_eq!(actions[4]["status"], "dynamic");
    assert!(actions[4]["name"].is_null());
    assert_eq!(actions[5]["name"], "index");
    assert_eq!(actions[5]["receiver"]["kind"], "dynamic");
    assert_eq!(actions[5]["status"], "dynamic");
    assert!(actions[5].get("target").is_none());
    assert_eq!(duplicate["laravel_actions"][0]["status"], "ambiguous");
    assert!(duplicate["laravel_actions"][0].get("target").is_none());
}

#[test]
fn laravel_groups_trace_literal_route_files_only_on_the_route_facade() {
    let root = std::env::temp_dir().join(format!("briarpatch-route-groups-{}", process::id()));
    fs::create_dir_all(root.join("routes")).unwrap();
    let entry = root.join("index.php");
    let source = r"<?php
namespace App;
use Illuminate\Support\Facades\Route as R;
R::middleware('web')->group(base_path('routes/web.php'));
R::domain($host)->prefix('v1')->middleware('api')->group(\base_path('routes/api.php'));
R::group([], base_path('routes/admin.php'));
Other::middleware('web')->group(base_path('routes/unused.php'));
R::get('/')->group(base_path('routes/unused.php'));
R::prefix('api')->other()->group(base_path('routes/unused.php'));
R::group(base_path('routes/unused.php'));
R::prefix('v1')->group(...base_path('routes/unused.php'));
R::middleware('api')->group(base_path(sprintf('routes/%s.php', $type)));
";
    fs::write(&entry, source).unwrap();
    for file in ["web", "api", "admin", "unused"] {
        fs::write(root.join(format!("routes/{file}.php")), "<?php").unwrap();
    }
    let plain = symbols(&root, 0);
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^13.0"}}"#,
    )
    .unwrap();
    let live = symbols(&root, 0);
    fs::write(&entry, source.replace("Route as R", "SomethingElse as R")).unwrap();
    let removed = symbols(&root, 0);
    fs::write(&entry, source).unwrap();
    fs::write(
        root.join("helpers.php"),
        "<?php namespace App; function base_path($path) {}",
    )
    .unwrap();
    let shadowed = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();

    for report in [plain, removed] {
        assert!(report.get("laravel_routes").is_none());
        assert_eq!(report["file_reachability"].as_object().unwrap().len(), 1);
    }
    let routes = live["laravel_routes"].as_array().unwrap();
    assert_eq!(routes.len(), 3);
    for (site, file) in routes.iter().zip(["web", "api", "admin"]) {
        let path = format!("routes/{file}.php");
        assert_eq!(site["kind"], "group");
        assert_eq!(site["target"], path);
        assert_eq!(live["file_reachability"][path]["via"], "laravel_route");
    }
    assert_eq!(routes[0]["line"], 4);
    assert_eq!(routes[0]["column"], 23);
    assert!(live["file_reachability"].get("routes/unused.php").is_none());
    let remaining = shadowed["laravel_routes"].as_array().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["target"], "routes/api.php");
}

#[test]
fn laravel_console_discovery_requires_a_loader_and_a_concrete_command() {
    let root = std::env::temp_dir().join(format!("briarpatch-commands-{}", process::id()));
    let dir = root.join("app/Console/Commands");
    fs::create_dir_all(dir.join("Admin")).unwrap();
    fs::create_dir(root.join("bootstrap")).unwrap();
    fs::write(
        root.join("index.php"),
        "<?php require __DIR__.'/bootstrap/app.php';",
    )
    .unwrap();
    let manifest =
        r#"{"require":{"laravel/framework":"^13.0"},"autoload":{"psr-4":{"Site\\":"app/"}}}"#;
    fs::write(root.join("composer.json"), manifest).unwrap();
    let bootstrap = root.join("bootstrap/app.php");
    fs::write(
        &bootstrap,
        r"<?php \Illuminate\Foundation\Application::configure();",
    )
    .unwrap();
    let base = r"<?php namespace Site\Console\Commands; use Illuminate\Console\Command as Task; ";
    for (name, body) in [
        ("Sync", "class Sync extends Task {}"),
        ("Support", "abstract class Support extends Task {}"),
        ("Unused", "abstract class Unused extends Task {}"),
        ("Wrong", "class Other extends Task {}"),
        ("Helper", "class Helper extends Command {}"),
        (
            "Copies",
            "class Copies extends Task {} class COPIES extends Task {}",
        ),
        ("Loop", "class Loop extends Loop {}"),
        ("Broken", "class Broken extends Misplaced {}"),
    ] {
        fs::write(dir.join(format!("{name}.php")), format!("{base}{body}")).unwrap();
    }
    fs::write(
        dir.join("Admin/Clear.php"),
        r"<?php namespace Site\Console\Commands\Admin;
class Clear extends \Site\Console\Commands\Support {}",
    )
    .unwrap();

    let paths = || symbols(&root, 0)["file_reachability"].take();
    fs::write(
        root.join("elsewhere.php"),
        format!("{base}abstract class Misplaced extends Task {{}}"),
    )
    .unwrap();
    let modern = paths();
    fs::write(root.join("composer.json"), manifest.replace("app/", "src/")).unwrap();
    let unmapped = paths();
    fs::write(root.join("composer.json"), manifest).unwrap();
    fs::write(&bootstrap, r"<?php Site\Console\Kernel::class;").unwrap();
    let kernel = root.join("app/Console/Kernel.php");
    let source = r"<?php namespace Site\Console;
class Kernel extends \Illuminate\Foundation\Console\Kernel {
    protected function commands() { $this->load(__DIR__.'/Commands'); }
}";
    fs::write(&kernel, source).unwrap();
    let legacy = paths();
    fs::write(&kernel, source.replace("'/Commands'", "$folder")).unwrap();
    let dynamic = paths();
    fs::write(&kernel, source.replace("Foundation", "Other")).unwrap();
    let unrelated = paths();
    fs::write(&kernel, source).unwrap();
    fs::write(&bootstrap, "<?php").unwrap();
    let detached = paths();
    fs::remove_dir_all(&root).unwrap();

    for (trace, from) in [
        (&modern, "bootstrap/app.php"),
        (&legacy, "app/Console/Kernel.php"),
    ] {
        for name in ["Sync", "Admin/Clear"] {
            let step = &trace[format!("app/Console/Commands/{name}.php")];
            assert_eq!(step["via"], "laravel_command");
            assert_eq!(step["from"], from);
        }
        assert_eq!(trace["app/Console/Commands/Support.php"]["via"], "relation");
        for name in ["Unused", "Wrong", "Helper", "Copies", "Loop", "Broken"] {
            assert!(
                trace
                    .get(format!("app/Console/Commands/{name}.php"))
                    .is_none()
            );
        }
    }
    for trace in [unmapped, dynamic, unrelated, detached] {
        assert!(trace.get("app/Console/Commands/Sync.php").is_none());
    }
}

#[test]
fn laravel_policy_discovery_respects_reachability_and_explicit_choices() {
    let root = std::env::temp_dir().join(format!("briarpatch-policies-{}", process::id()));
    for dir in ["app/Models/Policies", "app/Policies"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^13.0"},"autoload":{"psr-4":{"Site\\":"app/"}}}"#,
    )
    .unwrap();
    let entry = root.join("index.php");
    let model = root.join("app/Models/Album.php");
    let policy = "app/Policies/AlbumPolicy.php";
    let nearer = "app/Models/Policies/AlbumPolicy.php";
    let start = r"<?php use Site\Models\Album as Record; new Record();";
    fs::write(&entry, start).unwrap();
    fs::write(&model, "<?php namespace Site\\Models;\nclass Album {}").unwrap();
    fs::write(
        root.join(policy),
        r"<?php namespace Site\Policies; class AlbumPolicy {}",
    )
    .unwrap();
    fs::write(root.join("alternate.php"), "<?php class Alternate {}").unwrap();
    fs::write(
        root.join("provider.php"),
        r"<?php
class Provider extends \Illuminate\Foundation\Support\Providers\AuthServiceProvider {
    protected $policies = [\Site\Models\Album::class => Alternate::class];
}",
    )
    .unwrap();
    let paths = || symbols(&root, 0)["file_reachability"].take();
    let conventional = paths();
    let step = &conventional[policy];
    assert_eq!(step["via"], "laravel_policy");
    assert_eq!(step["from"], "app/Models/Album.php");
    assert_eq!(
        (step["line"].as_u64(), step["column"].as_u64()),
        (Some(2), Some(7))
    );
    assert!(conventional.get("alternate.php").is_none());

    fs::write(&entry, "<?php").unwrap();
    assert!(paths().get(policy).is_none());
    for statement in [
        "require __DIR__.'/provider.php';",
        r"use Illuminate\Support\Facades\Gate as G; G::policy(Record::class, Alternate::class);",
    ] {
        fs::write(&entry, format!("{start} {statement}")).unwrap();
        let explicit = paths();
        assert_eq!(explicit["alternate.php"]["via"], "class_reference");
        assert!(explicit.get(policy).is_none());
    }
    fs::write(
        &entry,
        format!(r"{start} \Illuminate\Support\Facades\Gate::guessPolicyNamesUsing($callback);"),
    )
    .unwrap();
    assert!(paths().get(policy).is_none());

    fs::write(&entry, start).unwrap();
    fs::write(
        root.join(nearer),
        r"<?php namespace Site\Models\Policies; class AlbumPolicy {}",
    )
    .unwrap();
    let local = paths();
    assert_eq!(local[nearer]["via"], "laravel_policy");
    assert!(local.get(policy).is_none());
    let duplicate = root.join("duplicate.php");
    fs::copy(root.join(nearer), &duplicate).unwrap();
    let ambiguous = paths();
    assert!(ambiguous.get(nearer).is_none());
    assert!(ambiguous.get(policy).is_none());
    fs::remove_file(duplicate).unwrap();

    fs::write(
        &model,
        r"<?php namespace Site\Models;
#[\Illuminate\Database\Eloquent\Attributes\UsePolicy(\Alternate::class)]
class Album {}",
    )
    .unwrap();
    let attributed = paths();
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(attributed["alternate.php"]["via"], "class_reference");
    assert!(attributed.get(nearer).is_none());
    assert!(attributed.get(policy).is_none());
}

#[test]
fn review_points_to_missing_self_references_without_assuming_the_target_is_unused() {
    let root = std::env::temp_dir().join(format!("briarpatch-self-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let review = || {
        Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap()
    };
    let source = r"<?php
namespace App;
trait Names { public static function label() {} }
class Worker {
    use Names { label as alias; }
    public function run($fn) {
        self::oldName();
        $fn();
        return self::oldName(...);
    }
    private static function newName() {}
    public function ignore() {
        self::ALIAS();
        static::late();
        self::{'computed'}();
        (new self())->differentReceiver();
        $this->oldName();
        return fn() => self::rebound();
    }
}
class Proxy { public static function __callStatic($name, $args) {} }
class Child extends Proxy { function run() { self::virtual(); } }
trait Forward { function __call($name, $args) {} }
class Facade { use Forward; function run() { self::virtual(); } }
class External extends Unknown { function run() { self::external(); } }
abstract class Base { function run() { self::hook(); } }
class Example { use UnknownTrait; function run() { self::helper(); } }
enum State { case Ready; public static function all() { return self::cases(); } }
abstract class Tools {
    public static function run() {
        self::oldName();
        static::late();
        return self::oldName(...);
    }
    public static function newName() {}
    public static function defer() { return static fn() => self::rebound(); }
}
class MoreTools extends Tools { public static function oldName() {} }
abstract class Magic extends Proxy { static function run() { self::virtual(); } }
abstract class UnknownBase extends Unknown { static function run() { self::external(); } }
";
    let path = root.join("Worker.php");
    fs::write(&path, source).unwrap();
    let broken = review();
    let private = parse_with(&root, "--private-methods");
    fs::write(&path, source.replace("oldName", "newName")).unwrap();
    let fixed = review();
    fs::write(&path, source).unwrap();
    fs::write(root.join("error.php"), "<?php function (").unwrap();
    let partial = review();
    fs::remove_dir_all(&root).unwrap();

    assert!(broken.status.success() && fixed.status.success() && private.status.success());
    assert_eq!(partial.status.code(), Some(2));
    let text = String::from_utf8(broken.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|line| line.contains("No declaration found for"))
        .collect();
    assert_eq!(
        sites,
        [
            r"Worker.php:7:15: No declaration found for App\Worker::oldName (self:: call).",
            r"Worker.php:9:22: No declaration found for App\Worker::oldName (self:: callable).",
            r"Worker.php:17:16: No declaration found for App\Worker::oldName ($this-> call).",
            r"Worker.php:31:15: No declaration found for App\Tools::oldName (self:: call).",
            r"Worker.php:33:22: No declaration found for App\Tools::oldName (self:: callable).",
        ]
    );
    assert!(!text.contains("newName"));
    for output in [private, fixed, partial] {
        assert!(
            !String::from_utf8(output.stdout)
                .unwrap()
                .contains("No declaration found for")
        );
    }
}

#[test]
fn enum_review_keeps_php_methods_and_checks_project_methods() {
    let root = std::env::temp_dir().join(format!("briarpatch-enum-review-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("status.php"),
        r"<?php
namespace App;
use App\Status as State;
trait Labels { public static function label() {} }
enum Status: string {
    use Labels;
    case Ready = 'ready';
    function run() {
        self::CaSeS();
        $this->missing();
        array_map([self::class, 'tryFrom'], []);
        self::removed();
    }
}
State::FROM('ready');
State::label();
State::removed();
$factory = fn() => State::removed(...);
enum Phase {
    case First;
    function run() { array_map([self::class, 'tryFrom'], []); }
}
Phase::cases();
Phase::from(1);
enum Code: int { case One = 1; }
$parse = Code::TrYfRoM(...);
trait Forward { public static function __callStatic($name, $args) {} }
enum Proxy { use Forward; }
Proxy::virtual();
enum Partial { use UnknownTrait; }
Partial::unknown();",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|l| l.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            r"status.php:10:16: No declaration found for App\Status::missing ($this-> call).",
            r"status.php:12:15: No declaration found for App\Status::removed (self:: call).",
            r"status.php:17:8: No declaration found for App\Status::removed (named static call).",
            r"status.php:18:27: No declaration found for App\Status::removed (named static callable).",
            r"status.php:21:32: No declaration found for App\Phase::tryFrom (current class callback).",
            r"status.php:24:8: No declaration found for App\Phase::from (named static call).",
        ]
    );
}

#[test]
fn missing_named_static_references_use_the_imported_class_even_inside_closures() {
    let root = std::env::temp_dir().join(format!("briarpatch-named-static-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("calls.php"),
        r"<?php
namespace App;
use Lib\Invoice as Bill;
Bill::oldName();
$callback = fn() => Bill::oldName(...);
class Caller {
    function run() {
        \Lib\Invoice::removed();
        Bill::SAVE();
        Bill::label();
        Bill::{'computed'}();
        Bill::$method();
        (new Bill())->instance();
        \Lib\Proxy::virtual();
        \Lib\UnknownBase::external();
        \Lib\Status::cases();
        \Lib\Duplicate::ambiguous();
        External::unknown();
        static::late();
    }
}",
    )
    .unwrap();
    fs::write(
        root.join("types.php"),
        r"<?php namespace Lib;
        class Base { public static function save() {} }
        trait Labels { public static function label() {} }
        class Invoice extends Base { use Labels; }
        trait Forward { public static function __callStatic($name, $args) {} }
        class Proxy { use Forward; }
        class UnknownBase extends External {}
        enum Status { case Ready; }
        if (VERSION > 1) { class Duplicate {} } else { class Duplicate {} }",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|l| l.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            r"calls.php:4:7: No declaration found for Lib\Invoice::oldName (named static call).",
            r"calls.php:5:27: No declaration found for Lib\Invoice::oldName (named static callable).",
            r"calls.php:8:23: No declaration found for Lib\Invoice::removed (named static call).",
        ]
    );
}

#[test]
fn date_review_checks_project_methods_and_respects_each_native_parent() {
    let root = std::env::temp_dir().join(format!("briarpatch-dates-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("date.php"),
        r"<?php
namespace App;
use \DateTime as MutableDate;
class Clock extends MutableDate {}
final class Day extends Clock {
    function run() {
        $this->getMicrosecond();
        $this->missing();
    }
}
Day::createFromImmutable($date);
Day::createFromMutable($date);
Day::removed();
class Fixed extends \DateTimeImmutable {}
Fixed::createFromMutable($date);
Fixed::CREATEFROMTIMESTAMP(0);
Fixed::createFromImmutable($date);
class Zone extends \DateTimeZone {}
Zone::listIdentifiers();
$callback = Zone::removed(...);
trait Macros { static function __callStatic($name, $args) {} }
class Flexible extends MutableDate { use Macros; }
Flexible::dynamic();
class Local extends DateTime {}
Local::unknown();",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|l| l.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            r"date.php:8:16: No declaration found for App\Day::missing ($this-> call).",
            r"date.php:12:6: No declaration found for App\Day::createFromMutable (named static call).",
            r"date.php:13:6: No declaration found for App\Day::removed (named static call).",
            r"date.php:17:8: No declaration found for App\Fixed::createFromImmutable (named static call).",
            r"date.php:20:19: No declaration found for App\Zone::removed (named static callable).",
        ]
    );
}

#[test]
fn exception_review_distinguishes_removed_factories_from_inherited_methods() {
    let root = std::env::temp_dir().join(format!("briarpatch-exceptions-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("failure.php"),
        r"<?php
namespace App;
use \RuntimeException as Base;
require __DIR__ . '/RuntimeException.php';
class Failure extends Base { static function create() {} }
final class Rejected extends Failure {
    function explain() {
        $this->getMESSAGE();
        return $this->missing();
    }
}
Rejected::oldFactory();
Rejected::create();
$factory = Rejected::oldFactory(...);
final class Warning extends \ErrorException {
    function severity() { return $this->getSeverity(); }
}
class Local extends RuntimeException {}
Local::unknown();
class Proxy extends \Exception { static function __callStatic($name, $args) {} }
Proxy::virtual();
class Partial extends \LogicException { use UnknownTrait; }
Partial::unknown();",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|l| l.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            r"failure.php:9:23: No declaration found for App\Rejected::missing ($this-> call).",
            r"failure.php:12:11: No declaration found for App\Rejected::oldFactory (named static call).",
            r"failure.php:14:22: No declaration found for App\Rejected::oldFactory (named static callable).",
        ]
    );
    assert!(
        text.contains(r"Parent App\RuntimeException was not indexed"),
        "{text}"
    );
    assert_eq!(text.matches("Check required file").count(), 1);
    assert_eq!(report["static_calls"][0]["status"], "unresolved_relation");
}

#[test]
fn missing_parent_references_start_at_the_parent_and_respect_magic_on_both_classes() {
    let root = std::env::temp_dir().join(format!("briarpatch-parent-calls-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("base.php"),
        r"<?php namespace Lib;
        trait Helpers { function helper() {} }
        class RootType { protected function inherited() {} }
        class Base extends RootType { use Helpers; private function hidden() {} }
        class Proxy { public static function __callStatic($name, $args) {} }",
    )
    .unwrap();
    fs::write(
        root.join("child.php"),
        r"<?php
namespace App;
use Lib\Base as ParentType;
class Child extends ParentType {
    function run() {
        parent::removed();
        parent::INHERITED();
        parent::helper();
        parent::hidden();
        parent::{'computed'}();
        $later = fn() => parent::rebound();
        return parent::removed(...);
    }
    function removed() {}
}
class LocalProxy extends ParentType {
    function __call($name, $args) {}
    function run() { parent::virtual(); }
}
class Forward extends \Lib\Proxy { static function run() { parent::virtual(); } }
class Partial extends ParentType { use Unknown; function run() { parent::maybe(); } }
class External extends Missing { function run() { parent::external(); } }
abstract class AbstractChild extends ParentType {
    function run() { parent::maybe(); }
    static function create() { parent::oldFactory(); }
}
",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|l| l.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            r"child.php:6:17: No declaration found for Lib\Base::removed (parent:: call).",
            r"child.php:12:24: No declaration found for Lib\Base::removed (parent:: callable).",
            r"child.php:25:40: No declaration found for Lib\Base::oldFactory (parent:: call).",
        ]
    );
}

#[test]
fn missing_this_references_need_a_concrete_receiver_and_no_known_subclass() {
    let root = std::env::temp_dir().join(format!("briarpatch-instance-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php
namespace App;
class Renderer {
    function run() {
        $this->oldName();
        return $this->oldName(...);
    }
    private function render() {}
}
final class Receipt {
    function run() {
        $this?->printTotal();
        $this->{'dynamic'}();
        $this->other->indirect();
        return fn() => $this->rebound();
    }
}
class Factory {
    static function create() { return new self(); }
    function run() { $this->removed(); }
}
class Proxy { public function __call($name, $args) {} }
final class Child extends Proxy { function run() { $this->virtual(); } }
final class External extends Unknown { function run() { $this->unknown(); } }
trait Format { function label() {} }
final class View { use Format; function run() { $this->LABEL(); } }
class Late { function run() { new static(); $this->maybe(); } }
class Deferred { function run() { $this->maybe(); return fn() => new self(); } }
class Plugin { function run() { $this->hook(); } }
new Plugin();
new class extends Plugin { function hook() {} };
";
    let path = root.join("View.php");
    fs::write(&path, source).unwrap();
    let sites = |other: &str| {
        fs::write(root.join("Use.php"), other).unwrap();
        let review = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap();
        assert!(review.status.success());
        String::from_utf8(review.stdout)
            .unwrap()
            .lines()
            .filter(|s| s.contains("No declaration found for"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let expected = [
        r"View.php:12:17: No declaration found for App\Receipt::printTotal ($this?-> call).",
        r"View.php:20:29: No declaration found for App\Factory::removed ($this-> call).",
    ];
    let caller = r"<?php use App\Renderer as R; new R();";
    assert_eq!(sites("<?php new $class();"), expected);
    assert_eq!(
        sites(caller),
        [
            r"View.php:5:16: No declaration found for App\Renderer::oldName ($this-> call).",
            r"View.php:6:23: No declaration found for App\Renderer::oldName ($this-> callable).",
            expected[0],
            expected[1],
        ]
    );
    assert_eq!(
        sites(&format!(
            "{caller} class Custom extends R {{ function oldName() {{}} }}"
        )),
        expected
    );
    fs::write(&path, source.replace("oldName", "render")).unwrap();
    assert_eq!(sites(caller), expected);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn private_static_callback_receivers_require_consistent_writes_across_the_class() {
    let root = std::env::temp_dir().join(format!("briarpatch-static-instance-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php
namespace App;
final class Listener {
    private static $one;
    public static function register() {
        if (self::$one === null) { self::$one = new self(); }
        self::$one->ready = true;
        return \Closure::fromCallable([self::$one, 'listen']);
    }
    private function listen() {}
    public static function current() { return self::$one; }
}";
    let scan = |php: &str| {
        fs::write(root.join("Listener.php"), php).unwrap();
        let report = symbols(&root, 0);
        let review = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap();
        assert!(review.status.success());
        (report, String::from_utf8(review.stdout).unwrap())
    };
    let (original, clean) = scan(source);
    let broken = source.replace("function listen", "function renamed");
    let (changed, warning) = scan(&broken);
    for extra in [
        "function swap($other) { self::$one = $other; }",
        "function alias() { $alias =& self::$one; }",
        "function swap($key, $other) { self::$$key = $other; }",
        "function swap() { replace(self::$one); }",
        "function &reference() { return self::$one; }",
    ] {
        let (unknown, review) =
            scan(&broken.replace("private function", &format!("{extra} private function")));
        assert_eq!(
            unknown["callback_arguments"][0]["status"], "dynamic",
            "{extra}"
        );
        assert!(!review.contains("No declaration found"), "{extra}");
    }
    for other in [
        broken.replace("private static", "public static"),
        broken.replace("final class", "class"),
        broken.replace("new self()", "new Other()"),
        broken.replace(r"return \Closure", r"return fn() => \Closure"),
        broken.replace("private static", "use OtherTrait; private static"),
        broken.replace("private static $one;", "private static $one = 'Other';"),
    ] {
        let (unknown, review) = scan(&other);
        assert_eq!(
            unknown["callback_arguments"][0]["status"], "dynamic",
            "{other}"
        );
        assert!(!review.contains("No declaration found"), "{other}");
    }
    let (_, magic) = scan(
        &broken
            .replace("function renamed()", "function __call($key, $args)")
            .replace("private function", "public function"),
    );
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(original["callback_arguments"][0]["status"], "candidate");
    assert_eq!(
        original["callback_arguments"][0]["receiver"]["kind"],
        "static_instance"
    );
    assert_eq!(
        original["symbols"][0]["methods"][1]["private_review"]["reachability"],
        "entry_path"
    );
    assert!(!clean.contains("No declaration found"));
    assert_eq!(changed["callback_arguments"][0]["status"], "not_found");
    assert!(warning.contains(r"Listener.php:8:39: No declaration found for App\Listener::listen (self::$one callback)."), "{warning}");
    assert!(!magic.contains("No declaration found"));
}

#[test]
fn review_checks_literal_callback_arrays_only_at_known_callback_sites() {
    let root = std::env::temp_dir().join(format!("briarpatch-array-callback-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php
namespace App;
final class Formatter {
    public function run($rows, $name) {
        array_map([$this, 'oldName'], $rows);
        \array_map([self::class, 'oldStatic'], $rows);
        array_filter($rows, callback: [1 => 'oldName', 0 => $this]);
        array_map([$this, $name], $rows);
        $data = [$this, 'other'];
        array_map($data, $rows);
        return fn() => array_map([self::class, 'rebound'], $rows);
    }
    private function render() {}
    private static function clean() {}
}
class Base {
    function run($rows) { array_map([$this, 'hook'], $rows); }
}
class Child extends Base { function hook() {} }
new Base();
final class Proxy {
    function __call($method, $args) {}
    function run($rows) { array_map([$this, 'virtual'], $rows); }
}";
    let sites = |php: &str| {
        fs::write(root.join("Formatter.php"), php).unwrap();
        let review = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap();
        assert!(review.status.success());
        String::from_utf8(review.stdout)
            .unwrap()
            .lines()
            .filter(|s| s.contains("No declaration found"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let broken = sites(source);
    let repaired = sites(
        &source
            .replace("oldName", "render")
            .replace("oldStatic", "clean"),
    );
    fs::write(
        root.join("local.php"),
        "<?php namespace App; function array_map($data, $rows) {}",
    )
    .unwrap();
    let shadowed = sites(source);
    fs::remove_dir_all(&root).unwrap();
    let expected = [
        r"Formatter.php:5:19: No declaration found for App\Formatter::oldName ($this callback).",
        r"Formatter.php:6:20: No declaration found for App\Formatter::oldStatic (current class callback).",
        r"Formatter.php:7:39: No declaration found for App\Formatter::oldName ($this callback).",
    ];
    assert_eq!(broken, expected);
    assert!(repaired.is_empty());
    assert_eq!(shadowed, expected[1..]);
}

#[test]
fn review_explains_unresolved_inheritance_at_the_required_file_once() {
    let root = std::env::temp_dir().join(format!("briarpatch-parent-{}", process::id()));
    fs::create_dir_all(root.join("src")).unwrap();
    let source = r"<?php
namespace App;
use Lib\Base as ParentClass;
require_once __DIR__ . '/../lib/Base.php';
class Child extends ParentClass {
    function run() { self::save(); $this->save(); }
}
class Grandchild extends Child {
    function more() { return self::save(...); }
}
class Sibling extends ParentClass {
    function run() { return parent::save(); }
}
";
    let path = root.join("src/Child.php");
    fs::write(&path, source).unwrap();
    let review = || {
        let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    let missing = review();
    let hints = review_json(&root, 0);
    assert_eq!(
        hints["unindexed_parents"],
        serde_json::json!([{
            "path":"src/Child.php","line":4,"column":1,"parent":r"Lib\Base",
            "required_file":"lib/Base.php","unresolved_references":4
        }])
    );
    let json = symbols(&root, 0);
    fs::create_dir(root.join("lib")).unwrap();
    let parent = root.join("lib/Base.php");
    fs::write(&parent, r"<?php namespace Lib; class Base {}").unwrap();
    let empty = review();
    fs::write(
        &parent,
        r"<?php namespace Lib; class Base { static function save() {} }",
    )
    .unwrap();
    let inherited = review();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(
        missing.matches("Check required file").count(),
        1,
        "{missing}"
    );
    assert!(missing.contains(r"src/Child.php:4:1: Check required file lib/Base.php. Parent Lib\Base was not indexed (4 unresolved method references)."));
    assert!(!missing.contains("No declaration found"));
    assert_eq!(json["file_includes"][0]["status"], "not_indexed");
    assert!(json["file_includes"][0].get("target").is_none());
    assert_eq!(json["static_calls"][0]["status"], "unresolved_relation");
    assert!(json["static_calls"][0].get("parent_of").is_none());
    assert!(!empty.contains("Check required file"));
    assert!(empty.contains(r"No declaration found for App\Child::save"));
    assert!(!inherited.contains("Check required file"));
    assert!(!inherited.contains("No declaration found"));
}

#[test]
fn parent_hints_require_a_specific_file_and_a_blocked_lookup() {
    let root = std::env::temp_dir().join(format!("briarpatch-parent-controls-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("Other.php"),
        "<?php require __DIR__ . '/External.php';",
    )
    .unwrap();
    fs::write(
        root.join("Children.php"),
        r"<?php
require __DIR__ . '/one/Base.php';
require __DIR__ . '/two/Base.php';
require __DIR__ . '/Proxy.php';
require __DIR__ . '/Local.php';
include __DIR__ . '/Optional.php';
class A extends Base { function run() { self::save(); } }
class B extends Proxy { use UnknownTrait; function run() { self::save(); } }
class C extends Local { function save() {} function run() { $this->save(); } }
class D extends Optional { function run() { self::save(); } }
class E extends External { function run() { self::save(); } }
",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("Check required file"), "{text}");
    assert!(!text.contains("No declaration found"), "{text}");
}

#[test]
fn review_distinguishes_missing_laravel_actions_from_incomplete_inheritance() {
    let root = std::env::temp_dir().join(format!("briarpatch-route-review-{}", process::id()));
    fs::create_dir_all(root.join("routes")).unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^12.0"}}"#,
    )
    .unwrap();
    let routes = r"<?php
use Illuminate\Support\Facades\Route;
use App\Invoices as Bills;
Route::get('/bill', [Bills::class, 'oldName']);
Route::get('/show', [Bills::class, 'show']);
Route::post('/save', [App\Save::class, 'store']);
Route::get('/proxy', [App\Proxy::class, 'forward']);
Route::get('/custom', [App\Custom::class, 'send']);
Route::get('/external', [Vendor\Controller::class, 'show']);
Route::get('/variable', [Bills::class, $method]);
Route::get('/abstract', [App\Base::class, 'missing']);
Route::get('/invoke', App\Runner::class);
";
    fs::write(root.join("routes/api.base.php"), routes).unwrap();
    fs::write(root.join("Example.php"), routes).unwrap();
    let classes = r"<?php namespace App;
abstract class Base { public function show() {} }
class Invoices extends Base {}
class Save extends External {}
class Proxy { function __call($name, $args) {} }
class Custom extends External { function callAction($name, $args) {} }
class Runner {}
";
    let path = root.join("Controllers.php");
    fs::write(&path, classes).unwrap();
    let review = || {
        let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .filter(|line| line.contains("Laravel route"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let before = review();
    let json = review_json(&root, 0);
    let actions = &json["findings"];
    assert_eq!(actions[0]["kind"], "laravel_action");
    assert_eq!(actions[0]["class"], r"App\Invoices");
    assert_eq!(actions[0]["reason"], "missing");
    assert_eq!(actions[1]["reason"], "unresolved");
    fs::write(
        &path,
        classes
            .replace("class Runner {}", "class Runner { function __invoke() {} }")
            .replace("extends Base {}", "extends Base { function oldName() {} }")
            .replace(
                "class Save extends External {}",
                "trait Actions { function store() {} } class Save { use Actions; }",
            ),
    )
    .unwrap();
    let after = review();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(
        before,
        [
            r"routes/api.base.php:4:21: Laravel route to App\Invoices::oldName — no method declaration found.",
            r"routes/api.base.php:6:22: Laravel route to App\Save::store — could not verify the method because a parent or trait was unresolved.",
            r"routes/api.base.php:12:23: Laravel route to App\Runner::__invoke — no method declaration found.",
        ]
    );
    assert!(after.is_empty(), "{after:?}");
}

#[test]
fn named_static_review_checks_whether_instance_magic_can_receive_the_call() {
    let root = std::env::temp_dir().join(format!("briarpatch-dispatch-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let source = r"<?php
class Base { function run() { Proxy::fromChild(); } }
class Proxy extends Base {
    function __call($key, $args) {}
    function run() { Proxy::local(); }
    static function boot() { Proxy::missing(); }
}
class Child extends Proxy { function run() { Proxy::inherited(); } }
class Other extends Base {
    function run() {
        Proxy::removed();
        $callback = Proxy::rename(...);
        return fn() => Proxy::rebound();
    }
}
function caller() { Proxy::old(); }
trait Reusable { function run() { Proxy::fromTrait(); } }
class External extends Unknown { function run() { Proxy::unknown(); } }
Proxy::included();";
    let review = |php: &str| {
        fs::write(root.join("calls.php"), php).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
            .arg("review")
            .arg(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .filter(|line| line.contains("No declaration found"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        review(source),
        [
            "calls.php:6:37: No declaration found for Proxy::missing (named static call).",
            "calls.php:11:16: No declaration found for Proxy::removed (named static call).",
            "calls.php:12:28: No declaration found for Proxy::rename (named static callable).",
            "calls.php:16:28: No declaration found for Proxy::old (named static call).",
        ]
    );
    let both = source.replace(
        "function __call(",
        "static function __callStatic($m, $args) {} function __call(",
    );
    assert!(review(&both).is_empty());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn review_stops_at_known_native_parents_without_inventing_method_targets() {
    let root = std::env::temp_dir().join(format!("briarpatch-native-review-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("native.php"),
        r"<?php
namespace App;
use \StdClass as Record;
class Row extends Record { static function kept() {} }
class Item extends Row {}
Item::kept();
Item::removed();
final class Csv extends \PHP_USER_FILTER {
    function run($in, $out, &$consumed) {
        $this->onCREATE();
        $this->onClose();
        $this->filter($in, $out, $consumed, false);
        $this->gone();
    }
}
$parse = Csv::renamed(...);
class Local extends stdClass {}
Local::unknown();
class Partial extends Record { use UnknownTrait; }
Partial::unknown();
class Proxy extends Record {
    function __call($key, $args) {}
    function run() { Proxy::handled(); }
}
class Reader extends \RuntimeException {
    function run() { Proxy::missing(); }
}
class Forward extends Record { static function __callStatic($name, $args) {} }
Forward::handled();",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    let report = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|s| s.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            r"native.php:7:7: No declaration found for App\Item::removed (named static call).",
            r"native.php:13:16: No declaration found for App\Csv::gone ($this-> call).",
            r"native.php:16:15: No declaration found for App\Csv::renamed (named static callable).",
            r"native.php:26:29: No declaration found for App\Proxy::missing (named static call).",
        ]
    );
    assert_eq!(report["static_calls"][1]["status"], "unresolved_relation");
}

#[test]
fn review_tracks_only_stable_locally_constructed_objects() {
    let root = std::env::temp_dir().join(format!("briarpatch-local-new-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("calls.php"),
        r"<?php
namespace App;
use App\User as Model;
class Base { function find() {} }
class User extends Base {}
function loadUser($id) {
    $user = new Model();
    $row = $user->find($id);
    if (!$row) return $user->getDb()->prepare();
}
class Caller {
    function run() {
        $item = new User;
        $item?->gone();
        return $item->old(...);
    }
}
class Proxy { function __call($method, $args) {} }
class Child extends External {}
function magic() { $x = new Proxy; $x->virtual(); }
function inherited() { $x = new Child; $x->external(); }
function branch($ok) { if ($ok) { $x = new User; } $x->gone(); }
function changed($ok) { $x = new User; if ($ok) $x = other(); $x->gone(); }
function escaped() { $x = new User; replace($x); $x->gone(); }
function aliasing() { $alias =& $x; $x = new User; $x->gone(); }
function early() { $x->gone(); $x = new User; }
function shadow($x) { $x = new User; $x->gone(); }
function capture() { $x = new User; $f = function() use (&$x) {}; $x->gone(); }
function dynamic($name) { $x = new $name; $x->gone(); }
function factory() { $x = make(); $x->gone(); }
",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_briarpatch"))
        .arg("review")
        .arg(&root)
        .output()
        .unwrap();
    let report = symbols(&root, 0);
    let calls = report["instance_calls"].as_array().unwrap();
    let find = calls.iter().find(|call| call["name"] == "find").unwrap();
    assert_eq!(find["receiver"]["kind"], "local");
    assert_eq!(find["receiver"]["name"], r"App\User");
    assert_eq!(find["target"], 0); // Base declares find.
    for call in calls {
        if call["name"] == "prepare" || (call["name"] == "gone" && call["line"] != 14) {
            assert_eq!(call["status"], "dynamic", "{call}");
        }
    }
    fs::remove_dir_all(&root).unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let sites: Vec<_> = text
        .lines()
        .filter(|l| l.contains("No declaration found"))
        .collect();
    assert_eq!(
        sites,
        [
            r"calls.php:9:30: No declaration found for App\User::getDb (local instance call).",
            r"calls.php:14:17: No declaration found for App\User::gone (local instance call).",
            r"calls.php:15:23: No declaration found for App\User::old (local instance callable).",
        ]
    );
}

#[test]
fn laravel_direct_container_calls_preserve_runtime_uncertainty() {
    let root = std::env::temp_dir().join(format!("briarpatch-direct-container-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.php"),
        r"<?php namespace Billing;
class Rate {
    public function quote() {}
    private function hidden() {}
    public static function shared() {}
}
class Other { public function quote() {} }
interface Contract { public function quote(); }
",
    )
    .unwrap();
    fs::write(
        root.join("index.php"),
        r"<?php namespace Shop;
use Billing\Rate as Price;
use function resolve as service;
app(Price::class)->quote();
\resolve(\Billing\Rate::class)?->QUOTE();
service(Price::class)->quote();
app(Price::class)->missing();
app(Price::class)->hidden();
app(Price::class)->shared();
app(\Billing\Contract::class)->quote();
app($class)->quote();
app(abstract: Price::class)->quote();
app(Price::class, [])->quote();
app(Price::class)->$method();
app(Price::class)->quote()->next();
$rate = app(Price::class);
$rate->quote();
\Custom\app(Price::class)->quote();
app(Price::class)->quote(...);
app('Billing\Rate')->quote();
app(Price::OTHER)->quote();
app(...$args)->quote();
app(Price::class)->{'quote'}();
class Local { public function quote() { app(self::class)->quote(); } }
",
    )
    .unwrap();
    let plain = symbols(&root, 0);
    let review = review_json(&root, 0);
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^12.0"}}"#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    let after = review_json(&root, 0);
    fs::write(
        root.join("shadow.php"),
        r"<?php namespace Shop; function APP($type) {}",
    )
    .unwrap();
    let local = symbols(&root, 0);
    fs::write(root.join("shadow.php"), r"<?php function resolve($id) {}").unwrap();
    let global = symbols(&root, 0);
    fs::write(root.join("shadow.php"), r"<?php function App($id) {}").unwrap();
    let replaced = symbols(&root, 0);
    fs::write(
        root.join("shadow.php"),
        r"<?php namespace Billing; class Rate { public function quote() {} }",
    )
    .unwrap();
    let duplicate = symbols(&root, 0);
    fs::write(root.join("shadow.php"), "<?php if (").unwrap();
    let broken = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();
    for r in [&plain, &duplicate, &replaced, &broken] {
        assert!(
            r["instance_calls"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c.get("container_candidate").is_none())
        );
    }
    assert_eq!(review["findings"], after["findings"]);
    let calls = report["instance_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 20);
    for c in calls {
        assert_eq!(c["status"], "dynamic");
        assert_eq!(c["receiver"]["kind"], "dynamic");
        assert!(c.get("target").is_none());
        let line = c["line"].as_u64().unwrap();
        if matches!(line, 4..=6) || (line == 15 && c["name"] == "quote") {
            assert_eq!(
                c["container_candidate"],
                serde_json::json!({"helper":if line==5 || line==6 {"resolve"} else {"app"},"requested":r"Billing\Rate","target":0,"method":0})
            );
        } else {
            assert!(c.get("container_candidate").is_none(), "{c}");
        }
    }
    assert!(
        local["instance_calls"][0]
            .get("container_candidate")
            .is_none()
    );
    assert_eq!(
        local["instance_calls"][1]["container_candidate"]["target"],
        0
    );
    assert_eq!(
        global["instance_calls"][0]["container_candidate"]["target"],
        0
    );
    assert!(
        global["instance_calls"][1]
            .get("container_candidate")
            .is_none()
    );
}

#[test]
fn assigned_laravel_services_require_stable_local_receivers() {
    let root =
        std::env::temp_dir().join(format!("briarpatch-assigned-container-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("calls.php"),
        r"<?php namespace Shop;
use Domain\Rate as Price;
use function resolve as service;
function example() {
    $rate = app(Price::class);
    $rate->quote();
    ($rate)?->quote()->next();
    $rate->missing();
    $rate->hidden();
    $rate->quote(...);
}
class Caller {
    function run() {
        $rate = (service(Price::class));
        return $rate->QUOTE();
    }
}
function changed() { $x = app(Price::class); $x->quote(); $x = other(); }
function escape() { $x = app(Price::class); replace($x); $x->quote(); }
function branch($ok) { if ($ok) { $x = app(Price::class); } $x->quote(); }
function early() { $x->quote(); $x = app(Price::class); }
function aliasing() { $y =& $x; $x = app(Price::class); $x->quote(); }
function capture() { $x = app(Price::class); $f = function() use (&$x) {}; $x->quote(); }
function parameter($x) { $x = app(Price::class); $x->quote(); }
function unknown($type) { $x = app($type); $x->quote(); }
function computed($m) { $x = app(Price::class); $x->$m(); }
function overwrite($args) { $x = app(Price::class); extract($args); $x->quote(); }
function factory() { $x = \Custom\app(Price::class); $x->quote(); }
function nested() { $x = app(Price::class); return fn() => $x->quote(); }
function multiple() { $x = app(Price::class); $x = resolve(Price::class); $x->quote(); }
function unbound() { $x = app(Price::class); unset($x); $x->quote(); }
function exception() { $x = app(Price::class); try {} catch (\Exception $x) {} $x->quote(); }
function copy() { $x = app(Price::class); $other = $x; $other->quote(); }
function reference() { $x = app(Price::class); $alias =& $x; $x->quote(); }
$x = app(Price::class); $x->quote();
$f = function () { $x = app(Price::class); $x->quote(); };
",
    )
    .unwrap();
    fs::write(
        root.join("rate.php"),
        r"<?php namespace Domain;
class Rate { public function quote() {} private function hidden() {} public function next() {} }",
    )
    .unwrap();
    let plain = symbols(&root, 0);
    let review = review_json(&root, 0);
    fs::write(
        root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^12.0"}}"#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    let after = review_json(&root, 0);
    fs::write(
        root.join("shadow.php"),
        r"<?php namespace Shop; function app($id) {}",
    )
    .unwrap();
    let shadow = symbols(&root, 0);
    fs::write(root.join("shadow.php"), "<?php if (").unwrap();
    let broken = symbols(&root, 2);
    fs::remove_dir_all(&root).unwrap();
    let linked = |r: &serde_json::Value| {
        r["instance_calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c.get("container_candidate").is_some())
            .map(|c| c["line"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(linked(&report), [6, 7, 15]);
    assert_eq!(linked(&shadow), [15]);
    assert!(linked(&plain).is_empty() && linked(&broken).is_empty());
    assert_eq!(review["findings"], after["findings"]);
    for c in report["instance_calls"].as_array().unwrap() {
        assert_eq!(c["status"], "dynamic", "{c}");
        assert_eq!(c["receiver"]["kind"], "dynamic");
        if let Some(hint) = c.get("container_candidate") {
            assert_eq!(hint["requested"], r"Domain\Rate");
            assert_eq!(
                hint["helper"],
                if c["line"] == 15 { "resolve" } else { "app" }
            );
            assert_eq!(
                report["symbols"][hint["target"].as_u64().unwrap() as usize]["methods"]
                    [hint["method"].as_u64().unwrap() as usize]["name"],
                "quote"
            );
            assert!(c["name"].as_str().unwrap().eq_ignore_ascii_case("quote"));
        }
    }
}

#[test]
fn literal_ternary_methods_protect_both_names_without_choosing_a_target() {
    let root = std::env::temp_dir().join(format!("briarpatch-method-choices-{}", process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("choices.php"),
        r#"<?php
class Notice {
    function show($ok) { $this?->{($ok ? ('SuCcess') : "\x77arning")}(); }
    private function success() { $this->format(); }
    private function warning() {}
    private function format() {}
    private function spare() {}
}
trait Hooks {
    function dispatch($ok) { self::{$ok ? 'save' : 'skip'}(); }
}
class Worker {
    use Hooks;
    private static function save() {}
    private static function skip() {}
    private static function spare() {}
}
class Unknown {
    function show($ok,$name) { $this->{$ok ? 'success' : $name}(); }
    private function spare() {}
}
class Short {
    function show($name) { $this->{$name ?: 'success'}(); }
    private function spare() {}
}
class MixedDispatch {
    function show($ok,$name) { $this->{$ok ? 'a' : 'b'}(); $this->$name(); }
    private function spare() {}
}
class Reflective {
    function inspect($ok,$name) {
        (new ReflectionClass($this))->{$ok ? 'getMethod' : 'getProperty'}($name);
    }
    private function spare() {}
}
"#,
    )
    .unwrap();
    let r = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    let review = |ty: usize, m: usize| &r["symbols"][ty]["methods"][m]["private_review"];
    for m in [1, 2] {
        assert_eq!(review(0, m)["reason"], "possible_name");
    }
    assert_eq!(review(0, 3)["reason"], "uncertain_caller");
    assert_eq!(review(0, 4)["status"], "no_reference_found");
    for m in [0, 1] {
        assert_eq!(review(2, m)["reason"], "trait_use");
    }
    assert_eq!(review(2, 2)["status"], "no_reference_found");
    for ty in [3, 4, 5, 6] {
        assert_eq!(review(ty, 1)["reason"], "dynamic_dispatch");
    }
    let call = &r["instance_calls"][0];
    assert_eq!(
        call["possible_names"],
        serde_json::json!(["SuCcess", "warning"])
    );
    assert_eq!(call["line"], 3);
    assert_eq!(call["status"], "dynamic");
    assert!(call["name"].is_null() && call.get("target").is_none());
    assert_eq!(
        r["static_calls"][0]["possible_names"],
        serde_json::json!(["save", "skip"])
    );
    for i in [2, 3, 5] {
        assert!(r["instance_calls"][i].get("possible_names").is_none());
    }
}

#[test]
fn literal_foreach_dispatch_is_local_to_a_stable_loop_variable() {
    let root = std::env::temp_dir().join(format!("briarpatch-loop-methods-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let file = root.join("loop.php");
    fs::write(
        &file,
        r#"<?php
class Notice {
    function run() {
        foreach (['save', "Sk\x69p", 'cancel'] as $action) {
            $this?->{$action}();
            self::$action();
        }
    }
    private function save() { $this->format(); }
    private function skip() {}
    private function cancel() {}
    private function format() {}
    private function spare() {}
}
"#,
    )
    .unwrap();
    let report = symbols(&root, 0);
    let mut cases = String::from("<?php class Other { private function spare() {} ");
    for (i, body) in [
        "foreach (['save', $unknown] as $m) { $this->$m(); }",
        "foreach (['save', 'skip'] as &$m) { $this->$m(); }",
        "foreach (['save', 'skip'] as $m) { $this->$m(); $m = other(); }",
        "foreach (['save', 'skip'] as $m) { replace($m); $this->$m(); }",
        "$alias =& $m; foreach (['save', 'skip'] as $m) { $this->$m(); }",
        "foreach (['save', 'skip'] as $m) { $f = function () use (&$m) {}; $this->$m(); }",
        "foreach (['save', 'skip'] as $m) {} $this->$m();",
        "foreach (['save', 'skip'] as $m) { foreach ($values as $m) {} $this->$m(); }",
        "foreach (['save', ...$rest] as $m) { $this->$m(); }",
        "foreach (['save', 'skip'] as $m) { extract($args); $this->$m(); }",
        "foreach (['save', 'skip'] as $m) { $f = fn() => $this->$m(); }",
        "foreach (['save', 'skip'] as $m) { $this->outer($m)->$m(); }",
        "foreach (['key'=>'save'] as $m) { $this->$m(); }",
        "foreach (['save','skip'] as $key => $m) { $this->$m(); }",
        "foreach (['save','bad-name'] as $m) { $this->$m(); }",
        "foreach (['save','skip'] as $m) { $this->$m(); } $this->$m();",
    ]
    .iter()
    .enumerate()
    {
        cases.push_str(&format!("function example{i}() {{ {body} }}\n"));
    }
    cases.push('}');
    fs::write(&file, cases).unwrap();
    let uncertain = symbols(&root, 0);
    fs::remove_dir_all(&root).unwrap();
    for (key, line) in [("instance_calls", 5), ("static_calls", 6)] {
        let c = &report[key][0];
        assert_eq!(
            c["possible_names"],
            serde_json::json!(["save", "Skip", "cancel"]),
            "{c}"
        );
        assert_eq!(c["line"], line);
        assert!(c["name"].is_null() && c.get("target").is_none());
        assert_eq!(c["status"], "dynamic");
    }
    let review = |m: usize| &report["symbols"][0]["methods"][m]["private_review"];
    for m in 1..=3 {
        assert_eq!(review(m)["reason"], "possible_name");
    }
    assert_eq!(review(4)["reason"], "uncertain_caller");
    assert_eq!(review(5)["status"], "no_reference_found");
    let calls = uncertain["instance_calls"].as_array().unwrap();
    assert_eq!(calls.iter().filter(|c| c["name"].is_null()).count(), 17);
    for c in calls {
        assert!(c.get("possible_names").is_none(), "{c}");
    }
    assert_eq!(
        uncertain["symbols"][0]["methods"][0]["private_review"]["reason"],
        "dynamic_dispatch"
    );
}
