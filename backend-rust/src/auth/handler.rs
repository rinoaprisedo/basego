use std::time::Duration;

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use super::service::{AuthError, Service};
use crate::activity_logs::{log_activity, ACTION_LOGIN, ACTION_LOGOUT};
use crate::authcache::cached_profile;
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::middleware::{lockout, rate_limit};
use crate::response::{error_response, success, ApiError, ApiResult};
use crate::session;
use crate::response::JsonBody as JsonBodyReq;
use crate::state::AppState;

fn svc(st: &AppState) -> Service<'_> {
    Service { db: &st.db, rdb: &st.rdb, cfg: &st.cfg }
}

/// gin's `binding:"email"`, roughly: one @, non-empty local part, dotted domain, no spaces.
fn valid_email(e: &str) -> bool {
    if e.is_empty() || e.chars().any(char::is_whitespace) {
        return false;
    }
    match e.rsplit_once('@') {
        Some((local, domain)) => {
            !local.is_empty() && !domain.starts_with('.') && !domain.ends_with('.') && domain.contains('.') && !domain.contains("..") && !domain.contains('@')
        }
        None => false,
    }
}

#[derive(Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    email: String,
    #[serde(default)]
    password: String,
}

fn busy(e: &AuthError) -> Option<Response> {
    if matches!(e, AuthError::ServerBusy) {
        let mut r = error_response(503, &e.to_string());
        r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
        return Some(r);
    }
    None
}

/// POST /auth/login
pub async fn login(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, JsonBodyReq(req): JsonBodyReq<LoginRequest>) -> ApiResult {
    let ua = user_agent(&headers);

    // Per-IP lockout, then the per-IP login rate limiter (route middleware order in Go).
    if lockout::ip_locked(&st.rdb, &ip).await {
        return Ok(error_response(429, "too many failed login attempts, try again later"));
    }
    if let Some(resp) = rate_limit::check(&st.rdb, "login", &ip, st.cfg.rate_limit_login, Duration::from_secs(60)).await {
        return Ok(resp);
    }

    if !valid_email(&req.email) || req.password.is_empty() {
        return Err(ApiError::bad_request("invalid request payload"));
    }

    // Account-level lockout before any bcrypt work.
    if lockout::account_locked(&st.rdb, &req.email, st.cfg.rate_limit_login_account).await {
        let mut r = error_response(429, "too many failed login attempts for this account, try again later");
        if let Ok(v) = HeaderValue::from_str(&(st.cfg.rate_limit_login_lockout_min * 60).to_string()) {
            r.headers_mut().insert(header::RETRY_AFTER, v);
        }
        return Ok(r);
    }

    let service = svc(&st);
    let result = match service.login(&req.email, &req.password, &ip, &ua).await {
        Ok(r) => r,
        Err(e) => {
            if let Some(r) = busy(&e) {
                return Ok(r);
            }
            if e == AuthError::AccountInactive {
                return Err(ApiError::forbidden(e.to_string()));
            }
            lockout::register_login_failure(&st.rdb, &ip, st.cfg.rate_limit_login, st.cfg.rate_limit_login_lockout_min).await;
            lockout::register_account_failure(&st.rdb, &req.email, st.cfg.rate_limit_login_account, st.cfg.rate_limit_login_lockout_min).await;
            log_activity(None, ACTION_LOGIN, "auth", "", None, Some(json!({"email": req.email, "result": "failed"})), &ip, &ua);
            return Err(ApiError::unauthorized("invalid email or password"));
        }
    };

    let secure = st.cfg.is_production();
    let mut cookie = format!("{}={}; Path=/; Max-Age={}; HttpOnly; SameSite=Strict", session::COOKIE_NAME, result.token, st.cfg.session_max_age);
    if secure {
        cookie.push_str("; Secure");
    }

    lockout::clear_login_failures(&st.rdb, &ip).await;
    lockout::clear_account_failures(&st.rdb, &req.email).await;
    log_activity(Some(result.user.id), ACTION_LOGIN, "auth", &result.user.uuid.to_string(), None, Some(json!({"result": "success"})), &ip, &ua);

    let body = service.profile_response(&result.user).await;
    let mut resp = success(200, "login successful", body);
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    Ok(resp)
}

