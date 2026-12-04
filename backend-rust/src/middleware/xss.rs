use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::middleware::Next;
use axum::response::Response;
use serde_json::Value;

use super::has_prefix;
use crate::response::error_response;
use crate::utils::strip_tags;

#[derive(Clone)]
pub struct XssCfg {
    pub skip_prefixes: &'static [&'static str],
}

const MAX_BODY: usize = 10 << 20;

fn sanitize(v: Value) -> Value {
    match v {
        Value::String(s) => Value::String(strip_tags(&s)),
        Value::Array(a) => Value::Array(a.into_iter().map(sanitize).collect()),
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, sanitize(v))).collect()),
        other => other,
    }
}

/// Strips HTML tags from every string in a JSON request body.
pub async fn xss_sanitizer(State(cfg): State<XssCfg>, req: Request, next: Next) -> Response {
    let is_json = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false);
    if !is_json || has_prefix(req.uri().path(), cfg.skip_prefixes) {
        return next.run(req).await;
    }
    let (mut parts, body) = req.into_parts();
    let bytes = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return error_response(413, "request body too large"),
    };
    let out = match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) => serde_json::to_vec(&sanitize(v)).unwrap_or_else(|_| bytes.to_vec()),
        Err(_) => bytes.to_vec(),
    };
    parts.headers.remove(axum::http::header::CONTENT_LENGTH);
    next.run(Request::from_parts(parts, Body::from(out))).await
}
