"""Small offline checks for the benchmark's independent boundary labels."""

from pathlib import Path
import tempfile
import unittest

from evaluate import boundaries, summarize


class BoundaryTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.line = '<?php /* é */ function &a() { $f = fn() => "{$x}"; return $x; }function b() {}'
        (self.root / "Tests").mkdir()
        for path in ["a.php", "Tests/b.php"]:
            (self.root / path).write_text(self.line, encoding="utf-8")

    def copy(self, text, path="a.php"):
        start = self.line.encode().index(text.encode()) + 1
        return dict(
            path=path, line=1, column=start, end_line=1, end_column=start + len(text.encode())
        )

    def test_half_open_byte_columns(self):
        classify = boundaries(self.root, [{"evidence": [self.copy("return")]}])
        self.assertEqual(classify(self.copy("return $x; }")), "inside")
        self.assertEqual(classify(self.copy("}function")), "crossing")
        self.assertEqual(classify(self.copy("*/ function")), "edge")
        self.assertEqual(classify(self.copy("é")), "outside")

    def test_one_crossing_copy_counts_the_group_once(self):
        copies = [self.copy("return"), self.copy("}function", "Tests/b.php")]
        counts, _ = summarize(self.root, [{"rule": "duplication", "evidence": copies}])
        self.assertEqual(counts["crossing_mixed"], 1)
        self.assertEqual(counts["inside"], 0)
        self.assertEqual(counts["copies"], 2)


if __name__ == "__main__":
    unittest.main()
