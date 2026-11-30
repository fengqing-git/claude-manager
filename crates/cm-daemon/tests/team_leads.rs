//! The teams' 監工 main conversations through the protocol (part C of `docs/role-teams.md`),
//! on scripted runners in place of the accounts' Claude Code: a goal starts on the first lead
//! that can take it, a usage limit moves the same session to the next lead (or a new
//! conversation from a brief when sync is off), nobody left means waiting, the team's
//! conversations stay out of every account's lists, task news goes in once a turn is over and
//! wakes an idle goal, a menu of Claude Code's own that holds the terminal is told of and closed
//! from the app, and archiving or deleting the team ends the conversation.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

#[path = "team_leads/access.rs"]
mod access;
#[path = "team_leads/endings.rs"]
mod endings;
#[path = "team_leads/hidden.rs"]
mod hidden;
#[path = "team_leads/menu.rs"]
mod menu;
#[path = "team_leads/news.rs"]
mod news;
#[path = "team_leads/ready.rs"]
mod ready;
#[path = "team_leads/rules.rs"]
mod rules;
#[path = "team_leads/support.rs"]
mod support;
#[path = "team_leads/switch.rs"]
mod switch;
#[path = "team_leads/work.rs"]
mod work;
mod work_orders_support;
