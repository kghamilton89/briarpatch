# Briarpatch security policy

[Report a vulnerability privately on GitHub](https://github.com/kghamilton89/briarpatch/security/advisories/new).
Keep details out of public issues, pull requests and CI logs. If you're
unsure whether a problem has security implications, start with a private report.

## What to report

Use the private form for suspected security problems in the analyser,
GitHub Action, installers, release files or website. Examples include a
scan exposing files outside the project, executing PHP or leaking secrets.

For ordinary scoring errors, missed references and false positives,
[open an issue](https://github.com/kghamilton89/briarpatch/issues)
with a small, anonymised example.

## What to include

- The version from `briarpatch --version` or the commit pinned in your workflow.
- Your operating system, installation method and the command or Action inputs.
- What happened, who could be affected and how to reproduce it safely.

Use invented data and remove credentials, private paths and personal details.
If you suspect a download was altered, include its filename and release URL.
Avoid running it. See [how to verify a download](docs/verify.md).

## Versions and disclosure

During the beta, security fixes target the next release. Reports about
older versions are welcome. Tell us which build you tested even if you can't
repeat the problem on the [current beta](https://github.com/kghamilton89/briarpatch/releases).

Please use the private report to discuss the fix and coordinate disclosure
before publishing technical details.
