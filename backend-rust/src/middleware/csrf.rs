use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use rand::RngCore;
use subtle::ConstantTimeEq;

use super::has_prefix;
use crate::ctx::{get_cookie, set_cookie_header};
use crate::response::error_response;

const COOKIE: &str = "csrf_token";
const HEADER: &str = "x-csrf-token";

#[derive(Clone)]
pub struct CsrfCfg {
    pub secure: bool,
    pub skip_prefixes: &'static [&'static str],
}

/// Double-submit-cookie CSRF: the token is issued as a non-httpOnly cookie and
/// must be echoed in X-CSRF-Token on state-changing requests.
pub async fn csrf(State(cfg): State<CsrfCfg>, req: Request, next: Next) -> Response {
    if has_prefix(req.uri().path(), cfg.skip_prefixes) {
        return next.run(req).await;
    }
    let existing = get_cookie(req.headers(), COOKIE);
    let (token, issued) = match existing {
        Some(t) => (t, false),
        None => {
            let mut b = [0u8; 32];
            rand::rngs::OsRng.fill_bytes(&mut b);
            (hex::encode(b), true)
        }
    };
    let safe_method = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe_method {
        let header_val = req.headers().get(HEADER).and_then(|v| v.to_str().ok()).unwrap_or("");
        if header_val.is_empty() || header_val.as_bytes().ct_eq(token.as_bytes()).unwrap_u8() != 1 {
            return error_response(403, "invalid or missing CSRF token");
        }
    }
    let mut resp = next.run(req).await;
    if issued {
        if let Ok(v) = HeaderValue::from_str(&set_cookie_header(COOKIE, &token, 86400, cfg.secure, false)) {
            resp.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    resp
}
