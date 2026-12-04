pub mod handler;
pub mod service;

use std::time::Duration;

use axum::routing::{get, post, put};
use axum::Router;

use crate::guard::{guarded, rate_limited};
use crate::state::AppState;

pub fn router(st: &AppState) -> Router<AppState> {
    Router::new()
        .route("/settings/public", get(handler::public))
        .route(
            "/settings",
            guarded(st, "settings", "view", get(handler::list)).merge(guarded(st, "settings", "edit", put(handler::bulk_update))),
        )
        .route(
            "/settings/upload",
            // Layers added later run first: permission check, then the upload limiter.
            rate_limited(st, "upload", 10, Duration::from_secs(60), guarded(st, "settings", "edit", post(handler::upload))),
        )
}
