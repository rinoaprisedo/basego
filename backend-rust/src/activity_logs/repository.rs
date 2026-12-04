use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sqlx::{PgPool, QueryBuilder};

use super::model::*;
use crate::response::Pagination;

const COUNT_TTL: Duration = Duration::from_secs(10);
const COUNT_CACHE_LIMIT: usize = 256;

static COUNT_CACHE: Mutex<Option<HashMap<String, (i64, Instant)>>> = Mutex::new(None);

fn cache_get(key: &str) -> Option<i64> {
    let g = COUNT_CACHE.lock().unwrap();
    g.as_ref().and_then(|m| m.get(key)).filter(|(_, exp)| Instant::now() < *exp).map(|(n, _)| *n)
}

fn cache_set(key: String, n: i64) {
    let mut g = COUNT_CACHE.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() >= COUNT_CACHE_LIMIT {
        m.clear();
    }
    m.insert(key, (n, Instant::now() + COUNT_TTL));
}

/// Drops all cached totals (after a retention cleanup).
pub fn reset_count_cache() {
    *COUNT_CACHE.lock().unwrap() = None;
}

fn apply_filters<'a>(qb: &mut QueryBuilder<'a, sqlx::Postgres>, f: &'a ListFilter) {
    qb.push(" WHERE TRUE");
    if !f.user.is_empty() {
        let like = format!("%{}%", f.user);
        qb.push(" AND (users.name LIKE ").push_bind(like.clone()).push(" OR users.email LIKE ").push_bind(like).push(")");
    }
    if !f.search.is_empty() {
        let like = format!("%{}%", f.search);
        qb.push(" AND (activity_logs.action ILIKE ").push_bind(like.clone());
        qb.push(" OR activity_logs.module ILIKE ").push_bind(like.clone());
        qb.push(" OR activity_logs.record_id ILIKE ").push_bind(like.clone());
        qb.push(" OR activity_logs.ip_address ILIKE ").push_bind(like.clone());
        qb.push(" OR activity_logs.user_id IN (SELECT id FROM users WHERE name ILIKE ").push_bind(like.clone());
        qb.push(" OR email ILIKE ").push_bind(like).push("))");
    }
    if !f.module.is_empty() {
        qb.push(" AND activity_logs.module = ").push_bind(f.module.clone());
    }
    if !f.action.is_empty() {
        qb.push(" AND activity_logs.action = ").push_bind(f.action.clone());
    }
    if !f.ip_address.is_empty() {
        qb.push(" AND activity_logs.ip_address LIKE ").push_bind(format!("%{}%", f.ip_address));
    }
    if !f.date_from.is_empty() {
        qb.push(" AND activity_logs.created_at >= ").push_bind(f.date_from.clone()).push("::timestamptz");
    }
    if !f.date_to.is_empty() {
        qb.push(" AND activity_logs.created_at <= ").push_bind(f.date_to.clone()).push("::timestamptz");
    }
}

fn from_clause(f: &ListFilter) -> &'static str {
    if f.user.is_empty() {
        " FROM activity_logs"
    } else {
        " FROM activity_logs JOIN users ON users.id = activity_logs.user_id"
    }
}

pub async fn list(db: &PgPool, p: &Pagination, f: &ListFilter) -> Result<(Vec<ActivityLog>, i64), sqlx::Error> {
    // count(*) over a big log table is slow; the total only feeds the pager,
    // so a few seconds of staleness is fine.
    let key = format!("{f:?}");
    let total = match cache_get(&key) {
        Some(n) => n,
        None => {
            let mut qb = QueryBuilder::new("SELECT COUNT(*)");
            qb.push(from_clause(f));
            apply_filters(&mut qb, f);
            let n: i64 = qb.build_query_scalar().fetch_one(db).await?;
            cache_set(key, n);
            n
        }
    };

    // sort_by is validated as an identifier by Pagination; qualify bare names so
    // the optional users JOIN can't make them ambiguous.
    let sort = if p.sort_by.contains('.') { p.sort_by.clone() } else { format!("activity_logs.{}", p.sort_by) };
    let mut qb = QueryBuilder::new(format!("SELECT {SELECT_COLS}"));
    qb.push(from_clause(f));
    apply_filters(&mut qb, f);
    qb.push(format!(" ORDER BY {} {}", sort, p.sort_dir));
    qb.push(" OFFSET ").push_bind(p.offset).push(" LIMIT ").push_bind(p.limit);
    let rows = qb.build_query_as::<ActivityLog>().fetch_all(db).await?;
    Ok((rows, total))
}

pub async fn find_by_uuid(db: &PgPool, uuid: &str) -> Result<Option<ActivityLog>, sqlx::Error> {
    sqlx::query_as::<_, ActivityLog>(&format!("SELECT {SELECT_COLS} FROM activity_logs WHERE activity_logs.uuid::text = $1 LIMIT 1"))
        .bind(uuid)
        .fetch_optional(db)
        .await
}

/// {uuid, name} per user id.
pub async fn users_by_id(db: &PgPool, ids: &[i64]) -> HashMap<i64, UserRef> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return out;
    }
    let rows: Vec<(i64, uuid::Uuid, String)> =
        sqlx::query_as("SELECT id, uuid, name FROM users WHERE id = ANY($1)").bind(ids).fetch_all(db).await.unwrap_or_default();
    for (id, uuid, name) in rows {
        out.insert(id, UserRef { uuid: uuid.to_string(), name });
    }
    out
}

/// Distinct module names, for the filter dropdown.
pub async fn modules(db: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT DISTINCT module FROM activity_logs WHERE module <> '' ORDER BY module").fetch_all(db).await
}

pub async fn delete_older_than_days(db: &PgPool, days: i64) -> Result<u64, sqlx::Error> {
    let res = sqlx::query("DELETE FROM activity_logs WHERE created_at < NOW() - make_interval(days => $1::int)")
        .bind(days as i32)
        .execute(db)
        .await?;
    reset_count_cache();
    Ok(res.rows_affected())
}
