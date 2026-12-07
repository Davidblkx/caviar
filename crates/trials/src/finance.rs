use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

pub struct User {
    pub id: Uuid,
    pub name: Arc<str>,
}

pub struct Category {
    pub id: Uuid,
    pub name: Arc<str>,
}

pub enum BudgetFrequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

pub struct Budget {
    pub id: Uuid,
    pub name: Arc<str>,
    pub amount: f64,
    pub user_id: Uuid,
    pub categories: Vec<Category>,
    pub frequency: BudgetFrequency,
}

pub struct Account {
    pub id: Uuid,
    pub name: Arc<str>,
    pub user_id: Uuid,
    pub last_sync: Option<DateTime<Utc>>,
    pub bank: Arc<str>,
    pub iban: Arc<str>,
    pub bic: Arc<str>,
    pub swift: Arc<str>,
    pub number: Arc<str>,
}

pub struct CreditCard {
    pub id: Uuid,
    pub name: Arc<str>,
    pub number: Arc<str>,
    pub valid_until: DateTime<Utc>,
    pub provider: Arc<str>,
    pub physical: bool,
}

pub struct Invoice {
    pub id: Uuid,
    pub provider: Arc<str>,
    pub amount: f64,
    pub due_date: DateTime<Utc>,
    pub user_id: Uuid,
    pub files: Vec<Arc<str>>,
    pub category_id: Option<Uuid>,
}

pub struct LedgerRow {
    pub id: Uuid,
    pub invoice_id: Option<Uuid>,
    pub amount: f64,
    pub date: DateTime<Utc>,
    pub category_id: Option<Uuid>,
    pub user_id: Uuid,
    pub account_id: Uuid,
}
