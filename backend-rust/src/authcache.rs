//! Short-TTL in-process cache for identity / permission / profile lookups
//! (the AUTHZ_CACHE_TTL_SECONDS cache of the Go backend).
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use sqlx::PgPool;

const MAX_ENTRIES: usize = 20_000;

#[derive(Clone, Copy, Debug)]
pub struct Identity {
    pub is_superadmin: bool,
}

struct Ttl<K, V> {
    ttl: Duration,
    m: Mutex<HashMap<K, (V, Instant)>>,
}

impl<K: std::hash::Hash + Eq, V: Clone> Ttl<K, V> {
    fn new(ttl: Duration) -> Self {
        Ttl { ttl, m: Mutex::new(HashMap::new()) }
    }
    fn get(&self, k: &K) -> Option<V> {
        let m = self.m.lock().unwrap();
        m.get(k).filter(|(_, exp)| Instant::now() < *exp).map(|(v, _)| v.clone())
    }
    fn set(&self, k: K, v: V) {
        let mut m = self.m.lock().unwrap();
        if m.len() >= MAX_ENTRIES {
            m.clear();
        }
        m.insert(k, (v, Instant::now() + self.ttl));
    }
    fn flush(&self) {
        self.m.lock().unwrap().clear();
    }
}

pub struct AuthCache {
    db: PgPool,
    enabled: bool,
    ident: Ttl<i64, Identity>,
    perm: Ttl<(i64, String, &'static str), bool>,
    prof: Ttl<i64, Value>,
}

static ACTIVE: OnceLock<Arc<AuthCache>> = OnceLock::new();

impl AuthCache {
    /// ttl_secs <= 0 disables caching. Registers the instance for `flush_auth_cache`.
    pub fn new(db: PgPool, ttl_secs: u64) -> Arc<AuthCache> {
        let ttl = Duration::from_secs(ttl_secs);
        let a = Arc::new(AuthCache {
            db,
            enabled: ttl_secs > 0,
            ident: Ttl::new(ttl),
            perm: Ttl::new(ttl),
            prof: Ttl::new(ttl),
        });
        let _ = ACTIVE.set(a.clone());
        a
    }

    pub fn flush(&self) {
        self.ident.flush();
        self.perm.flush();
        self.prof.flush();
    }

    /// None when the user is gone or not active (never cached).
    pub async fn identity(&self, user_id: i64) -> Option<Identity> {
        if self.enabled {
            if let Some(i) = self.ident.get(&user_id) {
                return Some(i);
            }
        }
        let id = resolve_identity(&self.db, user_id).await?;
        if self.enabled {
            self.ident.set(user_id, id);
        }
        Some(id)
    }

    /// Whether the user's role grants `action` (view|create|edit|delete) on `menu_path`.
    pub async fn allowed(&self, user_id: i64, menu_path: &str, action: &'static str) -> bool {
        let Some(col) = column(action) else { return false };
        let k = (user_id, menu_path.to_string(), col);
        if self.enabled {
            if let Some(v) = self.perm.get(&k) {
                return v;
            }
        }
        let sql = format!(
            "SELECT COUNT(*) FROM permissions \
             JOIN menus ON menus.id = permissions.menu_id \
             JOIN users ON users.role_id = permissions.role_id \
             WHERE users.id = $1 AND menus.path = $2 AND permissions.{col} = TRUE"
        );
        let n: i64 = sqlx::query_scalar(&sql).bind(user_id).bind(menu_path).fetch_one(&self.db).await.unwrap_or(0);
        let ok = n > 0;
        if self.enabled {
            self.perm.set(k, ok);
        }
        ok
    }
}

fn column(action: &str) -> Option<&'static str> {
    match action {
        "view" => Some("can_view"),
        "create" => Some("can_create"),
        "edit" => Some("can_edit"),
        "delete" => Some("can_delete"),
        _ => None,
    }
}

/// None when the user is soft-deleted or not active. Role flags are read live.
pub async fn resolve_identity(db: &PgPool, user_id: i64) -> Option<Identity> {
    let row: Option<(String, bool)> = sqlx::query_as(
        "SELECT users.status, COALESCE(roles.is_superadmin, FALSE) FROM users \
         LEFT JOIN roles ON roles.id = users.role_id AND roles.deleted_at IS NULL \
         WHERE users.id = $1 AND users.deleted_at IS NULL LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    match row {
        Some((status, is_superadmin)) if status == "active" => Some(Identity { is_superadmin }),
        _ => None,
    }
}

/// Drops every cached identity/permission/profile on this instance. Call after
/// any change to roles, permissions or role assignments.
pub fn flush_auth_cache() {
    if let Some(a) = ACTIVE.get() {
        a.flush();
    }
}

/// Memoises a per-user response (the /auth/me profile) for the cache TTL.
pub async fn cached_profile<F, Fut, E>(user_id: i64, load: F) -> Result<Value, E>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Value, E>>,
{
    let a = ACTIVE.get().filter(|a| a.enabled);
    if let Some(a) = a {
        if let Some(v) = a.prof.get(&user_id) {
            return Ok(v);
        }
    }
    let v = load().await?;
    if let Some(a) = a {
        a.prof.set(user_id, v.clone());
    }
    Ok(v)
}
