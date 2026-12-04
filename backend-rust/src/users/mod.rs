//! Users module: CRUD, status, avatar, CSV/Excel export, bulk import.
mod export;
mod handler;
mod import;
mod model;
mod repository;
mod service;

use std::time::Duration;

use axum::routing::{get, post, put};
use axum::Router;

use crate::guard::{guarded, rate_limited};
use crate::state::AppState;

/// All routes of this module, with absolute paths relative to /api/v1.
pub fn router(st: &AppState) -> Router<AppState> {
    // The upload limiter sits inside the guard, so the guard (auth + permission) runs first.
    let upload = |mr| rate_limited(st, "upload", 10, Duration::from_secs(60), mr);
    Router::new()
        .route("/users", guarded(st, "users", "view", get(handler::list)).merge(guarded(st, "users", "create", post(handler::create))))
        .route("/users/export/csv", guarded(st, "users", "view", get(export::export_csv)))
        .route("/users/export/excel", guarded(st, "users", "view", get(export::export_excel)))
        .route("/users/import/template", guarded(st, "users", "view", get(import::import_template)))
        .route("/users/import/jobs/{token}", guarded(st, "users", "view", get(import::import_status)))
        .route("/users/import/insert/validate", guarded(st, "users", "create", upload(post(import::import_validate_insert))))
        .route("/users/import/insert/commit/{token}", guarded(st, "users", "create", post(import::import_commit_insert)))
        .route("/users/import/update/validate", guarded(st, "users", "edit", upload(post(import::import_validate_update))))
        .route("/users/import/update/commit/{token}", guarded(st, "users", "edit", post(import::import_commit_update)))
        .route(
            "/users/{uuid}",
            guarded(st, "users", "view", get(handler::get))
                .merge(guarded(st, "users", "edit", put(handler::update)))
                .merge(guarded(st, "users", "delete", axum::routing::delete(handler::delete))),
        )
        .route("/users/{uuid}/status", guarded(st, "users", "edit", put(handler::update_status)))
        .route("/users/{uuid}/avatar", guarded(st, "users", "edit", upload(post(handler::upload_avatar))))
}
