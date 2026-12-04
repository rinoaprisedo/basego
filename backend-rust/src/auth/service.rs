//! Business rules for authentication: credentials, sessions, password policy, reset tokens.
use chrono::{Duration as ChronoDuration, Utc};
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use super::password::{check_password, dummy_password_hash, hash_password, slots, ServerBusy, HASH_WAIT};
use super::repository::{self as repo, PermissionDto, UserRow};
use crate::config::Config;
use crate::session;
use crate::utils::validate_password_policy;

/// Service errors; `Display` is the exact client-facing message.
#[derive(Debug, PartialEq, Eq)]
pub enum AuthError {
    InvalidCredentials,
    AccountInactive,
    SessionFailed,
    UserNotFound,
    InvalidResetToken,
    ResetTokenExpired,
    WrongPassword,
    PasswordReused,
    ServerBusy,
    Other(String),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AuthError::InvalidCredentials => "invalid email or password",
            AuthError::AccountInactive => "account is not active",
            AuthError::SessionFailed => "failed to create session",
            AuthError::UserNotFound => "user not found",
            AuthError::InvalidResetToken => "invalid or already used token",
            AuthError::ResetTokenExpired => "token has expired",
            AuthError::WrongPassword => "current password is incorrect",
            AuthError::PasswordReused => "cannot reuse any of your last 5 passwords",
            AuthError::ServerBusy => "server is busy, please retry shortly",
            AuthError::Other(m) => m,
        })
    }
}

impl From<ServerBusy> for AuthError {
    fn from(_: ServerBusy) -> Self {
        AuthError::ServerBusy
    }
}

pub struct Service<'a> {
    pub db: &'a PgPool,
    pub rdb: &'a ConnectionManager,
    pub cfg: &'a Config,
}

pub struct LoginResult {
    pub user: UserRow,
    pub token: String,
}

impl<'a> Service<'a> {
    pub async fn login(&self, email: &str, password: &str, ip: &str, user_agent: &str) -> Result<LoginResult, AuthError> {
        let permit = slots(self.cfg.bcrypt_max_concurrent).acquire(HASH_WAIT).await?;
        let user = match repo::find_user_by_email(self.db, email).await {
            Ok(Some(u)) => u,
            _ => {
                // Burn the same bcrypt time as a real check so latency doesn't reveal registered emails.
                check_password(&dummy_password_hash().await, password).await;
                drop(permit);
                return Err(AuthError::InvalidCredentials);
            }
        };
        let ok = check_password(&user.password, password).await;
        drop(permit);
        if !ok {
            return Err(AuthError::InvalidCredentials);
        }
        if user.status.as_deref() != Some("active") {
            return Err(AuthError::AccountInactive);
        }

        let token = session::generate_token();
        let data = session::Data { user_id: user.id, user_uuid: user.uuid.to_string(), ip_address: ip.to_string(), user_agent: user_agent.to_string() };
        session::create(self.rdb, &token, &data, self.cfg.session_max_age, self.cfg.session_max_concurrent)
            .await
            .map_err(|_| AuthError::SessionFailed)?;

        // DB mirror lets /users/:uuid/sessions list and revoke; Redis stays the source of truth.
        let expired_at = Utc::now() + ChronoDuration::seconds(self.cfg.session_max_age);
        if let Err(e) = repo::create_session(self.db, user.id, &session::hash(&token), ip, user_agent, expired_at).await {
            tracing::warn!("CreateSession DB mirror failed for user {}: {e}", user.id);
        }
        repo::update_last_login(self.db, user.id, Utc::now()).await;
        Ok(LoginResult { user, token })
    }

    pub async fn logout(&self, token: &str, user_id: i64) {
        if token.is_empty() {
            return;
        }
        let _ = session::delete(self.rdb, token, user_id).await;
        repo::delete_session_by_token(self.db, &session::hash(token)).await;
    }

    pub async fn me(&self, user_id: i64) -> Result<UserRow, AuthError> {
        match repo::find_user_by_id(self.db, user_id).await {
            Ok(Some(u)) => Ok(u),
            _ => Err(AuthError::UserNotFound),
        }
    }

