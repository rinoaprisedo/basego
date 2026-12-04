use crate::authcache::flush_auth_cache;
use crate::response::{ApiError, Pagination};
use crate::session;
use crate::state::AppState;
use crate::storage::{StorageError, Upload};
use crate::utils::validate_password_policy;

use super::model::{valid_status, User, STATUS_ACTIVE};
use super::repository::Repository;

/// Business-rule errors; `Display` gives the exact Go message.
#[derive(Debug, thiserror::Error)]
pub enum UserError {
    #[error("user not found")]
    NotFound,
    #[error("failed to create user (email may already be in use)")]
    EmailInUse,
    #[error("superadmin user is protected from this action")]
    SuperadminLocked,
    #[error("you cannot delete your own account")]
    SelfDelete,
    #[error("only a superadmin can manage superadmin accounts or assign the superadmin role")]
    SuperadminRequired,
    #[error("status must be one of: active, inactive, suspended")]
    InvalidStatus,
    #[error("{0}")]
    Policy(&'static str),
    #[error("{0}")]
    Other(String),
}

impl From<sqlx::Error> for UserError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("users: database error: {e}");
        UserError::Other("internal error".into())
    }
}

impl From<UserError> for ApiError {
    fn from(e: UserError) -> Self {
        ApiError::bad_request(e.to_string())
    }
}

/// bcrypt cost 12 off the async threads.
pub async fn hash_password(pw: &str) -> Result<String, UserError> {
    let pw = pw.to_string();
    tokio::task::spawn_blocking(move || bcrypt::hash(pw, 12))
        .await
        .map_err(|e| UserError::Other(e.to_string()))?
        .map_err(|e| UserError::Other(e.to_string()))
}

pub struct CreateInput {
    pub name: String,
    pub email: String,
    pub password: String,
    pub status: String,
    pub role_uuid: String,
    pub actor_id: Option<i64>,
    pub actor_is_superadmin: bool,
}

pub struct UpdateInput {
    pub name: String,
    pub email: String,
    pub password: String,
    pub status: String,
    pub role_uuid: String,
    pub role_provided: bool,
    pub actor_id: Option<i64>,
    pub actor_is_superadmin: bool,
}

/// Rules for the users module: hashing, superadmin protection, role assignment.
#[derive(Clone)]
pub struct Service {
    pub st: AppState,
}

impl Service {
    pub fn new(st: AppState) -> Self {
        Service { st }
    }

    pub fn repo(&self) -> Repository {
        Repository { db: self.st.db.clone() }
    }

    /// Force-logs-out every session of the user (role/status/password change, delete).
    pub async fn invalidate_sessions(&self, user_id: i64) {
        flush_auth_cache();
        let _ = session::delete_all_for_user(&self.st.rdb, user_id).await;
        self.repo().delete_all_sessions(user_id).await;
    }

    pub async fn list(&self, p: &Pagination, status: &str, role_uuid: &str) -> Result<(Vec<User>, i64), sqlx::Error> {
        self.repo().list(p, status, role_uuid).await
    }

    pub async fn list_all(&self, search: &str, status: &str, role_uuid: &str) -> Result<Vec<User>, sqlx::Error> {
        self.repo().list_all(search, status, role_uuid).await
    }

    pub async fn get(&self, uuid: &str) -> Result<User, UserError> {
        self.repo().find_by_uuid(uuid).await.ok().flatten().ok_or(UserError::NotFound)
    }

    pub async fn create(&self, input: CreateInput) -> Result<User, UserError> {
        let repo = self.repo();
        validate_password_policy(&input.password).map_err(UserError::Policy)?;
        if !input.status.is_empty() && !valid_status(&input.status) {
            return Err(UserError::InvalidStatus);
        }
        if !input.role_uuid.is_empty() && !input.actor_is_superadmin && repo.role_is_superadmin(&input.role_uuid).await {
            return Err(UserError::SuperadminRequired);
        }
        let hashed = hash_password(&input.password).await?;
        let status = if input.status.is_empty() { STATUS_ACTIVE } else { &input.status };
        let user = repo.create(&input.name, &input.email, &hashed, status, input.actor_id).await.map_err(|_| UserError::EmailInUse)?;
        if !input.role_uuid.is_empty() {
            // Like Go: an unknown role is ignored, the user is created without one.
            let _ = repo.set_role(user.id, &input.role_uuid).await;
        }
        Ok(user)
    }

