const { execFileSync, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const source = path.resolve(__dirname, '..');

function enabled(name) {
  const value = process.env['INPUT_' + name];
  if (value !== 'true' && value !== 'false') {
    throw new Error(name.toLowerCase() + ' must be true or false');
  }
  return value === 'true';
}

function projectDirectory() {
  const workspace = fs.realpathSync(process.env.GITHUB_WORKSPACE);
  const input = process.env.INPUT_PATH;
  if (!input || path.isAbsolute(input)) throw new Error('Expected a relative project path');
  const root = fs.realpathSync(path.resolve(workspace, input));
  const relative = path.relative(workspace, root);
  const outside = relative.split(path.sep)[0] === '..' || path.isAbsolute(relative);
  if (outside || !fs.statSync(root).isDirectory()) {
    throw new Error('The project must be a directory inside the checkout');
  }
  return { root, prefix: relative.split(path.sep).join('/') };
}

// Run Cargo from the action checkout, away from the consumer's .cargo directory.
function build() {
  const env = { ...process.env };
  delete env.RUSTUP_TOOLCHAIN;
  delete env.CARGO_BUILD_TARGET;
  const options = { cwd: source, stdio: 'inherit', env };
  const target = path.join(source, 'target');
  execFileSync('rustup', ['toolchain', 'install', '--no-self-update'], options);
  execFileSync('cargo', ['build', '--locked', '--release', '--target-dir', target], options);
  return path.join(target, 'release', process.platform === 'win32' ? 'briarpatch.exe' : 'briarpatch');
}

function escapeData(text) {
  return text.replaceAll('%', '%25').replaceAll('\r', '%0D').replaceAll('\n', '%0A');
}

function annotate(level, prefix, item, message) {
  const properties = ['title=Briarpatch'];
  if (item.path !== '.') {
    const file = prefix ? `${prefix}/${item.path}` : item.path;
    properties.push('file=' + escapeData(file).replaceAll(':', '%3A').replaceAll(',', '%2C'));
    if (item.line) properties.push('line=' + item.line);
  }
  console.log(`::${level} ${properties.join(',')}::${escapeData(message)}`);
}

function publish(report, file, prefix, advisory) {
  const { status, findings, errors } = report;
  if (report.schema_version !== 1 || !['passed', 'violations', 'incomplete'].includes(status)
      || !Array.isArray(findings) || !Array.isArray(errors)) {
    throw new Error('Unsupported Briarpatch report');
  }

  for (const error of errors) annotate('error', prefix, error, error.message);
  for (const finding of findings) {
    const { rule, symbol, score, limit, previous_score, evidence } = finding;
    const previous = previous_score === undefined ? '' : `, previously ${previous_score}`;
    const message = rule === 'duplication'
      ? `${evidence.length} copies of ${score} tokens (limit ${limit})`
      : `${rule} in ${symbol} scored ${score} (limit ${limit}${previous})`;
    annotate(advisory ? 'warning' : 'error', prefix, finding, message);
  }
  console.log(`PHP files: ${report.parsed} · Violations: ${findings.length} · Errors: ${errors.length}`);
  fs.appendFileSync(process.env.GITHUB_OUTPUT, [
    'status=' + status, 'findings=' + findings.length, 'errors=' + errors.length, 'report=' + file, '',
  ].join('\n'));
}

function writeReviewSummary(file) {
  // Indent each line as literal code so project filenames cannot add Markdown.
  const limit = 64 * 1024;
  const buffer = Buffer.alloc(limit + 1);
  const fd = fs.openSync(file, 'r');
  let length;
  try {
    length = fs.readSync(fd, buffer);
  } finally {
    fs.closeSync(fd);
  }
  const text = buffer.toString('utf8', 0, Math.min(length, limit)).trimEnd();
  const note = length > limit ? '\n\nPreview shortened. The review-report output points to the full file.' : '';
  fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY,
    '## Briarpatch advisory review\n\n    ' + text.replaceAll('\n', '\n    ') + note + '\n');
}

function scan(binary, args, file) {
  // Review diagnostics can contain project-controlled text. Keep them
  // with the review, away from the runner's workflow command channel.
  const fd = fs.openSync(file, 'wx');
  let result;
  try {
    const stderr = args[0] === 'review' ? fd : 'pipe';
    result = spawnSync(binary, args, { cwd: source, stdio: ['ignore', fd, stderr] });
  } finally {
    fs.closeSync(fd);
  }
  if (result.error) throw result.error;
  const allowed = args[0] === 'review' ? [0, 2] : [0, 1, 2];
  if (!allowed.includes(result.status)) throw new Error('Briarpatch ' + args[0] + ' stopped unexpectedly');
  return result.status;
}

function review(binary, root, temp) {
  const file = path.join(temp, 'review.txt');
  const json = path.join(temp, 'review.json');
  const status = scan(binary, ['review', root, '--json-report', json], file);
  writeReviewSummary(file);
  const outcome = status === 0 ? 'complete' : 'incomplete';
  // A file write failure also exits 2. Never publish a partial report.
  let report;
  try {
    report = JSON.parse(fs.readFileSync(json, 'utf8'));
  } catch {
    throw new Error('Could not read the JSON review. See the job summary.');
  }
  if (report?.schema_version !== 1 || report.advisory !== true || report.status !== outcome
      || !Array.isArray(report.findings)) {
    throw new Error('Unsupported or inconsistent Briarpatch review');
  }
  const outputs = ['review-status=' + outcome, 'review-report=' + file, 'review-json=' + json];
  if (status === 0) outputs.push('review-findings=' + report.findings.length);
  fs.appendFileSync(process.env.GITHUB_OUTPUT, outputs.join('\n') + '\n');
  if (status === 2) throw new Error('Advisory review incomplete. See the job summary.');
}

function run() {
  const { root, prefix } = projectDirectory();
  const advisory = enabled('REPORT-ONLY');
  const includeReview = enabled('REVIEW');
  const args = ['check', root, '--format', 'json'];
  if (advisory) args.push('--report-only');
  if (enabled('BASELINE')) args.push('--baseline');

  const binary = build();
  const temp = fs.mkdtempSync(path.join(process.env.RUNNER_TEMP, 'briarpatch-'));
  const file = path.join(temp, 'report.json');
  const status = scan(binary, args, file);
  const report = JSON.parse(fs.readFileSync(file, 'utf8'));
  publish(report, file, prefix, advisory);
  if (includeReview && status !== 2) review(binary, root, temp);
  return status;
}

try {
  process.exitCode = run();
} catch (error) {
  console.log('::error title=Briarpatch::' + escapeData(error.message));
  process.exitCode = 2;
}
