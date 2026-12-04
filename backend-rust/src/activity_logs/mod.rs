pub mod handler;
pub mod logger;
pub mod model;
pub mod repository;
pub mod service;

pub use logger::*;
pub use service::cleanup_old;

use axum::routing::{delete, get};
use axum::Router;

use crate::guard::guarded;
use crate::state::AppState;

pub fn router(st: &AppState) -> Router<AppState> {
    Router::new()
        .route("/activity-logs", guarded(st, "activity-logs", "view", get(handler::list)))
        .route("/activity-logs/modules", guarded(st, "activity-logs", "view", get(handler::modules)))
        .route("/activity-logs/cleanup", guarded(st, "activity-logs", "delete", delete(handler::cleanup)))
        .route("/activity-logs/{uuid}", guarded(st, "activity-logs", "view", get(handler::get)))
}
