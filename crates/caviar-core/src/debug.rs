//! Debug session state and helpers for interactive Studio debugging.

use std::collections::HashSet;

use caviar_protocol::debug::SuppressedEventDto;
use serde::{Deserialize, Serialize};

use crate::node::{DebugContext, EmittedEvent};

fn default_true() -> bool {
    true
}

/// Persisted in `jobs.debug_state_json` for interactive Studio debug runs.
///
/// Operational jobs keep `debug_state_json = NULL`, so this state never affects
/// regular `manual`, `cron`, or `event` executions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebugState {
    /// Node IDs to pause AFTER they finish executing.
    #[serde(default)]
    pub breakpoints: HashSet<String>,
    /// When true, pause after every single node.
    #[serde(default)]
    pub step_mode: bool,
    /// When true, `deduplicate` passes items through as unseen and skips `dedup_keys`.
    #[serde(default = "default_true")]
    pub bypass_dedup: bool,
    /// When true, events are recorded in `suppressed_events` instead of starting other workflows.
    #[serde(default = "default_true")]
    pub suppress_events: bool,
    /// Node that just finished (when `debug_paused`) or failed (when `failed`).
    #[serde(default)]
    pub paused_node_id: Option<String>,
    /// Events captured while `suppress_events` was active.
    #[serde(default)]
    pub suppressed_events: Vec<SuppressedEventDto>,
}

impl Default for DebugState {
    fn default() -> Self {
        Self {
            breakpoints: HashSet::new(),
            step_mode: false,
            bypass_dedup: true,
            suppress_events: true,
            paused_node_id: None,
            suppressed_events: Vec::new(),
        }
    }
}

impl DebugState {
    /// Builds the per-step debug flags exposed to nodes through [`crate::node::NodeContext`].
    pub fn to_context(&self) -> DebugContext {
        DebugContext {
            bypass_dedup: self.bypass_dedup,
            suppress_events: self.suppress_events,
        }
    }

    /// Appends emitted events into `suppressed_events` for inspection in the Studio.
    pub fn record_suppressed_events(&mut self, node_id: &str, events: &[EmittedEvent]) {
        for event in events {
            let data = serde_json::to_value(&event.data).unwrap_or(serde_json::Value::Null);
            self.suppressed_events.push(SuppressedEventDto {
                node_id: node_id.to_owned(),
                name: event.name.clone(),
                data,
            });
        }
    }
}
