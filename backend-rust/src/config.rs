use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// One trusted proxy entry: a bare IP or a CIDR.
#[derive(Clone, Debug)]
pub struct Cidr {
    pub addr: IpAddr,
    pub prefix: u8,
}

impl Cidr {
    pub fn parse(s: &str) -> Option<Cidr> {
        let (ip, prefix) = match s.split_once('/') {
            Some((ip, p)) => (ip.trim(), Some(p.trim().parse::<u8>().ok()?)),
            None => (s.trim(), None),
        };
        let addr: IpAddr = ip.parse().ok()?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.unwrap_or(max);
        if prefix > max {
            return None;
        }
        Some(Cidr { addr, prefix })
    }

    pub fn contains(&self, ip: &IpAddr) -> bool {
        match (self.addr, ip) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                let mask = if self.prefix == 0 { 0 } else { u32::MAX << (32 - self.prefix as u32) };
                u32::from(a) & mask == u32::from(*b) & mask
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                let mask = if self.prefix == 0 { 0 } else { u128::MAX << (128 - self.prefix as u32) };
                u128::from(a) & mask == u128::from(*b) & mask
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub app_env: String,
    pub app_port: String,
    pub frontend_url: String,
    /// Comma-separated proxy IPs/CIDRs whose X-Forwarded-For is honoured.
    /// Empty = trust none, so the client IP is the real TCP peer.
    pub trusted_proxies: String,
    pub trusted: Vec<Cidr>,

    pub db_driver: String,
    pub db_host: String,
    pub db_port: String,
    pub db_user: String,
    pub db_pass: String,
    pub db_name: String,

    pub redis_host: String,
    pub redis_port: String,
    pub redis_pass: String,
    pub redis_db: i64,

    /// Seconds identity/permission lookups are cached in-process. 0 = off.
    pub authz_cache_ttl: u64,

    pub session_max_age: i64,
    pub session_max_concurrent: i64,

    pub storage_path: String,
    /// Sibling of storage_path, never served by /uploads.
    pub private_storage_path: String,
    pub storage_max_size: i64,

    pub log_cleanup_days: i64,
    pub rate_limit_login: i64,
    pub rate_limit_login_lockout_min: i64,
    pub rate_limit_api: i64,
    /// Failed logins per account (any IP) within 15 min before lockout. 0 disables.
    pub rate_limit_login_account: i64,
    /// Caps simultaneous bcrypt operations.
    pub bcrypt_max_concurrent: usize,
}

impl Config {
    pub fn load() -> Config {
        if dotenvy::dotenv().is_err() {
            tracing::info!("no .env file found, relying on environment variables");
        }
        let storage_path = get_env("STORAGE_PATH", "./storage/uploads");
        let private_storage_path = private_path(&storage_path);
        let trusted_proxies = get_env("TRUSTED_PROXIES", "");
        let trusted = trusted_proxies
            .split(',')
            .filter_map(|p| {
                let p = p.trim();
                if p.is_empty() { None } else { Cidr::parse(p) }
            })
            .collect();
        Config {
            app_env: get_env("APP_ENV", "development"),
            app_port: get_env("APP_PORT", "8800"),
            frontend_url: get_env("FRONTEND_URL", "http://localhost:8801,http://localhost:8802"),
            trusted_proxies,
            trusted,

            db_driver: get_env("DB_DRIVER", "postgres"),
            db_host: get_env("DB_HOST", "localhost"),
            db_port: get_env("DB_PORT", "5401"),
            db_user: get_env("DB_USER", "postgres"),
            db_pass: get_env("DB_PASS", "password"),
            db_name: get_env("DB_NAME", "basego"),

            redis_host: get_env("REDIS_HOST", "localhost"),
            redis_port: get_env("REDIS_PORT", "6301"),
            redis_pass: get_env("REDIS_PASS", ""),
            redis_db: get_env_int("REDIS_DB", 0),

            authz_cache_ttl: get_env_int("AUTHZ_CACHE_TTL_SECONDS", 5).max(0) as u64,

            session_max_age: get_env_int("SESSION_MAX_AGE", 86400),
            session_max_concurrent: get_env_int("SESSION_MAX_CONCURRENT", 3),

            storage_path,
            private_storage_path,
            storage_max_size: get_env_int("STORAGE_MAX_SIZE", 2097152),

            log_cleanup_days: get_env_int("LOG_CLEANUP_DAYS", 90),
            rate_limit_login: get_env_int("RATE_LIMIT_LOGIN", 5),
            rate_limit_login_lockout_min: get_env_int("RATE_LIMIT_LOGIN_LOCKOUT_MINUTES", 15),
            rate_limit_api: get_env_int("RATE_LIMIT_API", 100),
            rate_limit_login_account: get_env_int("RATE_LIMIT_LOGIN_ACCOUNT", 10),
            bcrypt_max_concurrent: get_env_int("BCRYPT_MAX_CONCURRENT", default_bcrypt_concurrency() as i64).max(1) as usize,
        }
    }

    pub fn is_production(&self) -> bool {
        self.app_env == "production"
    }

    pub fn database_url(&self) -> String {
        format!(
            "postgres://{}:{}@{}:{}/{}",
            urlenc(&self.db_user),
            urlenc(&self.db_pass),
            self.db_host,
            self.db_port,
            self.db_name
        )
    }

    pub fn redis_url(&self) -> String {
        if self.redis_pass.is_empty() {
            format!("redis://{}:{}/{}", self.redis_host, self.redis_port, self.redis_db)
        } else {
            format!("redis://:{}@{}:{}/{}", urlenc(&self.redis_pass), self.redis_host, self.redis_port, self.redis_db)
        }
    }
}

fn private_path(storage_path: &str) -> String {
    let p = PathBuf::from(storage_path);
    let parent = p.parent().map(Path::to_path_buf).unwrap_or_default();
    // Mirrors filepath.Join(filepath.Dir(Clean(p)), "private"), including "./storage/uploads" -> "storage/private".
    let joined = parent.join("private");
    let s = joined.to_string_lossy().to_string();
    s.strip_prefix("./").map(str::to_string).unwrap_or(s)
}

fn default_bcrypt_concurrency() -> usize {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2) / 2;
    n.max(1)
}

fn urlenc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn get_env(key: &str, fallback: &str) -> String {
    match std::env::var(key) {
        Ok(v) if !v.is_empty() => v,
        _ => fallback.to_string(),
    }
}

fn get_env_int(key: &str, fallback: i64) -> i64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(fallback)
}
