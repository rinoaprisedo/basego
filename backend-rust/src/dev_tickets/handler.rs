use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;

use super::model::*;
use super::service::{self, ListFilter, SvcErr, TicketInput, ATTACHMENT_FOLDER};
use crate::activity_logs::{log_activity, to_json, ACTION_CREATE, ACTION_DELETE, ACTION_UPDATE};
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::response::{build_meta, success, success_list, ApiError, ApiResult, Pagination};
use crate::state::AppState;
use crate::storage::Upload;

pub const MENU: &str = "dev-tickets";

/// `ShouldBindJSON` after the ticket lookup, so a missing ticket is a 404 before a bad body is a 400.
pub fn parse_body<T: DeserializeOwned>(b: &Bytes) -> Result<T, ApiError> {
    serde_json::from_slice(b).map_err(|_| ApiError::bad_request("invalid request payload"))
}

pub async fn actor_name(st: &AppState, user_id: Option<i64>) -> String {
    let Some(id) = user_id else { return "Staff".into() };
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM users WHERE id = $1").bind(id).fetch_optional(&st.db).await.ok().flatten();
    match name {
        Some(n) if !n.is_empty() => n,
        _ => "Staff".into(),
    }
}

/// Ticket by the `number` path segment; 404 "tiket tidak ditemukan" otherwise.
pub async fn find(st: &AppState, number: &str) -> ApiResult<Ticket> {
    let not_found = || ApiError::not_found("tiket tidak ditemukan");
    let n: u64 = number.parse().map_err(|_| not_found())?;
    let n = i64::try_from(n).map_err(|_| not_found())?;
    service::find(&st.db, n).await.ok().flatten().ok_or_else(not_found)
}

fn list_filter(q: &HashMap<String, String>) -> ListFilter {
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    ListFilter {
        platform: get("platform"),
        role: get("role"),
        priority: get("priority"),
        category: get("category"),
        module: get("module"),
        status: get("status").split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
    }
}

pub async fn meta(State(st): State<AppState>) -> ApiResult {
    let fail = || ApiError::internal("gagal memuat data tiket");
    let counts = service::counts(&st.db).await.map_err(|_| fail())?;
    let modules = service::modules(&st.db).await.map_err(|_| fail())?;
    let statuses: Vec<_> = STATUSES.iter().map(|s| json!({"value": s, "label": status_label(s)})).collect();
    Ok(success(
        200,
        "ok",
        json!({
            "platforms": PLATFORMS, "roles": ROLES, "priorities": PRIORITIES, "categories": CATEGORIES,
            "statuses": statuses, "claude_statuses": CLAUDE_STATUSES, "modules": modules, "counts": counts,
        }),
    ))
}

pub async fn analytics(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let mut days: i64 = q.get("days").and_then(|d| d.parse().ok()).unwrap_or(0);
    if !(0..=365).contains(&days) {
        days = 0;
    }
    let a = super::analytics::analytics(&st.db, days).await.map_err(|e| {
        tracing::error!("dev_tickets analytics: {e}");
        ApiError::internal("gagal memuat analitik tiket")
    })?;
    Ok(success(200, "ok", a))
}

pub async fn list(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let p = Pagination::from_query(&q, "number");
    let (list, total) = service::list(&st.db, &p, &list_filter(&q)).await.map_err(|e| {
        tracing::error!("dev_tickets list: {e}");
        ApiError::internal("gagal memuat tiket")
    })?;
    Ok(success_list("ok", list, build_meta(p.page, p.limit, total)))
}

pub async fn get(State(st): State<AppState>, Path(number): Path<String>) -> ApiResult {
    let t = find(&st, &number).await?;
    let comments = service::comments(&st.db, t.id).await.map_err(|e| {
        tracing::error!("dev_tickets comments: {e}");
        ApiError::internal("gagal memuat timeline")
    })?;
    Ok(success(200, "ok", json!({"ticket": t, "comments": comments})))
}

