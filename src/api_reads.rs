use crate::{Brain, api_workspace, dash, graph};
use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Component, Path};

pub(crate) fn read(brain: &Brain, route: &str, query: &HashMap<String, String>) -> Result<Value> {
    match route {
        "graph" => graph_data(brain),
        "doctor" => doctor(brain),
        "activity" => dash::activity(brain),
        "stats" => Ok(serde_json::to_value(usage(brain)?)?),
        _ => api_workspace::read(brain, route, query),
    }
}

fn doctor(brain: &Brain) -> Result<Value> {
    let sqlite: String = brain.conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    let count = |sql: &str| brain.conn.query_row(sql, [], |row| row.get::<_, i64>(0));
    let provider_configured = match &brain.provider {
        crate::inference::Provider::AnthropicApi { key_env, .. } => std::env::var_os(key_env).is_some(),
        provider => provider.available(),
    };
    Ok(json!({
        "database_ok": sqlite == "ok",
        "foreign_keys_ok": count("SELECT count(*) FROM pragma_foreign_key_check")? == 0,
        "pending_blocks": count("SELECT count(*) FROM blocks WHERE status='pending' AND present=1")?,
        "failed_blocks": count("SELECT count(*) FROM blocks WHERE status='failed' AND present=1")?,
        "journal_sync": crate::sync::active(brain),
        "calendar_enabled": brain.cfg.calendar.enabled,
        "provider": brain.provider.name(),
        "provider_configured": provider_configured,
        "ui_language": brain.ui_language(),
    }))
}

fn graph_data(brain: &Brain) -> Result<Value> {
    let mut graph = graph::build(brain)?;
    let vault = brain.vault();
    for node in &mut graph.nodes {
        node.path = node.path.take().and_then(|path| {
            let path = Path::new(&path).strip_prefix(&vault).ok()?;
            if !path.components().all(|c| matches!(c, Component::Normal(_))) {
                return None;
            }
            path.to_str().map(str::to_owned)
        });
    }
    Ok(json!({
        "generated": graph.generated,
        "nodes": graph.nodes,
        "edges": graph.edges,
    }))
}

#[derive(Serialize)]
pub struct UsageRow {
    pub purpose: String,
    pub provider: String,
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub estimated: i64,
    pub avg_context_tokens: f64,
    pub cost_usd: Option<f64>,
    pub ok: i64,
}

#[derive(Serialize)]
pub struct Efficiency {
    pub journals: i64,
    pub blocks: i64,
    pub deterministic_blocks: i64,
    pub extraction_calls: i64,
    pub cache_hits: i64,
    pub active_memories: i64,
    pub entities: i64,
    pub open_tasks: i64,
    pub pending_blocks: i64,
}

#[derive(Serialize)]
pub struct UsageReport {
    pub usage: Vec<UsageRow>,
    pub efficiency: Efficiency,
}

pub fn usage(brain: &Brain) -> Result<UsageReport> {
    let conn = &brain.conn;
    let mut stmt = conn.prepare(
        "SELECT purpose, provider, count(*), sum(input_tokens), sum(output_tokens), sum(tokens_estimated),
         avg(context_tokens), sum(cost_usd), sum(ok) FROM llm_calls GROUP BY purpose, provider ORDER BY purpose",
    )?;
    let usage = stmt
        .query_map([], |row| {
            Ok(UsageRow {
                purpose: row.get(0)?,
                provider: row.get(1)?,
                calls: row.get(2)?,
                input_tokens: row.get(3)?,
                output_tokens: row.get(4)?,
                estimated: row.get(5)?,
                avg_context_tokens: row.get(6)?,
                cost_usd: row.get(7)?,
                ok: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0));
    Ok(UsageReport {
        usage,
        efficiency: Efficiency {
            journals: count("SELECT count(*) FROM sources")?,
            blocks: count("SELECT count(*) FROM blocks")?,
            deterministic_blocks: count("SELECT count(*) FROM blocks WHERE status IN ('deterministic','skipped')")?,
            extraction_calls: count("SELECT count(*) FROM llm_calls WHERE purpose='extract' AND provider!='cache'")?,
            cache_hits: count("SELECT count(*) FROM llm_calls WHERE provider='cache'")?,
            active_memories: count("SELECT count(*) FROM memories WHERE status='active'")?,
            entities: count("SELECT count(*) FROM entities")?,
            open_tasks: count("SELECT count(*) FROM tasks WHERE status IN ('open','proposed')")?,
            pending_blocks: count("SELECT count(*) FROM blocks WHERE status='pending' AND present=1")?,
        },
    })
}
