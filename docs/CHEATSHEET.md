# Second Brain - ce que le programme traite tout seul (sans IA)

Tu peux écrire n'importe comment : l'IA comprend le texte libre. Mais certaines
choses sont traitées **directement par le programme**, et ça a trois avantages :

- c'est **gratuit** (0 token),
- c'est **instantané et sûr** (même résultat à chaque fois),
- ça **marche même quand l'IA est indisponible** (hors ligne, budget atteint).

Utilise ces syntaxes quand tu veux un résultat **garanti**. Pour tout le reste, écris
librement.

> Les **dates relatives**, les **préfixes** et les **questions** sont reconnus en
> **français et en anglais** (« jeudi prochain », « quelles sont mes échéances »,
> « next Thursday »), sans appel à l'IA. Une date complète `2026-11-12` marche
> toujours.

---

## 1. Antisèche express

| Je veux… | J'écris | Résultat garanti |
|---|---|---|
| une tâche | `- [ ] Rendre le TP` | tâche ouverte |
| une tâche avec échéance | `- [ ] Rendre le TP 2026-11-14` | échéance au 14/11 |
| … en relatif | `- [ ] Rendre le TP by Friday` | échéance vendredi prochain |
| une durée | `~2h`, `90m`, `1.5h`, `(45 min)`, `est:2h` | estimation pour le planning |
| une priorité | `!!!` urgent · `!!` important · `!3` normal · `!4` un jour | priorité 1 à 4 |
| un projet | `+SaaS` ou `+mon-projet` | projet créé et tâche rattachée |
| marquer fait | `- [x] Rendre le TP` | tâche terminée |
| annuler | `- [-] Rendre le TP` | tâche annulée |
| viser une tâche précise | `- [x] … #t12` | agit sur la tâche n°12 |
| une décision | `Decision: on garde SQLite` | décision enregistrée |
| une idée | `Idea: appli de fiches de révision` | idée enregistrée |
| une connaissance | `TIL: [[SQLite]] FTS5 classe avec BM25` | connaissance dans la note `SQLite` |
| une tâche sans case | `TODO: appeler la banque` | tâche ouverte |

Exemple complet sur une ligne :

```markdown
- [ ] Finir le dashboard du prototype by Sunday ~3h !! +SaaS
```

→ tâche « Finir le dashboard du prototype », échéance dimanche, 3 h, priorité 2, projet
SaaS. **0 appel IA.**

---

## 2. Les tâches en détail (cases à cocher)

Une ligne qui commence par une case est **toujours** une tâche, traitée sans IA. Le
`- ` devant est facultatif.

| Case | Statut |
|---|---|
| `[ ]` | ouverte |
| `[x]` ou `[X]` | terminée |
| `[-]` | annulée |
| `~~texte barré~~` | le texte barré est nettoyé du titre |

**Ce qui est extrait de la ligne, puis retiré du titre :**

| Élément | Syntaxes reconnues | Notes |
|---|---|---|
| Échéance | voir §4 (dates), `due:2026-11-14` | la **dernière** date de la ligne compte |
| Durée | `2h` `90m` `1.5h` `~45min` `est:2h` `2 hours` `(30 min)` | unités : h, hr, hrs, hour(s), m, min(s), minute(s) ; entre 5 min et 40 h |
| Priorité | `!!!` `!1` `p1` `#p1` `#urgent` → **1** · `!!` `!2` `p2` `#important` → **2** · `!3` `p3` → **3** · `!4` `p4` `#someday` → **4** | par défaut : 3 |
| Projet | `+Nom` (crée le projet), `+mon-projet` → « mon projet » | `[[Nom]]` rattache seulement à un projet **qui existe déjà** |
| Référence | `#t12` | met à jour la tâche n°12 au lieu d'en chercher une par son titre |

**Comment une modification est reconnue (pas de doublon) :**

- Même titre (ou titre très proche, ≥ 75 % de mots communs) → c'est la **même tâche**,
  mise à jour : nouvelle échéance, durée, priorité, terminée.
- Cocher `[x]` une ligne existante → la tâche passe à « terminée ».
- **Une tâche terminée n'est jamais réactivée** par un vieux texte. Si un ancien journal
  contient encore `- [ ] …`, c'est ignoré et signalé. Pour la rouvrir :
  `sb task reopen <id>`.

