//! `sb`: the reference application built on [`sb_core`].
//!
//! The engine (journal parsing, typed memory, knowledge graph, planner, syntheses,
//! model providers) lives in the `sb-core` crate and is re-exported here so both
//! crates read as one. This crate adds the interfaces and the optional integrations:
//! the terminal dashboard, the HTTP API and local web UI, Google Calendar & Tasks and
//! git journal sync. This fork adds mail (read only), message drafts, the morning and
//! evening routines, the calendars of several accounts, goals, LinkedIn and the PWA.

pub use sb_core::{
    Brain, actions, brain, config, connect, consolidate, dates, db, forget, graph, inference, journal, memory, notes,
    planner, portable, retrieval, synth, synth_page, tasks, taxonomy, types, ui, util,
};

pub mod accounts;
pub mod agendas;
pub mod api_day;
pub mod api_graph;
pub mod api_reads;
pub mod api_web;
pub(crate) mod api_workspace;
pub mod briefing;
pub mod calendar;
pub mod checklist;
pub mod compose;
pub mod daemon;
pub mod daily;
pub mod dash;
pub mod evening;
pub mod gcal_admin;
pub mod gtasks;
pub mod ingest;
pub mod linkedin;
pub mod mail;
pub mod objectives;
pub mod pad;
pub mod server;
pub mod sync;

pub mod theme;
