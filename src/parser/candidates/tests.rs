use super::*;
use crate::parser::{Analysis, Parser, source};

fn find(bytes: &[u8]) -> Vec<Candidate> {
    search(bytes).unwrap()
}

fn search(bytes: &[u8]) -> Result<Vec<Candidate>, SearchLimit> {
    let (source, expansions) = source::prepare(bytes).unwrap_or_else(|e| panic!("{}", e.message));
    let mut parser = Parser::new(Analysis::Parse);
    let parsed = parser.context.reparse(&source);
    assert!(parsed.errors.is_empty() && !parsed.errors_truncated);
    let StmtKind::Function(f) = &parsed.program.stmts[0].kind else {
        panic!()
    };
    let map = SourceMap {
        parser: parsed.source_map,
        expansions,
    };
    calculations(f.body, &map, &f.params, f.by_ref)
}

#[test]
fn finds_a_local_calculation_without_absorbing_the_loop() {
    let found = find(
        br"<?php function run($rows) {
    foreach ($rows as $row) {
        $n = ord($row[1]);
        $result = match ($row[0]) {
            1 => $n ? 'on' : 'off',
            default => null,
        };
        $out[] = $result;
    }
    return $out;
}",
    );
    let [c] = found.as_slice() else {
        panic!("{found:?}")
    };
    assert_eq!(c.range, (3, 9)..(7, 11));
    assert_eq!(c.inputs, BTreeSet::from(["row".into()]));
    assert_eq!(c.output, "result");
    assert_eq!(c.calls, BTreeSet::from(["ord".into()]));
}

#[test]
fn separate_ternaries_and_unused_results_are_not_candidates() {
    assert!(
        find(
            br"<?php function run($a,$b) {
        $x = [$a ? 1 : 0, $b ? 1 : 0];
        $y = $a ? ($b ? 1 : 2) : 3;
        $y = 0;
        return [$x,$y];
    }"
        )
        .is_empty()
    );
}

#[test]
fn keeps_shared_or_unrelated_temporaries_in_the_caller() {
    for prev in ["$n = $row[1];", "$n = $other;", "$unused = $row[1];"] {
        let source = format!(
            "<?php function run($row,$other,$n) {{
            {prev}
            $x = $row[0] ? ($n ? 1 : 2) : 3;
            return [$x,$n];
        }}"
        );
        let found = find(source.as_bytes());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].range.start.0, 3);
        assert_eq!(found[0].inputs, BTreeSet::from(["row".into(), "n".into()]));
        assert!(found[0].calls.is_empty());
    }
}

#[test]
fn reports_each_call_for_review_and_maps_original_byte_columns() {
    let source = b"<?php function run($a) { /* \xff */ $x = match(true) { 1 => strlen($a) ? substr($a,0,1) : null, default => null }; return $x; }";
    let found = find(source);
    assert_eq!(found.len(), 1);
    let offset = |s: &[u8]| source.windows(s.len()).position(|w| w == s).unwrap() as u32 + 1;
    assert_eq!(
        found[0].range,
        (1, offset(b"$x"))..(1, offset(b"; return") + 1)
    );
    assert_eq!(
        found[0].calls,
        BTreeSet::from(["strlen".into(), "substr".into()])
    );
}

#[test]
fn rejects_mutation_dynamic_scope_and_nonlocal_exits() {
    for arm in [
        "$b++",
        "++$b",
        "($b = 3)",
        "$this->value",
        "$obj->value",
        "$fn()",
        "$$name",
        "throw $error",
        "exit(1)",
        "(yield 1)",
        "__METHOD__",
        "$x",
        "$_POST['key']",
        "[&$b]",
    ] {
        let source = format!(
            "<?php function run($a,$b) {{
            $x = $a ? ($b ? {arm} : 2) : 3;
            return $x;
        }}"
        );
        assert!(find(source.as_bytes()).is_empty(), "{arm}");
    }
}

#[test]
fn does_not_treat_an_alias_or_loop_accumulator_as_a_helper_result() {
    for signature in ["run(&$a,$b)", "&run($a,$b)"] {
        let source =
            format!("<?php function {signature} {{ $x = $a ? ($b ? 1 : 2) : 3; return $x; }}");
        assert!(find(source.as_bytes()).is_empty());
    }
    assert!(
        find(
            br"<?php function run($a, $b) {
        $alias =& $x;
        $x = $a ? ($b ? 1 : 2) : 3;
        return $x;
    }"
        )
        .is_empty()
    );
    assert!(
        find(
            br"<?php function run($a, $b) {
        while ($x) {
            $x = $a ? ($b ? 1 : 2) : 3;
            consume($x);
        }
    }"
        )
        .is_empty()
    );
}

#[test]
fn does_not_borrow_statements_from_nested_callables() {
    assert!(
        find(
            br"<?php function run() {
        return function ($a,$b) {
            $x = $a ? ($b ? 1 : 2) : 3;
            return $x;
        };
    }"
        )
        .is_empty()
    );
}

