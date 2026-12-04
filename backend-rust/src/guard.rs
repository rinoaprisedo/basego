//! Session authentication + permission checks, applied per route.
//!
//! ```ignore
//! .route("/users", guarded(&st, "users", "view", get(list)).merge(guarded(&st, "users", "create", post(create))))
//! ```
use std::time::Duration;

use axum::extract::{ConnectInfo, Request, State};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::Response;
use axum::routing::MethodRouter;
use std::net::SocketAddr;

use crate::ctx::{client_ip, get_cookie, AuthUser};
use crate::response::error_response;
use crate::session;
use crate::state::AppState;

/// Validates the session cookie and returns the caller; Err = ready 401 response.
pub async fn authenticate(st: &AppState, headers: &axum::http::HeaderMap) -> Result<AuthUser, Response> {
    let Some(token) = get_cookie(headers, session::COOKIE_NAME) else {
        return Err(error_response(401, "authentication required"));
    };
    let Some(data) = session::get(&st.rdb, &token).await else {
        return Err(error_response(401, "session expired or invalid"));
    };
    // Re-checked every request: the Redis entry may outlive the account.
    let Some(ident) = st.authz.identity(data.user_id).await else {
        return Err(error_response(401, "session expired or invalid"));
    };
    Ok(AuthUser { user_id: data.user_id, user_uuid: data.user_uuid, is_superadmin: ident.is_superadmin, token })
}

/// Err = ready 403/401 response.
pub async fn check_permission(st: &AppState, user: &AuthUser, menu: &str, action: &'static str) -> Result<(), Response> {
    if user.is_superadmin {
        return Ok(());
    }
    if !matches!(action, "view" | "create" | "edit" | "delete") {
        return Err(error_response(403, "you do not have permission to perform this action"));
    }
    if st.authz.allowed(user.user_id, menu, action).await {
        Ok(())
    } else {
        Err(error_response(403, "you do not have permission to perform this action"))
    }
}

async fn authed_mw(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    match authenticate(&st, req.headers()).await {
        Ok(u) => {
            req.extensions_mut().insert(u);
            next.run(req).await
        }
        Err(r) => r,
    }
}

async fn guard_mw(State((st, menu, action)): State<(AppState, &'static str, &'static str)>, mut req: Request, next: Next) -> Response {
    let user = match authenticate(&st, req.headers()).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    if let Err(r) = check_permission(&st, &user, menu, action).await {
        return r;
    }
    req.extensions_mut().insert(user);
    next.run(req).await
}

/// Session required (any logged-in user).
pub fn authed(st: &AppState, mr: MethodRouter<AppState>) -> MethodRouter<AppState> {
    mr.route_layer(from_fn_with_state(st.clone(), authed_mw))
}

/// Session + permission `action` on menu `menu` (superadmin bypasses).
pub fn guarded(st: &AppState, menu: &'static str, action: &'static str, mr: MethodRouter<AppState>) -> MethodRouter<AppState> {
    mr.route_layer(from_fn_with_state((st.clone(), menu, action), guard_mw))
}

async fn superadmin_mw(mut req: Request, next: Next) -> Response {
    match req.extensions().get::<AuthUser>() {
        Some(u) if u.is_superadmin => next.run(req).await,
        _ => error_response(403, "superadmin access required"),
    }
}

/// Session + superadmin only.
pub fn superadmin_only(st: &AppState, mr: MethodRouter<AppState>) -> MethodRouter<AppState> {
    // Layers added later run first: authenticate, then require superadmin.
    mr.route_layer(axum::middleware::from_fn(superadmin_mw)).route_layer(from_fn_with_state(st.clone(), authed_mw))
}

async fn rate_limit_mw(State((st, prefix, max, window)): State<(AppState, &'static str, i64, Duration)>, req: Request, next: Next) -> Response {
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    let ip = client_ip(req.headers(), peer, &st.cfg.trusted);
    if let Some(resp) = crate::middleware::rate_limit::check(&st.rdb, prefix, &ip, max, window).await {
        return resp;
    }
    next.run(req).await
}

/// Fixed-window per-client-IP limiter for a single route.
pub fn rate_limited(st: &AppState, prefix: &'static str, max: i64, window: Duration, mr: MethodRouter<AppState>) -> MethodRouter<AppState> {
    mr.route_layer(from_fn_with_state((st.clone(), prefix, max, window), rate_limit_mw))
}
