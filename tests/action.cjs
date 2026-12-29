const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

test('nested projects keep annotations on one line and incomplete checks fail even in report-only mode', t => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'briarpatch-action-'));
  t.after(() => fs.rmSync(temp, { recursive: true, force: true }));
  const workspace = path.join(temp, 'checkout');
  const project = path.join(workspace, 'php app');
  fs.mkdirSync(project, { recursive: true });
  fs.writeFileSync(path.join(project, 'briarpatch.toml'), 'max_parameters = 0');
  fs.writeFileSync(path.join(project, 'a%,:\n::warning::b.php'), '<?php function f($x) {}');

  function check(reportOnly, expected) {
    const output = path.join(temp, 'output');
    fs.writeFileSync(output, '');
    const result = spawnSync(process.execPath, [path.join(__dirname, '../scripts/action.cjs')], {
      cwd: workspace,
      encoding: 'utf8',
      env: {
        ...process.env, RUNNER_TEMP: temp, GITHUB_WORKSPACE: workspace, GITHUB_OUTPUT: output,
        INPUT_PATH: 'php app', 'INPUT_REPORT-ONLY': String(reportOnly), INPUT_BASELINE: 'false',
      },
    });
    assert.equal(result.status, expected, result.stderr);
    const outputs = fs.readFileSync(output, 'utf8');
    const report = JSON.parse(fs.readFileSync(outputs.match(/^report=(.+)$/m)[1], 'utf8'));
    assert.ok(outputs.startsWith(`status=${report.status}\nfindings=1\nerrors=${report.errors.length}\n`));
    return result.stdout.split('\n').filter(line => line.startsWith('::'));
  }

  const location = 'file=php app/a%25%2C%3A%0A%3A%3Awarning%3A%3Ab.php,line=1';
  const violation = `title=Briarpatch,${location}::parameters in f scored 1 (limit 0)`;
  assert.deepEqual(check(false, 1), ['::error ' + violation]);
  assert.deepEqual(check(true, 0), ['::warning ' + violation]);
  fs.writeFileSync(path.join(project, 'broken.php'), '<?php function (');
  const annotations = check(true, 2);
  assert.match(annotations[0], /^::error title=Briarpatch,file=php app\/broken\.php,line=1::/);
  assert.equal(annotations[1], '::warning ' + violation);
});
