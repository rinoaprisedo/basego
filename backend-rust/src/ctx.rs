//! Per-request identity and client-IP helpers.
use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::header::COOKIE;
use axum::http::request::Parts;
use axum::http::HeaderMap;

use crate::config::Cidr;
use crate::response::ApiError;
use crate::state::AppState;

/// The authenticated caller. Inserted into request extensions by the guard
/// (`guard::guarded` / `guard::authed`); handlers take it as an extractor.
#[derive(Clone, Debug)]
pub struct AuthUser {
    pub user_id: i64,
    pub user_uuid: String,
    pub is_superadmin: bool,
    pub token: String,
}

impl<S: Send + Sync> FromRequestParts<S> for AuthUser {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<AuthUser>().cloned().ok_or_else(|| ApiError::unauthorized("authentication required"))
    }
}

/// Client IP honouring X-Forwarded-For only when the TCP peer is a trusted proxy.
pub fn client_ip(headers: &HeaderMap, peer: Option<SocketAddr>, trusted: &[Cidr]) -> String {
    let Some(peer) = peer else { return String::new() };
    let peer_ip = peer.ip();
    if trusted.iter().any(|c| c.contains(&peer_ip)) {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            // Rightmost entry that is not itself a trusted proxy.
            for part in xff.rsplit(',') {
                if let Ok(ip) = part.trim().parse::<IpAddr>() {
                    if !trusted.iter().any(|c| c.contains(&ip)) {
                        return ip.to_string();
                    }
                }
            }
        }
    }
    peer_ip.to_string()
}

/// `ClientIp(ip)` extractor (needs `into_make_service_with_connect_info`).
#[derive(Clone, Debug)]
pub struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
        Ok(ClientIp(client_ip(&parts.headers, peer, &state.cfg.trusted)))
    }
}

/// User-Agent header or "".
pub fn user_agent(headers: &HeaderMap) -> String {
    headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

/// Value of the named cookie, if present and non-empty.
pub fn get_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for h in headers.get_all(COOKIE) {
        let Ok(s) = h.to_str() else { continue };
        for pair in s.split(';') {
            if let Some((k, v)) = pair.trim().split_once('=') {
                if k == name && !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Builds a `Set-Cookie` value (Path=/, SameSite=Lax). `max_age < 0` expires it.
pub fn set_cookie_header(name: &str, value: &str, max_age: i64, secure: bool, http_only: bool) -> String {
    let mut s = format!("{name}={value}; Path=/; Max-Age={max_age}; SameSite=Lax");
    if http_only {
        s.push_str("; HttpOnly");
    }
    if secure {
        s.push_str("; Secure");
    }
    s
}
