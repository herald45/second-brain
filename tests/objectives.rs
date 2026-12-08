//! Goals in vault/objectifs become dated tasks the planner places (fictitious data,
//! no model).

use chrono::{TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::Config;
use second_brain::inference::Provider;

const GOAL: &str = "---
objectif: Certification de langue
echeance: 2027-03-15 (date à confirmer)
projet: Langues
---
# Certification

Texte libre : jamais lu par le modèle.

## Jalons

- [ ] S'inscrire à l'examen 2026-12-20 ~30m
- [ ] Faire un examen blanc ~2h
- [x] Choisir le centre d'examen
";

fn brain(d: &std::path::Path) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), language: "fr".into(), ..Default::default() };
    c.calendar.enabled = false;
    Brain::open_with(d, c, Provider::None, Utc.with_ymd_and_hms(2026, 12, 8, 8, 0, 0).unwrap()).unwrap()
}

fn task(b: &Brain, title: &str) -> (String, String, Option<String>, Option<String>, String) {
    b.conn
        .query_row(
            "SELECT t.kind, t.status, t.due, e.name, t.origin FROM tasks t LEFT JOIN entities e ON e.id = t.project_id
             WHERE t.title = ?1",
            [title],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap()
}

#[test]
fn milestones_become_dated_tasks_and_get_planned() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let dir = b.vault().join("objectifs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("certif.md"), GOAL).unwrap();

    let rep = second_brain::ingest::ingest_all(&b).unwrap();
    assert_eq!(rep.llm_calls, 0);
    let due = Some("2027-03-15".to_string());
    let proj = Some("Langues".to_string());
    assert_eq!(
        task(&b, "Objectif : Certification de langue"),
        ("deadline".into(), "open".into(), due.clone(), proj.clone(), "objective".into())
    );
    let (kind, status, d1, p1, _) = task(&b, "S'inscrire à l'examen");
    assert_eq!((kind.as_str(), status.as_str(), d1.as_deref(), p1), ("task", "open", Some("2026-12-20"), proj.clone()));
    let (_, _, d2, p2, _) = task(&b, "Faire un examen blanc");
    assert_eq!((d2, p2), (due.clone(), proj.clone()), "no date: the goal's due date");
    assert_eq!(task(&b, "Choisir le centre d'examen").1, "done");
    let n: i64 = b.conn.query_row("SELECT count(*) FROM blocks", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "the goal's free text is not queued for the model");

    // Unchanged: nothing read again.
    assert_eq!(second_brain::ingest::ingest_all(&b).unwrap().files_changed, 0);

    // The planner places the milestones before their due dates.
    let diff = second_brain::planner::compute(&b).unwrap();
    let id: i64 =
        b.conn.query_row("SELECT id FROM tasks WHERE title=\"S'inscrire à l'examen\"", [], |r| r.get(0)).unwrap();
    assert!(
        diff.create.iter().any(|(t, iv)| *t == id && iv.end <= Utc.with_ymd_and_hms(2026, 12, 21, 0, 0, 0).unwrap())
    );

    // A checked box closes the task; nothing is written in the vault.
    std::fs::write(dir.join("certif.md"), GOAL.replace("- [ ] S'inscrire", "- [x] S'inscrire")).unwrap();
    second_brain::ingest::ingest_all(&b).unwrap();
    assert_eq!(task(&b, "S'inscrire à l'examen").1, "done");
    assert!(std::fs::read_to_string(dir.join("certif.md")).unwrap().contains("- [x] S'inscrire"));
}

#[test]
fn a_vague_due_date_gives_no_date() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path());
    let dir = b.vault().join("objectifs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("x.md"),
        "---\nobjectif: Plus tard\necheance: printemps 2027\n---\n## Jalons\n- [ ] Se renseigner\n",
    )
    .unwrap();
    second_brain::ingest::ingest_all(&b).unwrap();
    let deadlines: i64 =
        b.conn.query_row("SELECT count(*) FROM tasks WHERE kind='deadline'", [], |r| r.get(0)).unwrap();
    assert_eq!(deadlines, 0);
    assert_eq!(task(&b, "Se renseigner").2, None);
}
