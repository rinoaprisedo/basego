//! bcrypt helpers and the shared concurrency limiter for bcrypt-heavy requests.
use std::sync::OnceLock;
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const BCRYPT_COST: u32 = 12;

/// How long a request queues for a bcrypt slot before being shed with 503.
pub const HASH_WAIT: Duration = Duration::from_secs(3);

/// Returned when no bcrypt slot freed up within the wait.
#[derive(Debug, PartialEq, Eq)]
pub struct ServerBusy;

/// Bounds concurrent bcrypt work so a login flood cannot starve the API.
pub struct HashSlots(std::sync::Arc<Semaphore>);

impl HashSlots {
    pub fn new(n: usize) -> HashSlots {
        HashSlots(std::sync::Arc::new(Semaphore::new(n.max(1))))
    }

    /// Reserves one slot (released on drop); sheds with `ServerBusy` after `wait`.
    pub async fn acquire(&self, wait: Duration) -> Result<OwnedSemaphorePermit, ServerBusy> {
        match tokio::time::timeout(wait, self.0.clone().acquire_owned()).await {
            Ok(Ok(p)) => Ok(p),
            _ => Err(ServerBusy),
        }
    }
}

static SLOTS: OnceLock<HashSlots> = OnceLock::new();

/// Process-wide slots, sized from BCRYPT_MAX_CONCURRENT on first use.
pub fn slots(n: usize) -> &'static HashSlots {
    SLOTS.get_or_init(|| HashSlots::new(n))
}

pub async fn hash_password(password: &str) -> Result<String, String> {
    let pw = password.to_string();
    tokio::task::spawn_blocking(move || bcrypt::hash(pw, BCRYPT_COST).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

pub async fn check_password(hash: &str, password: &str) -> bool {
    let (h, p) = (hash.to_string(), password.to_string());
    tokio::task::spawn_blocking(move || bcrypt::verify(p, &h).unwrap_or(false)).await.unwrap_or(false)
}

static DUMMY: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();

/// A bcrypt hash (same cost as real ones) of a random value, built once.
pub async fn dummy_password_hash() -> String {
    DUMMY
        .get_or_init(|| async { hash_password(&crate::session::generate_token()).await.unwrap_or_default() })
        .await
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hash_slots_bound_concurrency_and_shed_load() {
        let s = HashSlots::new(2);
        let wait = Duration::from_millis(60);
        let r1 = s.acquire(wait).await.unwrap();
        let r2 = s.acquire(wait).await.unwrap();
        let start = std::time::Instant::now();
        assert_eq!(s.acquire(wait).await.err(), Some(ServerBusy));
        assert!(start.elapsed() < Duration::from_secs(1));
        drop(r1);
        let r3 = s.acquire(wait).await.expect("after release");
        drop(r2);
        drop(r3);
    }

    #[tokio::test]
    async fn clamps_concurrency_to_one() {
        let s = HashSlots::new(0);
        let _p = s.acquire(Duration::from_millis(20)).await.unwrap();
        assert!(s.acquire(Duration::from_millis(20)).await.is_err());
    }

    #[tokio::test]
    async fn hash_roundtrip() {
        let h = bcrypt::hash("Passw0rd!", 4).unwrap();
        assert!(check_password(&h, "Passw0rd!").await);
        assert!(!check_password(&h, "nope").await);
    }
}
