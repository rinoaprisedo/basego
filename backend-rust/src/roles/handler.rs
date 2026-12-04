use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::service::{self, PermissionInput, RoleError, RoleInput};
use crate::activity_logs::{log_activity, to_json, ACTION_CREATE, ACTION_DELETE, ACTION_UPDATE};
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::response::{build_meta, success, success_list, ApiError, ApiResult, JsonBody, Pagination};
use crate::state::AppState;

pub async fn list(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let p = Pagination::from_query(&q, "created_at");
    let (list, total) = service::list(&st.db, &p).await.map_err(|e| {
        tracing::error!("roles list: {e}");
        ApiError::internal("failed to fetch roles")
    })?;
    Ok(success_list("ok", list, build_meta(p.page, p.limit, total)))
}

pub async fn get_one(State(st): State<AppState>, Path(uuid): Path<String>) -> ApiResult {
    let (role, perms) = service::get(&st.db, &uuid).await.map_err(|_| ApiError::not_found("role not found"))?;
    Ok(success(200, "ok", json!({ "role": role, "permissions": perms })))
}

#[derive(Deserialize)]
pub struct RoleRequest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    is_superadmin: bool,
}

fn validate(req: &RoleRequest) -> Result<(), ApiError> {
    if req.name.is_empty() {
        return Err(ApiError::bad_request("invalid request payload"));
    }
    Ok(())
}

pub async fn create(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, JsonBody(req): JsonBody<RoleRequest>) -> ApiResult {
    validate(&req)?;
    let input = RoleInput {
        name: req.name,
        description: req.description,
        is_superadmin: req.is_superadmin,
        actor_id: Some(user.user_id),
        actor_is_superadmin: user.is_superadmin,
    };
    let role = service::create(&st.db, input).await.map_err(|e| match e {
        RoleError::SuperadminRequired => ApiError::forbidden(e.message()),
        e => ApiError::bad_request(e.message()),
    })?;
    log_activity(Some(user.user_id), ACTION_CREATE, "roles", &role.uuid.to_string(), None, to_json(&role), &ip, &user_agent(&headers));
    Ok(success(201, "role created", role))
}

pub async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(uuid): Path<String>,
    JsonBody(req): JsonBody<RoleRequest>,
) -> ApiResult {
    validate(&req)?;
    let input = RoleInput {
        name: req.name,
        description: req.description,
        is_superadmin: req.is_superadmin,
        actor_id: Some(user.user_id),
        actor_is_superadmin: false,
    };
    let (before, after) = service::update(&st.db, &uuid, input).await.map_err(|e| match e {
        RoleError::NotFound => ApiError::not_found("role not found"),
        RoleError::SuperadminLocked => ApiError::forbidden("superadmin role cannot be demoted"),
        _ => ApiError::bad_request("failed to update role"),
    })?;
    log_activity(Some(user.user_id), ACTION_UPDATE, "roles", &after.uuid.to_string(), to_json(&before), to_json(&after), &ip, &user_agent(&headers));
    Ok(success(200, "role updated", after))
}

pub async fn delete(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(uuid): Path<String>) -> ApiResult {
    let role = service::delete(&st.db, &uuid, Some(user.user_id)).await.map_err(|e| match e {
        RoleError::NotFound => ApiError::not_found("role not found"),
        RoleError::SuperadminLocked => ApiError::forbidden("superadmin role cannot be deleted"),
        RoleError::RoleInUse => ApiError::conflict(e.message()),
        _ => ApiError::internal("failed to delete role"),
    })?;
    log_activity(Some(user.user_id), ACTION_DELETE, "roles", &role.uuid.to_string(), to_json(&role), None, &ip, &user_agent(&headers));
    Ok(success(200, "role deleted", serde_json::Value::Null))
}

pub async fn get_permissions(State(st): State<AppState>, Path(uuid): Path<String>) -> ApiResult {
    let perms = service::permissions_of(&st.db, &uuid).await.map_err(|_| ApiError::not_found("role not found"))?;
    Ok(success(200, "ok", perms))
}

#[derive(Deserialize, Serialize)]
pub struct PermissionUpdate {
    #[serde(default)]
    menu_uuid: String,
    #[serde(default)]
    can_view: bool,
    #[serde(default)]
    can_create: bool,
    #[serde(default)]
    can_edit: bool,
    #[serde(default)]
    can_delete: bool,
}

#[derive(Deserialize)]
pub struct UpdatePermissionsRequest {
    permissions: Option<Vec<PermissionUpdate>>,
}

pub async fn update_permissions(
    State(st): State<AppState>,
    user: AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(uuid): Path<String>,
    JsonBody(req): JsonBody<UpdatePermissionsRequest>,
) -> ApiResult<Response> {
    // `permissions` is required (null/missing rejected) and each item needs menu_uuid.
    let perms = req.permissions.ok_or_else(|| ApiError::bad_request("invalid request payload"))?;
    if perms.iter().any(|p| p.menu_uuid.is_empty()) {
        return Err(ApiError::bad_request("invalid request payload"));
    }
    let items: Vec<PermissionInput> = perms
        .iter()
        .map(|p| PermissionInput { menu_uuid: p.menu_uuid.clone(), can_view: p.can_view, can_create: p.can_create, can_edit: p.can_edit, can_delete: p.can_delete })
        .collect();
    service::update_permissions(&st.db, &uuid, &items).await.map_err(|_| ApiError::not_found("role not found"))?;
    log_activity(Some(user.user_id), ACTION_UPDATE, "role_permissions", &uuid, None, to_json(&perms), &ip, &user_agent(&headers));
    Ok(success(200, "permissions updated", serde_json::Value::Null))
}
