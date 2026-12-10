# locomo

1979 questions (1533 answerable, 446 without an answer). Full context: 22081 tokens per question on average.
Scores are on the top-k units a system returns (turns or sessions); tok = tokens those units cost.

| system | any@1 | any@5 | any@10 | all@5 | all@10 | nDCG@5 | turn@5 | tok@5 | tok@10 | abstain AUROC |
|---|---|---|---|---|---|---|---|---|---|---|
| existing | 0.601 | 0.841 | 0.925 | 0.716 | 0.804 | 0.689 | 0.469 | 188 | 375 | 0.425 |
| fit4k-existing | 0.601 | 0.841 | 0.925 | 0.716 | 0.804 | 0.689 | 0.469 | 188 | 375 | – |
| bm25-turn | 0.586 | 0.834 | 0.920 | 0.709 | 0.800 | 0.679 | 0.463 | 182 | 364 | 0.424 |
| bm25-session | 0.602 | 0.881 | 0.941 | 0.767 | 0.847 | 0.718 | 0.821 | 4200 | 8415 | 0.432 |
| bm25-turn-nostem | 0.559 | 0.809 | 0.901 | 0.684 | 0.775 | 0.652 | 0.426 | 177 | 355 | 0.402 |
| bm25-turn-trigram | 0.590 | 0.830 | 0.917 | 0.706 | 0.796 | 0.677 | 0.448 | 183 | 364 | 0.413 |
| hybrid | 0.568 | 0.823 | 0.902 | 0.696 | 0.777 | 0.664 | 0.445 | 178 | 356 | 0.461 |
| recency | 0.031 | 0.239 | 0.435 | 0.171 | 0.328 | 0.118 | 0.199 | 4315 | 8440 | – |

At a fixed token budget (units taken in rank order while they fit):

| system | any@1k | all@1k | any@4k | all@4k | any@16k | all@16k |
|---|---|---|---|---|---|---|
| existing | 0.975 | 0.900 | 0.998 | 0.989 | 1.000 | 0.999 |
| fit4k-existing | 0.975 | 0.900 | 0.998 | 0.989 | 1.000 | 0.999 |
| bm25-turn | 0.977 | 0.902 | 0.999 | 0.990 | 1.000 | 0.999 |
| bm25-session | 0.449 | 0.374 | 0.868 | 0.749 | 0.989 | 0.943 |
| bm25-turn-nostem | 0.971 | 0.887 | 0.998 | 0.990 | 1.000 | 0.999 |
| bm25-turn-trigram | 0.973 | 0.894 | 0.999 | 0.991 | 1.000 | 0.999 |
| hybrid | 0.974 | 0.892 | 0.993 | 0.963 | 0.996 | 0.986 |
| recency | 0.025 | 0.018 | 0.198 | 0.144 | 0.753 | 0.658 |

Recall all within 4k tokens, by question category:

| category | n | existing | fit4k-existing | bm25-turn | bm25-session | bm25-turn-nostem | bm25-turn-trigram | hybrid | recency |
|---|---|---|---|---|---|---|---|---|---|
| multi-hop | 282 | 0.961 | 0.961 | 0.961 | 0.277 | 0.965 | 0.961 | 0.865 | 0.028 |
| open-domain | 89 | 0.966 | 0.966 | 0.978 | 0.427 | 0.978 | 0.989 | 0.876 | 0.090 |
| single-hop | 841 | 0.999 | 0.999 | 0.999 | 0.911 | 0.999 | 1.000 | 0.996 | 0.180 |
| temporal | 321 | 0.994 | 0.994 | 0.997 | 0.829 | 0.994 | 0.994 | 0.988 | 0.168 |