#[test]
fn hidden_reads_of_a_temporary_block_extraction() {
    assert!(
        find(
            br"<?php function run($row) {
        $n = $row[1];
        $x = $row[0] ? ($n ? 1 : 2) : 3;
        return [$x, \COMPACT('n')];
    }"
        )
        .is_empty()
    );
}

#[test]
fn exceeding_the_budget_never_returns_a_partial_list() {
    let source = |n| {
        format!(
            "<?php function run($a,$b) {{ {} }}",
            "$x = $a ? ($b ? 1 : 2) : 3; consume($x);".repeat(n)
        )
    };
    assert_eq!(find(source(MAX_CHECKS).as_bytes()).len(), MAX_CHECKS);
    assert!(search(source(MAX_CHECKS + 1).as_bytes()).is_err());
}

#[test]
fn discovery_requires_nesting_that_would_disappear_in_a_helper() {
    let text = r"<?php function run($a,$b) {
        $flat = $a ? ($b ? 1 : 2) : 3;
        try {
            $alsoFlat = $a ? ($b ? 1 : 2) : 3;
            consume($alsoFlat);
        } finally {}
        if ($a) {
            $nested = $a ? ($b ? 1 : 2) : 3;
            consume($nested);
        }
        return $flat;
    }";
    assert_eq!(find(text.as_bytes()).len(), 3);
    let found = projections(text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].candidate.output, "nested");
}

fn projections(text: &str) -> Vec<Projection> {
    inspect(text, false)
}

fn screened(text: &str) -> Vec<Projection> {
    inspect(text, true)
}

fn inspect(text: &str, screen: bool) -> Vec<Projection> {
    use crate::{
        engine::{Config, Evidence},
        parser::branches,
    };
    let config: Config = toml::from_str("max_cognitive_complexity = 0").unwrap();
    let mut parser = Parser::new(Analysis::Parse);
    let parsed = parser.context.reparse(text);
    assert!(parsed.errors.is_empty() && !parsed.errors_truncated);
    let map = SourceMap {
        parser: parsed.source_map,
        expansions: Default::default(),
    };
    let (findings, _, _) = branches::check(
        &parsed.program,
        &map,
        &config,
        text,
        None,
        &mut Default::default(),
        None,
    )
    .unwrap_or_else(|e| panic!("{}", e.message));
    let mut names = php_ast::resolve::NameResolver::new();
    let f = parsed
        .program
        .stmts
        .iter()
        .find_map(|s| {
            names.observe_stmt(s);
            if let StmtKind::Function(f) = &s.kind {
                Some(f)
            } else {
                None
            }
        })
        .unwrap();
    let Evidence::Cognitive(decisions) = &findings[0].evidence else {
        panic!()
    };
    assert!(
        discover(f.body, &map, &f.params, f.by_ref, &[], &names)
            .unwrap()
            .is_empty()
    );
    if screen {
        discover(f.body, &map, &f.params, f.by_ref, decisions, &names).unwrap()
    } else {
        projected(f.body, &map, &f.params, f.by_ref, decisions).unwrap()
    }
}

#[test]
fn skips_a_recursive_call_whose_score_would_change_when_moved() {
    let source = r"<?php function run($a,$b) {
        if ($a) {
            $result = $b ? ($a > 1 ? run($a-1,$b) : 1) : 2;
            return $result;
        }
        return 0;
    }";
    assert_eq!(find(source.as_bytes()).len(), 1);
    assert!(projections(source).is_empty());
}

fn scores(text: &str) -> Vec<u64> {
    let config = toml::from_str("max_cognitive_complexity = 0").unwrap();
    let mut parser = Parser::new(Analysis::Check(&config, None));
    parser
        .parse(text.as_bytes())
        .unwrap_or_else(|e| panic!("{}", e.message))
        .findings
        .into_iter()
        .filter(|f| f.rule == "cognitive-complexity")
        .map(|f| f.score)
        .collect()
}

#[test]
fn projection_matches_rescoring_a_two_statement_extraction() {
    let original = r"<?php function run($rows) {
        if ($rows) {
            foreach ($rows as $row) {
                $n = $row[0] ? 1 : 2;
                $x = match ($row[1]) {
                    1 => $n && $row[2] || $row[3] ? 3 : 4,
                    default => $n ? 5 : 6,
                };
                consume($x);
            }
        }
    }";
    let extracted = r"<?php function run($rows) {
        if ($rows) {
            foreach ($rows as $row) {
                $x = compute($row);
                consume($x);
            }
        }
    }
    function compute($row) {
        $n = $row[0] ? 1 : 2;
        return match ($row[1]) {
            1 => $n && $row[2] || $row[3] ? 3 : 4,
            default => $n ? 5 : 6,
        };
    }";
    let found = projections(original);
    let [p] = found.as_slice() else {
        panic!("{found:?}")
    };
    // Caller keeps if +1 and foreach +2. The helper keeps +1 for each
    // top-level decision, two nested branches at +2 and two logical runs.
    assert_eq!((p.before, p.caller, p.helper, p.saved), (19, 3, 8, 8));
    assert_eq!(scores(original), [p.before]);
    assert_eq!(scores(extracted), [p.caller, p.helper]);
}

