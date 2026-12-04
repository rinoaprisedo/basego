//! QC ticket tracker ("Dev Tickets") plus the bearer-token API for Claude Code.
mod analytics;
mod claude;
mod handler;
mod model;
mod service;

use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn_with_state;
use axum::routing::{delete, get, patch, post, put};
use axum::Router;
use std::time::Duration;

use crate::guard::{guarded, rate_limited};
use crate::state::AppState;
use handler::MENU;

pub use model::{ApiToken, Comment, Ticket};
pub use service::TicketInput;

/// Mounted outside the cookie session: requests carry `Authorization: Bearer <token>`
/// and no cookies, so the CSRF and XSS middlewares skip it.
pub const API_PREFIX: &str = "/api/v1/dev-api/";

/// All routes of this module, with absolute paths relative to /api/v1.
pub fn router(st: &AppState) -> Router<AppState> {
    let upload = |action: &'static str, mr| rate_limited(st, "upload", 10, Duration::from_secs(60), guarded(st, MENU, action, mr));

    let admin = Router::new()
        .route("/dev-tickets/meta", guarded(st, MENU, "view", get(handler::meta)))
        .route("/dev-tickets/analytics", guarded(st, MENU, "view", get(handler::analytics)))
        .route(
            "/dev-tickets",
            guarded(st, MENU, "view", get(handler::list)).merge(guarded(st, MENU, "create", post(handler::create))),
        )
        .route("/dev-tickets/import", guarded(st, MENU, "create", post(handler::import)))
        .route("/dev-tickets/attachments", upload("create", post(handler::upload)))
        .route("/dev-tickets/comment-attachments", upload("edit", post(handler::upload_comment_file)))
        .route(
            "/dev-tickets/tokens",
            guarded(st, MENU, "view", get(claude::list_tokens)).merge(guarded(st, MENU, "edit", post(claude::create_token))),
        )
        .route("/dev-tickets/tokens/{uuid}", guarded(st, MENU, "edit", delete(claude::delete_token)))
        .route("/dev-tickets/bulk-status", guarded(st, MENU, "edit", patch(handler::bulk_set_status)))
        .route(
            "/dev-tickets/{number}",
            guarded(st, MENU, "view", get(handler::get))
                .merge(guarded(st, MENU, "edit", put(handler::update)))
                .merge(guarded(st, MENU, "delete", delete(handler::delete))),
        )
        .route("/dev-tickets/{number}/status", guarded(st, MENU, "edit", patch(handler::set_status)))
        .route("/dev-tickets/{number}/comments", guarded(st, MENU, "edit", post(handler::comment)));

    let claude = Router::new()
        .route("/dev-api/meta", get(handler::meta))
        .route("/dev-api/tickets", get(handler::list))
        .route("/dev-api/tickets/{number}", get(handler::get))
        .route("/dev-api/tickets/{number}/attachments/{index}", get(claude::attachment))
        .route("/dev-api/tickets/{number}/status", post(claude::status))
        .route("/dev-api/tickets/{number}/comments", post(claude::comment))
        .route_layer(from_fn_with_state(st.clone(), claude::bearer));

    admin.merge(claude).layer(DefaultBodyLimit::max(10 << 20))
}
