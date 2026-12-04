pub mod csrf;
pub mod lockout;
pub mod maintenance;
pub mod rate_limit;
pub mod security;
pub mod xss;

pub fn has_prefix(path: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| path.starts_with(p))
}
