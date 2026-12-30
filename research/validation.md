# PHP validation outside the calibration projects

Freeze the analyser at [659e6cf](https://github.com/kghamilton89/briarpatch/commit/659e6cff3dd432d19a617f69aabfbbb260406968).
Use [ten pinned source selections](calibration/validation.txt) with no rule
changes between runs. Nine projects are new to these studies. An older
PHPUnit revision appeared in the [historical study](private-history.md).
Reserve other projects for a fresh test after this round.

## Protocol

- Use the listed source directories, excluding test, tests, fixtures,
  vendor, node_modules and .git directories case-insensitively. Copy only
  regular PHP files to a temporary directory. Count files containing PHP
  opening tags in common additional extensions separately. No dependency
  installation, project bootstrap, source execution or root Composer metadata.
- Run the five health checks at 80 lines, 7 parameters, depth 4 and 15 for
  both complexity scores, plus duplicate detection at 99 tokens. Verify
  repeatability and enforcement parity. Count incomplete scans separately.
  Never drop a failing file to obtain a score.
- Check [preselected references](calibration/validation-labels.txt) before
  interpreting unlabelled findings. Each row gives the sample, declaration
  kind, declaration path, name and line, then evidence path and line.
  Select the first two files in path order with simple private calls per
  project where available. Add examples of functions, hooks and an event
  subscriber. A review candidate for a connected declaration is a false
  alarm. Separate uncertain results from recognised links. For public
  methods measure reference coverage only.
- On complete symbol scans, rank named classes by SHA-256 of relative path,
  a newline and qualified class name. Take up to 100 per project. Use the
  [existing probes](calibration/private_methods.py) to insert an isolated
  private method, then separately connect it by a direct call, a literal
  callback and a computed method name. Count a withheld isolated method
  as a miss. Count a connected method listed for review as a false alarm.
  Report each project separately. Repeat the same sampling on the three
  calibration trees for context.
- Inspect unmodified private candidates and a sample of named functions
  for missed references. A warning count alone cannot establish accuracy.
