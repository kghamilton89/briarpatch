const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

test('nested projects keep annotations separate from advisory reviews and fail incomplete scans', t => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'briarpatch-action-'));
  t.after(() => fs.rmSync(temp, { recursive: true, force: true }));
  const workspace = path.join(temp, 'checkout');
  const project = path.join(workspace, 'php app');
  fs.mkdirSync(project, { recursive: true });
  fs.writeFileSync(path.join(project, 'briarpatch.toml'), 'max_parameters = 0');
  fs.writeFileSync(path.join(project, 'a%,:\n::warning::b.php'), '<?php function f($x) {}');

  const worker = path.join(project, 'Worker.php');
  const brokenCall = '<?php class Worker { function run() { self::oldName(); } }';
  fs.writeFileSync(worker, brokenCall);

  function check(reportOnly, expected, review = false) {
    const summary = path.join(temp, 'summary');
    fs.writeFileSync(summary, '');
    const output = path.join(temp, 'output');
    fs.writeFileSync(output, '');
    const result = spawnSync(process.execPath, [path.join(__dirname, '../scripts/action.cjs')], {
      cwd: workspace,
      encoding: 'utf8',
      env: {
        ...process.env, RUNNER_TEMP: temp, GITHUB_WORKSPACE: workspace, GITHUB_OUTPUT: output,
        GITHUB_STEP_SUMMARY: summary, INPUT_REVIEW: String(review),
        INPUT_PATH: 'php app', 'INPUT_REPORT-ONLY': String(reportOnly), INPUT_BASELINE: 'false',
      },
    });
    assert.equal(result.status, expected, result.stderr);
    const outputs = fs.readFileSync(output, 'utf8');
    const report = JSON.parse(fs.readFileSync(outputs.match(/^report=(.+)$/m)[1], 'utf8'));
    assert.ok(outputs.startsWith(`status=${report.status}\nfindings=1\nerrors=${report.errors.length}\n`));
    return {
      annotations: result.stdout.split('\n').filter(line => line.startsWith('::')),
      preview: fs.readFileSync(summary, 'utf8'),
      reviewJson: outputs.match(/^review-json=(.+)$/m)?.[1],
      reviewFindings: outputs.match(/^review-findings=(.*)$/m)?.[1],
      reviewFile: outputs.match(/^review-report=(.+)$/m)?.[1],
      reviewStatus: outputs.match(/^review-status=(.+)$/m)?.[1],
    };
  }

  const location = 'file=php app/a%25%2C%3A%0A%3A%3Awarning%3A%3Ab.php,line=1';
  const violation = `title=Briarpatch,${location}::parameters in f scored 1 (limit 0)`;
  const normal = check(false, 1);
  assert.deepEqual(normal.annotations, ['::error ' + violation]);
  assert.equal(normal.preview, '');
  assert.equal(normal.reviewFile, undefined);
  assert.equal(normal.reviewJson, undefined);
  assert.equal(normal.reviewFindings, undefined);
  assert.equal(normal.reviewStatus, undefined);
  assert.deepEqual(check(true, 0).annotations, ['::warning ' + violation]);

  const advisory = check(true, 0, true);
  assert.deepEqual(advisory.annotations, ['::warning ' + violation]);
  assert.equal(advisory.reviewStatus, 'complete');
  const json = JSON.parse(fs.readFileSync(advisory.reviewJson, 'utf8'));
  assert.equal(json.status, 'complete');
  assert.equal(advisory.reviewFindings, '2');
  assert.equal(json.coverage.functions.candidates, 1);
  assert.equal(json.coverage.unreviewed.public_methods, 1);
  assert.match(advisory.preview, /Unused-code review/);
  assert.deepEqual(json.findings.map(item => item.name), ['oldName', 'f']);
  assert.equal(json.findings[1].path, 'a%,:\n::warning::b.php');
  assert.match(advisory.preview, /^    Worker\.php:1:\d+: No declaration found for Worker::oldName/m);
  assert.match(fs.readFileSync(advisory.reviewFile, 'utf8'), /f\(\) — No recognised reference/);
  assert.match(advisory.preview, /^    a%,:.*::warning::b\.php:1:16: f\(\)/m);
  const enforced = check(false, 1, true);
  assert.deepEqual(enforced.annotations, normal.annotations);
  assert.equal(enforced.preview, advisory.preview);

  fs.writeFileSync(worker, '<?php f(1);');
  const clean = check(true, 0, true);
  assert.equal(clean.reviewStatus, 'complete');
  assert.equal(clean.reviewFindings, '0');
  fs.writeFileSync(worker, brokenCall);

  // Check and advisory review must use identical project exclusions.
  const stubs = path.join(project, 'stubs');
  fs.mkdirSync(stubs);
  fs.writeFileSync(path.join(stubs, 'broken.php'), '<?php if (');
  fs.appendFileSync(path.join(project, 'briarpatch.toml'), '\nexclude = ["stubs"]\n');
  const scoped = check(false, 1, true);
  assert.deepEqual(scoped.annotations, normal.annotations);
  assert.deepEqual(JSON.parse(fs.readFileSync(scoped.reviewJson, 'utf8')).excluded, ['stubs']);

  // Only symbol analysis needs Composer metadata.
  fs.writeFileSync(path.join(project, 'composer.json'), '{');
  const partial = check(true, 2, true);
  assert.match(partial.annotations.at(-1), /^::error .*review/i);
  assert.equal(partial.reviewStatus, 'incomplete');
  assert.equal(partial.reviewFindings, undefined);
  const incomplete = JSON.parse(fs.readFileSync(partial.reviewJson, 'utf8'));
  assert.equal(incomplete.status, 'incomplete');
  assert.equal(incomplete.coverage, null);
  assert.deepEqual(incomplete.findings, []);
  assert.equal(incomplete.errors[0].path, 'composer.json');
  assert.match(partial.preview, /review withheld/);
  assert.match(partial.preview, /composer\.json/);
  assert.doesNotMatch(partial.preview, /f\(\)/);

  fs.writeFileSync(path.join(project, 'broken.php'), '<?php function (');
  const broken = check(true, 2, true);
  assert.match(broken.annotations[0], /^::error title=Briarpatch,file=php app\/broken\.php,line=1::/);
  assert.equal(broken.annotations[1], '::warning ' + violation);
  assert.equal(broken.reviewFile, undefined);
  assert.equal(broken.reviewJson, undefined);
  assert.equal(broken.reviewFindings, undefined);
  assert.equal(broken.reviewStatus, undefined);
});