    /// Returns (before, after) so the caller can log a diff.
    pub async fn update(&self, uuid: &str, input: UpdateInput) -> Result<(User, User), UserError> {
        let repo = self.repo();
        let mut user = repo.find_by_uuid(uuid).await.ok().flatten().ok_or(UserError::NotFound)?;
        let old = user.clone();
        if !input.actor_is_superadmin {
            if user.is_superadmin() {
                return Err(UserError::SuperadminRequired);
            }
            if input.role_provided && !input.role_uuid.is_empty() && repo.role_is_superadmin(&input.role_uuid).await {
                return Err(UserError::SuperadminRequired);
            }
        }
        if !input.status.is_empty() && !valid_status(&input.status) {
            return Err(UserError::InvalidStatus);
        }
        if !input.password.is_empty() {
            validate_password_policy(&input.password).map_err(UserError::Policy)?;
        }
        let status_changed = !input.status.is_empty() && input.status != old.status;
        let role_changed = input.role_provided && old.role.as_ref().map(|r| r.uuid.to_string() != input.role_uuid).unwrap_or(true);
        let password_changed = !input.password.is_empty();

        if !input.name.is_empty() {
            user.name = input.name;
        }
        if !input.email.is_empty() {
            user.email = input.email;
        }
        if password_changed {
            user.password = hash_password(&input.password).await?;
        }
        if !input.status.is_empty() {
            user.status = input.status;
        }
        repo.save(&user, input.actor_id).await.map_err(|e| {
            tracing::warn!("users: update failed: {e}");
            UserError::Other("failed to update user".into())
        })?;
        if input.role_provided {
            let _ = repo.set_role(user.id, &input.role_uuid).await;
        }
        // The cached /auth/me profile shows name/email/role: refresh it now.
        flush_auth_cache();

        // An admin forcing a new credential/role/status ends existing sessions immediately.
        if status_changed || role_changed || password_changed {
            self.invalidate_sessions(user.id).await;
        }
        // Reload so the response carries the current role (not the pre-update one).
        let after = repo.find_by_uuid(uuid).await.ok().flatten().unwrap_or(user);
        Ok((old, after))
    }

    /// A superadmin can be deleted only by another superadmin; nobody deletes themselves.
    pub async fn delete(&self, uuid: &str, actor_id: Option<i64>, actor_is_superadmin: bool) -> Result<User, UserError> {
        let repo = self.repo();
        let user = repo.find_by_uuid(uuid).await.ok().flatten().ok_or(UserError::NotFound)?;
        if actor_id == Some(user.id) {
            return Err(UserError::SelfDelete);
        }
        if user.is_superadmin() && !actor_is_superadmin {
            return Err(UserError::SuperadminLocked);
        }
        repo.delete(user.id, actor_id).await?;
        self.invalidate_sessions(user.id).await;
        Ok(user)
    }

    /// Returns (old status, user with the new status).
    pub async fn update_status(&self, uuid: &str, status: &str) -> Result<(String, User), UserError> {
        if !valid_status(status) {
            return Err(UserError::InvalidStatus);
        }
        let repo = self.repo();
        let mut user = repo.find_by_uuid(uuid).await.ok().flatten().ok_or(UserError::NotFound)?;
        if user.is_superadmin() {
            return Err(UserError::SuperadminLocked);
        }
        let old = std::mem::replace(&mut user.status, status.to_string());
        repo.set_status(user.id, status).await?;
        if old != user.status {
            self.invalidate_sessions(user.id).await;
        }
        Ok((old, user))
    }

    pub async fn upload_avatar(&self, uuid: &str, filename: &str, data: &[u8], actor_is_superadmin: bool) -> Result<String, UserError> {
        let repo = self.repo();
        let user = repo.find_by_uuid(uuid).await.ok().flatten().ok_or(UserError::NotFound)?;
        if user.is_superadmin() && !actor_is_superadmin {
            return Err(UserError::SuperadminRequired);
        }
        let path = self.st.storage.upload(&Upload { filename, data }, "avatars").await.map_err(|e| match e {
            StorageError::Invalid(m) => UserError::Other(m),
            other => UserError::Other(other.to_string()),
        })?;
        repo.set_avatar(user.id, &path).await?;
        flush_auth_cache();
        Ok(self.st.storage.get_url(&path))
    }
}

/// Reasonable RFC 5322 addr-spec check (single address, no display name).
pub fn valid_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    if local.is_empty() || domain.is_empty() || domain.contains('@') || s.len() > 320 {
        return false;
    }
    let atext = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c);
    let local_ok = local.split('.').all(|p| !p.is_empty() && p.chars().all(atext));
    let domain_ok = domain.split('.').all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    local_ok && domain_ok
}
