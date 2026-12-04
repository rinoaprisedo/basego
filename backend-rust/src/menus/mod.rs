use axum::routing::{delete, get, post, put};
use axum::Router;

use crate::guard::{authed, guarded};
use crate::state::AppState;

pub mod handler;
pub mod model;
pub mod repository;
pub mod service;

/// /menus/* and /menu-sections/*, with absolute paths relative to /api/v1.
///
/// GET /menus is gated by session only (not "menus:view"): every signed-in user
/// needs it to build the sidebar. Write operations stay permission-guarded.
pub fn router(st: &AppState) -> Router<AppState> {
    Router::new()
        .route("/menus", authed(st, get(handler::list)).merge(guarded(st, "menus", "create", post(handler::create))))
        .route("/menus/reorder", guarded(st, "menus", "edit", put(handler::reorder)))
        .route(
            "/menus/{uuid}",
            guarded(st, "menus", "view", get(handler::get_one))
                .merge(guarded(st, "menus", "edit", put(handler::update)))
                .merge(guarded(st, "menus", "delete", delete(handler::delete))),
        )
        .route("/menu-sections", guarded(st, "menus", "view", get(handler::list_sections)).merge(guarded(st, "menus", "create", post(handler::create_section))))
        .route("/menu-sections/reorder", guarded(st, "menus", "edit", put(handler::reorder_sections)))
        .route(
            "/menu-sections/{uuid}",
            guarded(st, "menus", "view", get(handler::get_section))
                .merge(guarded(st, "menus", "edit", put(handler::update_section)))
                .merge(guarded(st, "menus", "delete", delete(handler::delete_section))),
        )
}
