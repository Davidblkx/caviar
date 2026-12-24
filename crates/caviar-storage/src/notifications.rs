//! `notifications` and `push_devices` tables.

use caviar_protocol::notifications::{
    NotificationDto, NotificationLinkType, NotificationListQuery, NotificationSeverity,
};
use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::StorageError;
use crate::time::{fmt_ts, parse_opt_ts, parse_ts, parse_uuid};

type Res<T> = Result<T, StorageError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNotification {
    pub title: String,
    pub body: String,
    pub severity: NotificationSeverity,
    pub link_type: Option<NotificationLinkType>,
    pub link_id: Option<Uuid>,
    pub job_id: Option<Uuid>,
}

/// Web Push encryption keys of a device, base64url.
#[derive(Clone, PartialEq, Eq)]
pub struct PushKeys {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct UpsertPushDevice {
    pub client_device_id: String,
    /// The token that registered it; `None` for a browser session.
    pub api_token_id: Option<Uuid>,
    pub device_name: String,
    pub endpoint: String,
    pub keys: Option<PushKeys>,
}

/// A registered device, including its secret `endpoint`: never return it from the API.
#[derive(Clone, PartialEq, Eq)]
pub struct PushDeviceRecord {
    pub id: Uuid,
    pub client_device_id: String,
    pub api_token_id: Option<Uuid>,
    pub device_name: String,
    pub endpoint: String,
    pub keys: Option<PushKeys>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Leaves out the endpoint and keys, so logging a record cannot leak it.
impl std::fmt::Debug for PushDeviceRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushDeviceRecord")
            .field("id", &self.id)
            .field("device_name", &self.device_name)
            .field("last_error", &self.last_error)
            .finish_non_exhaustive()
    }
}

fn opt_id(row: &SqliteRow, col: &'static str) -> Res<Option<Uuid>> {
    let raw: Option<String> = row.try_get(col)?;
    raw.map(|r| parse_uuid(col, &r)).transpose()
}

fn notification(row: &SqliteRow) -> Res<NotificationDto> {
    let severity: &str = row.try_get("severity")?;
    let link_type: Option<String> = row.try_get("link_type")?;
    Ok(NotificationDto {
        id: parse_uuid("notifications.id", row.try_get("id")?)?,
        title: row.try_get("title")?,
        body: row.try_get("body")?,
        severity: severity
            .parse()
            .map_err(|e| StorageError::corrupt("notifications.severity", e))?,
        link_type: link_type
            .map(|raw| raw.parse())
            .transpose()
            .map_err(|e: String| StorageError::corrupt("notifications.link_type", e))?,
        link_id: opt_id(row, "link_id")?,
        job_id: opt_id(row, "job_id")?,
        read_at: parse_opt_ts("notifications.read_at", row.try_get("read_at")?)?,
        created_at: parse_ts("notifications.created_at", row.try_get("created_at")?)?,
    })
}

