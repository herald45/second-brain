//! Second Brain: an autonomous, token-efficient personal knowledge and
//! productivity system. See README.md for the architecture overview.

pub mod accounts;
pub mod actions;
pub mod agendas;
pub mod api_day;
pub mod api_graph;
pub mod api_reads;
pub mod api_web;
pub(crate) mod api_workspace;
pub mod brain;
pub mod briefing;
pub mod calendar;
pub mod config;
pub mod connect;
pub mod consolidate;
pub mod daemon;
pub mod daily;
pub mod dash;
pub mod dates;
pub mod db;
pub mod evening;
pub mod gcal_admin;
pub mod graph;
pub mod gtasks;
pub mod inference;
pub mod ingest;
pub mod journal;
pub mod linkedin;
pub mod mail;
pub mod memory;
pub mod notes;
pub mod objectives;
pub mod pad;
pub mod planner;
pub mod retrieval;
pub mod server;
pub mod sync;
pub mod synth;
pub mod synth_page;
pub mod tasks;
pub mod taxonomy;
pub mod theme;
pub mod ui;
pub mod util;

pub use brain::Brain;
