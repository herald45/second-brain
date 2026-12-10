# local

28 questions (22 answerable, 6 without an answer). Full context: 456 tokens per question on average.
Scores are on the top-k units a system returns (turns or sessions); tok = tokens those units cost.

| system | any@1 | any@5 | any@10 | all@5 | all@10 | nDCG@5 | turn@5 | tok@5 | tok@10 | abstain AUROC |
|---|---|---|---|---|---|---|---|---|---|---|
| existing | 0.545 | 0.773 | 0.773 | 0.591 | 0.591 | 0.607 | 0.693 | 45 | 48 | 0.746 |
| fit4k-existing | 0.182 | 0.636 | 1.000 | 0.273 | 0.727 | 0.327 | 0.443 | 177 | 353 | – |
| bm25-turn | 0.545 | 0.773 | 0.773 | 0.591 | 0.591 | 0.607 | 0.693 | 45 | 48 | 0.735 |
| bm25-session | 0.545 | 0.773 | 0.773 | 0.591 | 0.591 | 0.607 | 0.693 | 96 | 96 | 0.750 |
| bm25-turn-nostem | 0.500 | 0.773 | 0.773 | 0.591 | 0.591 | 0.590 | 0.693 | 42 | 42 | 0.693 |
| bm25-turn-trigram | 0.545 | 0.773 | 0.773 | 0.591 | 0.591 | 0.607 | 0.693 | 51 | 54 | 0.739 |
| hybrid | 0.545 | 0.773 | 0.773 | 0.591 | 0.591 | 0.607 | 0.693 | 99 | 141 | 0.795 |
| recency | 0.182 | 0.636 | 1.000 | 0.273 | 0.727 | 0.327 | 0.443 | 177 | 353 | – |

At a fixed token budget (units taken in rank order while they fit):

| system | any@1k | all@1k | any@4k | all@4k | any@16k | all@16k |
|---|---|---|---|---|---|---|
| existing | 0.773 | 0.591 | 0.773 | 0.591 | 0.773 | 0.591 |
| fit4k-existing | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 |
| bm25-turn | 0.773 | 0.591 | 0.773 | 0.591 | 0.773 | 0.591 |
| bm25-session | 0.773 | 0.591 | 0.773 | 0.591 | 0.773 | 0.591 |
| bm25-turn-nostem | 0.773 | 0.591 | 0.773 | 0.591 | 0.773 | 0.591 |
| bm25-turn-trigram | 0.773 | 0.591 | 0.773 | 0.591 | 0.773 | 0.591 |
| hybrid | 0.773 | 0.591 | 0.773 | 0.591 | 0.773 | 0.591 |
| recency | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 |

Recall all within 4k tokens, by question category:

| category | n | existing | fit4k-existing | bm25-turn | bm25-session | bm25-turn-nostem | bm25-turn-trigram | hybrid | recency |
|---|---|---|---|---|---|---|---|---|---|
| correction | 2 | 0.000 | 1.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 1.000 |
| cross-lingual | 4 | 0.500 | 1.000 | 0.500 | 0.500 | 0.500 | 0.500 | 0.500 | 1.000 |
| multi-session | 2 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 |
| single | 6 | 0.667 | 1.000 | 0.667 | 0.667 | 0.667 | 0.667 | 0.667 | 1.000 |
| temporal | 4 | 0.750 | 1.000 | 0.750 | 0.750 | 0.750 | 0.750 | 0.750 | 1.000 |
| update | 4 | 0.500 | 1.000 | 0.500 | 0.500 | 0.500 | 0.500 | 0.500 | 1.000 |
