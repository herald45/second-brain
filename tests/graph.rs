//! Declared themes, proposals, note headers and the graph API. No network; mock model.
//! Fictitious data.

use chrono::{TimeZone, Utc};
use second_brain::config::Config;
use second_brain::inference::{Provider, Request};
use second_brain::{Brain, api_graph, ingest, notes, taxonomy};
use std::collections::HashMap;
use std::sync::Arc;

const THEMES: &str =
    "# Thèmes\n\n- Making\n  - Woodwork\n    - Joinery\n  - Pottery\n- Wellbeing (sensible)\n  - Sleep\n";

/// The fake model files everything it reads under the theme named after "theme=" in the block.
fn provider() -> Provider {
    Provider::Mock(Arc::new(|req: &Request| {
        let mut items = vec![];
        for line in req.prompt.lines() {
            let Some(rest) = line.strip_prefix('[') else { continue };
            let Some((n, text)) = rest.split_once("] ") else { continue };
            let Ok(b) = n.parse::<usize>() else { continue };
            let text = text.split_once(") ").filter(|_| text.starts_with("(under heading")).map_or(text, |(_, t)| t);
            let Some((concept, theme)) = text.split_once(" theme=") else { continue };
            items.push(serde_json::json!({"t":"knowledge","b":b,"concept":concept.trim(),
                "point":format!("{} is worth knowing.", concept.trim()),"area":"Making","theme":theme.trim()}));
        }
        Ok(serde_json::json!({ "items": items }).to_string())
    }))
}

fn brain(d: &std::path::Path) -> Brain {
    let mut c = Config { timezone: "Europe/Paris".into(), ..Default::default() };
    c.calendar.enabled = false;
    c.ingest.auto_connect = false;
    Brain::open_with(d, c, provider(), Utc.with_ymd_and_hms(2026, 12, 7, 18, 0, 0).unwrap()).unwrap()
}

fn setup(d: &std::path::Path) -> Brain {
    let b = brain(d);
    std::fs::create_dir_all(b.vault().join("contexte")).unwrap();
    std::fs::write(b.vault().join(taxonomy::THEMES_FILE), THEMES).unwrap();
    b
}

fn journal(b: &Brain, name: &str, text: &str) {
    std::fs::write(b.vault().join("journal").join(name), text).unwrap();
}