#[test]
fn same_line_projections_are_independent_and_use_byte_columns() {
    let text = r"<?php function run($a,$b) {
        if ($a) {
            $x = $a ? ($b ? 1 : 2) : 3; $y = $b ? ($a ? 4 : 5) : 6;
            return [$x,$y];
        }
    }";
    let found = projections(text);
    assert_eq!(found.len(), 2);
    for p in found {
        assert_eq!((p.before, p.caller, p.helper, p.saved), (11, 6, 3, 2));
    }
}

#[test]
fn only_surrounding_nesting_changes_with_extraction_depth() {
    // Four branches lose depth. The logical run always contributes one point.
    let expression = "match ($a) { 1 => $b && ($a ? 1 : 2), default => $a ? ($b ? 3 : 4) : 5 }";
    for depth in 1..=5 {
        let caller = |rhs: &str| {
            format!(
                "<?php function run($a,$b) {{ {} $x = {rhs}; consume($x); {} }}",
                "if ($a) {".repeat(depth),
                "}".repeat(depth)
            )
        };
        let original = caller(expression);
        let extracted = format!(
            "{} function compute($a,$b) {{ return {expression}; }}",
            caller("compute($a,$b)")
        );
        let found = projections(&original);
        let [p] = found.as_slice() else {
            panic!("{found:?}")
        };
        assert_eq!(scores(&original), [p.before]);
        assert_eq!(scores(&extracted), [p.caller, p.helper]);
        assert_eq!(p.saved, 4 * depth as u64);
        assert_eq!(p.helper, 9);
    }
}

#[test]
fn function_resolution_requires_an_exact_supported_target() {
    for (prefix, call, expected) in [
        ("", "strlen($text)", 1),
        ("namespace Demo;", "strlen($text)", 0),
        ("namespace Demo;", r"\StrLen($text)", 1),
        (
            "namespace Demo; use function strlen as length;",
            "length($text)",
            1,
        ),
        (
            "namespace Demo; use function Other\\change as strlen;",
            "strlen($text)",
            0,
        ),
        ("", "sort($text)", 0),
        ("", "strlen($text, 2)", 0),
        ("", "strlen(string: $text)", 0),
    ] {
        let source = format!(
            "<?php {prefix} function run(string $text, bool $ok) {{
            if ($ok) {{
                $result = $ok ? ({call} ? 1 : 2) : 0;
                return $result;
            }}
        }}"
        );
        assert_eq!(screened(&source).len(), expected, "{prefix} {call}");
    }
}

#[test]
fn do_not_eagerly_read_an_unavailable_or_mutable_input() {
    for (signature, prelude, expected) in [
        ("bool $ok, int $n", "", 1),
        ("bool $ok", "if ($ok) { $n = 1; }", 0),
        ("bool $ok, int $n", "$n = other();", 0),
        ("bool $ok, int $n", "modify($n);", 0),
        ("bool $ok, mixed $n", "", 0),
        ("bool $ok, int ...$n", "", 0),
    ] {
        let source = format!(
            "<?php function run({signature}) {{
            {prelude}
            if (ready()) {{
                $result = $ok ? ($n ? 1 : 2) : 0;
                return $result;
            }}
        }}"
        );
        assert_eq!(screened(&source).len(), expected, "{signature} {prelude}");
    }
}

#[test]
fn checks_calls_in_the_producer_and_preserves_a_temporary_used_elsewhere() {
    for (prelude, producer, expected) in [
        ("", r"\strlen($text)", 1),
        ("", "change($text)", 0),
        ("$n = other();", r"\strlen($text)", 0),
        ("", r"\strlen($text[0])", 0),
    ] {
        let source = format!(
            r"<?php namespace Example;
            function run(string $text) {{
                {prelude}
                if ($text) {{
                    $n = {producer};
                    $x = $text ? ($n ? 1 : 2) : 0;
                    return $x;
                }}
            }}"
        );
        let raw = projections(&source);
        assert_eq!(raw.len(), 1);
        assert_eq!(raw[0].candidate.temporary.as_deref(), Some("n"));
        assert_eq!(screened(&source).len(), expected, "{prelude} {producer}");
    }
}

#[test]
fn a_later_loop_write_can_change_the_next_iterations_input() {
    for (update, expected) in [("", 1), ("$text = lookup();", 0), ("update($text);", 0)] {
        let source = format!(
            r"<?php function run(string $text, bool $ok) {{
            while (active()) {{
                $result = $ok ? (strlen($text) ? 1 : 2) : 0;
                consume($result);
                {update}
            }}
        }}"
        );
        assert_eq!(screened(&source).len(), expected, "{update}");
    }
}

#[test]
fn imported_symbol_table_functions_can_observe_a_removed_temporary() {
    let source = r"<?php namespace Example;
        use function compact as gather;
        function run(string $text) {
            if ($text) {
                $n = \strlen($text);
                $x = $text ? ($n ? 1 : 2) : 0;
                return [$x, gather('n')];
            }
        }";
    assert_eq!(projections(source).len(), 1);
    assert!(screened(source).is_empty());
}
