use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

/// Row of `activity_logs`. old_value/new_value are jsonb selected as text and
/// serialized as JSON *strings*, exactly like the Go backend's `*string`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ActivityLog {
    pub uuid: Uuid,
    pub user_id: Option<i64>,
    pub action: String,
    pub module: Option<String>,
    pub record_id: Option<String>,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
}

pub const SELECT_COLS: &str = "activity_logs.uuid, activity_logs.user_id, activity_logs.action, activity_logs.module, \
    activity_logs.record_id, activity_logs.old_value::text AS old_value, activity_logs.new_value::text AS new_value, \
    activity_logs.ip_address, activity_logs.user_agent, activity_logs.created_at";

/// The actor shown next to a log entry.
#[derive(Debug, Clone, Serialize)]
pub struct UserRef {
    pub uuid: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct LogWithUser {
    pub uuid: Uuid,
    pub action: String,
    pub module: String,
    pub record_id: Option<String>,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub ip_address: String,
    pub user_agent: String,
    pub created_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<UserRef>,
}

#[derive(Debug, Default, Clone)]
pub struct ListFilter {
    pub user: String,
    pub module: String,
    pub action: String,
    pub ip_address: String,
    pub date_from: String,
    pub date_to: String,
    pub search: String,
}
