//! Tasks that are only a message get a draft, not a work session; the others get a
//! session even without a due date (fictitious data, no model, no network).

use chrono::{TimeZone, Utc};
use second_brain::Brain;
use second_brain::config::Config;
use second_brain::inference::Provider;
use second_brain::tasks::is_message_task;

fn brain(d: &std::path::Path, skip: bool) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), language: "fr".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.schedule.work_hours = vec!["daily 10:00-21:00".into()];
    c.schedule.plan_undated = true;
    c.schedule.skip_message_tasks = skip;
    Brain::open_with(d, c, Provider::None, Utc.with_ymd_and_hms(2026, 12, 8, 8, 0, 0).unwrap()).unwrap()
}

fn id(b: &Brain, title: &str) -> i64 {
    b.conn.query_row("SELECT id FROM tasks WHERE title = ?1", [title], |r| r.get(0)).unwrap()
}

#[test]
fn message_words() {
    for t in [
        "Envoyer à Paul la demande de remboursement",
        "Répondre à Camille sur le projet",
        "Poster le message dans le groupe Slack",
        "Relancer l'agence",
        "Écrire à la scolarité",
        "Contacter les anciens du club",
        "Demander à Paul combien de personnes viennent",
        "Confirmer sa présence au repas de fin d'année",
    ] {
        assert!(is_message_task(t), "{t}");
    }
    for t in [
        "Écrire le rapport de stage",
        "Trier mes mails de la semaine",
        "Préparer le mail de rentrée et les slides",
        "Réviser le chapitre 3",
        "Demander un devis pour la salle",
        "Faire le SIPOC du rapport",
    ] {
        assert!(!is_message_task(t), "{t}");
    }
}

#[test]
fn message_tasks_get_no_session() {
    let d = tempfile::tempdir().unwrap();
    let b = brain(d.path(), true);
    second_brain::tasks::add(&b, "Envoyer à Paul la demande de remboursement").unwrap();
    second_brain::tasks::add(&b, "Écrire le rapport de stage ~1h").unwrap();
    let diff = second_brain::planner::compute(&b).unwrap();
    let (msg, work) = (id(&b, "Envoyer à Paul la demande de remboursement"), id(&b, "Écrire le rapport de stage"));
    assert!(diff.create.iter().any(|(t, _)| *t == work), "undated work task gets a session");
    assert!(!diff.create.iter().any(|(t, _)| *t == msg), "message task: a draft, no session");

    // Option off: the message task is planned like any other task.
    let d2 = tempfile::tempdir().unwrap();
    let b2 = brain(d2.path(), false);
    second_brain::tasks::add(&b2, "Envoyer à Paul la demande de remboursement").unwrap();
    let diff2 = second_brain::planner::compute(&b2).unwrap();
    assert!(!diff2.create.is_empty());
}
