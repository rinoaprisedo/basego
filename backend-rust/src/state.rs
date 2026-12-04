use std::sync::Arc;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::authcache::AuthCache;
use crate::config::Config;
use crate::storage::LocalStorage;

/// Shared application state, cloned into every handler.
#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub rdb: ConnectionManager,
    pub cfg: Arc<Config>,
    pub authz: Arc<AuthCache>,
    /// Public store, served at /uploads (avatars, logos).
    pub storage: Arc<LocalStorage>,
    /// Private store, only reachable through /api/v1/files.
    pub private_storage: Arc<LocalStorage>,
}
