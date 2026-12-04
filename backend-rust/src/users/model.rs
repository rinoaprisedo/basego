use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::postgres::PgRow;
use sqlx::Row;
use uuid::Uuid;

pub const STATUS_ACTIVE: &str = "active";

pub fn valid_status(s: &str) -> bool {
    matches!(s, "active" | "inactive" | "suspended")
}

/// The embedded `role` object (same JSON as the Go `roles.Role`).
#[derive(Clone, Debug, Serialize)]
pub struct RoleBrief {
    #[serde(skip)]
    pub id: i64,
    pub uuid: Uuid,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: String,
    pub description: String,
    pub is_superadmin: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct User {
    #[serde(skip)]
    pub id: i64,
    pub uuid: Uuid,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: String,
    pub email: String,
    #[serde(skip)]
    pub password: String,
    pub avatar: Option<String>,
    pub status: String,
    pub last_login_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    pub role_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleBrief>,
}

impl User {
    pub fn is_superadmin(&self) -> bool {
        self.role.as_ref().map(|r| r.is_superadmin).unwrap_or(false)
    }
}

/// Columns + join shared by every user query (role = non-deleted role, like GORM Preload).
pub const USER_COLS: &str = "users.id, users.uuid, users.created_at, users.updated_at, users.name, users.email, users.password, \
     users.avatar, COALESCE(users.status, 'active') AS status, users.last_login_at, users.role_id, \
     roles.id AS r_id, roles.uuid AS r_uuid, roles.created_at AS r_created_at, roles.updated_at AS r_updated_at, \
     roles.name AS r_name, COALESCE(roles.description, '') AS r_description, COALESCE(roles.is_superadmin, FALSE) AS r_is_superadmin";
pub const USER_FROM: &str = "FROM users LEFT JOIN roles ON roles.id = users.role_id AND roles.deleted_at IS NULL";

pub fn user_from_row(row: &PgRow) -> Result<User, sqlx::Error> {
    let role = match row.try_get::<Option<i64>, _>("r_id")? {
        Some(id) => Some(RoleBrief {
            id,
            uuid: row.try_get("r_uuid")?,
            created_at: row.try_get("r_created_at")?,
            updated_at: row.try_get("r_updated_at")?,
            name: row.try_get("r_name")?,
            description: row.try_get("r_description")?,
            is_superadmin: row.try_get("r_is_superadmin")?,
        }),
        None => None,
    };
    Ok(User {
        id: row.try_get("id")?,
        uuid: row.try_get("uuid")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
        name: row.try_get("name")?,
        email: row.try_get("email")?,
        password: row.try_get("password")?,
        avatar: row.try_get("avatar")?,
        status: row.try_get("status")?,
        last_login_at: row.try_get("last_login_at")?,
        role_id: row.try_get("role_id")?,
        role,
    })
}
