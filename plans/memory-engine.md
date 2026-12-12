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

## Mesures de référence (L1, 2026-12-10)

`bench/results/`, hors ligne, sans modèle. Comparaison à budget de tokens égal : à k égal, un système qui renvoie des sessions entières paraît meilleur parce qu'il consomme 10 à 40 fois plus de tokens.

| LongMemEval-S, 470 questions | all@1k | all@4k | all@16k |
| --- | --- | --- | --- |
| existant (blocs-paragraphes, BM25) | **0.838** | **0.955** | **0.998** |
| BM25 tours bruts | 0.666 | 0.870 | 0.970 |
| BM25 sessions | 0.045 | 0.245 | 0.830 |
| hybride RRF | 0.657 | 0.845 | 0.970 |
| récence (contexte complet = 123k tokens) | 0 | 0.015 | 0.057 |

- **Granularité.** L'unité « bloc » du moteur (paragraphe) est le meilleur grain de preuve. Avec 4 000 tokens, elle retrouve toutes les preuves dans 95,5 % des cas, contre 123 000 tokens pour le contexte complet. L'écart avec les tours bruts est surtout net sur *multi-session* (0.89 contre 0.74) et *temporal-reasoning* (0.95 contre 0.80). On garde le bloc comme unité de preuve.
- **Hybride RRF** : ne bat pas son meilleur membre. Rejeté.
- **H3 (tokenisation).** Sur l'anglais, ni « sans stemmer » ni « trigrammes » ne gagnent. Sur le français, rien n'est tranché : la suite locale est trop petite. Il faut un jeu FR plus grand avant de changer l'index.
- **Petite mémoire.** Dans la suite locale (456 tokens au total), la recherche lexicale rate 23 % des questions : aucun mot commun, questions dans l'autre langue, mises à jour, corrections. Tout envoyer fait 100 % pour un coût dérisoire. Il faut donc, en L3, envoyer toute la mémoire quand elle tient dans le budget, avant de rechercher.
- **H2 (abstention).** L'AUROC du meilleur score BM25 vaut 0,68 à 0,71 sur LongMemEval et moins de 0,5 sur LoCoMo, dont les questions adverses reprennent le vocabulaire du corpus. Un seuil lexical ne suffit pas pour s'abstenir. Il faudra une vérification de couverture de la question par les preuves (L3), mesurée contre ce seuil.
- **LoCoMo** est saturé à 4 000 tokens (≥ 0,99 partout) : seul le budget de 1 000 tokens départage les systèmes.
- **H1** reste ouverte : le système « faits » n'est pas encore mesuré, faute de cache d'extraction par bloc (L4).

## Avancement (branche `memory-core`)

| Lot | État | Commit |
| --- | --- | --- |
| L0 passes coûteuses désactivées | fait | `0d7824c` |
| L1 benchmark | fait, sans le système « faits » | `ec512b6`, `75c34f1`, `4d99aaa` |
| L1b exactitude des réponses (`--answers`) | fait : 4 conditions (sans mémoire, moteur, moteur amélioré, preuves annotées), juge par lots | `8b161e8`, `07e43e4` |
| L3a mémoire entière si elle tient, abstention sans appel si aucune preuve | fait (suite locale : 59 % → 100 % des preuves) | `8ebaa84`, `a10cac6` |
| L3b budget de preuves de `ask` : 800 → 16 000 tokens | fait, mesuré (voir ci-dessous) | `1086510` |
| L2a preuves datées + règle « le plus récent l'emporte » | fait, mesuré : suffisant | `6f73ef7` |
| L2b schéma temporel (validité, relations) | **écarté** : aucune erreur observée ne le demande | — |
| L4a extraction stockée par bloc, export / import sans modèle | fait | `d67dedb` |
| L4b export v2 (corrections, rétractations, tâches), `correct`, `forget` vérifiable | fait, deux relectures indépendantes | voir `git log` |
| L5a crate `sb-memory` : API stable, exemple, sans pile réseau | fait (façade sur `sb-core`) | voir `git log` |
| L5b déplacer les modules mémoire dans `sb-memory` | à faire, API inchangée | — |

### Exactitude des réponses (2026-12-10)

Réponses de Claude Haiku, jugées par Claude Sonnet contre les réponses de référence. LongMemEval-S, 20 questions par catégorie (140), part des questions avec réponse justes :

| contexte donné au modèle | justes | tokens de contexte |
| --- | --- | --- |
| aucun | 0 % | 0 |
| `ask` d'origine : 800 tokens de résultats | 50 % | 584 |
| 4 000 tokens | 71 % | 3 751 |
| 8 000 tokens | 75 % | 7 768 |
| 16 000 tokens | 84 % | 15 805 |
| preuves annotées seules (plafond de la récupération) | 83 % | 169 |

- Le goulot n'était pas la recherche mais le budget : 800 tokens coupaient des preuves que BM25 avait trouvées. Le défaut passe à 16 000 tokens pour la recherche comme pour la « mémoire entière ». Coût : environ 0,005 $ par question en équivalent API Haiku, +0,8 s.
- Trier les preuves par date : pas de gain (différence sous le bruit du juge, environ 0,06). Rejeté.
- Suite locale : 100 % avec la mémoire entière, y compris mises à jour, corrections et questions sans réponse ; 0 % sans mémoire.
- **L2b.** À 16 000 tokens, *knowledge-update* fait 100 % et *temporal-reasoning* 95 %. Les erreurs restantes sont des comptes et des totaux sur plusieurs sessions (8), des questions de conseil où la consigne « uniquement les notes » fait refuser (7), deux questions sans réponse auxquelles le modèle répond quand même, et un calcul de dates. Aucune ne vient d'un conflit entre versions d'un fait : le schéma de validité n'est pas ajouté.
- Pistes mesurables ensuite : agrégation multi-sessions (le système « faits », H1), et une consigne qui autorise des conseils généraux en les distinguant des notes.

Décisions :
- Les mémoires extraites avant la migration 8 n'ont pas d'extraction stockée. Un `sb reprocess` par fichier les rend exportables (environ 1 appel par fichier).
- `sb-memory` est d'abord une façade : l'API (ingest, search, context, history, correct, retract, forget, export, import) est fixée et testée avant de déplacer le code. `cargo tree -p sb-memory` ne contient ni reqwest, ni ratatui, ni tiny_http (vérifié en CI) ; le fournisseur API Anthropic est derrière la feature `anthropic-api` de `sb-core`.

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
