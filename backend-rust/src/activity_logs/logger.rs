//! Async, batched audit-log writer. Handlers call `log_activity` (never blocks);
//! a background task persists entries in batches.
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use uuid::Uuid;

pub const ACTION_CREATE: &str = "create";
pub const ACTION_UPDATE: &str = "update";
pub const ACTION_DELETE: &str = "delete";
pub const ACTION_LOGIN: &str = "login";
pub const ACTION_LOGOUT: &str = "logout";
pub const ACTION_VIEW: &str = "view";

const QUEUE_SIZE: usize = 10_000;
const BATCH_SIZE: usize = 100;
const FLUSH_EVERY: Duration = Duration::from_millis(200);

struct Entry {
    user_id: Option<i64>,
    action: String,
    module: String,
    record_id: Option<String>,
    old_value: Option<Value>,
    new_value: Option<Value>,
    ip: String,
    ua: String,
}

static TX: Mutex<Option<mpsc::Sender<Entry>>> = Mutex::new(None);
static WORKER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Serialize any value for `log_activity`'s old/new arguments.
pub fn to_json<T: Serialize>(v: &T) -> Option<Value> {
    serde_json::to_value(v).ok()
}

/// Starts the background writer (call once at boot, inside the tokio runtime).
pub fn start_worker(db: PgPool) {
    let (tx, mut rx) = mpsc::channel::<Entry>(QUEUE_SIZE);
    *TX.lock().unwrap() = Some(tx);
    let h = tokio::spawn(async move {
        let mut batch: Vec<Entry> = Vec::with_capacity(BATCH_SIZE);
        let mut tick = tokio::time::interval(FLUSH_EVERY);
        loop {
            tokio::select! {
                e = rx.recv() => match e {
                    Some(e) => {
                        batch.push(e);
                        if batch.len() >= BATCH_SIZE {
                            flush(&db, &mut batch).await;
                        }
                    }
                    None => { flush(&db, &mut batch).await; return; }
                },
                _ = tick.tick() => flush(&db, &mut batch).await,
            }
        }
    });
    *WORKER.lock().unwrap() = Some(h);
}

async fn flush(db: &PgPool, batch: &mut Vec<Entry>) {
    if batch.is_empty() {
        return;
    }
    let entries = std::mem::take(batch);
    if insert_many(db, &entries).await.is_ok() {
        return;
    }
    // One bad row must not discard its neighbours: retry row by row.
    for e in &entries {
        if let Err(err) = insert_many(db, std::slice::from_ref(e)).await {
            tracing::error!("activity log write failed: {err}");
        }
    }
}

async fn insert_many(db: &PgPool, entries: &[Entry]) -> Result<(), sqlx::Error> {
    let mut qb = sqlx::QueryBuilder::new(
        "INSERT INTO activity_logs (uuid, user_id, action, module, record_id, old_value, new_value, ip_address, user_agent, created_at) ",
    );
    qb.push_values(entries, |mut b, e| {
        b.push_bind(Uuid::new_v4())
            .push_bind(e.user_id)
            .push_bind(&e.action)
            .push_bind(&e.module)
            .push_bind(&e.record_id)
            .push_bind(&e.old_value)
            .push_bind(&e.new_value)
            .push_bind(&e.ip)
            .push_bind(&e.ua)
            .push("NOW()");
    });
    qb.build().execute(db).await.map(|_| ())
}

/// Flushes what is queued and stops the writer (graceful shutdown).
pub async fn stop(timeout: Duration) {
    TX.lock().unwrap().take(); // dropping the sender closes the channel
    let h = WORKER.lock().unwrap().take();
    if let Some(h) = h {
        if tokio::time::timeout(timeout, h).await.is_err() {
            tracing::warn!("activity log flush timed out on shutdown");
        }
    }
}

pub fn dropped() -> u64 {
    DROPPED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Queues an audit entry. Never blocks; when the 10000-entry queue is full the
/// entry is dropped and counted.
#[allow(clippy::too_many_arguments)]
pub fn log_activity(user_id: Option<i64>, action: &str, module: &str, record_id: &str, old_value: Option<Value>, new_value: Option<Value>, ip: &str, user_agent: &str) {
    let tx = TX.lock().unwrap().clone();
    let Some(tx) = tx else { return };
    let entry = Entry {
        user_id,
        action: action.to_string(),
        module: module.to_string(),
        record_id: if record_id.is_empty() { None } else { Some(record_id.to_string()) },
        old_value,
        new_value,
        ip: ip.to_string(),
        ua: user_agent.to_string(),
    };
    if tx.try_send(entry).is_err() {
        let n = DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n == 1 || n % 1000 == 0 {
            tracing::warn!("activity log queue full: {n} entries dropped so far");
        }
    }
}
