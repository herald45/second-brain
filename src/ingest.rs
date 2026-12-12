//! Journal ingestion: the engine's ([`sb_core::ingest`]) plus the goals of
//! `vault/objectifs/`, whose milestones become dated tasks by rules only.

pub use sb_core::ingest::*;

use crate::brain::Brain;
use anyhow::Result;

/// Full pass: the engine's [`sb_core::ingest::ingest_all`], then the goals.
pub fn ingest_all(brain: &Brain) -> Result<IngestReport> {
    let mut rep = sb_core::ingest::ingest_all(brain)?;
    crate::objectives::sync_all(brain, &mut rep)?;
    Ok(rep)
}
