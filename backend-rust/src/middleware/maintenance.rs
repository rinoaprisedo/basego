use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use redis::AsyncCommands;

use crate::authcache::resolve_identity;
use crate::ctx::get_cookie;
use crate::response::error_response;
use crate::session;
use crate::state::AppState;

const CACHE_KEY: &str = "settings:maintenance_mode";
const LOCAL_TTL: Duration = Duration::from_secs(2);

static LOCAL: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// Forget the in-process flag; call after the maintenance_mode setting changes.
pub fn reset_maintenance_cache() {
    *LOCAL.lock().unwrap() = None;
}

fn exempt(method: &Method, path: &str) -> bool {
    match path {
        "/api/v1/auth/login" => method == Method::POST,
        "/api/v1/settings/public" | "/api/v1/version" => method == Method::GET,
        _ => false,
    }
}

async fn value(st: &AppState) -> String {
    if let Some((v, exp)) = LOCAL.lock().unwrap().as_ref() {
        if Instant::now() < *exp {
            return v.clone();
        }
    }
    let mut rdb = st.rdb.clone();
    let val: String = match rdb.get::<_, Option<String>>(CACHE_KEY).await {
        Ok(Some(v)) => v,
        _ => {
            let v: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'maintenance_mode'")
                .fetch_optional(&st.db)
                .await
                .ok()
                .flatten()
                .unwrap_or_default();
            let _: redis::RedisResult<()> = rdb.set_ex(CACHE_KEY, &v, 60).await;
            v
        }
    };
    *LOCAL.lock().unwrap() = Some((val.clone(), Instant::now() + LOCAL_TTL));
    val
}

async fn is_superadmin_session(st: &AppState, headers: &axum::http::HeaderMap) -> bool {
    let Some(token) = get_cookie(headers, session::COOKIE_NAME) else { return false };
    let Some(data) = session::get(&st.rdb, &token).await else { return false };
    matches!(resolve_identity(&st.db, data.user_id).await, Some(i) if i.is_superadmin)
}

/// 503 for everyone but superadmins while maintenance_mode=true.
pub async fn maintenance_mode(State(st): State<AppState>, req: Request, next: Next) -> Response {
    if value(&st).await == "true" {
        let headers = req.headers().clone();
        if exempt(req.method(), req.uri().path()) || is_superadmin_session(&st, &headers).await {
            return next.run(req).await;
        }
        return error_response(503, "the application is currently under maintenance");
    }
    next.run(req).await
}
