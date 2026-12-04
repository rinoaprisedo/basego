use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use serde_json::json;

use super::model::ListFilter;
use super::service;
use crate::response::{build_meta, success, success_list, ApiError, ApiResult, Pagination};
use crate::state::AppState;

pub async fn list(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Response> {
    let p = Pagination::from_query(&q, "created_at");
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    let f = ListFilter {
        user: get("user"),
        module: get("module"),
        action: get("action"),
        ip_address: get("ip"),
        date_from: get("date_from"),
        date_to: get("date_to"),
        search: p.search.clone(),
    };
    match service::list(&st.db, &p, &f).await {
        Ok((list, total)) => Ok(success_list("ok", list, build_meta(p.page, p.limit, total))),
        Err(e) => {
            tracing::error!("activity logs list: {e}");
            Err(ApiError::internal("failed to fetch activity logs"))
        }
    }
}

pub async fn modules(State(st): State<AppState>) -> ApiResult<Response> {
    match service::modules(&st.db).await {
        Ok(m) => Ok(success(200, "ok", m)),
        Err(e) => {
            tracing::error!("activity logs modules: {e}");
            Err(ApiError::internal("failed to fetch modules"))
        }
    }
}

pub async fn get(State(st): State<AppState>, Path(uuid): Path<String>) -> ApiResult<Response> {
    match service::get(&st.db, &uuid).await {
        Some(e) => Ok(success(200, "ok", e)),
        None => Err(ApiError::not_found("activity log not found")),
    }
}

pub async fn cleanup(State(st): State<AppState>) -> ApiResult<Response> {
    match service::cleanup_old(&st.db, st.cfg.log_cleanup_days).await {
        Ok(n) => Ok(success(200, "activity logs cleaned up", json!({ "deleted": n }))),
        Err(e) => {
            tracing::error!("activity logs cleanup: {e}");
            Err(ApiError::internal("failed to clean up activity logs"))
        }
    }
}