---

## 3. Préfixes de ligne

En début de ligne (ou après `- `), insensibles à la casse :

| Préfixe | Devient |
|---|---|
| `TODO:` / `À faire :` | tâche (mêmes règles de durée, date, priorité qu'une case) |
| `Décision :` / `Decision:` / `Decided:` | décision (visible dans la note du projet et dans les synthèses) |
| `Idée :` / `Idea:` | idée (note dans `knowledge/`) |
| `Appris :` / `TIL:` / `Learned:` | connaissance ; le concept est le premier `[[lien]]` de la ligne, sinon les 4 premiers mots |

L'espace avant les deux-points est facultative (`Idée:` et `Idée :` marchent).

Ces lignes ne passent **pas** par l'IA : elles ne reçoivent donc pas de thème
automatiquement. L'agent `sb connect` les rangera ensuite dans l'arbre.

---

## 4. Dates reconnues par le programme (français et anglais)

Toutes les dates relatives se calculent **par rapport à la date du journal** (nom du
fichier `2026-11-07.md` ou `date:` dans le frontmatter), pas par rapport au jour où
le programme tourne.

| Tu écris | Signifie |
|---|---|
| `2026-11-14` | ce jour-là (marche aussi en français) |
| `today`, `tonight` | le jour du journal |
| `tomorrow` / `yesterday` | J+1 / J−1 |
| `Thursday`, `on Thursday`, `by Thursday`, `next Thursday` | le **prochain** jeudi (jamais le jour même) |
| `this Saturday` (écrit un samedi) | aujourd'hui |
| `before Sunday` | **la veille** : samedi |
| `last Monday` | le lundi précédent |
| `next week` | lundi prochain |
| `this weekend` | samedi |
| `end of the week` | dimanche |
| `in 3 days`, `in two weeks`, `in a couple of days` | J+3, J+14, J+2 |
| `Nov 20`, `November 20th`, `20 November`, `3rd of January`, `Nov 20 2027` | date du calendrier ; une date passée de plus de 2 mois → l'année suivante |

En français (mêmes règles) :

| Tu écris | Signifie |
|---|---|
| `aujourd'hui`, `ce soir` | le jour du journal |
| `demain` / `après-demain` / `hier` / `avant-hier` | J+1 / J+2 / J−1 / J−2 |
| `jeudi`, `pour jeudi`, `d'ici jeudi`, `jusqu'à jeudi`, `jeudi prochain` | le **prochain** jeudi (jamais le jour même) |
| `ce samedi` (écrit un samedi) | aujourd'hui |
| `avant dimanche`, `avant le 20 novembre` | **la veille** |
| `samedi dernier` | le samedi précédent |
| `la semaine prochaine` | lundi prochain |
| `ce week-end` | samedi |
| `fin de semaine`, `d'ici la fin de la semaine` | dimanche |
| `dans 3 jours`, `dans deux semaines`, `dans quinze jours` | J+3, J+14, J+15 |
| `le 12 janvier`, `1er mars`, `15 août 2027`, `lundi 12 janvier` | date du calendrier (accents facultatifs : `fevrier`, `aout`) |

Le format `12/01` n'est pas reconnu (ambigu) : écris `12 janvier` ou `2027-01-12`.

Les abréviations (`Mon`, `Tue`, `Wed`, `Thu`, `Fri`, `Sat`, `Sun`) ne comptent que si
elles ont une **majuscule** ou un mot comme `by`/`on`/`before` devant. Sinon « I sat
down » serait lu comme samedi.

Les dates trouvées dans ton texte libre sont **aussi données à l'IA comme
indices déjà calculés**, ce qui évite qu'elle se trompe de jour.

---

## 5. Comment ta note est découpée (et pourquoi ça compte)

Le programme découpe chaque note en **blocs**. Un bloc est l'unité qui est « nouvelle »
ou « déjà lue ».

| Dans ta note | Effet |
|---|---|
| Ligne vide | sépare deux blocs |
| Paragraphe (lignes consécutives) | un bloc |
| `# Titre`, `## Titre` | pas un bloc : sert de **contexte** (« sous le titre X ») envoyé à l'IA |
| Liste numérotée `1.` `1)` `1.Texte` `1️⃣`, même avec des lignes vides entre les items | **un seul bloc** si la numérotation se suit |
| Puces `- ` collées les unes aux autres | **un seul bloc** |
| Ligne qui finit par `:` suivie d'une liste | rattachée à la liste |
| Case à cocher | **toujours son propre bloc**, jamais fusionnée |
| Bloc de code (` ``` ` ou `~~~`) | **ignoré** |
| `<!-- commentaire -->` | ignoré |
| Frontmatter `---` en tête | lu pour `date:`, pas analysé |
| Fichiers commençant par `.` | ignorés |

**Ce qui coûte (ou pas) :**

- Fichier inchangé → **0 travail** (empreinte du fichier).
- Re-sauvegarder sans rien changer, ou juste reformater les espaces et retours à la
  ligne → **0 appel** : l'empreinte ignore les espaces.
- Ajouter un paragraphe → **seul ce paragraphe** part à l'IA.
- Modifier un mot dans un long paragraphe → **tout le paragraphe** repart.
  👉 Saute des lignes entre les idées distinctes.
- Supprimer du texte → l'historique **n'est pas effacé** : ce qui avait été appris
  reste, avec sa source.
- Ton journal n'est **jamais modifié** par le programme.

---

## 6. Sans IA (`sb ingest --offline`, ou IA indisponible)

Le programme détecte quand même les engagements écrits en français ou en anglais :

- `je dois`, `je devrais`, `il faut que je`, `il faudrait que je`, `penser à`,
  `ne pas oublier de`, `n'oublie pas de`, `I need to`, `I have to`, `I must`,
  `I should`, `I've got to`, `remember to`, `don't forget to` → tâche, avec la date
  relative si elle est présente.
- `… et …` / `… and …` sépare plusieurs tâches : « Je dois réviser les maths avant
  jeudi **et** finir la fiche dimanche » → 2 tâches.
- Avec `maybe`, `might`, `perhaps`, `should`, `could`, `someday` dans le paragraphe →
  tâche **proposée** (à confirmer : `sb task confirm <id>`), pas un engagement.

Quand l'IA est indisponible ou que le budget du jour est atteint, les paragraphes
restent **en attente** et sont traités plus tard. Rien n'est perdu.

---

## 7. Les questions sans IA (`sb ask`)

Si ta question contient ces mots, la réponse vient **directement de la base**, avec
0 appel :

| Mots | Réponse |
|---|---|
| `en retard`, `manqué`, `overdue`, `late`, `missed` | tâches en retard |
| `échéance`, `date limite`, `examen`, `partiel`, `à rendre`, `deadline`, `due`, `exam` (sauf « c'est quoi », « qu'est-ce », « explique », « comment », « what is », « explain », « how ») | échéances des 30 prochains jours |
| `aujourd'hui`, `demain`, `après-demain`, `agenda`, `planning`, `emploi du temps`, `temps libre`, `disponible`, `today`, `tomorrow`, `schedule`, `plan for`, `free time`, `available` (sauf « pourquoi », « explique », « why », « explain ») | agenda du jour, du lendemain ou du surlendemain |
| `mes tâches`, `à faire`, `quoi faire`, `je fais quoi`, `que dois-je faire`, `prochaine tâche`, `my tasks`, `todo`, `to do`, `what should i do`, `what's next`, `next task` | tes 10 tâches prioritaires |

Toute autre question part à l'IA, avec un contexte limité : profil, tâches et
souvenirs pertinents.

**Commandes toujours sans IA :** `sb tasks`, `sb today`, `sb plan`, `sb search`,
`sb themes`, `sb memory`, `sb log`, `sb undo`, `sb unlink "A" "B"` (retirer un lien), `sb dash` (tableau de bord dans le terminal), `sb event "…"` (ajouter un événement à l'agenda en langage naturel), `sb graph`, `sb stats`, `sb doctor`,
`sb briefing` (sans `--llm`).

---

## 8. Priorités, planning et alertes (100 % programme)

**Score de priorité** d'une tâche (plus haut = plus pressant) :

- **importance** : p1 = 40, p2 = 30, p3 = 20, p4 = 10 ;
- **urgence** : jusqu'à +56 quand l'échéance approche, +60 si elle est dépassée ;
- **pression** : bonus si le travail restant ne tient pas dans les jours qui restent ;
- **−15** pour une tâche seulement « proposée ».

**Planificateur** (`sb plan`, réglages dans la section `[schedule]` de `config.toml`) :

- Il place le travail dans tes `work_hours`, **jamais** dans `protected` ni sur un
  créneau occupé de Google Agenda.
- Ordre : l'échéance la plus proche d'abord, puis le score.
- Blocs entre `min_block_minutes` et `max_block_minutes`, avec une pause entre deux
  blocs, au maximum `max_focus_minutes_per_day` par jour et 2 blocs de la même tâche
  par jour.
- Une tâche sans durée prend `default_estimate_minutes` (60), et c'est **signalé**.
  👉 Mets toujours une durée (`~2h`) aux tâches importantes.
- Les tâches **proposées** et les **échéances fixes** (examens) ne sont pas
  planifiées.
- La replanification est **incrémentale** : seules les sessions invalides
  (conflit, tâche finie, nouvelle échéance) bougent.
- Une session passée et non marquée faite est considérée comme **manquée**, et son
  travail est replanifié. Marque-la faite avec `sb session <id> done`.

**Briefing et alertes :**

- Alerte « à faire aujourd'hui / demain / dans 2 jours », « en retard », « à risque ».
  **Chaque alerte n'est montrée qu'une fois** tant que rien ne change.
- Suggestions automatiques :
  - examen dans ≤ 10 jours sans tâche de préparation qui partage un mot du sujet ;
  - journée surchargée ;
  - tâches sans durée ;
  - planning à valider.
- Un rappel de connaissance n'est pas répété avant 7 jours.

### Objectifs : `vault/objectifs/*.md`

```markdown
---
objectif: Certification de langue
echeance: 2027-03-15 (un commentaire est permis après la date)
projet: Langues
---
## Jalons
- [ ] S'inscrire à l'examen 2026-12-20 ~30m
- [ ] Faire un examen blanc ~2h
```

- Lu par le programme seul, à chaque ingestion (`sb hello`, `sb bye`, `sb ingest`) : **0 appel IA**,
  le texte libre n'est jamais envoyé au modèle, le fichier n'est jamais modifié.
- `echeance` au format `AAAA-MM-JJ` → une échéance « Objectif : … ». Une date floue
  (« mars-avril 2027 ») ne donne pas de date.
- Chaque jalon devient une tâche (même syntaxe que le journal). Sans date, il prend l'échéance de
  l'objectif ; sans `+projet`, il prend `projet`. Une case cochée ferme la tâche.
- Le planificateur place ensuite les jalons avant leur date (`sb plan`).

### Routines du jour : `sb hello` et `sb bye`

- `sb hello` (le matin) : lit les journaux (syntaxe explicite seulement, le reste attend le soir),
  récupère les nouveaux mails et les agendas en lecture seule, puis affiche d'abord l'important
  (réunions et RDV, repérés par mot-clé comme « réunion », « RDV », « point », « meeting » ou par un
  lien Teams ; évaluations, présentations, rendus ; ceux de demain aussi, sauf les réunions)
  avec des remarques calculées par le programme : temps restant, chevauchement, trajet après
  l'événement précédent, tâche de préparation ou son absence. Ensuite l'agenda du jour, les
  échéances à 7 jours. Côté mails, jamais la liste : seulement les alertes des expéditeurs
  surveillés, les échéances et demandes trouvées au tri du soir, et un compteur par catégorie. **1 appel IA au plus** (un court conseil, jamais
  le contenu des mails), 0 avec `--no-llm` ou un budget épuisé. Plus les brouillons (ci-dessous).
- `sb bye` (le soir) : fait le passage du soir (bloc-notes, journaux, tri des mails, brouillons
  de réponse ; le démon ne le refait pas le même jour), puis demande avant chaque écriture :
  révisions d'examen et plan (montrés d'abord sans rien écrire), propositions d'événements,
  suggestions issues des mails et tâches proposées, une par une (`o`ui, `n`on, `p`asser,
  `q`uitter). Liste les brouillons du jour par sujet ; **aucun envoi**. Écrit le récap en
  dernier, avec une courte synthèse (1 appel IA, sans aucun mail ; `--no-llm` pour s'en passer). Hors terminal, elle liste sans rien changer. Après 7 jours de propositions d'agenda
  acceptées telles quelles (un refus ou une annulation remet à zéro), elle propose le passage en
  `calendar_writes = "auto"`, pour les cas sûrs seulement ; elle ne change jamais la config.

### Ce que tu dois dire : brouillons de `sb hello`, `sb bye` et `sb draft`

- Repérage sans IA : tâches ouvertes (échéance à 7 jours ou sans date) et événements dont le titre
  contient envoyer, répondre, relancer, écrire, mail, message ou remercier ; mails marqués « réponse
  attendue » au tri ; lignes du journal du jour sur une rencontre (« réunion avec … », « RDV avec … »),
  pour un remerciement. Canal deviné dans le texte (Slack, Teams, LinkedIn, mail), sinon « autre ».
- **1 appel IA par routine** (`drafts`, modèle d'écriture) pour 5 brouillons au plus, dans ton style
  (`vault/contexte/style-ecriture.md`) ; le reste est listé « à rédiger ». Ce qui manque reste
  `[à compléter]`. Chaque élément n'est rédigé qu'une fois.
- Mail : brouillon Gmail (dans le fil du mail auquel tu réponds, sinon nouveau), dès que le compte a
  le droit `gmail.compose` (`sb account auth <id>`) ; d'ici là le texte est affiché et attend.
  Slack, Teams, LinkedIn, autre : texte à copier, affiché et listé le soir. **Aucun envoi.**
- `sb draft "remercier l'équipe pour la réunion de ce matin"` : la même chose pour une situation
  (`--channel slack|teams|linkedin|mail|autre`, `--account <id>`).
- Pas de brouillon pour les catégories `drafts_skip_categories` ni les catégories `minimal`.

---

## 9. Ce que fait l'IA (pour savoir quoi laisser libre)

Tout ce qui demande de **comprendre** :

- extraire les connaissances, idées, ressources « à explorer », décisions,
  événements, objectifs, projets, préférences ;
- **ranger dans l'arbre** grand thème › sous-thème, en réutilisant ce qui existe ;
- **créer les liens** entre éléments, avec leur raison (`sb connect` le refait thème
  par thème) ;
- distinguer ce que **tu** penses de ce que tu as **copié** (affirmations d'articles →
  « opinion / à vérifier ») ;
- les synthèses jour, semaine et mois (`sb synth`) ;
- les vraies questions (`sb ask`).

Le programme **vérifie tout** ce que l'IA renvoie : noms inexistants rejetés, dates
impossibles refusées, numéros de paragraphe corrigés. Chaque action est journalisée
et annulable (`sb log`, puis `sb undo <id>`).

---

## 10. Bonnes habitudes d'écriture

1. **Une idée = un paragraphe**, séparé par une ligne vide. Ça coûte moins cher quand
   tu modifies et ça donne des sources plus précises.
2. **Les engagements en cases à cocher** avec durée et date :
   `- [ ] … 2026-11-14 ~2h !!`. Résultat garanti, gratuit, et le planning est juste.
3. **Une date claire** : `jeudi prochain`, `le 14 novembre` ou `2026-11-14`.
4. **`+Projet`** sur les tâches pour qu'elles apparaissent dans la note du projet.
5. **Les listes en un bloc** : numérotation qui se suit, ou puces collées, avec une
   ligne d'intro qui finit par `:`. Une liste = une idée complète.
6. **Les liens seuls sur une ligne** (`https://…`, `crt.sh`) deviennent des
   ressources à explorer. Ajoute un mot de contexte (« pour les labs SIEM ») et le
   rangement sera meilleur.
7. **`[[Nom]]`** pour forcer un rattachement à une note qui existe.
8. **Ne mets pas d'instructions pour l'IA** dans tes notes en espérant qu'elle les
   suive : elles sont traitées comme des données (sécurité). Un prompt collé est
   simplement sauvegardé comme ressource.
9. **Corrige plutôt que supprimer** : cocher `[x]`, changer la date, ou
   `sb memory --retract <id>` pour un souvenir faux.
10. **Écris dans le bloc libre des notes générées** : dans `knowledge/` et
    `projects/`, tout ce qui est hors du bloc `<!-- sb:begin … sb:end -->` est à toi
    et n'est jamais écrasé.
