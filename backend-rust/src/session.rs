//! Redis-backed sessions; same keys/format as the Go backend.
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const COOKIE_NAME: &str = "session";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Data {
    pub user_id: i64,
    pub user_uuid: String,
    pub ip_address: String,
    pub user_agent: String,
}

fn key(token: &str) -> String {
    format!("session:{token}")
}
fn user_set_key(user_id: i64) -> String {
    format!("user_sessions:{user_id}")
}

/// SHA-256 hex of a bearer token; anything persisted outside Redis stores this.
pub fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn generate_token() -> String {
    let mut buf = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    hex::encode(buf)
}

/// Stores a session and evicts the oldest ones beyond `max_concurrent`.
pub async fn create(rdb: &ConnectionManager, token: &str, data: &Data, ttl_secs: i64, max_concurrent: i64) -> redis::RedisResult<()> {
    let mut c = rdb.clone();
    let body = serde_json::to_string(data).map_err(|e| redis::RedisError::from((redis::ErrorKind::TypeError, "json", e.to_string())))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as f64;
    let usk = user_set_key(data.user_id);
    redis::pipe()
        .atomic()
        .set_ex(key(token), body, ttl_secs as u64)
        .ignore()
        .zadd(&usk, token, now)
        .ignore()
        .expire(&usk, ttl_secs)
        .ignore()
        .query_async::<()>(&mut c)
        .await?;

    if let Ok(count) = c.zcard::<_, i64>(&usk).await {
        if count > max_concurrent {
            let evict = count - max_concurrent;
            if let Ok(oldest) = c.zrange::<_, Vec<String>>(&usk, 0, (evict - 1) as isize).await {
                for t in oldest {
                    let _: redis::RedisResult<()> = c.del(key(&t)).await;
                    let _: redis::RedisResult<()> = c.zrem(&usk, &t).await;
                }
            }
        }
    }
    Ok(())
}

/// None when the token is unknown/expired/corrupt.
pub async fn get(rdb: &ConnectionManager, token: &str) -> Option<Data> {
    let mut c = rdb.clone();
    let raw: Option<String> = c.get(key(token)).await.ok()?;
    serde_json::from_str(&raw?).ok()
}

pub async fn delete(rdb: &ConnectionManager, token: &str, user_id: i64) -> redis::RedisResult<()> {
    let mut c = rdb.clone();
    redis::pipe().atomic().del(key(token)).ignore().zrem(user_set_key(user_id), token).ignore().query_async::<()>(&mut c).await
}

/// Force-logs-out every session of a user.
pub async fn delete_all_for_user(rdb: &ConnectionManager, user_id: i64) -> redis::RedisResult<()> {
    let mut c = rdb.clone();
    let usk = user_set_key(user_id);
    let tokens: Vec<String> = c.zrange(&usk, 0, -1).await?;
    for t in tokens {
        let _: redis::RedisResult<()> = c.del(key(&t)).await;
    }
    c.del::<_, ()>(&usk).await
}
