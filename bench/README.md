# Memory retrieval benchmark

`sb-bench` measures how well the memory engine finds the evidence for a question,
and how many tokens that evidence costs. Each change to retrieval or memory has
to beat a simpler alternative here before it is kept (see
[`plans/memory-engine.md`](../plans/memory-engine.md)).

```sh
cargo run --release -p sb-bench -- --suite local          # in-repo FR/EN suite, no download
./scripts/bench-data.sh                                  # LongMemEval + LoCoMo into bench/data/ (git-ignored)
cargo run --release -p sb-bench -- --suite locomo
cargo run --release -p sb-bench -- --suite longmemeval [--limit 100] [--systems existing,bm25-session]
```

It runs offline, calls no model and gives the same numbers on every run. Results
are written to `bench/results/<suite>.{md,json}`.

## Suites

| suite | source | licence | questions |
|---|---|---|---|
| `local` | `bench/suites/local.json`, written for this project: one writer, 12 dated journal sessions in French and English | MIT/Apache-2.0 | 22 answerable (single, cross-lingual, update, correction, temporal, multi-session) + 6 without an answer |
| `longmemeval` | LongMemEval-S cleaned (Wu et al., 2024): ~50 chat sessions per question, ~115k tokens | MIT | 470 answerable + 30 abstention (`*_abs`) |
| `locomo` | LoCoMo (Maharana et al., 2024): 10 long two-person conversations | CC BY-NC 4.0, never committed | 1,533 answerable + 446 adversarial |

LoCoMo does not name its category numbers. The harness uses the mapping most
papers report: 1 multi-hop, 2 temporal, 3 open-domain, 4 single-hop and 5
adversarial. Adversarial questions count as questions without an answer.

## Systems

| system | what it is |
|---|---|
| `existing` | the engine as it ships: each session becomes a dated journal file, `ingest` stores its blocks (no model), `retrieval::search` ranks memories and blocks |
| `bm25-turn` | BM25 on raw turns, FTS5 `porter unicode61`, the same query builder as the engine |
| `bm25-session` | the same on whole sessions |
| `bm25-turn-nostem` | turns, `unicode61 remove_diacritics 2` (no English stemmer) |
| `bm25-turn-trigram` | turns, `trigram` tokenizer |
| `hybrid` | experimental: reciprocal rank fusion of turn (stemmed and not) and session BM25 |
| `recency` | no retrieval: newest sessions first. At full depth it is the full-context baseline |

Retrieval from extracted facts (`facts` in the plan) needs one model pass over
the corpus. It will be added once per-block extraction is cached and can be
replayed for free (plan L4).

## Metrics

All scores use the top-k **units** a system returns. A unit is a turn or a
session, depending on the system. A turn system is judged on what it would
actually put in a prompt.

- `any@k`: at least one evidence session among the top-k units (LongMemEval's `recall_any`).
- `all@k`: every evidence session among the top-k units.
- `nDCG@k`: binary relevance at session level, each session counted once.
- `turn@k`: share of the evidence turns covered. A session unit covers all of its turns.
- `tok@k`: estimated tokens of those k units (characters / 4).
- `any@1k`, `all@4k`, …: the same recalls at a fixed token budget (1k, 4k and 16k).
  Units are taken in rank order while they fit. This is the fair comparison between
  systems whose units differ in size. Each system returns at most 500 units.
- `abstain AUROC`: probability that an answerable question gets a higher top
  score than an unanswerable one. At 0.5, the score carries no information for
  deciding to abstain.
