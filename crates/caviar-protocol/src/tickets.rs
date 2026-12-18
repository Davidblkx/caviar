//! Ticket/Events DTOs: real-world events (concerts, trips, …) and their tickets. Unrelated
//! to the pub/sub events workflows subscribe to.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What kind of event it is.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EventCategory {
    Concert,
    Festival,
    Cinema,
    Theater,
    Sports,
    Travel,
    Conference,
    #[default]
    Other,
}

impl EventCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Concert => "concert",
            Self::Festival => "festival",
            Self::Cinema => "cinema",
            Self::Theater => "theater",
            Self::Sports => "sports",
            Self::Travel => "travel",
            Self::Conference => "conference",
            Self::Other => "other",
        }
    }
}

impl std::str::FromStr for EventCategory {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "concert" => Self::Concert,
            "festival" => Self::Festival,
            "cinema" => Self::Cinema,
            "theater" => Self::Theater,
            "sports" => Self::Sports,
            "travel" => Self::Travel,
            "conference" => Self::Conference,
            "other" => Self::Other,
            other => return Err(format!("unknown event category `{other}`")),
        })
    }
}

/// Where an event stands. Past events stay `upcoming` until marked otherwise.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TicketEventStatus {
    #[default]
    Upcoming,
    Attended,
    Cancelled,
}

impl TicketEventStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upcoming => "upcoming",
            Self::Attended => "attended",
            Self::Cancelled => "cancelled",
        }
    }
}

impl std::str::FromStr for TicketEventStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "upcoming" => Self::Upcoming,
            "attended" => Self::Attended,
            "cancelled" => Self::Cancelled,
            other => return Err(format!("unknown event status `{other}`")),
        })
    }
}

/// How a ticket is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TicketKind {
    File,
    Qr,
    Link,
}

impl TicketKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Qr => "qr",
            Self::Link => "link",
        }
    }
}

impl std::str::FromStr for TicketKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "file" => Self::File,
            "qr" => Self::Qr,
            "link" => Self::Link,
            other => return Err(format!("unknown ticket kind `{other}`")),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EventTicketDto {
    pub id: Uuid,
    pub event_id: Uuid,
    pub kind: TicketKind,
    pub label: String,
    pub seat: Option<String>,
    /// The stored file of a `file` ticket (null once that file was deleted).
    pub file_id: Option<Uuid>,
    pub file_name: Option<String>,
    pub file_mime_type: Option<String>,
    /// Text encoded in the QR code of a `qr` ticket.
    pub qr_content: Option<String>,
    /// Address of a `link` ticket.
    pub url: Option<String>,
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A ticket to attach. `file` needs `file_id`, `qr` needs `qr_content` and `link` needs
/// `url`; the fields of the other kinds are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EventTicketInput {
    pub kind: TicketKind,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub seat: Option<String>,
    #[serde(default)]
    pub file_id: Option<Uuid>,
    #[serde(default)]
    pub qr_content: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TicketEventDto {
    pub id: Uuid,
    pub title: String,
    pub category: EventCategory,
    pub status: TicketEventStatus,
    pub event_date: NaiveDate,
    /// Local time, `HH:MM` (24 h).
    pub start_time: Option<String>,
    pub end_date: Option<NaiveDate>,
    /// Local time, `HH:MM` (24 h).
    pub end_time: Option<String>,
    pub location: Option<String>,
    pub url: Option<String>,
    pub notes: Option<String>,
    pub user_id: Option<Uuid>,
    pub invoice_id: Option<Uuid>,
    pub tickets: Vec<EventTicketDto>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /tickets/events`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateTicketEventRequest {
    pub title: String,
    #[serde(default)]
    pub category: EventCategory,
    #[serde(default)]
    pub status: TicketEventStatus,
    pub event_date: NaiveDate,
    #[serde(default)]
    pub start_time: Option<String>,
    /// Last day of an event spanning several days.
    #[serde(default)]
    pub end_date: Option<NaiveDate>,
    #[serde(default)]
    pub end_time: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub invoice_id: Option<Uuid>,
    /// On `PUT`, replaces the event's ticket list.
    #[serde(default)]
    pub tickets: Vec<EventTicketInput>,
}

/// Body of `PUT /tickets/events/{id}`: replaces every field and the ticket list.
pub type UpdateTicketEventRequest = CreateTicketEventRequest;

impl From<EventTicketDto> for EventTicketInput {
    fn from(t: EventTicketDto) -> Self {
        Self {
            kind: t.kind,
            label: t.label,
            seat: t.seat,
            file_id: t.file_id,
            qr_content: t.qr_content,
            url: t.url,
        }
    }
}

/// The request that would leave the event as it is, to build partial edits from.
impl From<TicketEventDto> for CreateTicketEventRequest {
    fn from(e: TicketEventDto) -> Self {
        Self {
            title: e.title,
            category: e.category,
            status: e.status,
            event_date: e.event_date,
            start_time: e.start_time,
            end_date: e.end_date,
            end_time: e.end_time,
            location: e.location,
            url: e.url,
            notes: e.notes,
            user_id: e.user_id,
            invoice_id: e.invoice_id,
            tickets: e.tickets.into_iter().map(Into::into).collect(),
        }
    }
}

/// Body of `POST /tickets/events/{id}/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct UpdateTicketEventStatusRequest {
    pub status: TicketEventStatus,
}

#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    utoipa::ToSchema,
    utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct TicketEventListQuery {
    pub status: Option<TicketEventStatus>,
    pub category: Option<EventCategory>,
    /// Only `upcoming` events that are not over yet, soonest first (otherwise the latest
    /// date comes first).
    #[serde(default)]
    pub upcoming_only: bool,
    /// Events still running on or after this date.
    pub from_date: Option<NaiveDate>,
    /// Events starting on or before this date.
    pub to_date: Option<NaiveDate>,
    pub user_id: Option<Uuid>,
    /// Only events not assigned to a user.
    #[serde(default)]
    pub shared_only: bool,
    pub invoice_id: Option<Uuid>,
    /// Case-insensitive substring of the title, location or notes.
    pub search: Option<String>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrips<T>(names: &[&str], as_str: fn(T) -> &'static str)
    where
        T: std::str::FromStr<Err = String> + Copy + Serialize,
    {
        for name in names {
            let value: T = name.parse().unwrap();
            assert_eq!(as_str(value), *name);
            assert_eq!(serde_json::to_value(value).unwrap(), *name);
        }
        assert!("nope".parse::<T>().is_err());
    }

    #[test]
    fn enum_strings() {
        roundtrips(
            &[
                "concert",
                "festival",
                "cinema",
                "theater",
                "sports",
                "travel",
                "conference",
                "other",
            ],
            EventCategory::as_str,
        );
        roundtrips(
            &["upcoming", "attended", "cancelled"],
            TicketEventStatus::as_str,
        );
        roundtrips(&["file", "qr", "link"], TicketKind::as_str);
    }
}
