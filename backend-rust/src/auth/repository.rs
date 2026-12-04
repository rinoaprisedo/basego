//! SQL access for auth: users, role permissions, sessions mirror, reset tokens, password history.
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

#[derive(Debug, Clone, FromRow)]
pub struct UserRow {
    pub id: i64,
    pub uuid: Uuid,
    pub name: String,
    pub email: String,
    pub password: String,
    pub avatar: Option<String>,
    pub status: Option<String>,
    pub role_id: Option<i64>,
    pub role_name: Option<String>,
    pub role_is_superadmin: Option<bool>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PermissionDto {
    pub path: String,
    pub can_view: bool,
    pub can_create: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}

#[derive(Debug, FromRow)]
pub struct ResetToken {
    pub email: String,
    pub expired_at: DateTime<Utc>,
}

const USER_SELECT: &str = "SELECT users.id, users.uuid, users.name, users.email, users.password, users.avatar, users.status, users.role_id, \
     roles.name AS role_name, roles.is_superadmin AS role_is_superadmin \
     FROM users LEFT JOIN roles ON roles.id = users.role_id AND roles.deleted_at IS NULL";

pub async fn find_user_by_email(db: &PgPool, email: &str) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(&format!("{USER_SELECT} WHERE users.email = $1 AND users.deleted_at IS NULL ORDER BY users.id LIMIT 1"))
        .bind(email)
        .fetch_optional(db)
        .await
}

pub async fn find_user_by_id(db: &PgPool, id: i64) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(&format!("{USER_SELECT} WHERE users.id = $1 AND users.deleted_at IS NULL LIMIT 1")).bind(id).fetch_optional(db).await
}

pub async fn update_last_login(db: &PgPool, user_id: i64, at: DateTime<Utc>) {
    let _ = sqlx::query("UPDATE users SET last_login_at = $1, updated_at = $1 WHERE id = $2").bind(at).bind(user_id).execute(db).await;
}

pub async fn create_session(db: &PgPool, user_id: i64, token_hash: &str, ip: &str, ua: &str, expired_at: DateTime<Utc>) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO sessions (uuid, user_id, token, ip_address, user_agent, expired_at, created_at) VALUES ($1,$2,$3,$4,$5,$6,NOW())")
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind(token_hash)
        .bind(ip)
        .bind(ua)
        .bind(expired_at)
        .execute(db)
        .await
        .map(|_| ())
}

pub async fn delete_session_by_token(db: &PgPool, token_hash: &str) {
    let _ = sqlx::query("DELETE FROM sessions WHERE token = $1").bind(token_hash).execute(db).await;
}

pub async fn delete_sessions_by_user(db: &PgPool, user_id: i64) {
    let _ = sqlx::query("DELETE FROM sessions WHERE user_id = $1").bind(user_id).execute(db).await;
}

pub async fn create_password_reset_token(db: &PgPool, email: &str, token_hash: &str, expired_at: DateTime<Utc>) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO password_reset_tokens (email, token, expired_at, created_at) VALUES ($1,$2,$3,NOW())")
        .bind(email)
        .bind(token_hash)
        .bind(expired_at)
        .execute(db)
        .await
        .map(|_| ())
}

pub async fn find_valid_reset_token(db: &PgPool, token_hash: &str) -> Result<Option<ResetToken>, sqlx::Error> {
    sqlx::query_as("SELECT email, expired_at FROM password_reset_tokens WHERE token = $1 AND used_at IS NULL LIMIT 1")
        .bind(token_hash)
        .fetch_optional(db)
        .await
}

/// Burns every outstanding token for the email so older emailed links can't be replayed.
pub async fn mark_reset_token_used(db: &PgPool, email: &str, at: DateTime<Utc>) {
    let _ = sqlx::query("UPDATE password_reset_tokens SET used_at = $1 WHERE email = $2 AND used_at IS NULL").bind(at).bind(email).execute(db).await;
}

pub async fn update_password(db: &PgPool, user_id: i64, hashed: &str) {
    let _ = sqlx::query("UPDATE users SET password = $1, updated_at = NOW() WHERE id = $2").bind(hashed).bind(user_id).execute(db).await;
}

pub async fn create_password_history(db: &PgPool, user_id: i64, hashed: &str) {
    let _ = sqlx::query("INSERT INTO password_histories (user_id, password, created_at) VALUES ($1,$2,NOW())").bind(user_id).bind(hashed).execute(db).await;
}

pub async fn recent_password_history(db: &PgPool, user_id: i64, limit: i64) -> Vec<String> {
    sqlx::query_scalar("SELECT password FROM password_histories WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2")
        .bind(user_id)
        .bind(limit)
        .fetch_all(db)
        .await
        .unwrap_or_default()
}

pub async fn role_permissions_for(db: &PgPool, role_ids: &[i64]) -> Vec<PermissionDto> {
    if role_ids.is_empty() {
        return vec![];
    }
    let rows: Result<Vec<(String, i32, i32, i32, i32)>, _> = sqlx::query_as(
        "SELECT menus.path AS path, \
         (MAX(CASE WHEN permissions.can_view THEN 1 ELSE 0 END))::int, \
         (MAX(CASE WHEN permissions.can_create THEN 1 ELSE 0 END))::int, \
         (MAX(CASE WHEN permissions.can_edit THEN 1 ELSE 0 END))::int, \
         (MAX(CASE WHEN permissions.can_delete THEN 1 ELSE 0 END))::int \
         FROM permissions JOIN menus ON menus.id = permissions.menu_id \
         WHERE permissions.role_id = ANY($1) GROUP BY menus.path",
    )
    .bind(role_ids)
    .fetch_all(db)
    .await;
    match rows {
        Ok(rows) => rows
            .into_iter()
            .map(|(path, v, c, e, d)| PermissionDto { path, can_view: v == 1, can_create: c == 1, can_edit: e == 1, can_delete: d == 1 })
            .collect(),
        Err(e) => {
            tracing::error!("RolePermissionsFor query failed: {e}");
            vec![]
        }
    }
}
