use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::Value;

use super::service::{self, MenuError, MenuInput, ReorderItem, SectionInput};
use crate::activity_logs::{log_activity, to_json, ACTION_CREATE, ACTION_DELETE, ACTION_UPDATE};
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::response::{success, ApiError, ApiResult, JsonBody};
use crate::state::AppState;

fn invalid() -> ApiError {
    ApiError::bad_request("invalid request payload")
}

pub async fn list(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let empty = String::new();
    let result = service::tree(&st.db, q.get("is_active").unwrap_or(&empty), q.get("section").unwrap_or(&empty)).await.map_err(|e| {
        tracing::error!("menus list: {e}");
        ApiError::internal("failed to fetch menus")
    })?;
    Ok(success(200, "ok", result))
}

pub async fn get_one(State(st): State<AppState>, Path(uuid): Path<String>) -> ApiResult {
    let menu = service::get(&st.db, &uuid).await.map_err(|_| ApiError::not_found("menu not found"))?;
    Ok(success(200, "ok", menu))
}

#[derive(Deserialize)]
pub struct MenuRequest {
    #[serde(default)]
    menu_section_uuid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    order: i64,
    #[serde(default)]
    is_active: bool,
}

fn to_input(req: MenuRequest, actor: i64) -> Result<MenuInput, ApiError> {
    if req.menu_section_uuid.is_empty() || req.name.is_empty() {
        return Err(invalid());
    }
    Ok(MenuInput {
        menu_section_uuid: req.menu_section_uuid,
        name: req.name,
        icon: req.icon,
        path: req.path,
        order: req.order,
        is_active: req.is_active,
        actor_id: Some(actor),
    })
}

pub async fn create(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, JsonBody(req): JsonBody<MenuRequest>) -> ApiResult {
    let input = to_input(req, user.user_id)?;
    let menu = service::create(&st.db, input).await.map_err(|e| match e {
        MenuError::InvalidSectionRef => ApiError::bad_request("invalid menu_section_uuid"),
        _ => ApiError::bad_request("failed to create menu"),
    })?;
    log_activity(Some(user.user_id), ACTION_CREATE, "menus", &menu.uuid.to_string(), None, to_json(&menu), &ip, &user_agent(&headers));
    Ok(success(201, "menu created", menu))
}

pub async fn update(
    State(st): State<AppState>,
    user: AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(uuid): Path<String>,
    JsonBody(req): JsonBody<MenuRequest>,
) -> ApiResult {
    let input = to_input(req, user.user_id)?;
    let (before, after) = service::update(&st.db, &uuid, input).await.map_err(|e| match e {
        MenuError::NotFound => ApiError::not_found("menu not found"),
        MenuError::InvalidSectionRef => ApiError::bad_request("invalid menu_section_uuid"),
        _ => ApiError::bad_request("failed to update menu"),
    })?;
    log_activity(Some(user.user_id), ACTION_UPDATE, "menus", &after.uuid.to_string(), to_json(&before), to_json(&after), &ip, &user_agent(&headers));
    Ok(success(200, "menu updated", after))
}

pub async fn delete(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(uuid): Path<String>) -> ApiResult {
    let menu = service::delete(&st.db, &uuid, Some(user.user_id)).await.map_err(|_| ApiError::not_found("menu not found"))?;
    log_activity(Some(user.user_id), ACTION_DELETE, "menus", &menu.uuid.to_string(), to_json(&menu), None, &ip, &user_agent(&headers));
    Ok(success(200, "menu deleted", Value::Null))
}

#[derive(Deserialize)]
pub struct ReorderBody {
    #[serde(default)]
    uuid: String,
    #[serde(default)]
    order: i64,
}

fn reorder_items(items: Vec<ReorderBody>) -> Result<Vec<ReorderItem>, ApiError> {
    if items.iter().any(|i| i.uuid.is_empty()) {
        return Err(invalid());
    }
    Ok(items.into_iter().map(|i| ReorderItem { uuid: i.uuid, order: i.order }).collect())
}

pub async fn reorder(State(st): State<AppState>, JsonBody(items): JsonBody<Vec<ReorderBody>>) -> ApiResult {
    let items = reorder_items(items)?;
    service::reorder(&st.db, &items).await;
    Ok(success(200, "reordered", Value::Null))
}

// ---- sections ----

pub async fn list_sections(State(st): State<AppState>) -> ApiResult {
    let list = service::list_sections(&st.db).await.map_err(|e| {
        tracing::error!("menu sections list: {e}");
        ApiError::internal("failed to fetch menu sections")
    })?;
    Ok(success(200, "ok", list))
}

pub async fn get_section(State(st): State<AppState>, Path(uuid): Path<String>) -> ApiResult {
    let s = service::get_section(&st.db, &uuid).await.map_err(|_| ApiError::not_found("menu section not found"))?;
    Ok(success(200, "ok", s))
}

#[derive(Deserialize)]
pub struct SectionRequest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    order: i64,
}

fn section_input(req: SectionRequest, actor: i64) -> Result<SectionInput, ApiError> {
    if req.name.is_empty() {
        return Err(invalid());
    }
    Ok(SectionInput { name: req.name, icon: req.icon, order: req.order, actor_id: Some(actor) })
}

pub async fn create_section(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, JsonBody(req): JsonBody<SectionRequest>) -> ApiResult {
    let input = section_input(req, user.user_id)?;
    let section = service::create_section(&st.db, input).await.map_err(|_| ApiError::bad_request("failed to create menu section"))?;
    log_activity(Some(user.user_id), ACTION_CREATE, "menu_sections", &section.uuid.to_string(), None, to_json(&section), &ip, &user_agent(&headers));
    Ok(success(201, "menu section created", section))
}

pub async fn update_section(
    State(st): State<AppState>,
    user: AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(uuid): Path<String>,
    JsonBody(req): JsonBody<SectionRequest>,
) -> ApiResult {
    let input = section_input(req, user.user_id)?;
    let (before, after) = service::update_section(&st.db, &uuid, input).await.map_err(|_| ApiError::not_found("menu section not found"))?;
    log_activity(Some(user.user_id), ACTION_UPDATE, "menu_sections", &after.uuid.to_string(), to_json(&before), to_json(&after), &ip, &user_agent(&headers));
    Ok(success(200, "menu section updated", after))
}

pub async fn delete_section(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(uuid): Path<String>) -> ApiResult {
    let section = service::delete_section(&st.db, &uuid, Some(user.user_id)).await.map_err(|_| ApiError::not_found("menu section not found"))?;
    log_activity(Some(user.user_id), ACTION_DELETE, "menu_sections", &section.uuid.to_string(), to_json(&section), None, &ip, &user_agent(&headers));
    Ok(success(200, "menu section deleted", Value::Null))
}

pub async fn reorder_sections(State(st): State<AppState>, JsonBody(items): JsonBody<Vec<ReorderBody>>) -> ApiResult {
    let items = reorder_items(items)?;
    service::reorder_sections(&st.db, &items).await;
    Ok(success(200, "reordered", Value::Null))
}
