# Recentrage : moteur de mémoire personnelle

Source : `audit3.md`. Référence de départ : `080f318` + WIP commité par l'auteur. Ce plan remplace la trajectoire « application de productivité » par un moteur de mémoire générique, local-first, sans dépendance aux interfaces ni aux fournisseurs IA. Rust, SQLite, Markdown, l'ingestion incrémentale par bloc, les transactions et la provenance `mémoire → bloc → fichier:ligne` sont conservés.

## État constaté (décembre 2026)

| Sujet | Existant | Manque |
| --- | --- | --- |
| Temps | `memories.occurred_on`, `recorded_at` | validité (`valid_from/valid_to`), date d'acquisition distincte de la date d'écriture |
| Révision | `status` active/superseded/retracted, supersession du **profil** seulement | contradictions, corroborations, corrections pour les faits ordinaires ; rétractation venue du journal |
| Récupération | FTS5 `porter unicode61`, BM25, 16 mots OR | aucune mesure de qualité ; stemmer anglais sur texte français ; pas de filtre temporel ; `ask` appelle toujours le modèle (pas d'abstention) |
| Persistance | `llm_cache` en base, sauvegardes `VACUUM INTO` | ni export, ni reconstruction sans LLM, ni effacement complet (cache, FTS, sauvegardes) |
| Couplage | `memory.rs` écrit dans `tasks` ; `retrieval.rs` importe `tasks`, `planner` | crate mémoire autonome |
| Coût par défaut | `ingest.auto_connect = true` (≤ 6 appels), routage taxonomique (+1 appel au-delà de 2 500 tokens), résumés de consolidation, synthèses | — |

## Hypothèses

- H1. Pour retrouver une preuve, BM25 sur les blocs bruts fait au moins aussi bien que BM25 sur les faits extraits. Les faits extraits apportent surtout sur les questions de mise à jour et les questions temporelles. *À mesurer, pas à supposer.*
- H2. Un seuil de score BM25 calibré suffit à s'abstenir sur les questions sans preuve de LongMemEval (`*_abs`) avec une précision utile, sans appeler le modèle.
- H3. Le stemmer Porter dégrade le rappel en français. La tokenisation `unicode61 remove_diacritics 2` sans stemmer, ou les trigrammes, font mieux sur un corpus bilingue.
- H4. Rejouer `llm_cache` (clé = hash du prompt) ne suffit pas pour reconstruire la base. Il faut stocker l'extraction **par bloc** (hash du bloc → items JSON). Le prompt dépend de l'état de la base (taxonomie, tâches ouvertes), donc il n'est pas reproductible.
- H5. L'arbre thématique et `connect` n'améliorent pas la récupération mesurée. On les désactive par défaut, sans supprimer le code, jusqu'à preuve du contraire.

Chaque ajout est comparé à l'alternative la plus simple citée dans son lot. Il n'est gardé que si le gain mesuré dépasse le bruit (graine fixe, mêmes questions) et justifie son coût en appels, en tokens et en lignes de code.

## Lots

### L0 — Coûts désactivés par défaut (petit, réversible)

- `ingest.auto_connect = false`, routage taxonomique et résumés de `consolidate` désactivés par défaut. Synthèses : déjà hors du démon (`daemon_llm = false`). Les commandes explicites (`sb connect`, `sb synth`, `sb consolidate`) restent disponibles.
- Le gabarit `config.toml` écrit ces valeurs explicitement. Une config existante qui contient `auto_connect = true` garde donc son comportement : le noter dans le CHANGELOG et vérifier la config du serveur maison avant déploiement.
- **Acceptation** : une ingestion avec la config par défaut fait exactement un appel par lot (test `pipeline.rs`).

### L1 — Benchmark reproductible (`crates/sb-bench`, binaire hors du cœur)

- Jeux : LongMemEval-S et LoCoMo, téléchargés par un script dans `bench/data/` (ignoré par git, sommes de contrôle vérifiées, jamais commités ; LoCoMo est sous CC BY-NC). Plus une suite maison FR/EN dans le dépôt, avec des questions temporelles, des mises à jour, des contradictions et des questions sans réponse.
- Systèmes comparés, avec la même interface `fn retrieve(question, as_of) -> Vec<EvidenceId>` :
  1. **existant** : `retrieval::memory_context` après ingestion ;
  2. **BM25 brut** : sessions ou tours bruts dans FTS5, sans extraction ;
  3. **contexte complet** : tout l'historique. Borne de coût, rappel = 1 par construction ;
  4. **faits + preuves** : BM25 sur les faits, remontée vers les blocs sources ;
  5. **hybride expérimental** : fusion RRF de 2 et 4, plus un filtre temporel. Embeddings locaux seulement derrière une feature, jamais par défaut.
- Métriques : rappel@k et nDCG@k sur les identifiants de preuve fournis par les jeux, tokens renvoyés, latence, précision et rappel d'abstention. La justesse des réponses jugée par un LLM vient plus tard, en option, sur un échantillon fixe et avec un plafond de coût.
- Les systèmes 1 et 4 demandent une extraction LLM. Elle est faite une fois sur un échantillon fixe, mise en cache par bloc, puis rejouée gratuitement (prérequis partiel de L4).
- **Acceptation** : `cargo run -p sb-bench -- --suite local` sans réseau donne un rapport JSON et un tableau Markdown identiques d'une exécution à l'autre.

### L2 — Mémoire temporelle

- Colonnes `valid_from`, `valid_to` (validité du fait dans le monde), `observed_at` (date d'acquisition, distincte de `recorded_at`). Nouvelle table `memory_relations(memory_id, other_id, relation ∈ {corroborates, contradicts, corrects, retracts}, block_id, created_at)` : la révision est un événement avec sa provenance, jamais une réécriture.
- L'extraction peut émettre `corrects` ou `retracts` vers un fait existant, quand le journal dit « en fait non… ». Sans cible sûre, on émet `contradicts` et on garde les deux faits.
- Alternative simple à battre : « le plus récent par `recorded_at` gagne ».
- **Acceptation** : la suite maison (mises à jour, contradictions, rétractations) et les catégories *knowledge-update* et *temporal-reasoning* de LongMemEval progressent par rapport à L1, sans régression ailleurs.

### L3 — Récupération evidence-first

- Le résultat est une liste de **preuves** (texte du bloc, `fichier:ligne`, date). Les faits servent d'index et d'annotation. Filtre `as_of` et fenêtre temporelle extraite de la question (`dates.rs`).
- Tokenisation choisie par mesure (H3). Index FTS reconstruit, sans perte de données.
- Abstention : sans preuve au-dessus du seuil calibré, `ask` répond « pas trouvé » sans appeler le modèle (H2).
- **Acceptation** : gain de rappel@5 par rapport au BM25 brut, ou égalité avec moins de tokens. Précision d'abstention ≥ cible fixée après la mesure L1.

### L4 — Portabilité et effacement

- `sb export` : JSONL versionné des sources, blocs, extractions par bloc, mémoires, relations et actions. Les journaux Markdown restent la source de vérité.
- `sb rebuild` : base neuve depuis Markdown + export, **zéro appel LLM**. Test : `rebuild(export(db))` a le même contenu logique que `db`.
- `sb forget <requête|bloc|fichier>` : efface les blocs, mémoires, FTS, cache d'extraction et `llm_cache` liés, puis `VACUUM`. Le rapport liste les sauvegardes antérieures qui contiennent encore les données.
- **Acceptation** : test aller-retour, et après `forget` le texte n'apparaît plus dans le fichier SQLite (`grep` sur le binaire).

### L5 — Crate `sb-memory`

- Contenu : journal (parse/blocs), schéma mémoire, `apply` sans tâches, récupération, export/rebuild/forget. Une interface `Extractor` (blocs → items JSON) remplace la dépendance à `inference::Provider`. Fournisseurs, tâches, agenda et interfaces restent dans `sb-core` et le binaire, branchés par un crochet sur les items non mémoire.
- **Acceptation** : `cargo tree -p sb-memory` ne contient ni reqwest, ni ratatui, ni tiny_http. Le benchmark tourne contre `sb-memory` seul.

## Hors périmètre

Nouvelles applications, agents autonomes, graphes complexes (type Graphiti), auto-édition de mémoire par le modèle (type MemGPT), apprentissage. LongMemEval, LoCoMo, MemGPT, Mem0 et Graphiti servent de références expérimentales.

## Règles de travail

Petits commits atomiques sur une branche `memory-core`. `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` et `cargo test --workspace --locked` passent à chaque commit. Toute migration est additive, testée sur une copie de la vraie base, et précédée d'une sauvegarde. Aucune suppression de fonctionnalité avant évaluation.
