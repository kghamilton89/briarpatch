use crate::parsers::Evidence;

// Preorder and exact, end-exclusive byte ranges matter. Each expected
// substring occurs once, so a misplaced boundary or missing child is visible.
pub fn compare(mut parse: impl FnMut(&str, Option<&mut Evidence>) -> bool) {
    let mut valid = |case: &str, source: &str, labels: &[(&str, &str)]| {
        let expected: Vec<_> = labels
            .iter()
            .map(|&(kind, text)| {
                let start = source.find(text).unwrap();
                assert_eq!(source.rfind(text), Some(start));
                (kind, start..start + text.len())
            })
            .collect();
        let mut out = Evidence::default();
        let clean = parse(source, Some(&mut out));
        if clean && out.nodes == expected {
            println!("{case}: match");
        } else {
            println!("{case}: expected {expected:?}, got {out:?}");
        }
    };

    let flat = "function canPublish(bool $verified, bool $blocked): bool {
    if (!$verified) { return false; }
    if ($blocked) { return false; }
    return true;
}";
    valid(
        "flat",
        &format!("<?php\n{flat}"),
        &[
            ("function", flat),
            ("if", "if (!$verified) { return false; }"),
            ("if", "if ($blocked) { return false; }"),
        ],
    );

    let nested = "function canPublish(bool $verified, bool $blocked): bool {
    if ($verified) {
        if (!$blocked) { return true; }
    }
    return false;
}";
    valid(
        "nested",
        &format!("<?php\n{nested}"),
        &[
            ("function", nested),
            (
                "if",
                "if ($verified) {\n        if (!$blocked) { return true; }\n    }",
            ),
            ("if", "if (!$blocked) { return true; }"),
        ],
    );

    let method = "#[Example] public function label() { return 'café'; }";
    valid(
        "attributed trait method",
        &format!("<?php namespace A; trait T {{ {method} }}"),
        &[("method", method)],
    );
    let method = "public function run() { return fn($v) => match ($v) { default => 1 }; }";
    valid(
        "anonymous class",
        &format!("<?php $x = new class {{ {method} }};"),
        &[
            ("method", method),
            ("arrow", "fn($v) => match ($v) { default => 1 }"),
            ("match", "match ($v) { default => 1 }"),
        ],
    );
    valid(
        "mixed HTML, UTF-8 and CRLF",
        "<p>été</p>\r\n<?php $f = function () {\r\n    return 1;\r\n}; ?>",
        &[("closure", "function () {\r\n    return 1;\r\n}")],
    );
    valid(
        "PHP 8.4 property hook",
        "<?php class C { public int $n { get => 42; } }",
        &[],
    );
    valid("PHP 8.5 pipe", "<?php $s = ' abc ' |> trim(...);", &[]);

    let malformed = format!(
        "<?php\n{}",
        nested.replace("if (!$blocked)", "if (!$blocked")
    );
    for (case, source) in [
        ("missing parenthesis", malformed.as_str()),
        ("truncated", "<?php function cut() { if (true) {"),
        ("unsupported syntax", "<?php async function fetch() {}"),
        (
            "duplicate modifier",
            "<?php class C { public public function run() {} }",
        ),
    ] {
        let mut out = Evidence::default();
        let clean = parse(source, Some(&mut out));
        println!("{case}: clean={clean}, error ranges={:?}", out.errors);
    }
}