    /// Role names, superadmin flag and permissions returned by login and /me.
    pub async fn profile_dto(&self, u: &UserRow) -> (Vec<String>, bool, Vec<PermissionDto>) {
        let (Some(role_id), Some(name)) = (u.role_id, u.role_name.clone()) else {
            return (vec![], false, vec![]);
        };
        let is_super = u.role_is_superadmin.unwrap_or(false);
        if is_super {
            return (vec![name], true, vec![]);
        }
        (vec![name], false, repo::role_permissions_for(self.db, &[role_id]).await)
    }

    pub async fn profile_response(&self, u: &UserRow) -> Value {
        let (roles, is_superadmin, perms) = self.profile_dto(u).await;
        json!({
            "uuid": u.uuid,
            "name": u.name,
            "email": u.email,
            "avatar": u.avatar,
            "status": u.status,
            "roles": roles,
            "is_superadmin": is_superadmin,
            "permissions": perms,
        })
    }

    pub async fn forgot_password(&self, email: &str) {
        if !matches!(repo::find_user_by_email(self.db, email).await, Ok(Some(_))) {
            return; // never leak whether the email exists
        }
        let token = session::generate_token();
        let _ = repo::create_password_reset_token(self.db, email, &session::hash(&token), Utc::now() + ChronoDuration::hours(1)).await;
        // SMTP isn't configured; a token in production logs would allow account takeover.
        if !self.cfg.is_production() {
            println!("password reset requested for {email} token: {token}");
        }
    }

    pub async fn reset_password(&self, token: &str, new_password: &str) -> Result<(), AuthError> {
        validate_password_policy(new_password).map_err(|m| AuthError::Other(m.to_string()))?;
        let _permit = slots(self.cfg.bcrypt_max_concurrent).acquire(HASH_WAIT).await?;

        let reset = match repo::find_valid_reset_token(self.db, &session::hash(token)).await {
            Ok(Some(r)) => r,
            _ => return Err(AuthError::InvalidResetToken),
        };
        if Utc::now() > reset.expired_at {
            return Err(AuthError::ResetTokenExpired);
        }
        let user = match repo::find_user_by_email(self.db, &reset.email).await {
            Ok(Some(u)) => u,
            _ => return Err(AuthError::UserNotFound),
        };
        let hashed = hash_password(new_password).await.map_err(AuthError::Other)?;
        repo::update_password(self.db, user.id, &hashed).await;
        repo::create_password_history(self.db, user.id, &hashed).await;
        repo::mark_reset_token_used(self.db, &reset.email, Utc::now()).await;

        let _ = session::delete_all_for_user(self.rdb, user.id).await;
        repo::delete_sessions_by_user(self.db, user.id).await;
        Ok(())
    }

    pub async fn change_password(&self, user_id: i64, current: &str, new_password: &str) -> Result<(), AuthError> {
        validate_password_policy(new_password).map_err(|m| AuthError::Other(m.to_string()))?;
        // Up to 7 bcrypt operations below: hold one slot for the whole request.
        let _permit = slots(self.cfg.bcrypt_max_concurrent).acquire(HASH_WAIT).await?;

        let user = match repo::find_user_by_id(self.db, user_id).await {
            Ok(Some(u)) => u,
            _ => return Err(AuthError::UserNotFound),
        };
        if !check_password(&user.password, current).await {
            return Err(AuthError::WrongPassword);
        }
        for hist in repo::recent_password_history(self.db, user.id, 5).await {
            if check_password(&hist, new_password).await {
                return Err(AuthError::PasswordReused);
            }
        }
        if check_password(&user.password, new_password).await {
            return Err(AuthError::PasswordReused);
        }
        let hashed = hash_password(new_password).await.map_err(AuthError::Other)?;
        repo::update_password(self.db, user.id, &hashed).await;
        repo::create_password_history(self.db, user.id, &hashed).await;
        Ok(())
    }
}
