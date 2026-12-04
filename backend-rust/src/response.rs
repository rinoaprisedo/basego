//! JSON envelope + error type shared by every handler. The wire format is
//! identical to the Go backend: `{success, message, data?, meta?}`.
use std::collections::HashMap;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize, Clone, Debug)]
pub struct Meta {
    pub page: i64,
    pub limit: i64,
    pub total: i64,
    pub total_pages: i64,
}

pub fn build_meta(page: i64, limit: i64, total: i64) -> Meta {
    let total_pages = if limit > 0 { (total + limit - 1) / limit } else { 0 };
    Meta { page, limit, total, total_pages }
}

#[derive(Serialize)]
struct Body {
    success: bool,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<Meta>,
}

fn to_value<T: Serialize>(data: T) -> Option<Value> {
    match serde_json::to_value(data) {
        Ok(Value::Null) | Err(_) => None,
        Ok(v) => Some(v),
    }
}

/// `utils.Success`: data is omitted when it serializes to null.
pub fn success<T: Serialize>(code: u16, message: &str, data: T) -> Response {
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
    (status, Json(Body { success: true, message: message.to_string(), data: to_value(data), meta: None })).into_response()
}

/// `utils.SuccessList`.
pub fn success_list<T: Serialize>(message: &str, data: T, meta: Meta) -> Response {
    (StatusCode::OK, Json(Body { success: true, message: message.to_string(), data: to_value(data), meta: Some(meta) })).into_response()
}

/// An error response; `?` on `sqlx::Error` yields a generic 500.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

pub type ApiResult<T = Response> = Result<T, ApiError>;

impl ApiError {
    pub fn new(code: u16, message: impl Into<String>) -> Self {
        ApiError { status: StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), message: message.into() }
    }
    pub fn bad_request(m: impl Into<String>) -> Self { Self::new(400, m) }
    pub fn unauthorized(m: impl Into<String>) -> Self { Self::new(401, m) }
    pub fn forbidden(m: impl Into<String>) -> Self { Self::new(403, m) }
    pub fn not_found(m: impl Into<String>) -> Self { Self::new(404, m) }
    pub fn conflict(m: impl Into<String>) -> Self { Self::new(409, m) }
    pub fn internal(m: impl Into<String>) -> Self { Self::new(500, m) }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(Body { success: false, message: self.message, data: None, meta: None })).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("database error: {e}");
        ApiError::internal("internal server error")
    }
}

/// `utils.Error` as a ready-made response (for middleware).
pub fn error_response(code: u16, message: &str) -> Response {
    ApiError::new(code, message).into_response()
}

/// page/limit/search/sort_by/sort_dir with the same defaults as `utils.GetPagination`.
#[derive(Debug, Clone)]
pub struct Pagination {
    pub page: i64,
    pub limit: i64,
    pub search: String,
    pub sort_by: String,
    pub sort_dir: String,
    pub offset: i64,
}

fn is_sort_column(s: &str) -> bool {
    // ^[a-zA-Z_][a-zA-Z0-9_]*(\.[a-zA-Z_][a-zA-Z0-9_]*)?$ — the value is interpolated into ORDER BY.
    fn ident(p: &str) -> bool {
        let mut ch = p.chars();
        matches!(ch.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && ch.all(|c| c.is_ascii_alphanumeric() || c == '_')
    }
    let parts: Vec<&str> = s.split('.').collect();
    (parts.len() == 1 || parts.len() == 2) && parts.iter().all(|p| ident(p))
}

/// Digits-only parse, otherwise fallback (`utils.QueryInt`).
pub fn query_int(q: &HashMap<String, String>, key: &str, fallback: i64) -> i64 {
    match q.get(key) {
        Some(v) if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) => v.parse().unwrap_or(fallback),
        _ => fallback,
    }
}

impl Pagination {
    /// Use with `Query<HashMap<String, String>>`.
    pub fn from_query(q: &HashMap<String, String>, default_sort: &str) -> Pagination {
        let mut page = query_int(q, "page", 1);
        let mut limit = query_int(q, "limit", 10);
        if page < 1 {
            page = 1;
        }
        if limit < 1 || limit > 200 {
            limit = 10;
        }
        let mut sort_by = q.get("sort_by").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| default_sort.to_string());
        if !is_sort_column(&sort_by) {
            sort_by = default_sort.to_string();
        }
        let mut sort_dir = q.get("sort_dir").filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "desc".to_string());
        if sort_dir != "asc" && sort_dir != "desc" {
            sort_dir = "desc".to_string();
        }
        Pagination {
            page,
            limit,
            search: q.get("search").cloned().unwrap_or_default(),
            sort_by,
            sort_dir,
            offset: (page - 1) * limit,
        }
    }
}

/// JSON body extractor whose failures are the Go backend's
/// `400 {"success":false,"message":"invalid request payload"}`.
pub struct JsonBody<T>(pub T);

impl<T, S> axum::extract::FromRequest<S> for JsonBody<T>
where
    T: serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;
    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(JsonBody(v)),
            Err(_) => Err(ApiError::bad_request("invalid request payload")),
        }
    }
}
