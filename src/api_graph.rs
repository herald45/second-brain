//! Knowledge graph for the web app: themes › sub-themes › items, with two kinds of edges,
//! "part_of" (fait partie de) and "related" (lié à).
//!
//! `GET /v1/graph?theme=<id|name>&since=YYYY-MM-DD`: nodes and edges, filtered to one
//! theme's branch and/or to what moved since a date (ancestors kept for the structure), plus
//! the open theme proposals. `GET /v1/node/<id>`: notes, tasks and deadlines of one node.
//! Sensitive themes (themes.md `(sensible)`) are one node each, with counts only.

use crate::Brain;
use crate::taxonomy::{self, UP};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

type Query = HashMap<String, String>;

const KINDS: &str = "'area','theme','project','goal','concept','idea'";

struct Node {
    id: i64,
    name: String,
    kind: String,
    count: i64,
    open_tasks: i64,
    last: Option<String>,
}

fn up_sql() -> String {
    UP.iter().map(|r| format!("'{r}'")).collect::<Vec<_>>().join(",")
}

pub fn graph(brain: &Brain, query: &Query) -> Result<Value> {
    let c = &brain.conn;
    let sensitive = taxonomy::sensitive_ids(c)?;
    let declared: HashSet<i64> = c
        .prepare("SELECT entity_id FROM theme_meta WHERE declared=1")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = c.prepare(&format!(
        "SELECT e.id, e.name, e.kind,
           (SELECT count(*) FROM memory_entities me JOIN memories m ON m.id=me.memory_id WHERE me.entity_id=e.id AND m.status='active'),
           (SELECT count(*) FROM tasks t WHERE t.project_id=e.id AND t.status='open'),
           max(e.updated_at, coalesce((SELECT max(coalesce(m.occurred_on, m.recorded_at)) FROM memory_entities me JOIN memories m ON m.id=me.memory_id
              WHERE me.entity_id=e.id AND m.status='active'), ''))
         FROM entities e WHERE e.status='active' AND e.kind IN ({KINDS})"
    ))?;
    let all: Vec<Node> = st
        .query_map([], |r| {
            Ok(Node {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                count: r.get(3)?,
                open_tasks: r.get(4)?,
                last: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut st =
        c.prepare(&format!("SELECT src, dst, relation, why FROM links WHERE relation IN ({}, 'related')", up_sql()))?;
    let links: Vec<(i64, i64, String, Option<String>)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
    let ids: HashSet<i64> = all.iter().map(|n| n.id).collect();

    // A sensitive branch collapses into its top theme(s): what is under it is not shown.
    let tops = taxonomy::sensitive_tops(c)?;
    let hidden = |id: i64| sensitive.contains(&id) && !tops.contains(&id);

    // Parent of each node: the first upward link (most specific relation first).
    let mut parent: HashMap<i64, i64> = HashMap::new();
    for rel in UP {
        for (s, d, r, _) in &links {
            if r == rel && ids.contains(s) && ids.contains(d) {
                parent.entry(*s).or_insert(*d);
            }
        }
    }
    let ancestors = |id: i64| -> Vec<i64> {
        let mut out = vec![];
        let mut at = parent.get(&id).copied();
        while let Some(p) = at.filter(|p| !out.contains(p) && *p != id) {
            out.push(p);
            at = parent.get(&p).copied();
        }
        out
    };

    let mut keep: HashSet<i64> = ids.iter().copied().filter(|id| !hidden(*id)).collect();
    if let Some(t) = query.get("theme").filter(|t| !t.is_empty()) {
        let root = match t.parse::<i64>() {
            Ok(id) => id,
            Err(_) => crate::memory::find_entity(c, t)?.context("unknown theme")?.0,
        };
        // The branch under the theme, and the theme's own ancestors for context.
        let mut branch: HashSet<i64> = HashSet::from([root]);
        let mut grew = true;
        while grew {
            grew = false;
            for (s, d, r, _) in &links {
                if UP.contains(&r.as_str()) && branch.contains(d) && branch.insert(*s) {
                    grew = true;
                }
            }
        }
        branch.extend(ancestors(root));
        keep.retain(|id| branch.contains(id));
    }
    if let Some(since) = query.get("since").filter(|s| !s.is_empty()) {
        crate::util::parse_date(since).context("since: YYYY-MM-DD")?;
        let recent: HashSet<i64> =
            all.iter().filter(|n| n.last.as_deref().is_some_and(|l| l >= since.as_str())).map(|n| n.id).collect();
        let mut with_up: HashSet<i64> = HashSet::new();
        for id in &recent {
            with_up.insert(*id);
            with_up.extend(ancestors(*id));
        }
        keep.retain(|id| with_up.contains(id));
    }

    // Counts of a collapsed sensitive theme include its branch, nothing else is told.
    let mut branch_count: HashMap<i64, (i64, i64)> = HashMap::new();
    for n in all.iter().filter(|n| sensitive.contains(&n.id)) {
        let top = std::iter::once(n.id).chain(ancestors(n.id)).find(|a| tops.contains(a)).unwrap_or(n.id);
        let e = branch_count.entry(top).or_default();
        e.0 += n.count;
        e.1 += n.open_tasks;
    }
    let nodes: Vec<Value> = all
        .iter()
        .filter(|n| keep.contains(&n.id))
        .map(|n| {
            let (count, open_tasks) = if tops.contains(&n.id) {
                branch_count.get(&n.id).copied().unwrap_or_default()
            } else {
                (n.count, n.open_tasks)
            };
            json!({
                "id": n.id, "name": n.name, "kind": n.kind,
                "parent": parent.get(&n.id).filter(|p| keep.contains(p)),
                "count": count, "open_tasks": open_tasks,
                "last": n.last.as_deref().filter(|l| !l.is_empty()).map(|l| &l[..10.min(l.len())]),
                "sensitive": tops.contains(&n.id), "declared": declared.contains(&n.id),
            })
        })
        .collect();
    let mut seen = HashSet::new();
    let edges: Vec<Value> = links
        .iter()
        .filter(|(s, d, _, _)| keep.contains(s) && keep.contains(d) && s != d)
        .filter_map(|(s, d, r, why)| {
            let kind = if r == "related" { "related" } else { "part_of" };
            // One edge per pair and kind ("related" counts both ways).
            let key = if kind == "related" { (kind, *s.min(d), *s.max(d)) } else { (kind, *s, *d) };
            seen.insert(key).then(|| json!({"source": s, "target": d, "kind": kind, "why": why}))
        })
        .collect();
    Ok(json!({
        "nodes": nodes,
        "edges": edges,
        "proposals": taxonomy::proposals(c)?,
        "themes_declared": taxonomy::declared(c)?,
    }))
}

/// One node: what is known (notes), open tasks, deadlines. Sensitive: counts only.
pub fn node(brain: &Brain, id: i64) -> Result<Value> {
    if taxonomy::sensitive_ids(&brain.conn)?.contains(&id) {
        let (name, kind): (String, String) = brain
            .conn
            .query_row("SELECT name, kind FROM entities WHERE id=?1 AND status='active'", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .context("unknown node")?;
        let count: i64 = brain.conn.query_row(
            "SELECT count(*) FROM memory_entities me JOIN memories m ON m.id=me.memory_id WHERE me.entity_id=?1 AND m.status='active'",
            [id],
            |r| r.get(0),
        )?;
        return Ok(json!({
            "id": id, "name": name, "kind": kind, "sensitive": true,
            "summary": format!("Thème sensible : {count} élément(s) connu(s), contenu non affiché."),
            "parents": [], "children": [], "related": [], "tasks": [], "deadlines": [], "memories": [],
        }));
    }
    let mut v = crate::api_web::knowledge_of(brain, id)?;
    // Deadlines apart from the work to do.
    let tasks = v["tasks"].as_array().cloned().unwrap_or_default();
    let ids: Vec<i64> = tasks.iter().filter_map(|t| t["id"].as_i64()).collect();
    let deadline_ids: HashSet<i64> = if ids.is_empty() {
        HashSet::new()
    } else {
        let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        brain
            .conn
            .prepare(&format!("SELECT id FROM tasks WHERE kind='deadline' AND id IN ({list})"))?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    let (deadlines, work): (Vec<Value>, Vec<Value>) =
        tasks.into_iter().partition(|t| t["id"].as_i64().is_some_and(|i| deadline_ids.contains(&i)));
    v["tasks"] = json!(work);
    v["deadlines"] = json!(deadlines);
    v["sensitive"] = json!(false);
    // Sensitive neighbours are named, never opened.
    let hidden = taxonomy::sensitive_ids(&brain.conn)?;
    for key in ["children", "related", "parents"] {
        if let Some(list) = v[key].as_array_mut() {
            for r in list.iter_mut() {
                if r["id"].as_i64().is_some_and(|i| hidden.contains(&i)) {
                    r["sensitive"] = json!(true);
                }
            }
        }
    }
    Ok(v)
}
