# First run on large PHP projects

We scanned two public source archives without installed dependencies or
project-specific settings. Each project used the same suggested limits.
Only Briarpatch ran. We treated PHP as input data.

| Project and revision | PHP files | Function findings | Duplicate groups | Ranked groups | Previous median | Ranked median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Firefly III](https://github.com/firefly-iii/firefly-iii/tree/37a3ffe413aced383cc3f3037b79030f5e2ee26a) | 1,415 | 286 | 154 | 336 | 489 ms | 489 ms |
| [Laravel framework](https://github.com/laravel/framework/tree/9956ba446f30ec93eea79912ab27cc3e41206486) | 1,706 | 162 | 37 | 156 | 514 ms | 495 ms |

Build with `cargo build --release --locked` at b4b779f and on the ranked
overview branch. From each unpacked root run each binary with no arguments
five times, alternating order. Time the entire process with output captured,
after warming the filesystem with JSON and text runs. These are local macOS
arm64 measurements. Small differences can reflect normal variation.

Compare `--format json` across builds. Both projects retained identical
findings, reviews, exceptions, settings, file counts and errors. The review
had zero actionable candidates in these archives. Uncertainty remained
visible for 31 and 52 candidates respectively. Every finding index appeared
once in the new priorities, repeated reports matched, and `--all` showed all
groups. The first five groups pointed to five different files on each project.

Grouping reduces repeated navigation. For example, Firefly III's
`updateCollector` at `app/Support/Search/OperatorQuerySearch.php:1294`
exceeded three limits. Read those scores together before deciding whether
the code needs changes. A high score alone does not establish a defect.
