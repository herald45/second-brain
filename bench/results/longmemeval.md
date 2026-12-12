# longmemeval

500 questions (470 answerable, 30 without an answer). Full context: 123505 tokens per question on average.
Scores are on the top-k units a system returns (turns or sessions); tok = tokens those units cost.

| system | any@1 | any@5 | any@10 | all@5 | all@10 | nDCG@5 | turn@5 | tok@5 | tok@10 | abstain AUROC |
|---|---|---|---|---|---|---|---|---|---|---|
| existing | 0.855 | 0.945 | 0.974 | 0.691 | 0.809 | 0.797 | 0.601 | 397 | 824 | 0.688 |
| fit4k-existing | 0.855 | 0.945 | 0.974 | 0.691 | 0.809 | 0.797 | 0.601 | 397 | 824 | – |
| bm25-turn | 0.870 | 0.947 | 0.977 | 0.751 | 0.853 | 0.825 | 0.686 | 1363 | 2972 | 0.712 |
| bm25-session | 0.870 | 0.972 | 0.989 | 0.851 | 0.917 | 0.893 | 0.929 | 16105 | 31112 | 0.683 |
| bm25-turn-nostem | 0.849 | 0.947 | 0.966 | 0.734 | 0.819 | 0.810 | 0.662 | 1282 | 2834 | 0.708 |
| bm25-turn-trigram | 0.845 | 0.934 | 0.966 | 0.732 | 0.845 | 0.804 | 0.676 | 1285 | 2898 | 0.681 |
| hybrid | 0.847 | 0.949 | 0.968 | 0.734 | 0.830 | 0.813 | 0.668 | 1332 | 2912 | 0.450 |
| recency | 0.045 | 0.238 | 0.417 | 0.057 | 0.130 | 0.093 | 0.138 | 13062 | 26311 | – |

At a fixed token budget (units taken in rank order while they fit):

| system | any@1k | all@1k | any@4k | all@4k | any@16k | all@16k |
|---|---|---|---|---|---|---|
| existing | 0.979 | 0.838 | 1.000 | 0.955 | 1.000 | 0.998 |
| fit4k-existing | 0.979 | 0.838 | 1.000 | 0.955 | 1.000 | 0.998 |
| bm25-turn | 0.932 | 0.666 | 0.981 | 0.870 | 0.998 | 0.970 |
| bm25-session | 0.047 | 0.045 | 0.655 | 0.245 | 0.972 | 0.830 |
| bm25-turn-nostem | 0.930 | 0.668 | 0.983 | 0.849 | 0.998 | 0.974 |
| bm25-turn-trigram | 0.921 | 0.657 | 0.972 | 0.862 | 0.998 | 0.951 |
| hybrid | 0.919 | 0.657 | 0.979 | 0.845 | 1.000 | 0.970 |
| recency | 0.000 | 0.000 | 0.038 | 0.015 | 0.253 | 0.057 |

Recall all within 4k tokens, by question category:

| category | n | existing | fit4k-existing | bm25-turn | bm25-session | bm25-turn-nostem | bm25-turn-trigram | hybrid | recency |
|---|---|---|---|---|---|---|---|---|---|
| knowledge-update | 72 | 0.986 | 0.986 | 0.986 | 0.000 | 0.972 | 0.986 | 0.986 | 0.000 |
| multi-session | 121 | 0.893 | 0.893 | 0.744 | 0.008 | 0.669 | 0.719 | 0.661 | 0.000 |
| single-session-assistant | 56 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 1.000 | 0.036 |
| single-session-preference | 30 | 1.000 | 1.000 | 0.900 | 0.167 | 0.967 | 0.900 | 0.933 | 0.033 |
| single-session-user | 64 | 1.000 | 1.000 | 1.000 | 0.688 | 1.000 | 1.000 | 1.000 | 0.062 |
| temporal-reasoning | 127 | 0.945 | 0.945 | 0.795 | 0.071 | 0.780 | 0.787 | 0.772 | 0.000 |
