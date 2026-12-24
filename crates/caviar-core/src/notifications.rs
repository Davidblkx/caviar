//! Notification inbox and registered push devices. Delivering pushes over HTTP is up to the
//! `notify` node.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use caviar_protocol::notifications::*;
use caviar_protocol::sse::SseEvent;
use caviar_storage::notifications as db;
use caviar_storage::notifications::{
    NewNotification, PushDeviceRecord, PushKeys, UpsertPushDevice,
};
use caviar_storage::{SqlitePool, time};
use uuid::Uuid;

use crate::domain::DomainError;
use crate::packages::{blank_to_none, is_web_url};
use crate::sse::SseHub;

pub const DOMAIN: &str = "notifications";

const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 4000;
const MAX_CLIENT_DEVICE_ID: usize = 128;
const MAX_DEVICE_NAME: usize = 100;
const MAX_ENDPOINT: usize = 2048;

type Res<T> = Result<T, DomainError>;

/// Trims `value` and checks it has between 1 and `max` characters.
fn bounded(field: &str, value: &str, max: usize) -> Res<String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(DomainError::Invalid(format!("{field} must not be empty")));
    }
    if value.chars().count() > max {
        return Err(DomainError::Invalid(format!(
            "{field} must have at most {max} characters"
        )));
    }
    Ok(value.to_owned())
}

/// Host of an `http(s)` URL, with its port unless it is the default one. Everything else
/// (credentials, path, query) may be secret and is left out.
fn endpoint_host(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let default_port = if scheme.eq_ignore_ascii_case("https") {
        ":443"
    } else {
        ":80"
    };
    host.strip_suffix(default_port)
        .unwrap_or(host)
        .to_ascii_lowercase()
}

/// Checks the shape of a device's Web Push keys: an uncompressed P-256 point and 16 bytes.
fn push_keys(p256dh: Option<String>, auth: Option<String>) -> Res<Option<PushKeys>> {
    let decode = |key: &str| URL_SAFE_NO_PAD.decode(key.trim_end_matches('=')).ok();
    match (blank_to_none(p256dh), blank_to_none(auth)) {
        (None, None) => Ok(None),
        (Some(p256dh), Some(auth))
            if decode(&p256dh).is_some_and(|k| k.len() == 65 && k[0] == 4)
                && decode(&auth).is_some_and(|k| k.len() == 16) =>
        {
            Ok(Some(PushKeys { p256dh, auth }))
        }
        _ => Err(DomainError::Invalid(
            "p256dh and auth must be the device's base64url Web Push keys, or both be left out"
                .into(),
        )),
    }
}

