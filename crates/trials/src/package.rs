use std::sync::Arc;

use uuid::Uuid;

pub struct Package {
    pub id: Uuid,
    pub description: Arc<str>,
    pub tracking_id: Option<Arc<str>>,
    pub provider: Arc<str>,
    pub url: Option<Arc<str>>,
}
