# longmemeval — final answers

140 questions. Answers by `haiku`, graded by `sonnet` against the reference answers.
Context = tokens of notes given to the model; latency and cost are for the answer call (Claude CLI, API-equivalent cost as the CLI reports it).

| condition | accuracy | answerable | abstention | cites | citation precision | context tok | latency p50 (ms) | cost ($) |
|---|---|---|---|---|---|---|---|---|
| no-memory | 0.143 | 0.000 | 1.000 | 0.000 | – | 0 | 2554 | 0.034 |
| current | 0.564 | 0.500 | 0.950 | 0.925 | 0.870 | 584 | 2955 | 0.065 |
| engine-4k | 0.743 | 0.708 | 0.950 | 0.975 | 0.929 | 3751 | 3605 | 0.194 |
| engine-8k | 0.779 | 0.750 | 0.950 | 0.992 | 0.935 | 7768 | 3505 | 0.349 |
| engine-16k | 0.850 | 0.842 | 0.900 | 0.992 | 0.944 | 15805 | 3755 | 0.659 |
| oracle | 0.857 | 0.833 | 1.000 | 1.000 | 1.000 | 169 | 2904 | 0.050 |

Accuracy by category:

| category | n | no-memory | current | engine-4k | engine-8k | engine-16k | oracle |
|---|---|---|---|---|---|---|---|
| abstention | 20 | 1.000 | 0.950 | 0.950 | 0.950 | 0.900 | 1.000 |
| knowledge-update | 20 | 0.000 | 0.600 | 0.950 | 1.000 | 1.000 | 1.000 |
| multi-session | 20 | 0.000 | 0.100 | 0.200 | 0.250 | 0.550 | 0.700 |
| single-session-assistant | 20 | 0.000 | 0.900 | 0.950 | 0.950 | 0.950 | 0.900 |
| single-session-preference | 20 | 0.000 | 0.250 | 0.500 | 0.550 | 0.650 | 0.450 |
| single-session-user | 20 | 0.000 | 0.800 | 0.900 | 0.900 | 0.950 | 0.950 |
| temporal-reasoning | 20 | 0.000 | 0.350 | 0.750 | 0.850 | 0.950 | 1.000 |
