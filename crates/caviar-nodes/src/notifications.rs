//! `notify`: inbox notification plus UnifiedPush wake-up pings.

use std::time::Duration;

use async_trait::async_trait;
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
    RetryPolicy,
};
use caviar_protocol::notifications::{NotificationLinkType, NotificationSeverity};
use caviar_storage::notifications::{NewNotification, PushDeviceRecord};
use futures_util::future::join_all;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_ENCODING, CONTENT_TYPE};
use rr_value::RRValue;
use uuid::Uuid;

use crate::util::{map, opt_enum, opt_uuid, req_str, transport_error, truncate_chars, try_node};
use crate::web_push;

const PUSH_TIMEOUT: Duration = Duration::from_secs(10);
/// How long push servers keep a ping for an unreachable phone, in seconds (one day).
const PUSH_TTL: &str = "86400";
const MAX_PUSH_ERROR: usize = 300;

/// Saves a notification and wakes up the registered phones, which then fetch it.
pub struct Notify {
    http: reqwest::Client,
}

enum Delivery {
    Accepted,
    /// The endpoint no longer exists.
    Gone,
    Failed(String),
}

impl Notify {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    /// The ping only carries the notification id: its text never reaches the push server.
    async fn ping(&self, device: &PushDeviceRecord, notification_id: Uuid) -> Delivery {
        let body =
            serde_json::json!({ "type": "wake", "notification_id": notification_id }).to_string();
        let request = self
            .http
            .post(&device.endpoint)
            .timeout(PUSH_TIMEOUT)
            .header("TTL", PUSH_TTL);
        let request = match &device.keys {
            Some(keys) => match web_push::encrypt(body.as_bytes(), &keys.p256dh, &keys.auth) {
                Ok(encrypted) => request
                    .header(CONTENT_TYPE, "application/octet-stream")
                    .header(CONTENT_ENCODING, "aes128gcm")
                    .body(encrypted),
                Err(e) => return Delivery::Failed(e.to_string()),
            },
            None => request.header(CONTENT_TYPE, "application/json").body(body),
        };
        match request.send().await {
            Ok(r) if r.status().is_success() => Delivery::Accepted,
            Ok(r) if matches!(r.status(), StatusCode::NOT_FOUND | StatusCode::GONE) => {
                Delivery::Gone
            }
            Ok(r) => Delivery::Failed(format!("push server returned HTTP {}", r.status())),
            // The endpoint is a secret: `transport_error` leaves the URL out.
            Err(e) => Delivery::Failed(transport_error(e)),
        }
    }

    /// Pings one device and records the result. Returns whether it was accepted.
    async fn deliver(&self, ctx: &NodeContext, device: &PushDeviceRecord, id: Uuid) -> bool {
        let service = &ctx.domain.notifications;
        let (accepted, recorded) = match self.ping(device, id).await {
            Delivery::Accepted if device.last_error.is_none() => (true, Ok(())),
            Delivery::Accepted => (true, service.record_push_error(device.id, None).await),
            Delivery::Gone => {
                tracing::info!(device = %device.id, "push endpoint is gone, forgetting the device");
                (
                    false,
                    service.prune_push_device(device.id).await.map(|_| ()),
                )
            }
            Delivery::Failed(error) => {
                tracing::warn!(device = %device.id, %error, "push failed");
                let error = truncate_chars(&error, MAX_PUSH_ERROR);
                (
                    false,
                    service.record_push_error(device.id, Some(error)).await,
                )
            }
        };
        if let Err(error) = recorded {
            tracing::warn!(device = %device.id, %error, "could not record the push result");
        }
        accepted
    }
}

/// Reads the inputs; `job_id` is the default target of a `job` link.
fn parse(input: &RRValue, job_id: Uuid) -> Result<NewNotification, String> {
    let title = req_str(input, "title")?.to_owned();
    let body = req_str(input, "body")?.to_owned();
    let severity: Option<NotificationSeverity> = opt_enum(input, "severity")?;
    let link_type: Option<NotificationLinkType> = opt_enum(input, "link_type")?;
    let link_id = match (link_type, opt_uuid(input, "link_id")?) {
        (None, Some(_)) => return Err("`link_id` requires `link_type`".into()),
        (Some(NotificationLinkType::Job), None) => Some(job_id),
        (Some(kind), None) => {
            return Err(format!(
                "`link_id` is required when `link_type` is `{}`",
                kind.as_str()
            ));
        }
        (_, id) => id,
    };
    Ok(NewNotification {
        title,
        body,
        severity: severity.unwrap_or_default(),
        link_type,
        link_id,
        job_id: Some(job_id),
    })
}

#[async_trait]
impl Node for Notify {
    fn key(&self) -> &'static str {
        "notify"
    }
    fn name(&self) -> &'static str {
        "Notify"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::IoExternal
    }
    fn description(&self) -> &'static str {
        "Saves a notification in Caviar's inbox and sends a UnifiedPush wake-up ping to \
         registered mobile devices."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("title", T::String, "Notification title"),
            NodeField::required("body", T::String, "Notification message body"),
            NodeField::optional(
                "severity",
                T::String,
                "Severity: info, warning, error or action",
            )
            .with_default("info"),
            NodeField::optional(
                "link_type",
                T::String,
                "Deep-link target type: job, invoice, package or event",
            ),
            NodeField::optional(
                "link_id",
                T::String,
                "Target record UUID (defaults to the current job when link_type is job)",
            ),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new(
                "ok",
                "Sent",
                "The notification was saved and wake-up pings were attempted",
            )
            .with_output(vec![
                NodeField::required("notification_id", T::String, "Saved notification UUID"),
                NodeField::required(
                    "delivered_count",
                    T::Int,
                    "Push endpoints that accepted the wake-up ping",
                ),
                NodeField::required(
                    "failed_count",
                    T::Int,
                    "Push endpoints that failed or timed out",
                ),
            ]),
        ]
    }
    /// A retry would save the notification twice.
    fn default_retry_policy(&self) -> RetryPolicy {
        RetryPolicy::none()
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let new = try_node!(parse(&input, ctx.job_id));
        let service = &ctx.domain.notifications;
        let saved = match service.create(new).await {
            Ok(dto) => dto,
            Err(e) => return NodeOutcome::fail(format!("could not save the notification: {e}")),
        };
        // From here on nothing fails the step: the notification is in the inbox.
        let devices = service
            .list_active_push_records()
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "could not list push devices");
                Vec::new()
            });
        let results = join_all(devices.iter().map(|d| self.deliver(ctx, d, saved.id))).await;
        let delivered = results.iter().filter(|accepted| **accepted).count();
        NodeOutcome::next(
            "ok",
            map([
                ("notification_id", RRValue::from(saved.id.to_string())),
                ("delivered_count", RRValue::from(delivered as i64)),
                (
                    "failed_count",
                    RRValue::from((results.len() - delivered) as i64),
                ),
            ]),
        )
    }
}