fn count(b: &Brain, sql: &str) -> i64 {
    b.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn id_of(b: &Brain, name: &str) -> i64 {
    b.conn.query_row("SELECT id FROM entities WHERE name=?1", [name], |r| r.get(0)).unwrap()
}

#[test]
fn the_hierarchy_is_read_from_an_indented_list() {
    let d = taxonomy::parse_themes(THEMES);
    let names: Vec<(&str, Option<&str>, bool)> =
        d.iter().map(|d| (d.name.as_str(), d.parent.as_deref(), d.sensitive)).collect();
    assert_eq!(
        names,
        vec![
            ("Making", None, false),
            ("Woodwork", Some("Making"), false),
            ("Joinery", Some("Woodwork"), false),
            ("Pottery", Some("Making"), false),
            ("Wellbeing", None, true),
            ("Sleep", Some("Wellbeing"), true),
        ]
    );
    let text = taxonomy::insert_line(THEMES, "Glazes", Some("Pottery"));
    assert!(text.contains("  - Pottery\n    - Glazes\n- Wellbeing"), "{text}");
    let text = taxonomy::insert_line(THEMES, "Music", None);
    assert!(text.ends_with("  - Sleep\n- Music\n"), "{text}");
}

#[test]
fn the_model_proposes_a_theme_and_only_the_user_creates_it() {
    let d = tempfile::tempdir().unwrap();
    let b = setup(d.path());
    journal(&b, "2026-12-07.md", "# Monday\n\nDovetail theme=Joinery\n\nRaku firing theme=Ceramics kilns\n");
    ingest::ingest_all(&b).unwrap();

    // Known theme: attached. Unknown one: a proposal, no entity.
    assert_eq!(count(&b, "SELECT count(*) FROM entities WHERE name='Ceramics kilns'"), 0);
    let dovetail = id_of(&b, "Dovetail");
    assert_eq!(
        count(
            &b,
            &format!(
                "SELECT count(*) FROM links WHERE src={dovetail} AND dst={} AND relation='in_theme'",
                id_of(&b, "Joinery")
            )
        ),
        1
    );
    let props = taxonomy::proposals(&b.conn).unwrap();
    assert_eq!(props.len(), 1);
    assert_eq!(props[0]["name"], "Ceramics kilns");
    assert_eq!(props[0]["parent"], "Making");

    // Accepted from the web app: written into themes.md, then created under its parent.
    let pid = props[0]["id"].as_i64().unwrap();
    taxonomy::accept(&b, pid).unwrap();
    let text = std::fs::read_to_string(b.vault().join(taxonomy::THEMES_FILE)).unwrap();
    assert!(text.contains("  - Ceramics kilns\n"), "{text}");
    let kilns = id_of(&b, "Ceramics kilns");
    assert_eq!(
        count(
            &b,
            &format!(
                "SELECT count(*) FROM links WHERE src={kilns} AND dst={} AND relation='part_of'",
                id_of(&b, "Making")
            )
        ),
        1
    );
    assert!(taxonomy::proposals(&b.conn).unwrap().is_empty());
    assert!(taxonomy::accept(&b, pid).is_err(), "handled once");
}

#[test]
fn note_headers_carry_the_edges_and_your_edit_wins() {
    let d = tempfile::tempdir().unwrap();
    let b = setup(d.path());
    journal(&b, "2026-12-07.md", "# Monday\n\nDovetail theme=Joinery\n\nMortise theme=Joinery\n");
    ingest::ingest_all(&b).unwrap();
    let note = b.vault().join("knowledge/Dovetail.md");
    let text = std::fs::read_to_string(&note).unwrap();
    assert!(text.contains("\ntheme: Joinery\n"), "{text}");

    // You move it under Pottery and link it to Mortise, in the file.
    let edited = taxonomy::set_fm(&text, Some("Pottery"), &["Mortise".to_string()]);
    std::fs::write(&note, &edited).unwrap();
    ingest::ingest_all(&b).unwrap();
    let (dovetail, pottery, mortise) = (id_of(&b, "Dovetail"), id_of(&b, "Pottery"), id_of(&b, "Mortise"));
    assert_eq!(
        count(
            &b,
            &format!("SELECT count(*) FROM links WHERE src={dovetail} AND relation='in_theme' AND dst={pottery}")
        ),
        1
    );
    assert_eq!(count(&b, &format!("SELECT count(*) FROM links WHERE src={dovetail} AND relation='in_theme'")), 1);
    assert_eq!(
        count(
            &b,
            &format!(
                "SELECT count(*) FROM links WHERE relation='related' AND ((src={dovetail} AND dst={mortise}) OR (src={mortise} AND dst={dovetail}))"
            )
        ),
        1
    );

    // Recomputable from the vault: edges gone from the database come back.
    b.conn.execute("DELETE FROM links", []).unwrap();
    let r = taxonomy::import_all(&b, true).unwrap();
    assert_eq!(r.themes, 6);
    assert_eq!(
        count(
            &b,
            &format!("SELECT count(*) FROM links WHERE src={dovetail} AND relation='in_theme' AND dst={pottery}")
        ),
        1
    );
    assert_eq!(
        count(
            &b,
            &format!(
                "SELECT count(*) FROM links WHERE src={} AND relation='part_of' AND dst={}",
                id_of(&b, "Joinery"),
                id_of(&b, "Woodwork")
            )
        ),
        1
    );
    assert_eq!(count(&b, "SELECT count(*) FROM links WHERE relation='related'"), 1);
    notes::regenerate_dirty(&b).unwrap();
}

#[test]
fn the_graph_filters_by_theme_and_date_and_collapses_sensitive_themes() {
    let d = tempfile::tempdir().unwrap();
    let b = setup(d.path());
    journal(
        &b,
        "2026-12-07.md",
        "# Monday\n\nDovetail theme=Joinery\n\nWheel throwing theme=Pottery\n\nNaps theme=Sleep\n",
    );
    ingest::ingest_all(&b).unwrap();
    let q = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    };
    let names = |v: &serde_json::Value| -> Vec<String> {
        let mut n: Vec<String> =
            v["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap().to_string()).collect();
        n.sort();
        n
    };

    let all = api_graph::graph(&b, &q(&[])).unwrap();
    let n = names(&all);
    assert!(n.contains(&"Wellbeing".to_string()));
    assert!(!n.contains(&"Sleep".to_string()) && !n.contains(&"Naps".to_string()), "sensitive branch collapsed: {n:?}");
    let wellbeing = all["nodes"].as_array().unwrap().iter().find(|n| n["name"] == "Wellbeing").unwrap();
    assert_eq!(wellbeing["sensitive"], true);
    assert_eq!(wellbeing["count"], 1, "counts of the branch, nothing else");
    assert!(all["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "part_of"));

    let wood = api_graph::graph(&b, &q(&[("theme", "Woodwork")])).unwrap();
    assert_eq!(names(&wood), vec!["Dovetail", "Joinery", "Making", "Woodwork"]);
    let later = api_graph::graph(&b, &q(&[("since", "2027-01-01")])).unwrap();
    assert!(later["nodes"].as_array().unwrap().is_empty());

    // A sensitive node opens to a minimal summary only.
    let node = api_graph::node(&b, id_of(&b, "Naps")).unwrap();
    assert_eq!(node["sensitive"], true);
    assert!(node["memories"].as_array().unwrap().is_empty());
    assert!(!node.to_string().contains("worth knowing"));
    // And it never shows up from above.
    let making = api_graph::node(&b, id_of(&b, "Making")).unwrap();
    assert!(making["memories"].as_array().unwrap().iter().all(|m| !m["content"].as_str().unwrap().contains("Naps")));
    let pottery = api_graph::node(&b, id_of(&b, "Pottery")).unwrap();
    assert!(
        pottery["memories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["content"].as_str().unwrap().contains("Wheel throwing"))
    );
}
