//! Authentication: login/logout/me, password reset and change.
mod handler;
mod password;
mod repository;
mod service;

use std::time::Duration;

use axum::routing::{get, post, put};
use axum::Router;

use crate::guard::{authed, rate_limited};
use crate::state::AppState;

pub use password::{check_password, hash_password};

/// All routes of this module, with absolute paths relative to /api/v1.
pub fn router(st: &AppState) -> Router<AppState> {
    Router::new()
        // Per-IP lockout and login rate limit run inside the handler (same order as the Go middleware chain).
        .route("/auth/login", post(handler::login))
        .route("/auth/logout", authed(st, post(handler::logout)))
        .route("/auth/me", authed(st, get(handler::me)))
        // Keyed by IP rather than email, as in the Go backend.
        .route("/auth/forgot-password", rate_limited(st, "forgot-password", 3, Duration::from_secs(3600), post(handler::forgot_password)))
        .route("/auth/reset-password", post(handler::reset_password))
        .route("/auth/change-password", authed(st, put(handler::change_password)))
}