/// POST /auth/logout
pub async fn logout(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap) -> ApiResult {
    if !user.token.is_empty() {
        svc(&st).logout(&user.token, user.user_id).await;
        log_activity(Some(user.user_id), ACTION_LOGOUT, "auth", "", None, None, &ip, &user_agent(&headers));
    }
    let mut cookie = format!("{}=; Path=/; Max-Age=0; HttpOnly", session::COOKIE_NAME);
    if st.cfg.is_production() {
        cookie.push_str("; Secure");
    }
    let mut resp = success(200, "logout successful", serde_json::Value::Null);
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    Ok(resp)
}

/// GET /auth/me
pub async fn me(State(st): State<AppState>, user: AuthUser) -> ApiResult {
    let profile = cached_profile(user.user_id, || async {
        let service = svc(&st);
        let u = service.me(user.user_id).await?;
        Ok::<_, AuthError>(service.profile_response(&u).await)
    })
    .await;
    match profile {
        Ok(p) => Ok(success(200, "ok", p)),
        Err(_) => Err(ApiError::not_found("user not found")),
    }
}

#[derive(Deserialize)]
pub struct ForgotPasswordRequest {
    #[serde(default)]
    email: String,
}

/// POST /auth/forgot-password
pub async fn forgot_password(State(st): State<AppState>, JsonBodyReq(req): JsonBodyReq<ForgotPasswordRequest>) -> ApiResult {
    if !valid_email(&req.email) {
        return Err(ApiError::bad_request("invalid request payload"));
    }
    svc(&st).forgot_password(&req.email).await;
    Ok(success(200, "if the email exists, a reset link has been sent", serde_json::Value::Null))
}

#[derive(Deserialize)]
pub struct ResetPasswordRequest {
    #[serde(default)]
    token: String,
    #[serde(default)]
    new_password: String,
}

/// POST /auth/reset-password
pub async fn reset_password(State(st): State<AppState>, JsonBodyReq(req): JsonBodyReq<ResetPasswordRequest>) -> ApiResult {
    if req.token.is_empty() || req.new_password.is_empty() {
        return Err(ApiError::bad_request("invalid request payload"));
    }
    match svc(&st).reset_password(&req.token, &req.new_password).await {
        Ok(()) => Ok(success(200, "password reset successfully", serde_json::Value::Null)),
        Err(e) => Ok(password_error(e)),
    }
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    #[serde(default)]
    current_password: String,
    #[serde(default)]
    new_password: String,
}

/// PUT /auth/change-password
pub async fn change_password(State(st): State<AppState>, user: AuthUser, JsonBodyReq(req): JsonBodyReq<ChangePasswordRequest>) -> ApiResult {
    if req.current_password.is_empty() || req.new_password.is_empty() {
        return Err(ApiError::bad_request("invalid request payload"));
    }
    match svc(&st).change_password(user.user_id, &req.current_password, &req.new_password).await {
        Ok(()) => Ok(success(200, "password changed successfully", serde_json::Value::Null)),
        Err(e) => Ok(password_error(e)),
    }
}

fn password_error(e: AuthError) -> Response {
    if let Some(r) = busy(&e) {
        return r;
    }
    if e == AuthError::UserNotFound {
        return ApiError::not_found(e.to_string()).into_response();
    }
    ApiError::bad_request(e.to_string()).into_response()
}


#[cfg(test)]
mod tests {
    use super::valid_email;

    #[test]
    fn email_validation() {
        assert!(valid_email("admin@example.com"));
        assert!(!valid_email("admin"));
        assert!(!valid_email("a@b"));
        assert!(!valid_email("@example.com"));
        assert!(!valid_email("a b@example.com"));
    }
}
