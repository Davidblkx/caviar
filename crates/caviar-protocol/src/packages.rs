//! Package tracking DTOs.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PackageStatus {
    #[default]
    Ordered,
    Shipped,
    InTransit,
    OutForDelivery,
    Delivered,
    Cancelled,
}

impl PackageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ordered => "ordered",
            Self::Shipped => "shipped",
            Self::InTransit => "in_transit",
            Self::OutForDelivery => "out_for_delivery",
            Self::Delivered => "delivered",
            Self::Cancelled => "cancelled",
        }
    }

    /// Still on its way (neither delivered nor cancelled).
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Delivered | Self::Cancelled)
    }
}

impl std::str::FromStr for PackageStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "ordered" => Self::Ordered,
            "shipped" => Self::Shipped,
            "in_transit" => Self::InTransit,
            "out_for_delivery" => Self::OutForDelivery,
            "delivered" => Self::Delivered,
            "cancelled" => Self::Cancelled,
            other => return Err(format!("unknown package status `{other}`")),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PackageDto {
    pub id: Uuid,
    pub description: String,
    pub provider: String,
    pub tracking_id: Option<String>,
    pub url: Option<String>,
    pub status: PackageStatus,
    pub invoice_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    pub expected_delivery: Option<NaiveDate>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub notes: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Body of `POST /packages`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreatePackageRequest {
    pub description: String,
    pub provider: String,
    #[serde(default)]
    pub tracking_id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub status: PackageStatus,
    #[serde(default)]
    pub invoice_id: Option<Uuid>,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub expected_delivery: Option<NaiveDate>,
    /// Defaults to now when the status is `delivered`.
    #[serde(default)]
    pub delivered_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Body of `PUT /packages/{id}`: replaces every field.
pub type UpdatePackageRequest = CreatePackageRequest;

/// Body of `POST /packages/{id}/status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct UpdatePackageStatusRequest {
    pub status: PackageStatus,
    /// Defaults to now (or the existing value) when the status is `delivered`.
    #[serde(default)]
    pub delivered_at: Option<DateTime<Utc>>,
}

#[derive(
    Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct PackageListQuery {
    pub status: Option<PackageStatus>,
    /// Only packages still on their way.
    #[serde(default)]
    pub active_only: bool,
    pub user_id: Option<Uuid>,
    /// Only packages not assigned to a user.
    #[serde(default)]
    pub shared_only: bool,
    /// Case-insensitive substring of the description, provider or tracking id.
    pub search: Option<String>,
    pub invoice_id: Option<Uuid>,
    /// Case-insensitive exact match.
    pub provider: Option<String>,
    pub tracking_id: Option<String>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_strings() {
        for s in [
            "ordered",
            "shipped",
            "in_transit",
            "out_for_delivery",
            "delivered",
            "cancelled",
        ] {
            let status: PackageStatus = s.parse().unwrap();
            assert_eq!(status.as_str(), s);
            assert_eq!(serde_json::to_value(status).unwrap(), s);
        }
        assert!(PackageStatus::InTransit.is_active() && !PackageStatus::Delivered.is_active());
    }
}
