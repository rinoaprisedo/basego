use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use tower_http::cors::{AllowOrigin, CorsLayer};

const DEFAULT_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

/// Whitelists the configured frontend origin(s) (comma-separated).
pub fn cors(frontend_urls: &str) -> CorsLayer {
    let origins: Vec<HeaderValue> = frontend_urls.split(',').filter_map(|o| HeaderValue::from_str(o.trim()).ok()).filter(|v| !v.is_empty()).collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE, Method::OPTIONS])
        .allow_headers(
            ["origin", "content-type", "accept", "x-csrf-token", "authorization"].map(HeaderName::from_static),
        )
        .allow_credentials(true)
}

/// Helmet-equivalent response headers.
pub async fn security_headers(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("strict-transport-security", HeaderValue::from_static("max-age=31536000; includeSubDomains"));
    h.insert("referrer-policy", HeaderValue::from_static("strict-origin-when-cross-origin"));
    // Handlers that need a different policy (e.g. /files) set their own first.
    if !h.contains_key("content-security-policy") {
        h.insert("content-security-policy", HeaderValue::from_static(DEFAULT_CSP));
    }
    resp
}
