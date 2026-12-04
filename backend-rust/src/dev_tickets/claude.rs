//! Claude API tokens (admin side) and the bearer-token `/dev-api` the
//! `ticket` CLI talks to.
use axum::body::Bytes;
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Extension;
use chrono::{Duration, Utc};
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::handler::{actor_name, find, MENU};
use super::model::*;
use super::service::{self, SvcErr};
use crate::activity_logs::{log_activity, to_json, ACTION_CREATE, ACTION_DELETE, ACTION_UPDATE};
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::response::{error_response, success, ApiError, ApiResult};
use crate::state::AppState;

const TOKEN_PREFIX: &str = "basego_dev_";

fn hash_token(t: &str) -> String {
    hex::encode(Sha256::digest(t.as_bytes()))
}

pub async fn list_tokens(State(st): State<AppState>) -> ApiResult {
    let list: Vec<ApiToken> = sqlx::query_as(&format!("SELECT {TOKEN_COLS} FROM dev_api_tokens ORDER BY created_at DESC"))
        .fetch_all(&st.db)
        .await
        .map_err(|e| {
            tracing::error!("dev_tickets tokens: {e}");
            ApiError::internal("gagal memuat token")
        })?;
    Ok(success(200, "ok", list))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NameInput {
    name: String,
}

pub async fn create_token(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, body: Bytes) -> ApiResult {
    let input: NameInput = serde_json::from_slice(&body).unwrap_or_default();
    let name = input.name.trim().to_string();
    if name.is_empty() || name.len() > 100 {
        return Err(ApiError::bad_request("Nama token wajib diisi (maks 100 karakter)"));
    }
    let mut b = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut b);
    let plain = format!("{TOKEN_PREFIX}{}", hex::encode(b));
    let prefix = &plain[..TOKEN_PREFIX.len() + 4];
    let created_by = actor_name(&st, Some(user.user_id)).await;
    let fail = |e: sqlx::Error| {
        tracing::error!("dev_tickets create token: {e}");
        ApiError::internal("gagal membuat token")
    };
    let info: ApiToken = sqlx::query_as(&format!(
        "INSERT INTO dev_api_tokens (uuid, name, token_hash, prefix, created_by, created_at) VALUES ($1,$2,$3,$4,$5,$6) RETURNING {TOKEN_COLS}"
    ))
    .bind(Uuid::new_v4())
    .bind(&name)
    .bind(hash_token(&plain))
    .bind(prefix)
    .bind(&created_by)
    .bind(Utc::now())
    .fetch_one(&st.db)
    .await
    .map_err(fail)?;
    log_activity(Some(user.user_id), ACTION_CREATE, "dev-api-tokens", &info.uuid.to_string(), None, to_json(&info), &ip, &user_agent(&headers));
    Ok(success(201, "Token dibuat", json!({"token": plain, "info": info})))
}

pub async fn delete_token(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(id): Path<String>) -> ApiResult {
    let not_found = || ApiError::not_found("token tidak ditemukan");
    let uuid = Uuid::parse_str(&id).map_err(|_| not_found())?;
    let t: ApiToken = sqlx::query_as(&format!("SELECT {TOKEN_COLS} FROM dev_api_tokens WHERE uuid = $1"))
        .bind(uuid)
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten()
        .ok_or_else(not_found)?;
    sqlx::query("DELETE FROM dev_api_tokens WHERE id = $1").bind(t.id).execute(&st.db).await.map_err(|e| {
        tracing::error!("dev_tickets delete token: {e}");
        ApiError::internal("gagal mencabut token")
    })?;
    log_activity(Some(user.user_id), ACTION_DELETE, "dev-api-tokens", &t.uuid.to_string(), to_json(&t), None, &ip, &user_agent(&headers));
    Ok(success(200, "Token dicabut", serde_json::Value::Null))
}

/// Name of the token that authenticated a /dev-api request.
#[derive(Clone)]
pub struct TokenName(pub String);

pub async fn bearer(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let auth = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let plain = auth.strip_prefix("Bearer ").unwrap_or(&auth).trim().to_string();
    if !auth.starts_with("Bearer ") || !plain.starts_with(TOKEN_PREFIX) {
        return error_response(401, "Authorization: Bearer <token> wajib (buat token di menu Dev Tickets → Akses Claude)");
    }
    let t: Option<ApiToken> = sqlx::query_as(&format!("SELECT {TOKEN_COLS} FROM dev_api_tokens WHERE token_hash = $1"))
        .bind(hash_token(&plain))
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten();
    let Some(t) = t else { return error_response(401, "token tidak valid atau sudah dicabut") };
    if t.last_used_at.map_or(true, |l| Utc::now() - l > Duration::minutes(1)) {
        let _ = sqlx::query("UPDATE dev_api_tokens SET last_used_at = $1 WHERE id = $2").bind(Utc::now()).bind(t.id).execute(&st.db).await;
    }
    req.extensions_mut().insert(TokenName(t.name));
    next.run(req).await
}

fn author(name: &Option<Extension<TokenName>>) -> String {
    name.as_ref().map(|Extension(t)| t.0.clone()).unwrap_or_else(|| "Claude".into())
}

pub async fn attachment(State(st): State<AppState>, Path((number, index)): Path<(String, String)>) -> ApiResult {
    let t = find(&st, &number).await?;
    let not_found = || ApiError::not_found("lampiran tidak ditemukan");
    let atts = t.attachments.unwrap_or_default();
    let i: usize = index.parse::<i64>().ok().and_then(|i| usize::try_from(i).ok()).filter(|i| *i < atts.len()).ok_or_else(not_found)?;
    let rel = &atts[i];
    let (data, _) = st.private_storage.read(rel).await.map_err(|e| {
        if !matches!(e, crate::storage::StorageError::NotFound) {
            tracing::error!("dev ticket attachment {rel}: {e}");
        }
        not_found()
    })?;
    let mime = mime_guess::from_path(rel).first_or_octet_stream();
    let mut resp = data.into_response();
    if let Ok(v) = HeaderValue::from_str(mime.as_ref()) {
        resp.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    Ok(resp)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ClaudeStatusInput {
    status: String,
    note: String,
}

pub async fn status(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, name: Option<Extension<TokenName>>, Path(number): Path<String>, body: Bytes) -> ApiResult {
    let t = find(&st, &number).await?;
    let bad = || ApiError::bad_request(format!("body {{status, note}} wajib; status: {}", CLAUDE_STATUSES.join("|")));
    let input: ClaudeStatusInput = serde_json::from_slice(&body).map_err(|_| bad())?;
    if input.status.is_empty() {
        return Err(bad());
    }
    let uuid = t.uuid;
    let (before, after) = service::set_status(&st.db, t, &input.status, &input.note, &author(&name), true).await.map_err(|e| e.into_api("gagal mengubah status"))?;
    log_activity(None, ACTION_UPDATE, MENU, &uuid.to_string(), to_json(&before), to_json(&after), &ip, &user_agent(&headers));
    Ok(success(200, "Status diubah", after))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ClaudeCommentInput {
    body: String,
}

pub async fn comment(State(st): State<AppState>, name: Option<Extension<TokenName>>, Path(number): Path<String>, body: Bytes) -> ApiResult {
    let t = find(&st, &number).await?;
    let input: ClaudeCommentInput = serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("body {body} wajib"))?;
    let cm = service::add_comment(&st.db, &t, &input.body, None, &author(&name), true).await.map_err(|e: SvcErr| e.into_api("gagal menyimpan komentar"))?;
    Ok(success(201, "ok", cm))
}