fn push_device(row: &SqliteRow) -> Res<PushDeviceRecord> {
    let p256dh: Option<String> = row.try_get("p256dh")?;
    let auth: Option<String> = row.try_get("auth")?;
    Ok(PushDeviceRecord {
        id: parse_uuid("push_devices.id", row.try_get("id")?)?,
        client_device_id: row.try_get("client_device_id")?,
        api_token_id: opt_id(row, "api_token_id")?,
        device_name: row.try_get("device_name")?,
        endpoint: row.try_get("endpoint")?,
        keys: p256dh
            .zip(auth)
            .map(|(p256dh, auth)| PushKeys { p256dh, auth }),
        last_error: row.try_get("last_error")?,
        created_at: parse_ts("push_devices.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("push_devices.updated_at", row.try_get("updated_at")?)?,
    })
}

pub async fn insert_notification(
    conn: &mut SqliteConnection,
    new: &NewNotification,
    now: DateTime<Utc>,
) -> Res<NotificationDto> {
    let row = sqlx::query(
        "INSERT INTO notifications (id, title, body, severity, link_type, link_id, job_id,
                                    created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING *",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(&new.title)
    .bind(&new.body)
    .bind(new.severity.as_str())
    .bind(new.link_type.map(|t| t.as_str()))
    .bind(new.link_id.map(|id| id.to_string()))
    .bind(new.job_id.map(|id| id.to_string()))
    .bind(fmt_ts(now))
    .fetch_one(&mut *conn)
    .await?;
    notification(&row)
}

/// Newest first.
pub async fn list_notifications(
    conn: &mut SqliteConnection,
    q: &NotificationListQuery,
) -> Res<Vec<NotificationDto>> {
    let rows = sqlx::query(
        "SELECT * FROM notifications
         WHERE (?1 = 0 OR read_at IS NULL) AND (?2 IS NULL OR created_at > ?2)
         ORDER BY created_at DESC, id DESC
         LIMIT ?3 OFFSET ?4",
    )
    .bind(q.unread_only)
    .bind(q.since.map(fmt_ts))
    .bind(i64::from(q.limit.unwrap_or(50).clamp(1, 200)))
    .bind(i64::from(q.offset))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(notification).collect()
}

pub async fn count_unread(conn: &mut SqliteConnection) -> Res<u64> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE read_at IS NULL")
        .fetch_one(&mut *conn)
        .await?;
    Ok(count.unsigned_abs())
}

/// Reading twice keeps the first time.
pub async fn mark_read(
    conn: &mut SqliteConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Res<Option<NotificationDto>> {
    let row = sqlx::query(
        "UPDATE notifications SET read_at = COALESCE(read_at, ?) WHERE id = ? RETURNING *",
    )
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.as_ref().map(notification).transpose()
}

pub async fn mark_all_read(conn: &mut SqliteConnection, now: DateTime<Utc>) -> Res<u64> {
    let res = sqlx::query("UPDATE notifications SET read_at = ? WHERE read_at IS NULL")
        .bind(fmt_ts(now))
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected())
}

pub async fn delete_notification(conn: &mut SqliteConnection, id: Uuid) -> Res<bool> {
    let res = sqlx::query("DELETE FROM notifications WHERE id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Registers a device, or updates the one with the same `client_device_id`. Run it in a
/// transaction: an endpoint left behind by another install is taken over first.
pub async fn upsert_push_device(
    conn: &mut SqliteConnection,
    device: &UpsertPushDevice,
    now: DateTime<Utc>,
) -> Res<PushDeviceRecord> {
    sqlx::query("DELETE FROM push_devices WHERE endpoint = ? AND client_device_id <> ?")
        .bind(&device.endpoint)
        .bind(&device.client_device_id)
        .execute(&mut *conn)
        .await?;
    let row = sqlx::query(
        "INSERT INTO push_devices (id, client_device_id, api_token_id, device_name, endpoint,
                                   p256dh, auth, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(client_device_id) DO UPDATE SET
             api_token_id = excluded.api_token_id, device_name = excluded.device_name,
             endpoint = excluded.endpoint, p256dh = excluded.p256dh, auth = excluded.auth,
             last_error = NULL, updated_at = excluded.updated_at
         RETURNING *",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(&device.client_device_id)
    .bind(device.api_token_id.map(|id| id.to_string()))
    .bind(&device.device_name)
    .bind(&device.endpoint)
    .bind(device.keys.as_ref().map(|k| &k.p256dh))
    .bind(device.keys.as_ref().map(|k| &k.auth))
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .fetch_one(&mut *conn)
    .await?;
    push_device(&row)
}

pub async fn list_push_devices(conn: &mut SqliteConnection) -> Res<Vec<PushDeviceRecord>> {
    let rows = sqlx::query("SELECT * FROM push_devices ORDER BY created_at, id")
        .fetch_all(&mut *conn)
        .await?;
    rows.iter().map(push_device).collect()
}

/// Devices to push to: not the ones whose token was revoked or has expired.
pub async fn list_active_push_devices(
    conn: &mut SqliteConnection,
    now: DateTime<Utc>,
) -> Res<Vec<PushDeviceRecord>> {
    let rows = sqlx::query(
        "SELECT d.* FROM push_devices d
         LEFT JOIN api_tokens t ON t.id = d.api_token_id
         WHERE d.api_token_id IS NULL
            OR (t.revoked_at IS NULL AND (t.expires_at IS NULL OR t.expires_at > ?))
         ORDER BY d.created_at, d.id",
    )
    .bind(fmt_ts(now))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(push_device).collect()
}

pub async fn delete_push_device(conn: &mut SqliteConnection, id: Uuid) -> Res<bool> {
    let res = sqlx::query("DELETE FROM push_devices WHERE id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn set_push_device_error(
    conn: &mut SqliteConnection,
    id: Uuid,
    error: Option<&str>,
    now: DateTime<Utc>,
) -> Res<()> {
    sqlx::query("UPDATE push_devices SET last_error = ?, updated_at = ? WHERE id = ?")
        .bind(error)
        .bind(fmt_ts(now))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use caviar_protocol::auth::TokenScope;
    use chrono::{Duration, TimeZone};

    use super::*;
    use crate::auth::{AuthRepo, NewApiToken};
    use crate::connect_in_memory;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 3, 1, 12, 0, 0).unwrap()
    }

    fn new(title: &str) -> NewNotification {
        NewNotification {
            title: title.into(),
            body: "body".into(),
            severity: NotificationSeverity::Info,
            link_type: None,
            link_id: None,
            job_id: None,
        }
    }

    fn device(client: &str, endpoint: &str, token: Option<Uuid>) -> UpsertPushDevice {
        UpsertPushDevice {
            client_device_id: client.into(),
            api_token_id: token,
            device_name: "Phone".into(),
            endpoint: endpoint.into(),
            keys: None,
        }
    }

    fn titles(list: &[NotificationDto]) -> Vec<&str> {
        list.iter().map(|n| n.title.as_str()).collect()
    }

    #[tokio::test]
    async fn notifications_filter_read_and_delete() {
        let pool = connect_in_memory().await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let job = Uuid::now_v7();
        let first = insert_notification(
            &mut conn,
            &NewNotification {
                severity: NotificationSeverity::Action,
                link_type: Some(NotificationLinkType::Job),
                link_id: Some(job),
                job_id: Some(job),
                ..new("one")
            },
            t0(),
        )
        .await
        .unwrap();
        assert_eq!((first.link_id, first.job_id), (Some(job), Some(job)));
        for (i, title) in ["two", "three"].into_iter().enumerate() {
            let at = t0() + Duration::minutes(i as i64 + 1);
            insert_notification(&mut conn, &new(title), at)
                .await
                .unwrap();
        }

        let read_at = t0() + Duration::hours(1);
        let read = mark_read(&mut conn, first.id, read_at)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read.read_at, Some(read_at));
        let again = mark_read(&mut conn, first.id, read_at + Duration::hours(1)).await;
        assert_eq!(again.unwrap().unwrap().read_at, Some(read_at));
        let missing = mark_read(&mut conn, Uuid::now_v7(), read_at).await;
        assert!(missing.unwrap().is_none());

        let all = NotificationListQuery::default();
        for (query, expected) in [
            (all.clone(), vec!["three", "two", "one"]),
            (
                NotificationListQuery {
                    unread_only: true,
                    ..all.clone()
                },
                vec!["three", "two"],
            ),
            (
                NotificationListQuery {
                    since: Some(t0() + Duration::minutes(1)),
                    ..all.clone()
                },
                vec!["three"],
            ),
            (
                NotificationListQuery {
                    limit: Some(1),
                    offset: 1,
                    ..all.clone()
                },
                vec!["two"],
            ),
        ] {
            let list = list_notifications(&mut conn, &query).await.unwrap();
            assert_eq!(titles(&list), expected, "{query:?}");
        }

        assert_eq!(count_unread(&mut conn).await.unwrap(), 2);
        assert_eq!(mark_all_read(&mut conn, read_at).await.unwrap(), 2);
        assert_eq!(mark_all_read(&mut conn, read_at).await.unwrap(), 0);
        assert_eq!(count_unread(&mut conn).await.unwrap(), 0);
        assert!(delete_notification(&mut conn, first.id).await.unwrap());
        assert!(!delete_notification(&mut conn, first.id).await.unwrap());
    }

    #[tokio::test]
    async fn push_devices_rotate_and_dedupe() {
        let pool = connect_in_memory().await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let first = upsert_push_device(&mut conn, &device("a", "https://p.test/1", None), t0())
            .await
            .unwrap();
        set_push_device_error(&mut conn, first.id, Some("HTTP 500"), t0())
            .await
            .unwrap();
        let listed = list_push_devices(&mut conn).await.unwrap();
        assert_eq!(listed[0].last_error.as_deref(), Some("HTTP 500"));
        assert!(!format!("{:?}", listed[0]).contains("p.test"));

        // The distributor rotated the endpoint and keys: same row, error cleared.
        let later = t0() + Duration::hours(1);
        let keys = PushKeys {
            p256dh: "public".into(),
            auth: "secret".into(),
        };
        let rotated = UpsertPushDevice {
            keys: Some(keys.clone()),
            ..device("a", "https://p.test/2", None)
        };
        let rotated = upsert_push_device(&mut conn, &rotated, later)
            .await
            .unwrap();
        assert!(rotated.keys == Some(keys));
        assert_eq!((rotated.id, rotated.created_at), (first.id, t0()));
        assert_eq!(rotated.endpoint, "https://p.test/2");
        assert_eq!((rotated.last_error, rotated.updated_at), (None, later));

        // The same endpoint from another install replaces the old registration.
        let other = upsert_push_device(&mut conn, &device("b", "https://p.test/2", None), later)
            .await
            .unwrap();
        let listed = list_push_devices(&mut conn).await.unwrap();
        assert_eq!(listed, std::slice::from_ref(&other));
        assert!(delete_push_device(&mut conn, other.id).await.unwrap());
        assert!(!delete_push_device(&mut conn, other.id).await.unwrap());
    }

    #[tokio::test]
    async fn only_devices_with_a_valid_token_are_active() {
        let pool = connect_in_memory().await.unwrap();
        let auth = AuthRepo::new(pool.clone());
        let token = async |hash: &str, expires_at| {
            let new = NewApiToken {
                name: "phone",
                scope: TokenScope::Full,
                token_prefix: "cvr_abc",
                token_hash: hash,
                expires_at,
            };
            auth.create_api_token(&new, t0()).await.unwrap().id
        };
        let revoked = token("h1", None).await;
        let expired = token("h2", Some(t0() + Duration::hours(1))).await;
        let valid = token("h3", Some(t0() + Duration::days(1))).await;
        for (client, token) in [
            ("session", None),
            ("revoked", Some(revoked)),
            ("expired", Some(expired)),
            ("valid", Some(valid)),
        ] {
            let endpoint = format!("https://p.test/{client}");
            let mut conn = pool.acquire().await.unwrap();
            upsert_push_device(&mut conn, &device(client, &endpoint, token), t0())
                .await
                .unwrap();
        }
        let now = t0() + Duration::hours(2);
        // Revoked without the cleanup of `revoke_api_token`.
        sqlx::query("UPDATE api_tokens SET revoked_at = ? WHERE id = ?")
            .bind(fmt_ts(now))
            .bind(revoked.to_string())
            .execute(&pool)
            .await
            .unwrap();
        let clients = async |active: bool| -> Vec<String> {
            let mut conn = pool.acquire().await.unwrap();
            let list = if active {
                list_active_push_devices(&mut conn, now).await
            } else {
                list_push_devices(&mut conn).await
            };
            list.unwrap()
                .into_iter()
                .map(|d| d.client_device_id)
                .collect()
        };
        assert_eq!(clients(true).await, ["session", "valid"]);

        // Revoking forgets the token's devices.
        assert!(auth.revoke_api_token(revoked, now).await.unwrap());
        assert!(auth.revoke_api_token(valid, now).await.unwrap());
        assert_eq!(clients(false).await, ["session", "expired"]);
    }
}
