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
    assert_eq!(c.unresolved_calls, BTreeSet::from(["ord".into()]));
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
        assert!(found[0].unresolved_calls.is_empty());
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
        found[0].unresolved_calls,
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
    use crate::{
        engine::{Config, Evidence},
        parser::branches,
    };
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
    let StmtKind::Function(f) = &parsed.program.stmts[0].kind else {
        panic!()
    };
    let Evidence::Cognitive(decisions) = &findings[0].evidence else {
        panic!()
    };
    assert_eq!(find(text.as_bytes()).len(), 3);
    let found = discover(f.body, &map, &f.params, f.by_ref, decisions).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].output, "nested");
    assert!(
        discover(f.body, &map, &f.params, f.by_ref, &[])
            .unwrap()
            .is_empty()
    );
}
