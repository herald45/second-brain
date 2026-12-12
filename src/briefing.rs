//! Daily briefing: the engine's ([`sb_core::briefing`]) with the mail section
//! (alerts from watched senders, answers awaited) of this application.

pub use sb_core::briefing::*;

use crate::brain::Brain;
use anyhow::Result;
use chrono::NaiveDate;
use std::path::PathBuf;

/// [`sb_core::briefing::generate`] with the mail section.
pub fn generate(brain: &Brain, date: NaiveDate, use_llm: bool) -> Result<(PathBuf, String)> {
    generate_with(brain, date, use_llm, &crate::mail::briefing_section)
}
