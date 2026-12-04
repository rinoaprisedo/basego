use std::collections::HashMap;

use axum::extract::{Multipart, Path, Query, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::json;

use super::model::User;
use super::service::{valid_email, CreateInput, Service, UpdateInput, UserError};
use crate::activity_logs::{log_activity, to_json, ACTION_CREATE, ACTION_DELETE, ACTION_UPDATE};
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::response::{build_meta, success, success_list, ApiError, ApiResult, JsonBody, Pagination};
use crate::state::AppState;

fn q(m: &HashMap<String, String>, k: &str) -> String {
    m.get(k).cloned().unwrap_or_default()
}

pub async fn list(State(st): State<AppState>, Query(m): Query<HashMap<String, String>>) -> ApiResult {
    let p = Pagination::from_query(&m, "created_at");
    let (list, total) = Service::new(st).list(&p, &q(&m, "status"), &q(&m, "role")).await.map_err(|_| ApiError::internal("failed to fetch users"))?;
    Ok(success_list("ok", list, build_meta(p.page, p.limit, total)))
}

pub async fn get(State(st): State<AppState>, Path(uuid): Path<String>) -> ApiResult {
    let user = Service::new(st).get(&uuid).await.map_err(|_| ApiError::not_found("user not found"))?;
    Ok(success(200, "ok", user))
}

#[derive(Deserialize)]
pub struct CreateRequest {
    name: Option<String>,
    email: Option<String>,
    password: Option<String>,
    status: Option<String>,
    role_uuid: Option<String>,
}

pub async fn create(State(st): State<AppState>, actor: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, JsonBody(req): JsonBody<CreateRequest>) -> ApiResult {
    let (name, email, password) = (req.name.unwrap_or_default(), req.email.unwrap_or_default(), req.password.unwrap_or_default());
    if name.is_empty() || email.is_empty() || !valid_email(&email) || password.is_empty() {
        return Err(ApiError::bad_request("invalid request payload"));
    }
    let user = Service::new(st)
        .create(CreateInput {
            name,
            email,
            password,
            status: req.status.unwrap_or_default(),
            role_uuid: req.role_uuid.unwrap_or_default(),
            actor_id: Some(actor.user_id),
            actor_is_superadmin: actor.is_superadmin,
        })
        .await
        .map_err(|e| match e {
            UserError::SuperadminRequired => ApiError::forbidden(e.to_string()),
            e => ApiError::bad_request(e.to_string()),
        })?;
    log_activity(Some(actor.user_id), ACTION_CREATE, "users", &user.uuid.to_string(), None, to_json(&user), &ip, &user_agent(&headers));
    Ok(success(201, "user created", user))
}

#[derive(Deserialize)]
pub struct UpdateRequest {
    name: Option<String>,
    email: Option<String>,
    password: Option<String>,
    status: Option<String>,
    role_uuid: Option<String>,
}

pub async fn update(State(st): State<AppState>, actor: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(uuid): Path<String>, JsonBody(req): JsonBody<UpdateRequest>) -> ApiResult {
    let input = UpdateInput {
        name: req.name.unwrap_or_default(),
        email: req.email.unwrap_or_default(),
        password: req.password.unwrap_or_default(),
        status: req.status.unwrap_or_default(),
        role_provided: req.role_uuid.is_some(),
        role_uuid: req.role_uuid.unwrap_or_default(),
        actor_id: Some(actor.user_id),
        actor_is_superadmin: actor.is_superadmin,
    };
    let (before, after) = Service::new(st).update(&uuid, input).await.map_err(|e| match e {
        UserError::NotFound => ApiError::not_found("user not found"),
        UserError::SuperadminRequired => ApiError::forbidden(e.to_string()),
        UserError::InvalidStatus | UserError::Policy(_) => ApiError::bad_request(e.to_string()),
        _ => ApiError::bad_request("failed to update user"),
    })?;
    log_activity(Some(actor.user_id), ACTION_UPDATE, "users", &after.uuid.to_string(), to_json(&before), to_json(&after), &ip, &user_agent(&headers));
    Ok(success(200, "user updated", after))
}

pub async fn delete(State(st): State<AppState>, actor: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(uuid): Path<String>) -> ApiResult {
    let user = Service::new(st).delete(&uuid, Some(actor.user_id), actor.is_superadmin).await.map_err(|e| match e {
        UserError::NotFound => ApiError::not_found("user not found"),
        UserError::SuperadminLocked => ApiError::forbidden("only a superadmin can delete a superadmin user"),
        UserError::SelfDelete => ApiError::forbidden("you cannot delete your own account"),
        _ => ApiError::internal("failed to delete user"),
    })?;
    log_activity(Some(actor.user_id), ACTION_DELETE, "users", &user.uuid.to_string(), to_json(&user), None, &ip, &user_agent(&headers));
    Ok(success(200, "user deleted", serde_json::Value::Null))
}

#[derive(Deserialize)]
pub struct StatusRequest {
    status: Option<String>,
}

pub async fn update_status(State(st): State<AppState>, actor: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(uuid): Path<String>, JsonBody(req): JsonBody<StatusRequest>) -> ApiResult {
    let status = req.status.unwrap_or_default();
    if status.is_empty() {
        return Err(ApiError::bad_request("invalid request payload"));
    }
    let (old, user): (String, User) = Service::new(st).update_status(&uuid, &status).await.map_err(|e| match e {
        UserError::NotFound => ApiError::not_found("user not found"),
        UserError::SuperadminLocked => ApiError::forbidden("superadmin status cannot be changed"),
        UserError::InvalidStatus => ApiError::bad_request(e.to_string()),
        _ => ApiError::internal("failed to update status"),
    })?;
    log_activity(
        Some(actor.user_id),
        ACTION_UPDATE,
        "users",
        &user.uuid.to_string(),
        Some(json!({"status": old})),
        Some(json!({"status": user.status})),
        &ip,
        &user_agent(&headers),
    );
    Ok(success(200, "status updated", user))
}

pub async fn upload_avatar(State(st): State<AppState>, actor: AuthUser, Path(uuid): Path<String>, mut mp: Multipart) -> ApiResult {
    let mut file: Option<(String, Vec<u8>)> = None;
    while let Ok(Some(field)) = mp.next_field().await {
        if field.name() == Some("avatar") {
            let name = field.file_name().unwrap_or("").to_string();
            let data = field.bytes().await.map_err(|_| ApiError::bad_request("failed to read uploaded file"))?;
            file = Some((name, data.to_vec()));
            break;
        }
    }
    let (filename, data) = file.ok_or_else(|| ApiError::bad_request("avatar file is required"))?;
    let url = Service::new(st).upload_avatar(&uuid, &filename, &data, actor.is_superadmin).await.map_err(|e| match e {
        UserError::NotFound => ApiError::not_found("user not found"),
        UserError::SuperadminRequired => ApiError::forbidden(e.to_string()),
        e => ApiError::bad_request(e.to_string()),
    })?;
    Ok(success(200, "avatar uploaded", json!({"avatar": url})))
}
