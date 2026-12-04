use std::collections::HashMap;

use axum::extract::{Multipart, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::json;

use super::service::{self, UpdateError, UploadError};
use crate::activity_logs::{self, ACTION_UPDATE};
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::response::{success, ApiError, ApiResult, JsonBody};
use crate::state::AppState;

pub async fn list(State(st): State<AppState>) -> ApiResult<Response> {
    match service::list(&st).await {
        Ok(m) => Ok(success(200, "ok", m)),
        Err(e) => {
            tracing::error!("settings list: {e}");
            Err(ApiError::internal("failed to fetch settings"))
        }
    }
}

pub async fn public(State(st): State<AppState>) -> ApiResult<Response> {
    match service::public(&st).await {
        Ok(m) => Ok(success(200, "ok", m)),
        Err(e) => {
            tracing::error!("settings public: {e}");
            Err(ApiError::internal("failed to fetch settings"))
        }
    }
}

pub async fn bulk_update(
    State(st): State<AppState>,
    user: AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    JsonBody(payload): JsonBody<HashMap<String, String>>,
) -> ApiResult<Response> {
    match service::bulk_update(&st, &payload).await {
        Ok(()) => {}
        Err(UpdateError::InvalidPageSize) => return Err(ApiError::bad_request(service::ERR_INVALID_PAGE_SIZE)),
        Err(UpdateError::Db(e)) => {
            tracing::error!("settings update: {e}");
            return Err(ApiError::internal("failed to update settings"));
        }
    }
    activity_logs::log_activity(Some(user.user_id), ACTION_UPDATE, "settings", "", None, activity_logs::to_json(&payload), &ip, &user_agent(&headers));
    Ok(success(200, "settings updated", serde_json::Value::Null))
}

pub async fn upload(State(st): State<AppState>, mut mp: Multipart) -> ApiResult<Response> {
    let mut target = String::new();
    let mut file: Option<(String, Vec<u8>)> = None;
    while let Ok(Some(field)) = mp.next_field().await {
        match field.name().unwrap_or("") {
            "target" => target = field.text().await.unwrap_or_default(),
            "file" if file.is_none() => {
                let name = field.file_name().unwrap_or("").to_string();
                match field.bytes().await {
                    Ok(b) => file = Some((name, b.to_vec())),
                    Err(_) => return Err(ApiError::bad_request("failed to read uploaded file")),
                }
            }
            _ => {}
        }
    }
    let Some((name, data)) = file else { return Err(ApiError::bad_request("file is required")) };
    match service::upload(&st, &target, &name, &data).await {
        Ok(url) => Ok(success(200, "file uploaded", json!({ "url": url }))),
        Err(UploadError::Message(m)) => Err(ApiError::bad_request(m)),
    }
}
