"""Run the agent guide's commands and report reader against a temporary Git project."""

import json
from pathlib import Path
import re
import shlex
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest


GUIDE = Path("docs/agents.md").read_text(encoding="utf-8")
SECTION = GUIDE.split("## Verify a refactor\n", 1)[1].split("\n## ", 1)[0]
BEFORE, AFTER = re.findall(r"```sh\n(.*?)\n```", SECTION, re.DOTALL)
AUDIT, RECHECK = AFTER.splitlines()
READER, = re.findall(r"```python\n(.*?)\n```", GUIDE, re.DOTALL)
BINARY = Path("target/debug/briarpatch").resolve()


class RefactorGuide(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.source = self.root / "access.php"
        (self.root / "briarpatch.toml").write_text("max_cognitive_complexity = 2\n")

    def commit(self, source):
        self.source.write_text(source)
        for args in (["init", "-q"], ["add", "."], ["commit", "-qm", "before"]):
            subprocess.run(
                ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                 "-c", "commit.gpgsign=false", *args],
                cwd=self.root, check=True,
            )

    def report(self, command, expected=0):
        name, *args = shlex.split(command)
        self.assertEqual(name, "briarpatch")
        result = subprocess.run([BINARY, *args], cwd=self.root, capture_output=True)
        self.assertEqual(result.returncode, expected, result)
        return json.loads(result.stdout)

    def test_refactor_and_verify(self):
        self.commit("""<?php
function allowed($member, $active) {
    if ($member) {
        if ($active) return true;
    }
    return false;
}
allowed(true, false);
""")
        before = self.report(BEFORE)
        self.assertEqual(before["selection"]["top"], 5)
        index = before["priorities"][0]["findings"][0]
        self.assertEqual(before["findings"][index]["symbol"], "allowed")
        reader = subprocess.run(
            [sys.executable, "-c", READER], cwd=self.root, input=json.dumps(before),
            text=True, capture_output=True, check=True,
        )
        self.assertIn("access.php 2 cognitive-complexity 3 2", reader.stdout)

        # Moving the same complexity to a new helper still fails the audit.
        self.source.write_text(self.source.read_text().replace(
            "function allowed($member, $active) {",
            "function allowed($member, $active) { return helper($member, $active); }\n"
            "function helper($member, $active) {",
        ))
        mixed = self.report(AUDIT, 1)
        self.assertEqual(mixed["audit"]["improvements"][0]["symbol"], "allowed")
        self.assertEqual(mixed["findings"][0]["symbol"], "helper")

        self.source.write_text("""<?php
function allowed($member, $active) {
    if (!$member) return false;
    if (!$active) return false;
    return true;
}
allowed(true, false);
""")
        passed = self.report(AUDIT)
        improvement, = passed["audit"]["improvements"]
        self.assertEqual(improvement["symbol"], "allowed")
        self.assertEqual(improvement["previous_score"], 3)
        self.assertEqual(improvement["score"], 2)
        self.assertTrue(improvement["resolved"])
        self.assertEqual(passed["findings"], [])
        self.assertEqual(self.report(RECHECK)["priorities"], [])

        self.source.write_text("<?php if (")
        self.assertEqual(self.report(AUDIT, 2)["status"], "incomplete")

    def test_edited_closure_keeps_its_score_at_the_same_site(self):
        self.commit("<?php function check() { return function ($a, $b, $c) {"
                    "if ($a) { if ($b) { if ($c) run(); } } }; }")
        before = self.report(BEFORE)
        self.assertEqual(before["findings"][0]["score"], 6)
        self.source.write_text("""<?php function check() { return function ($a, $b, $c) {
    if (!$a) return;
    if (!$b) return;
    if ($c) run();
}; }""")
        audit = self.report(AUDIT)
        improvement, = audit["audit"]["improvements"]
        self.assertEqual(improvement["previous_score"], 6)
        self.assertEqual(improvement["score"], 3)
        self.assertFalse(improvement["resolved"])
        self.assertEqual(audit["baseline"]["stale"], [])

        # Changing the enclosing code removes the evidence for a match.
        self.source.write_text(self.source.read_text().replace("return function", "yield function"))
        unmatched = self.report(AUDIT, 1)
        self.assertEqual(unmatched["baseline"]["stale"][0]["score"], 6)
        self.assertNotIn("previous_score", unmatched["findings"][0])
        self.assertEqual(unmatched["audit"]["improvements"], [])


if __name__ == "__main__":
    unittest.main()
