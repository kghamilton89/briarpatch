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

function run() {
  const { root, prefix } = projectDirectory();
  const advisory = enabled('REPORT-ONLY');
  const args = ['check', root, '--format', 'json'];
  if (advisory) args.push('--report-only');
  if (enabled('BASELINE')) args.push('--baseline');

  const binary = build();
  const temp = fs.mkdtempSync(path.join(process.env.RUNNER_TEMP, 'briarpatch-'));
  const file = path.join(temp, 'report.json');
  const fd = fs.openSync(file, 'wx');
  let result;
  try {
    result = spawnSync(binary, args, { cwd: source, stdio: ['ignore', fd, 'pipe'] });
  } finally {
    fs.closeSync(fd);
  }
  if (result.error) throw result.error;
  if (![0, 1, 2].includes(result.status)) throw new Error('Briarpatch stopped unexpectedly');
  const report = JSON.parse(fs.readFileSync(file, 'utf8'));
  publish(report, file, prefix, advisory);
  return result.status;
}

try {
  process.exitCode = run();
} catch (error) {
  console.log('::error title=Briarpatch::' + escapeData(error.message));
  process.exitCode = 2;
}
