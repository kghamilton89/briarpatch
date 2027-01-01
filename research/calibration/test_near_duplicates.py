"""Small positive and negative controls for the offline near-copy study."""

import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest


def scan(source, minimum=1):
    with TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "Example.php").write_text("<?php\n" + source)
        (root / "skip.blade.php").write_text("<?php invalid PHP")
        script = Path(__file__).with_name("near_duplicates.php")
        data = subprocess.check_output(["php", script, root, str(minimum)])
        return json.loads(data)


class NearDuplicates(unittest.TestCase):
    def test_exact_copies_only_appear_alongside_a_variant(self):
        source = """function a($x) { return trim($x); }
function b($x) { /* comment */ return trim($x); }
"""
        self.assertEqual(scan(source)["groups"], [])
        source += "function &c($y) { return trim($y); }"
        result = scan(source)
        self.assertEqual(result["files"], 1)
        self.assertEqual(result["bodies"], 3)
        group, = result["groups"]
        self.assertEqual(group["mode"], "variables")
        self.assertEqual([s["line"] for s in group["sites"]], [2, 3, 4])
        self.assertEqual(scan(source, 7)["bodies"], 0)

    def test_keep_relationships_operators_and_this(self):
        for left, right in [
            ("$a + $a", "$b + $c"),
            ("$a + $b", "$x - $y"),
            ("$this->name", "$other->name"),
            ("[1, 1]", "[2, 3]"),
        ]:
            with self.subTest(left=left, right=right):
                result = scan(f"class A {{ function a() {{ return {left}; }} function b() {{ return {right}; }} }}")
                self.assertEqual(result["groups"], [])

    def test_literal_and_identifier_buckets(self):
        result = scan("""interface I { public function get(); }
function a() { return load('a'); }
function b() { return load('b'); }
function c() { return save('a'); }
""")
        self.assertEqual(result["bodies"], 3)
        self.assertEqual([(g["mode"], len(g["sites"])) for g in result["groups"]],
                         [("literals", 2), ("names", 3)])

    def test_single_guard_and_second_edit(self):
        def probe(guard, tail):
            return scan(f"""
function a() {{ $x = get(1, 2); return put($x, 1); }}
function b() {{ $x = get(1, 2); {guard} return put($x, {tail}); }}
""")["groups"]

        guard = "if (!$x) { return null; }"
        group, = probe(guard, 1)
        self.assertEqual(group["mode"], "insertion")
        self.assertEqual(group["gap"], 10)
        self.assertEqual(probe(guard, 2), [])

    def test_nested_braces_and_no_execution(self):
        result = scan("""exit(99);
function a() {
    $f = function () { return 1; };
    return "{$f}";
}
function b() {
    $g = function () { return 1; };
    return "{$g}";
}
""")
        group, = result["groups"]
        self.assertEqual([(s["line"], s["end"]) for s in group["sites"]], [(3, 6), (7, 10)])


if __name__ == "__main__":
    unittest.main()
