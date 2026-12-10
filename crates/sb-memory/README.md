# sb-memory

A local-first personal memory engine. You write dated notes in Markdown; you ask
a question and get back the evidence, dated and with its source (`file:line`),
ready to hand to any model. Everything lives in one directory you own.

```rust
use sb_memory::Memory;

let mem = Memory::open("my-memory".as_ref(), None)?;            // no model needed
mem.write(chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(), "Moved to Lyon today.")?;
mem.ingest()?;
let ctx = mem.context("Where do I live?")?;                     // evidence, no model call
// your_model(sb_memory::ANSWER_INSTRUCTIONS, &format!("{}\nQuestion: Where do I live?", ctx.text))
```

Run the full example (offline, rule-based extractor):

```sh
cargo run -p sb-memory --example minimal
```

## API

| call | what it does | model call |
|---|---|---|
| `Memory::open(home, extractor)` | open or create a memory directory | no |
| `write(date, text)` | append a paragraph to `vault/journal/<date>.md` | no |
| `ingest()` | read changed notes; extract new paragraphs | one per batch of new text, only with an extractor |
| `search(query, n)` | BM25 over memories and note paragraphs | no |
| `context(question)` | the evidence for a question (see below) | no |
| `history(id)` | every version of a fact, oldest first | no |
| `correct(id, text)` | new version written by the user; the old one stays in history | no |
| `retract(id)` | withdraw a memory; its note is untouched | no |
| `forget(selector, dry_run, delete_backups)` | erase paragraphs and everything derived from them, then check the bytes on disk | no |
| `export(out)` / `import(input)` | portable JSON Lines; import rebuilds without the model | no |

An `Extractor` is any `Fn(system, prompt) -> Result<String>`: a hosted model, a
local one, or rules. The engine sends the extraction instructions and the new
paragraphs, numbered `[1]`, `[2]`…, and validates the JSON that comes back
(types, dates, paragraph numbers) before one transaction writes it. Output that
does not validate is rejected and the paragraph is retried later; nothing is
guessed.

## How it works

```
vault/journal/2027-01-01.md      the truth: plain Markdown, never rewritten (except by forget)
        │  file hash unchanged → nothing to do
        ▼
paragraph blocks                 one block per paragraph or whole list, keyed by (file, hash of its text)
        │  new blocks only
        ▼
extractor → JSON → validation    typed memories (profile fact, event, knowledge, decision, idea…)
        │  one transaction; the JSON is stored per block (block_extractions)
        ▼
data/brain.db (SQLite)           memories with provenance → block → file:line, FTS5 index
        │
        ▼
context(question)                whole memory while it fits 16k tokens, else BM25 results within 16k tokens
```

**Evidence first.** `context` returns note paragraphs and memories, each with
its date and source. A small memory is sent whole (nothing to miss); a large one
is searched. When nothing matches, the context is empty and an application can
answer "not in your notes" without calling a model.

**Time.** Each piece of evidence carries its date. The instruction given with
it (`ANSWER_INSTRUCTIONS`, the system prompt to use with `context`) says that the most recent note wins and that a
later correction or cancellation replaces what it corrects. A profile fact with
the same key supersedes the previous one; `history` shows the chain.

**Portability.** The export holds, per paragraph, what the model extracted,
plus the user's corrections, retractions and task states, all keyed by file and
text hash, never by database ids. With the Markdown notes, it rebuilds an
identical memory in a fresh directory with zero model calls.

**Erasure.** `forget` removes the selected paragraphs from the notes, the
memories, tasks and links derived from them, their index entries, cached model
answers, log entries and summaries that quote them. It then compacts SQLite
(`VACUUM`) and searches the database and every note for the text, byte by
byte. It lists backups that still contain it (and deletes them on request) and
warns when the notes' git history still holds it.

## Data model

| table | holds |
|---|---|
| `sources` | one row per note file: path, content hash, date |
| `blocks` | paragraphs: text, hash, line, status (`pending`, `extracted`, `failed`), present or removed |
| `block_extractions` | the validated JSON extracted from each block: the input of export and rebuild |
| `memories` | kind, content, `occurred_on`, `recorded_at`, `origin` (llm, user), status (`active`, `superseded`, `retracted`), `superseded_by`, `block_id` |
| `entities`, `memory_entities`, `links` | what memories are about, and how those things relate |
| `fts` | FTS5 index (`porter unicode61`), BM25 ranking |
| `actions` | audit log with undo |

Schema changes are numbered migrations (`PRAGMA user_version`), additive, run
in a transaction with a foreign key check.

## Measured

`sb-bench` (`bench/README.md`) runs offline on LongMemEval-S, LoCoMo and a small
French/English suite, and can grade final answers with a model.

- **Evidence.** The paragraph block is the best unit: within 4,000 tokens it holds
  every piece of evidence for 95.5% of LongMemEval questions, against 87% for raw
  conversation turns and 25% for whole sessions. Fusing several rankings (RRF), other
  tokenizers and a score threshold for abstention did not beat the simpler choice and
  were dropped.
- **Answers** (Claude Haiku answers, graded against reference answers; 140
  LongMemEval questions, 20 per category). Share of answerable questions answered
  right:

  | context given to the model | right |
  |---|---|
  | none | 0% |
  | 800 tokens of evidence (the engine's earlier default) | 50% |
  | 4k | 71% |
  | 16k (default) | 84% |
  | the annotated evidence only | 83% |

  Knowledge updates are answered right 100% of the time and temporal questions 95%
  at 16k, so no extra validity schema was added. The errors left are counting and
  totals across many sessions, and advice questions where the "use only the notes"
  instruction makes the model decline.

## Limits

- Lexical search only (BM25). Synonyms and paraphrases that share no word with the
  question are missed when the memory is too large to send whole. Embeddings stay
  out until a measurement shows they pay off.
- The index uses an English stemmer. Its effect on French notes has not been
  measured on a large French set yet.
- Extraction quality depends on the model you plug in. Validation rejects malformed
  output; it cannot catch a wrong but well-formed fact.
- This crate wraps `sb-core`, which still holds the Second Brain application's
  tasks and planning: those tables exist in every memory directory. Moving the
  memory modules into this crate is the next step; the API above will not change.
- Git history of the notes is not rewritten by `forget`; it says so.

License: MIT OR Apache-2.0.
