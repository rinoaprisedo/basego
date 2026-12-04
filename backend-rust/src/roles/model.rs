use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

/// A role row; JSON shape matches the Go `Role` (audit columns other than
/// timestamps are not exposed).
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Role {
    #[serde(skip)]
    pub id: i64,
    pub uuid: Uuid,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: String,
    pub description: String,
    pub is_superadmin: bool,
}

/// A role's permission joined with the menu it applies to.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct PermissionRow {
    pub menu_uuid: String,
    pub menu_name: String,
    pub can_view: bool,
    pub can_create: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}
