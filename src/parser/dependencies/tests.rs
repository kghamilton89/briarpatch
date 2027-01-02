use super::*;
use crate::parser::{Analysis, Parser};

fn scan(before: &str, selection: &str, after: &str) -> Option<Dependencies> {
    let source = format!("<?php function example() {{ {before} {selection} {after} }}");
    let start = "<?php function example() { ".len() + before.len() + 1;
    let mut parser = Parser::new(Analysis::Parse);
    let parsed = parser.context.reparse(&source);
    assert!(parsed.errors.is_empty() && !parsed.errors_truncated);
    let StmtKind::Function(function) = &parsed.program.stmts[0].kind else {
        panic!()
    };
    analyze(
        function.body,
        start as u32..(start + selection.len()) as u32,
    )
}

fn names<const N: usize>(items: [&str; N]) -> Names {
    items.into_iter().map(String::from).collect()
}

#[test]
fn isolates_a_calculation_inside_a_loop() {
    let d = scan(
        "while ($more) {",
        "$value = $row[1]; $choice = match ($row[0]) { 1 => $value ? $a : $b, default => null };",
        "if ($choice) { $list[] = $choice; } }",
    )
    .unwrap();
    assert_eq!(d.reads, names(["row", "value", "a", "b"]));
    assert_eq!(d.inputs, names(["row", "a", "b"]));
    assert_eq!(d.writes, names(["value", "choice"]));
    assert_eq!(d.read_after, names(["choice"]));
    assert!(d.loop_carried.is_empty() && d.flow.is_empty() && d.unknown.is_empty());
}

#[test]
fn updates_and_append_targets_cross_iterations() {
    let d = scan(
        "while ($at < $limit) {",
        "$at += $width; $out[$key][] = $data[$at]; ++$n; $i++;",
        "} return $out;",
    )
    .unwrap();
    assert_eq!(
        d.inputs,
        names(["at", "width", "out", "key", "data", "n", "i"])
    );
    assert_eq!(d.writes, names(["at", "out", "n", "i"]));
    assert_eq!(d.read_after, names(["out"]));
    assert_eq!(d.loop_carried, names(["at", "out", "n", "i"]));
}

#[test]
fn conditional_writes_do_not_hide_inputs() {
    let d = scan(
        "",
        "if ($flag) { $v = $x; } $result = $v;",
        "return $result;",
    )
    .unwrap();
    assert_eq!(d.inputs, names(["flag", "x", "v"]));
    assert_eq!(d.read_after, names(["result"]));
    let d = scan("", "$v = $v + 1; $copy = $v;", "$copy = 0;").unwrap();
    assert_eq!(d.inputs, names(["v"]));
    assert!(d.read_after.is_empty());
}

#[test]
fn identifies_control_that_leaves_the_selected_statements() {
    let loop_body = "while ($x) { if ($a) break; continue; }";
    assert!(scan("", loop_body, "").unwrap().flow.is_empty());
    let d = scan(
        "foreach ($rows as $row) {",
        "while ($x) { if ($a) break 2; continue; } if ($b) continue; if ($c) return; throw $err;",
        "}",
    )
    .unwrap();
    assert_eq!(
        d.flow,
        BTreeSet::from([
            Flow::OuterBreak,
            Flow::OuterContinue,
            Flow::Return,
            Flow::Throw
        ])
    );
    let d = scan("", "yield $v; $n = $x ?? throw $err; exit(1);", "").unwrap();
    assert_eq!(
        d.flow,
        BTreeSet::from([Flow::Yield, Flow::Throw, Flow::Exit])
    );
}

#[test]
fn nested_scopes_cannot_supply_parent_reads_writes_or_returns() {
    let d = scan(
        "",
        "$f = function () use (&$outer) { $v++; return $outer; }; $g = fn () => $secret;",
        "return $f;",
    )
    .unwrap();
    assert_eq!(d.unknown, BTreeSet::from([Unknown::NestedScope]));
    assert_eq!(d.writes, names(["f", "g"]));
    assert!(d.inputs.is_empty() && d.flow.is_empty());
    assert_eq!(d.read_after, names(["f"]));
}

#[test]
fn records_uncertain_dependencies_instead_of_assuming_purity() {
    let d = scan(
        "$alias =& $v;",
        "$this->field = change($v); $$name = 1;",
        "",
    )
    .unwrap();
    assert!(d.unknown.is_superset(&BTreeSet::from([
        Unknown::Alias,
        Unknown::NonLocal,
        Unknown::IndirectWrite,
        Unknown::DynamicScope,
        Unknown::Call
    ])));
}

#[test]
fn rejects_partial_statements_and_cross_block_ranges() {
    assert!(scan("", "$a = 1", ";").is_none());
    assert!(scan("if ($ok) {", "$a = 1; } $b = 2;", "").is_none());
    assert!(scan("", "", "").is_none());
}

#[test]
fn loop_locals_are_defined_only_within_their_scope() {
    let d = scan(
        "",
        "for ($i=0; $i<$n; $i++) { $tmp = $items[$i]; $out[] = $tmp; }",
        "return $out;",
    )
    .unwrap();
    assert_eq!(d.inputs, names(["n", "items", "out"]));
    let d = scan(
        "",
        "foreach ($items as $k => $v) { $out[$k] = $v; } $x = $v;",
        "",
    )
    .unwrap();
    assert_eq!(d.inputs, names(["items", "out", "v"]));
}

#[test]
fn condition_assignments_and_catch_bindings_are_local() {
    let d = scan(
        "",
        "while (($marker = nextMarker($in)) !== null) { $last = $marker; }",
        "return $last;",
    )
    .unwrap();
    assert_eq!(d.inputs, names(["in"]));
    assert_eq!(d.read_after, names(["last"]));
    let d = scan(
        "try {",
        "try { work(); } catch (First $e) { report($e); }",
        "} catch (Second $e) { report($e); }",
    )
    .unwrap();
    assert_eq!(d.writes, names(["e"]));
    assert!(d.inputs.is_empty() && d.read_after.is_empty());
    let d = scan("try { work(); } catch (First $e) {", "$error = $e;", "}").unwrap();
    assert_eq!(d.inputs, names(["e"]));
}

#[test]
fn later_direct_reassignment_replaces_the_selected_value() {
    let d = scan(
        "",
        "$a = 1; $b = 2;",
        "$a = 3; if ($x) { $b = 4; } return [$a,$b];",
    )
    .unwrap();
    assert_eq!(d.read_after, names(["b"]));
}

#[test]
fn distinguishes_conditional_outputs_from_replacements() {
    let d = scan(
        "$result = null;",
        "if ($ok) { [$result, $log] = $pair; } $count = 1;",
        "return [$result, $count];",
    )
    .unwrap();
    assert_eq!(d.read_after, names(["result", "count"]));
    assert_eq!(d.possibly_preserved, names(["result"]));
    assert_eq!(d.writes, names(["result", "log", "count"]));
    assert_eq!(d.inputs, names(["pair", "ok"]));
}
