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

function publish(report, file, prefix, advisory, audit) {
  const { status, findings, errors } = report;
  if (report.schema_version !== 1 || !['passed', 'violations', 'incomplete'].includes(status)
      || !Array.isArray(findings) || !Array.isArray(errors)) {
    throw new Error('Unsupported Briarpatch report');
  }

  for (const error of errors) annotate('error', prefix, error, error.message);
  // A partial audit has no comparison. Its raw scores are not PR regressions.
  const comparable = !audit || status !== 'incomplete';
  for (const finding of comparable ? findings : []) {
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

function scan(binary, args, file, cwd = source) {
  // Review diagnostics can contain project-controlled text. Keep them
  // with the review, away from the runner's workflow command channel.
  const fd = fs.openSync(file, 'wx');
  let result;
  try {
    const stderr = args[0] === 'review' ? fd : 'pipe';
    result = spawnSync(binary, args, { cwd, stdio: ['ignore', fd, stderr] });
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

function auditBase(root) {
  const base = process.env.INPUT_BASE;
  if (base) {
    if (base.startsWith('-')) throw new Error('Expected a Git revision for base');
    return base;
  }
  // The target may have advanced since the event payload was generated.
  // Compare only the actual PR merge with its first parent.
  if (process.env.GITHUB_EVENT_NAME === 'pull_request' &&
      /^refs\/pull\/\d+\/merge$/.test(process.env.GITHUB_REF)) {
    const [head, parent, second] = execFileSync('git', ['rev-list', '--parents', '-1', 'HEAD'],
      { cwd: root, encoding: 'utf8' }).trim().split(' ');
    if (head === process.env.GITHUB_SHA && parent && second) return parent;
  }
  throw new Error('Audit needs the pull request merge checkout with fetch-depth: 2 or an explicit base revision.');
}

function writeAuditSummary(report, prefix) {
  const { findings, audit } = report;
  let text = '## Briarpatch function audit\n\n';
  if (report.status === 'incomplete') {
    text += 'Incomplete audit. Check the errors before interpreting any scores.\n';
  } else {
    text += `Base ${audit.base} · Findings: ${findings.length} · Improvements: ${audit.improvements.length}\n`;
    // Keep room for the review and GitHub's 1 MiB step summary limit.
    let remaining = 768 * 1024;
    for (const [heading, items] of [['Findings', findings], ['Improvements', audit.improvements]]) {
      if (!items.length) continue;
      text += `\n### ${heading}\n\n`;
      for (const item of items) {
        const { line, symbol, rule, score, previous_score, limit, resolved } = item;
        const file = prefix ? `${prefix}/${item.path}` : item.path;
        const change = previous_score == null ? score : `${previous_score} → ${score}`;
        const row = `${file}:${line}  ${symbol} · ${rule} ${change} (limit ${limit})${resolved ? ' · resolved' : ''}`;
        const literal = row.replace(/^/gm, '    ') + '\n';
        remaining -= Buffer.byteLength(literal);
        if (remaining < 0) break;
        text += literal;
      }
      if (remaining < 0) {
        text += '\nSummary shortened. The report output points to the full JSON file.\n';
        break;
      }
    }
  }
  fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, text + '\n');
}

function run() {
  const { root, prefix } = projectDirectory();
  const advisory = enabled('REPORT-ONLY');
  const includeReview = enabled('REVIEW');
  const baseline = enabled('BASELINE');
  const mode = process.env.INPUT_MODE ?? 'check';
  const audit = mode === 'audit';
  if (!audit && mode !== 'check') throw new Error('Expected mode to be check or audit');
  if (audit && baseline) throw new Error('Cannot combine audit with a saved baseline');
  if (!audit && process.env.INPUT_BASE) throw new Error('base requires audit mode');
  const args = audit
    ? ['audit', '--base', auditBase(root), '--format', 'json']
    : ['check', root, '--format', 'json'];
  if (!audit && advisory) args.push('--report-only');
  if (baseline) args.push('--baseline');

  const binary = build();
  const temp = fs.mkdtempSync(path.join(process.env.RUNNER_TEMP, 'briarpatch-'));
  const file = path.join(temp, 'report.json');
  const status = scan(binary, args, file, audit ? root : source);
  const report = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (audit && report.status !== ['passed', 'violations', 'incomplete'][status]) {
    throw new Error('Inconsistent Briarpatch audit status');
  }
  publish(report, file, prefix, advisory, audit);
  if (audit) writeAuditSummary(report, prefix);
  if (includeReview && status !== 2) review(binary, root, temp);
  return audit && advisory && status === 1 ? 0 : status;
}

try {
  process.exitCode = run();
} catch (error) {
  console.log('::error title=Briarpatch::' + escapeData(error.message));
  process.exitCode = 2;
}
