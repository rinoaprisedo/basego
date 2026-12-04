use std::collections::HashSet;

use sqlx::PgPool;

use super::model::*;
use super::repository as repo;
use crate::response::Pagination;

fn attach(list: Vec<ActivityLog>, users: &std::collections::HashMap<i64, UserRef>) -> Vec<LogWithUser> {
    list.into_iter()
        .map(|e| {
            let user = e.user_id.and_then(|id| users.get(&id).cloned());
            LogWithUser {
                uuid: e.uuid,
                action: e.action,
                module: e.module.unwrap_or_default(),
                record_id: e.record_id,
                old_value: e.old_value,
                new_value: e.new_value,
                ip_address: e.ip_address.unwrap_or_default(),
                user_agent: e.user_agent.unwrap_or_default(),
                created_at: e.created_at,
                user,
            }
        })
        .collect()
}

async fn attach_users(db: &PgPool, list: Vec<ActivityLog>) -> Vec<LogWithUser> {
    let mut seen = HashSet::new();
    let ids: Vec<i64> = list.iter().filter_map(|e| e.user_id).filter(|id| seen.insert(*id)).collect();
    let users = repo::users_by_id(db, &ids).await;
    attach(list, &users)
}

pub async fn list(db: &PgPool, p: &Pagination, f: &ListFilter) -> Result<(Vec<LogWithUser>, i64), sqlx::Error> {
    let (rows, total) = repo::list(db, p, f).await?;
    Ok((attach_users(db, rows).await, total))
}

/// None = not found (any lookup error counts as not found, like Go).
pub async fn get(db: &PgPool, uuid: &str) -> Option<LogWithUser> {
    let entry = repo::find_by_uuid(db, uuid).await.ok().flatten()?;
    attach_users(db, vec![entry]).await.into_iter().next()
}

pub async fn modules(db: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    repo::modules(db).await
}

/// Deletes activity logs older than `days`; returns how many were removed.
pub async fn cleanup_old(db: &PgPool, days: i64) -> Result<u64, sqlx::Error> {
    repo::delete_older_than_days(db, days).await
}