pub async fn create(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, body: Bytes) -> ApiResult {
    let input: TicketInput = parse_body(&body)?;
    let actor = actor_name(&st, Some(user.user_id)).await;
    let t = service::create(&st.db, input, Some(user.user_id), &actor).await.map_err(|e| e.into_api("gagal membuat tiket"))?;
    log_activity(Some(user.user_id), ACTION_CREATE, MENU, &t.uuid.to_string(), None, to_json(&t), &ip, &user_agent(&headers));
    Ok(success(201, "Tiket dibuat", t))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ImportBody {
    rows: Vec<TicketInput>,
}

pub async fn import(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, body: Bytes) -> ApiResult {
    let bad = || ApiError::bad_request("invalid request payload (maks 500 baris)");
    let b: ImportBody = serde_json::from_slice(&body).map_err(|_| bad())?;
    if b.rows.len() > 500 {
        return Err(bad());
    }
    let actor = actor_name(&st, Some(user.user_id)).await;
    let n = service::import(&st.db, b.rows, Some(user.user_id), &actor).await.map_err(|e| e.into_api("gagal mengimpor tiket"))?;
    log_activity(Some(user.user_id), ACTION_CREATE, MENU, "import", None, Some(json!({"rows": n})), &ip, &user_agent(&headers));
    Ok(success(201, &format!("{n} tiket diimpor"), json!({"count": n})))
}

/// Reads the multipart "file" field; Err = Go's 400s.
async fn read_file(mut mp: Multipart) -> ApiResult<(String, Vec<u8>)> {
    loop {
        match mp.next_field().await {
            Ok(Some(f)) if f.name() == Some("file") => {
                let name = f.file_name().unwrap_or("").to_string();
                let data = f.bytes().await.map_err(|_| ApiError::bad_request("file tidak bisa dibaca"))?;
                return Ok((name, data.to_vec()));
            }
            Ok(Some(_)) => continue,
            _ => return Err(ApiError::bad_request("file wajib diisi")),
        }
    }
}

pub async fn upload(State(st): State<AppState>, mp: Multipart) -> ApiResult {
    let (name, data) = read_file(mp).await?;
    let path = st.private_storage.upload(&Upload { filename: &name, data: &data }, ATTACHMENT_FOLDER).await.map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(success(201, "ok", json!({"path": path})))
}

pub async fn upload_comment_file(State(st): State<AppState>, mp: Multipart) -> ApiResult {
    let (name, data) = read_file(mp).await?;
    let path = st.private_storage.upload_file(&Upload { filename: &name, data: &data }, ATTACHMENT_FOLDER).await.map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(success(201, "ok", json!({"path": path})))
}

pub async fn update(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(number): Path<String>, body: Bytes) -> ApiResult {
    let t = find(&st, &number).await?;
    let input: TicketInput = parse_body(&body)?;
    let actor = actor_name(&st, Some(user.user_id)).await;
    let uuid = t.uuid;
    let (before, after) = service::update(&st.db, &st.private_storage, t, input, &actor).await.map_err(|e| e.into_api("gagal menyimpan tiket"))?;
    log_activity(Some(user.user_id), ACTION_UPDATE, MENU, &uuid.to_string(), to_json(&before), to_json(&after), &ip, &user_agent(&headers));
    Ok(success(200, "Tiket disimpan", after))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StatusInput {
    status: String,
    note: String,
}

pub async fn set_status(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(number): Path<String>, body: Bytes) -> ApiResult {
    let t = find(&st, &number).await?;
    let input: StatusInput = parse_body(&body)?;
    let actor = actor_name(&st, Some(user.user_id)).await;
    let uuid = t.uuid;
    let (before, after) = service::set_status(&st.db, t, &input.status, &input.note, &actor, false).await.map_err(|e| e.into_api("gagal mengubah status"))?;
    log_activity(Some(user.user_id), ACTION_UPDATE, MENU, &uuid.to_string(), to_json(&before), to_json(&after), &ip, &user_agent(&headers));
    Ok(success(200, "Status diubah", after))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BulkStatusInput {
    numbers: Vec<u64>,
    status: String,
}

pub async fn bulk_set_status(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, body: Bytes) -> ApiResult {
    let bad = || ApiError::bad_request("pilih 1-200 tiket dan status baru");
    let input: BulkStatusInput = serde_json::from_slice(&body).map_err(|_| bad())?;
    if input.status.is_empty() || input.numbers.is_empty() || input.numbers.len() > 200 {
        return Err(bad());
    }
    let actor = actor_name(&st, Some(user.user_id)).await;
    let ua = user_agent(&headers);
    let mut updated = 0;
    for n in input.numbers {
        let Ok(n) = i64::try_from(n) else { continue };
        let Some(t) = service::find(&st.db, n).await.ok().flatten() else { continue };
        let uuid = t.uuid;
        let (before, after) = service::set_status(&st.db, t, &input.status, "", &actor, false).await.map_err(|e| e.into_api("gagal mengubah status"))?;
        log_activity(Some(user.user_id), ACTION_UPDATE, MENU, &uuid.to_string(), to_json(&before), to_json(&after), &ip, &ua);
        updated += 1;
    }
    Ok(success(200, "Status diubah", json!({"updated": updated})))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CommentInput {
    body: String,
    attachments: Option<Vec<String>>,
}

pub async fn comment(State(st): State<AppState>, user: AuthUser, Path(number): Path<String>, body: Bytes) -> ApiResult {
    let t = find(&st, &number).await?;
    let input: CommentInput = parse_body(&body)?;
    let actor = actor_name(&st, Some(user.user_id)).await;
    let cm = service::add_comment(&st.db, &t, &input.body, input.attachments, &actor, false).await.map_err(|e: SvcErr| e.into_api("gagal menyimpan komentar"))?;
    Ok(success(201, "ok", cm))
}

pub async fn delete(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(number): Path<String>) -> ApiResult<Response> {
    let t = find(&st, &number).await?;
    service::delete(&st.db, &t).await.map_err(|e| {
        tracing::error!("dev_tickets delete: {e}");
        ApiError::internal("gagal menghapus tiket")
    })?;
    log_activity(Some(user.user_id), ACTION_DELETE, MENU, &t.uuid.to_string(), to_json(&t), None, &ip, &user_agent(&headers));
    Ok(success(200, "Tiket dihapus", serde_json::Value::Null))
}
