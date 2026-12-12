# local — final answers

28 questions. Answers by `haiku`, graded by `sonnet` against the reference answers.
Context = tokens of notes given to the model; latency and cost are for the answer call (Claude CLI, API-equivalent cost as the CLI reports it).

| condition | accuracy | answerable | abstention | cites | citation precision | context tok | latency p50 (ms) | cost ($) |
|---|---|---|---|---|---|---|---|---|
| no-memory | 0.214 | 0.000 | 1.000 | 0.000 | – | 0 | 2504 | 0.006 |
| current | 1.000 | 1.000 | 1.000 | 1.000 | 0.942 | 507 | 2653 | 0.012 |
| oracle | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 32 | 2605 | 0.008 |

Accuracy by category:

| category | n | no-memory | current | oracle |
|---|---|---|---|---|
| abstention | 6 | 1.000 | 1.000 | 1.000 |
| correction | 2 | 0.000 | 1.000 | 1.000 |
| cross-lingual | 4 | 0.000 | 1.000 | 1.000 |
| multi-session | 2 | 0.000 | 1.000 | 1.000 |
| single | 6 | 0.000 | 1.000 | 1.000 |
| temporal | 4 | 0.000 | 1.000 | 1.000 |
| update | 4 | 0.000 | 1.000 | 1.000 |
