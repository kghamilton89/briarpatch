const assert = require('node:assert/strict');
const { execFileSync, spawnSync } = require('node:child_process');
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

test('audit compares the tested merge with its first parent and reports every change', t => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'briarpatch-audit-'));
  t.after(() => fs.rmSync(temp, { recursive: true, force: true }));
  const workspace = path.join(temp, 'checkout');
  const project = path.join(workspace, 'php app');
  fs.mkdirSync(project, { recursive: true });
  const git = (...args) => execFileSync('git', [
    '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', '-c', 'commit.gpgsign=false', ...args,
  ], { cwd: workspace, encoding: 'utf8' }).trim();
  const file = path.join(project, 'methods.php');
  git('init', '-q', '-b', 'main');
  fs.writeFileSync(file, '<?php function kept($a, $b) {} function improved($a, $b) {}');
  fs.writeFileSync(path.join(project, 'briarpatch.toml'), 'max_parameters = 1');
  git('add', '.');
  git('commit', '-qm', 'base');
  const base = git('rev-parse', 'HEAD');
  git('checkout', '-qb', 'change');
  fs.writeFileSync(file, '<?php function kept($a, $b) {} function improved($a) {}');
  git('commit', '-qam', 'change');
  git('checkout', '-q', 'main');
  git('merge', '--no-ff', '-qm', 'test merge', 'change');
  const head = git('rev-parse', 'HEAD');

  function run(expected, inputs = {}) {
    const summary = path.join(temp, 'summary');
    const output = path.join(temp, 'output');
    fs.writeFileSync(summary, '');
    fs.writeFileSync(output, '');
    const result = spawnSync(process.execPath, [path.join(__dirname, '../scripts/action.cjs')], {
      cwd: workspace, encoding: 'utf8',
      env: {
        ...process.env, RUNNER_TEMP: temp, GITHUB_WORKSPACE: workspace,
        GITHUB_OUTPUT: output, GITHUB_STEP_SUMMARY: summary,
        GITHUB_EVENT_NAME: 'pull_request', GITHUB_REF: 'refs/pull/42/merge', GITHUB_SHA: head,
        INPUT_PATH: 'php app', INPUT_MODE: 'audit', INPUT_BASE: '', INPUT_BASELINE: 'false',
        INPUT_REVIEW: 'false', 'INPUT_REPORT-ONLY': 'true', ...inputs,
      },
    });
    assert.equal(result.status, expected, result.stdout + result.stderr);
    const outputs = fs.readFileSync(output, 'utf8');
    const report = outputs.match(/^report=(.+)$/m)?.[1];
    return { stdout: result.stdout, summary: fs.readFileSync(summary, 'utf8'), outputs,
      report: report && JSON.parse(fs.readFileSync(report, 'utf8')) };
  }

  const clean = run(0);
  assert.equal(clean.report.audit.base, base);
  assert.equal(clean.report.findings.length, 0);
  assert.match(clean.summary, /improved.*2 → 1.*resolved/);
  assert.doesNotMatch(clean.summary, /kept/);
  const shallow = path.join(temp, 'shallow');
  git('clone', '--quiet', '--depth=1', require('node:url').pathToFileURL(workspace).href, shallow);
  assert.match(run(2, { GITHUB_WORKSPACE: shallow }).stdout, /fetch-depth: 2/);
  assert.match(run(2, { GITHUB_SHA: base }).stdout, /merge/i);
  assert.match(run(2, { GITHUB_EVENT_NAME: 'push' }).stdout, /base/i);
  assert.match(run(2, { INPUT_BASELINE: 'true' }).stdout, /baseline/i);
  assert.match(run(2, { INPUT_MODE: 'other' }).stdout, /mode/i);
  assert.match(run(2, { INPUT_MODE: 'check', INPUT_BASE: base }).stdout, /base/i);
  assert.equal(run(2, { INPUT_BASE: 'missing-revision' }).report.status, 'incomplete');

  fs.writeFileSync(file, '<?php function kept($a, $b, $c) {} function improved($a) {}');
  const extra = path.join(project, 'more%,:\n## heading.php');
  fs.writeFileSync(extra, '<?php\n' + Array.from({ length: 12 }, (_, i) =>
    `function added${i}($a, $b) {}`).join('\n'));
  const advisory = run(0, { INPUT_REVIEW: 'true' });
  assert.equal(advisory.report.findings.length, 13);
  assert.match(advisory.outputs, /^status=violations\nfindings=13\n/);
  assert.match(advisory.stdout, /^::warning .*file=php app\/methods.php,line=1::.*previously 2/m);
  assert.match(advisory.summary, /heading.php:13.*added11/);
  assert.doesNotMatch(advisory.summary, /^## heading/m);
  assert.match(advisory.summary, /advisory review/);
  const strict = run(1, { INPUT_BASE: base, GITHUB_EVENT_NAME: 'push', 'INPUT_REPORT-ONLY': 'false' });
  assert.match(strict.stdout, /^::error .*kept/m);
  assert.deepEqual(strict.report, advisory.report);
  // Without a config the audit still uses suggested limits, while check requires one.
  fs.unlinkSync(path.join(project, 'briarpatch.toml'));
  const suggested = run(0);
  assert.equal(suggested.report.audit.configuration, 'suggested');
  assert.equal(suggested.report.findings.length, 0);
  fs.writeFileSync(path.join(project, 'briarpatch.toml'), 'max_parameters = 1');
  fs.writeFileSync(file, '<?php function (');
  const broken = run(2, { INPUT_REVIEW: 'true' });
  assert.equal(broken.report.status, 'incomplete');
  assert.doesNotMatch(broken.stdout, /^::warning/m);
  assert.doesNotMatch(broken.outputs, /^review-status=/m);
});
