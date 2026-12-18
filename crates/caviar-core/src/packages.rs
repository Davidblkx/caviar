//! Package tracking domain service with transactional `packages.package.*` events.

use caviar_protocol::packages::*;
use caviar_storage::packages as db;
use caviar_storage::{SqlitePool, time};
use chrono::{DateTime, Utc};
use sqlx::{Sqlite, Transaction};
use uuid::Uuid;

use crate::domain::{DomainError, MutationCtx, commit_with_events, entity_event};
use crate::event_bus::EventDispatcher;
use crate::node::EmittedEvent;
use crate::sse::SseHub;

pub const DOMAIN: &str = "packages";

type Res<T> = Result<T, DomainError>;

pub(crate) fn blank_to_none(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// `delivered_at` follows the status: kept or defaulted to `now` when delivered, cleared
/// otherwise.
fn delivered_at_for(
    status: PackageStatus,
    requested: Option<DateTime<Utc>>,
    existing: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    (status == PackageStatus::Delivered).then(|| requested.or(existing).unwrap_or(now))
}

pub struct PackageService {
    pool: SqlitePool,
    dispatcher: EventDispatcher,
    sse: SseHub,
}

impl PackageService {
    pub fn new(pool: SqlitePool, dispatcher: EventDispatcher, sse: SseHub) -> Self {
        Self {
            pool,
            dispatcher,
            sse,
        }
    }

    async fn finish(
        &self,
        tx: Transaction<'static, Sqlite>,
        ctx: &MutationCtx,
        events: &[EmittedEvent],
    ) -> Res<()> {
        commit_with_events(tx, &self.dispatcher, &self.sse, DOMAIN, ctx, events).await
    }

    fn clean(input: CreatePackageRequest) -> Res<CreatePackageRequest> {
        let description = input.description.trim().to_owned();
        let provider = input.provider.trim().to_owned();
        if description.is_empty() || provider.is_empty() {
            return Err(DomainError::Invalid(
                "description and provider must not be empty".into(),
            ));
        }
        let url = blank_to_none(input.url);
        if let Some(url) = &url
            && !is_web_url(url)
        {
            return Err(DomainError::Invalid(
                "url must be an http:// or https:// address".into(),
            ));
        }
        Ok(CreatePackageRequest {
            description,
            provider,
            tracking_id: blank_to_none(input.tracking_id),
            url,
            notes: blank_to_none(input.notes),
            ..input
        })
    }

    pub async fn find(&self, q: &PackageListQuery) -> Res<Vec<PackageDto>> {
        Ok(db::list(&mut *self.pool.acquire().await?, q).await?)
    }

    pub async fn get(&self, id: Uuid) -> Res<PackageDto> {
        db::get(&mut *self.pool.acquire().await?, id)
            .await?
            .ok_or(DomainError::NotFound("package"))
    }

    pub async fn create(&self, input: CreatePackageRequest, ctx: &MutationCtx) -> Res<PackageDto> {
        let mut input = Self::clean(input)?;
        let now = time::now();
        input.delivered_at = delivered_at_for(input.status, input.delivered_at, None, now);
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        let id = db::insert(&mut tx, &input, now).await?;
        let dto = db::get(&mut tx, id)
            .await?
            .ok_or(DomainError::NotFound("package"))?;
        let mut events = vec![entity_event("packages.package.created", &dto)];
        if dto.status == PackageStatus::Delivered {
            events.push(entity_event("packages.package.delivered", &dto));
        }
        self.finish(tx, ctx, &events).await?;
        Ok(dto)
    }

    /// Replaces every field.
    pub async fn update(
        &self,
        id: Uuid,
        input: UpdatePackageRequest,
        ctx: &MutationCtx,
    ) -> Res<PackageDto> {
        let input = Self::clean(input)?;
        self.apply(id, ctx, |_| input).await
    }

    pub async fn update_status(
        &self,
        id: Uuid,
        status: PackageStatus,
        delivered_at: Option<DateTime<Utc>>,
        ctx: &MutationCtx,
    ) -> Res<PackageDto> {
        self.apply(id, ctx, |current| CreatePackageRequest {
            description: current.description.clone(),
            provider: current.provider.clone(),
            tracking_id: current.tracking_id.clone(),
            url: current.url.clone(),
            status,
            invoice_id: current.invoice_id,
            user_id: current.user_id,
            expected_delivery: current.expected_delivery,
            delivered_at,
            notes: current.notes.clone(),
        })
        .await
    }

    /// Writes `change(current)` and emits `updated` (plus `delivered` when the package
    /// just became delivered).
    async fn apply(
        &self,
        id: Uuid,
        ctx: &MutationCtx,
        change: impl FnOnce(&PackageDto) -> CreatePackageRequest,
    ) -> Res<PackageDto> {
        let now = time::now();
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        let current = db::get(&mut tx, id)
            .await?
            .ok_or(DomainError::NotFound("package"))?;
        let mut input = change(&current);
        input.delivered_at =
            delivered_at_for(input.status, input.delivered_at, current.delivered_at, now);
        db::update(&mut tx, id, &input, now).await?;
        let dto = db::get(&mut tx, id)
            .await?
            .ok_or(DomainError::NotFound("package"))?;
        let mut events = vec![entity_event("packages.package.updated", &dto)];
        if dto.status == PackageStatus::Delivered && current.status != PackageStatus::Delivered {
            events.push(entity_event("packages.package.delivered", &dto));
        }
        self.finish(tx, ctx, &events).await?;
        Ok(dto)
    }

    pub async fn delete(&self, id: Uuid, ctx: &MutationCtx) -> Res<()> {
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        let dto = db::get(&mut tx, id)
            .await?
            .ok_or(DomainError::NotFound("package"))?;
        db::delete(&mut tx, id).await?;
        self.finish(tx, ctx, &[entity_event("packages.package.deleted", &dto)])
            .await
    }
}

/// User-supplied addresses are rendered as links, so only plain web addresses are accepted
/// (never `javascript:`, `data:` and the like).
pub(crate) fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    matches!(rest, Some(host) if !host.is_empty() && !host.starts_with('/'))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn only_web_urls_are_accepted() {
        for ok in ["https://track.example/RR1", "HTTP://example.test/a?b=c"] {
            assert!(is_web_url(ok), "{ok}");
        }
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,x",
            "//example.test",
            "https://",
            "https:///path",
            "ftp://example.test",
            "https://exa mple.test",
            "https://example.test/\nx",
        ] {
            assert!(!is_web_url(bad), "{bad:?}");
        }
    }

    #[test]
    fn delivered_at_follows_status() {
        let now = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let earlier = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        assert_eq!(
            delivered_at_for(PackageStatus::Delivered, None, None, now),
            Some(now)
        );
        assert_eq!(
            delivered_at_for(PackageStatus::Delivered, None, Some(earlier), now),
            Some(earlier)
        );
        assert_eq!(
            delivered_at_for(PackageStatus::Delivered, Some(earlier), None, now),
            Some(earlier)
        );
        assert_eq!(
            delivered_at_for(PackageStatus::InTransit, Some(earlier), Some(earlier), now),
            None
        );
    }
}
