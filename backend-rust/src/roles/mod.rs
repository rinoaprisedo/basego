use axum::routing::get;
use axum::Router;

use crate::guard::guarded;
use crate::state::AppState;

pub mod handler;
pub mod model;
pub mod repository;
pub mod service;

/// All routes of this module, with absolute paths relative to /api/v1.
pub fn router(st: &AppState) -> Router<AppState> {
    Router::new()
        .route("/roles", guarded(st, "roles", "view", get(handler::list)).merge(guarded(st, "roles", "create", axum::routing::post(handler::create))))
        .route(
            "/roles/{uuid}",
            guarded(st, "roles", "view", get(handler::get_one))
                .merge(guarded(st, "roles", "edit", axum::routing::put(handler::update)))
                .merge(guarded(st, "roles", "delete", axum::routing::delete(handler::delete))),
        )
        .route(
            "/roles/{uuid}/permissions",
            guarded(st, "roles", "view", get(handler::get_permissions)).merge(guarded(st, "roles", "edit", axum::routing::put(handler::update_permissions))),
        )
}
