use std::collections::HashMap;

use redis::AsyncCommands;
use uuid::Uuid;

use crate::middleware::maintenance::reset_maintenance_cache;
use crate::state::AppState;
use crate::storage::{StorageError, Upload};

pub const ERR_INVALID_UPLOAD_TARGET: &str = "target must be app_logo or app_favicon";
pub const ERR_INVALID_PAGE_SIZE: &str = "default_page_size must be \"auto\" or a whole number from 1 to 200";

pub enum UpdateError {
    InvalidPageSize,
    Db(sqlx::Error),
}

const PUBLIC_KEYS: &[&str] = &[
    "app_name",
    "app_logo",
    "app_favicon",
    "primary_color",
    "sidebar_color",
    "primary_color_dark",
    "sidebar_color_dark",
    "default_page_size",
];

pub async fn list(st: &AppState) -> Result<HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, Option<String>)> = sqlx::query_as("SELECT key, value FROM settings").fetch_all(&st.db).await?;
    Ok(rows.into_iter().map(|(k, v)| (k, v.unwrap_or_default())).collect())
}

pub async fn public(st: &AppState) -> Result<HashMap<String, String>, sqlx::Error> {
    let mut all = list(st).await?;
    Ok(PUBLIC_KEYS.iter().filter_map(|k| all.remove_entry(*k)).collect())
}

pub async fn upsert(st: &AppState, key: &str, value: &str, ty: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO settings (uuid, key, value, type, updated_at) VALUES ($1, $2, $3, $4, NOW()) \
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = NOW()",
    )
    .bind(Uuid::new_v4())
    .bind(key)
    .bind(value)
    .bind(ty)
    .execute(&st.db)
    .await
    .map(|_| ())
}

pub async fn bulk_update(st: &AppState, payload: &HashMap<String, String>) -> Result<(), UpdateError> {
    if let Some(v) = payload.get("default_page_size") {
        if !valid_page_size(v) {
            return Err(UpdateError::InvalidPageSize);
        }
    }
    for (k, v) in payload {
        upsert(st, k, v, "string").await.map_err(UpdateError::Db)?;
    }
    if payload.contains_key("maintenance_mode") {
        let mut rdb = st.rdb.clone();
        let _: redis::RedisResult<()> = rdb.del("settings:maintenance_mode").await;
        reset_maintenance_cache();
    }
    Ok(())
}

pub enum UploadError {
    Message(String),
}

/// Stores the logo/favicon and records its path; returns the public URL.
pub async fn upload(st: &AppState, target: &str, filename: &str, data: &[u8]) -> Result<String, UploadError> {
    if target != "app_logo" && target != "app_favicon" {
        return Err(UploadError::Message(ERR_INVALID_UPLOAD_TARGET.into()));
    }
    let path = st.storage.upload(&Upload { filename, data }, "settings").await.map_err(|e| match e {
        StorageError::Invalid(m) => UploadError::Message(m),
        other => UploadError::Message(other.to_string()),
    })?;
    upsert(st, target, &path, "file").await.map_err(|e| UploadError::Message(e.to_string()))?;
    Ok(st.storage.get_url(&path))
}

pub fn valid_page_size(v: &str) -> bool {
    if v == "auto" {
        return true;
    }
    match v.parse::<i64>() {
        Ok(n) => (1..=200).contains(&n) && n.to_string() == v,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_size() {
        for (v, ok) in [("auto", true), ("1", true), ("200", true), ("0", false), ("201", false), ("010", false), ("+5", false), ("x", false), ("", false)] {
            assert_eq!(valid_page_size(v), ok, "{v}");
        }
    }
}
