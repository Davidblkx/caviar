//! Shared plumbing for domain services (finance, packages, tickets): error type, mutation context,
//! and committing a change together with the events it emits.

use std::sync::Arc;

use caviar_protocol::jobs::JobStatus;
use caviar_protocol::sse::SseEvent;
use caviar_storage::StorageError;
use rr_value::RRValue;
use serde::Serialize;
use sqlx::{Sqlite, Transaction};

use crate::custom_types::CustomTypeService;
use crate::event_bus::{EngineError, EventDispatcher, EventOrigin};
use crate::finance::FinanceService;
use crate::node::EmittedEvent;
use crate::notifications::NotificationService;
use crate::packages::PackageService;
use crate::sse::SseHub;
use crate::tickets::TicketService;

#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Storage(StorageError),
    #[error(transparent)]
    Engine(#[from] EngineError),
}

impl From<StorageError> for DomainError {
    fn from(e: StorageError) -> Self {
        if let StorageError::Sqlx(sqlx::Error::Database(db_err)) = &e {
            if db_err.is_unique_violation() {
                return Self::Conflict("a record with the same unique value already exists".into());
            }
            // `ON DELETE RESTRICT` reports SQLITE_CONSTRAINT_TRIGGER (1811), which sqlx does
            // not classify as a foreign-key violation.
            if db_err.is_foreign_key_violation()
                || db_err.message().contains("FOREIGN KEY constraint failed")
            {
                return Self::Invalid("a referenced record does not exist".into());
            }
        }
        Self::Storage(e)
    }
}

impl From<sqlx::Error> for DomainError {
    fn from(e: sqlx::Error) -> Self {
        StorageError::from(e).into()
    }
}

/// How a mutation reports itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutationCtx {
    /// Dispatch domain events to subscribed workflows.
    pub emit_events: bool,
    /// The job performing the change, so its event chain (depth, lineage) continues.
    pub origin: Option<EventOrigin>,
}

impl MutationCtx {
    /// A change made through the REST API: always emits, starting a new chain.
    pub fn api() -> Self {
        Self {
            emit_events: true,
            origin: None,
        }
    }
}

/// An event whose payload is `dto` serialized (entity events carry the entity's fields).
pub fn entity_event<T: Serialize>(name: &str, dto: &T) -> EmittedEvent {
    let data = serde_json::to_value(dto)
        .and_then(serde_json::from_value::<RRValue>)
        .unwrap_or_else(|_| RRValue::empty_map());
    EmittedEvent::new(name, data)
}

/// Dispatches `events` (if enabled) inside `tx`, commits, then broadcasts
/// `domain.changed` and any jobs the events started.
pub async fn commit_with_events(
    mut tx: Transaction<'static, Sqlite>,
    dispatcher: &EventDispatcher,
    sse: &SseHub,
    domain: &str,
    ctx: &MutationCtx,
    events: &[EmittedEvent],
) -> Result<(), DomainError> {
    let spawned = if ctx.emit_events && !events.is_empty() {
        dispatcher
            .dispatch_in_tx(&mut tx, events, ctx.origin.as_ref())
            .await?
    } else {
        Vec::new()
    };
    tx.commit().await?;
    sse.send(SseEvent::DomainChanged {
        domain: domain.into(),
    });
    for job in &spawned {
        sse.send(SseEvent::JobUpdated {
            job_id: job.job_id,
            workflow_id: job.workflow_id,
            status: JobStatus::Ready,
            is_debug: false,
        });
    }
    if !spawned.is_empty() {
        dispatcher.notify_worker();
    }
    Ok(())
}

/// Domain services shared by the API and workflow nodes (one instance per engine).
pub struct DomainServices {
    pub finance: Arc<FinanceService>,
    pub packages: Arc<PackageService>,
    pub tickets: Arc<TicketService>,
    pub types: Arc<CustomTypeService>,
    pub notifications: Arc<NotificationService>,
}

impl MutationCtx {
    /// A mutation made by a workflow node: events carry the job's lineage.
    pub fn node(emit_events: bool, origin: &EventOrigin) -> Self {
        Self {
            emit_events,
            origin: Some(origin.clone()),
        }
    }
}

impl std::fmt::Debug for DomainServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DomainServices").finish_non_exhaustive()
    }
}