fn device_dto(record: PushDeviceRecord) -> PushDeviceDto {
    PushDeviceDto {
        id: record.id,
        client_device_id: record.client_device_id,
        device_name: record.device_name,
        endpoint_host: endpoint_host(&record.endpoint),
        last_error: record.last_error,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

pub struct NotificationService {
    pool: SqlitePool,
    sse: SseHub,
}

impl NotificationService {
    pub fn new(pool: SqlitePool, sse: SseHub) -> Self {
        Self { pool, sse }
    }

    fn changed(&self) {
        self.sse.send(SseEvent::DomainChanged {
            domain: DOMAIN.into(),
        });
    }

    pub async fn create(&self, input: NewNotification) -> Res<NotificationDto> {
        if input.link_id.is_some() && input.link_type.is_none() {
            return Err(DomainError::Invalid("link_id requires link_type".into()));
        }
        let input = NewNotification {
            title: bounded("title", &input.title, MAX_TITLE)?,
            body: bounded("body", &input.body, MAX_BODY)?,
            ..input
        };
        let mut conn = self.pool.acquire().await?;
        let dto = db::insert_notification(&mut conn, &input, time::now()).await?;
        self.changed();
        Ok(dto)
    }

    pub async fn list(&self, q: &NotificationListQuery) -> Res<NotificationListResponse> {
        let mut conn = self.pool.acquire().await?;
        Ok(NotificationListResponse {
            notifications: db::list_notifications(&mut conn, q).await?,
            unread_count: db::count_unread(&mut conn).await?,
        })
    }

    pub async fn mark_read(&self, id: Uuid) -> Res<NotificationDto> {
        let dto = db::mark_read(&mut *self.pool.acquire().await?, id, time::now())
            .await?
            .ok_or(DomainError::NotFound("notification"))?;
        self.changed();
        Ok(dto)
    }

    /// Returns how many were unread.
    pub async fn mark_all_read(&self) -> Res<u64> {
        let updated = db::mark_all_read(&mut *self.pool.acquire().await?, time::now()).await?;
        if updated > 0 {
            self.changed();
        }
        Ok(updated)
    }

    pub async fn delete(&self, id: Uuid) -> Res<()> {
        if !db::delete_notification(&mut *self.pool.acquire().await?, id).await? {
            return Err(DomainError::NotFound("notification"));
        }
        self.changed();
        Ok(())
    }

    /// Registers a device, or updates the one with the same `client_device_id`.
    /// `api_token_id` is the token used: revoking it forgets the device.
    pub async fn register_push_device(
        &self,
        api_token_id: Option<Uuid>,
        req: RegisterPushDeviceRequest,
    ) -> Res<PushDeviceDto> {
        let device = UpsertPushDevice {
            client_device_id: bounded(
                "client_device_id",
                &req.client_device_id,
                MAX_CLIENT_DEVICE_ID,
            )?,
            api_token_id,
            device_name: bounded("device_name", &req.device_name, MAX_DEVICE_NAME)?,
            endpoint: bounded("endpoint", &req.endpoint, MAX_ENDPOINT)?,
            keys: push_keys(req.p256dh, req.auth)?,
        };
        let host = endpoint_host(&device.endpoint);
        if !is_web_url(&device.endpoint) || host.is_empty() || host.starts_with(':') {
            return Err(DomainError::Invalid(
                "endpoint must be an http:// or https:// address".into(),
            ));
        }
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        let record = db::upsert_push_device(&mut tx, &device, time::now()).await?;
        tx.commit().await?;
        Ok(device_dto(record))
    }

    pub async fn list_push_devices(&self) -> Res<Vec<PushDeviceDto>> {
        let records = db::list_push_devices(&mut *self.pool.acquire().await?).await?;
        Ok(records.into_iter().map(device_dto).collect())
    }

    /// Devices to push to, with their secret endpoints.
    pub async fn list_active_push_records(&self) -> Res<Vec<PushDeviceRecord>> {
        let mut conn = self.pool.acquire().await?;
        Ok(db::list_active_push_devices(&mut conn, time::now()).await?)
    }

    pub async fn unregister_push_device(&self, id: Uuid) -> Res<()> {
        if self.prune_push_device(id).await? {
            Ok(())
        } else {
            Err(DomainError::NotFound("push device"))
        }
    }

    /// Remembers why the last push failed; `None` after one that worked.
    pub async fn record_push_error(&self, id: Uuid, error: Option<&str>) -> Res<()> {
        let mut conn = self.pool.acquire().await?;
        Ok(db::set_push_device_error(&mut conn, id, error, time::now()).await?)
    }

    /// Forgets a device whose endpoint is gone. Returns whether it was still registered.
    pub async fn prune_push_device(&self, id: Uuid) -> Res<bool> {
        Ok(db::delete_push_device(&mut *self.pool.acquire().await?, id).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_host_leaves_secrets_out() {
        for (url, host) in [
            ("https://ntfy.sh/upSECRET?up=1", "ntfy.sh"),
            ("https://ntfy.sh?up=SECRET", "ntfy.sh"),
            (
                "HTTPS://user:SECRET@Push.Example:8443/x",
                "push.example:8443",
            ),
            ("https://push.example:443/x", "push.example"),
            ("http://push.example:80", "push.example"),
            ("http://[fd00::1]:8080/SECRET", "[fd00::1]:8080"),
            ("https://user:SECRET@/x", ""),
        ] {
            assert_eq!(endpoint_host(url), host, "{url}");
        }
    }

    #[tokio::test]
    async fn validates_input() {
        let pool = caviar_storage::connect_in_memory().await.unwrap();
        let service = NotificationService::new(pool, SseHub::new());
        let valid = NewNotification {
            title: " Hello ".into(),
            body: "é".repeat(MAX_BODY),
            severity: NotificationSeverity::Info,
            link_type: None,
            link_id: None,
            job_id: None,
        };
        assert_eq!(service.create(valid.clone()).await.unwrap().title, "Hello");
        for bad in [
            NewNotification {
                title: "  ".into(),
                ..valid.clone()
            },
            NewNotification {
                title: "x".repeat(MAX_TITLE + 1),
                ..valid.clone()
            },
            NewNotification {
                body: "x".repeat(MAX_BODY + 1),
                ..valid.clone()
            },
            NewNotification {
                link_id: Some(Uuid::now_v7()),
                ..valid.clone()
            },
        ] {
            let err = service.create(bad).await;
            assert!(matches!(err, Err(DomainError::Invalid(_))), "{err:?}");
        }

        let request = |endpoint: &str| RegisterPushDeviceRequest {
            client_device_id: "device".into(),
            device_name: "Phone".into(),
            endpoint: endpoint.into(),
            p256dh: None,
            auth: None,
        };
        for bad in [
            "",
            "ftp://push.example/x",
            "https://",
            "https://user@/x",
            "https://:443/x",
            "https://push.example/a b",
        ] {
            let err = service.register_push_device(None, request(bad)).await;
            assert!(matches!(err, Err(DomainError::Invalid(_))), "{bad}");
        }
        let ok = service
            .register_push_device(None, request(" https://push.example/x "))
            .await;
        assert_eq!(ok.unwrap().endpoint_host, "push.example");

        let public = URL_SAFE_NO_PAD.encode([4; 65]);
        let secret = URL_SAFE_NO_PAD.encode([1; 16]);
        assert!(push_keys(None, Some(" ".into())).unwrap().is_none());
        assert!(push_keys(Some(public.clone()), Some(secret.clone())).is_ok());
        assert!(push_keys(Some(public.clone()), None).is_err());
        assert!(push_keys(Some(secret), Some(public)).is_err());
    }
}
