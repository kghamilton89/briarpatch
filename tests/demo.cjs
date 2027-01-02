const assert = require("node:assert/strict");
const test = require("node:test");
const parseReport = require("../site/static/demo.js");
const sample = require("../site/static/demo.json");

function focused() {
  const report = structuredClone(sample);
  report.review.findings = [];
  report.selection = {top: 1, matching_groups: 3};
  report.priorities = [{
    findings: [1, 2],
    related_duplication: {finding: 3, copy: 0, other_copy: 1, other_finding: 0}
  }];
  report.findings[0].rule = "cognitive-complexity";
  report.findings.push({
    path: "Shipping.php", line: 4, rule: "duplication",
    evidence: [
      {type: "copy", path: "Shipping.php", line: 4},
      {type: "copy", path: "Checkout.php", line: 4}
    ]
  });
  return report;
}

test("the guided sample follows ranked groups, including review candidates", () => {
  const {groups} = parseReport(sample);
  assert.deepEqual(groups.map(g => g.title), ["shippingFee", "checkout", "legacyDiscount"]);
  assert.equal(groups[0].items.length, 2);
});

test("supporting findings do not inflate a focused queue", () => {
  const report = focused();
  const result = parseReport(report);
  assert.equal(result.groups.length, 1);
  assert.equal(result.groups[0].related.path, "Checkout.php");
  assert.match(result.focus, /Top 1 · 1 of 3/);
  report.priorities.push({findings: [0]}, {findings: [3], primary_copy: 1});
  delete report.selection;
  assert.equal(parseReport(report).groups[2].location, "Checkout.php:4");
});

test("reject broken links, duplicate groups and orphaned evidence", () => {
  for (const key of ["finding", "other_finding", "copy", "other_copy"]) {
    const report = focused();
    report.priorities[0].related_duplication[key] = 100;
    assert.throws(() => parseReport(report));
  }
  const report = focused();
  report.priorities.push(report.priorities[0]);
  assert.throws(() => parseReport(report));
  report.priorities.pop();
  delete report.priorities[0].related_duplication;
  assert.throws(() => parseReport(report));
});
