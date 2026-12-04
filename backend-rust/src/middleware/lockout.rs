//! Login lockouts: per-IP (1 minute window) and per-account (15 minute window).
use std::time::Duration;

use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sha2::{Digest, Sha256};

use super::rate_limit::incr_with_ttl;

const ACCOUNT_FAIL_WINDOW: Duration = Duration::from_secs(15 * 60);

pub async fn ip_locked(rdb: &ConnectionManager, ip: &str) -> bool {
    let mut c = rdb.clone();
    c.exists::<_, bool>(format!("login_lockout:{ip}")).await.unwrap_or(false)
}

/// Counts a failed login for this IP; locks it for `lockout_min` once `max_fails` is hit.
pub async fn register_login_failure(rdb: &ConnectionManager, ip: &str, max_fails: i64, lockout_min: i64) {
    let fail_key = format!("login_fails:{ip}");
    let count = incr_with_ttl(rdb, &fail_key, Duration::from_secs(60)).await.unwrap_or(0);
    if count >= max_fails {
        let mut c = rdb.clone();
        let _: redis::RedisResult<()> = c.set_ex(format!("login_lockout:{ip}"), "1", (lockout_min * 60) as u64).await;
        let _: redis::RedisResult<()> = c.del(&fail_key).await;
    }
}

pub async fn clear_login_failures(rdb: &ConnectionManager, ip: &str) {
    let mut c = rdb.clone();
    let _: redis::RedisResult<()> = c.del(format!("login_fails:{ip}")).await;
}

/// Hashes the normalised email so Redis never stores addresses.
fn acct_key(prefix: &str, email: &str) -> String {
    let norm = email.trim().to_lowercase();
    format!("{prefix}{}", hex::encode(Sha256::digest(norm.as_bytes())))
}

pub async fn account_locked(rdb: &ConnectionManager, email: &str, max_fails: i64) -> bool {
    if max_fails <= 0 {
        return false;
    }
    let mut c = rdb.clone();
    c.exists::<_, bool>(acct_key("login_acct_lock:", email)).await.unwrap_or(false)
}

pub async fn register_account_failure(rdb: &ConnectionManager, email: &str, max_fails: i64, lockout_min: i64) {
    if max_fails <= 0 {
        return;
    }
    let fail_key = acct_key("login_acct_fails:", email);
    let Ok(count) = incr_with_ttl(rdb, &fail_key, ACCOUNT_FAIL_WINDOW).await else { return };
    if count >= max_fails {
        let mut c = rdb.clone();
        let _: redis::RedisResult<()> = c.set_ex(acct_key("login_acct_lock:", email), "1", (lockout_min * 60) as u64).await;
        let _: redis::RedisResult<()> = c.del(&fail_key).await;
    }
}

pub async fn clear_account_failures(rdb: &ConnectionManager, email: &str) {
    let mut c = rdb.clone();
    let _: redis::RedisResult<()> = c.del(acct_key("login_acct_fails:", email)).await;
}
