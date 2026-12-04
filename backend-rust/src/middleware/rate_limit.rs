use std::time::Duration;

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use redis::aio::ConnectionManager;
use serde_json::json;

const INCR_SCRIPT: &str = r#"
local c = redis.call('INCR', KEYS[1])
if redis.call('PTTL', KEYS[1]) < 0 then
  redis.call('PEXPIRE', KEYS[1], ARGV[1])
end
return c
"#;

/// Atomically increments a fixed-window counter (TTL set once, never extended).
pub async fn incr_with_ttl(rdb: &ConnectionManager, key: &str, window: Duration) -> redis::RedisResult<i64> {
    let mut c = rdb.clone();
    redis::Script::new(INCR_SCRIPT).key(key).arg(window.as_millis() as i64).invoke_async(&mut c).await
}

/// Counts one hit for `prefix:key`; Some(429 response) once over `max`.
/// Redis errors fail open, like the Go backend.
pub async fn check(rdb: &ConnectionManager, prefix: &str, key: &str, max: i64, window: Duration) -> Option<Response> {
    let k = format!("ratelimit:{prefix}:{key}");
    let count = incr_with_ttl(rdb, &k, window).await.ok()?;
    if count > max {
        let mut resp = (StatusCode::TOO_MANY_REQUESTS, Json(json!({"success": false, "message": "too many requests, please try again later"}))).into_response();
        if let Ok(v) = HeaderValue::from_str(&window.as_secs().to_string()) {
            resp.headers_mut().insert(header::RETRY_AFTER, v);
        }
        return Some(resp);
    }
    None
}
