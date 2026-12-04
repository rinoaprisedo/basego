use sqlx::PgPool;

use super::model::{PermissionRow, Role};
use super::repository as repo;
use crate::authcache::flush_auth_cache;
use crate::permissions;
use crate::response::Pagination;

#[derive(Debug)]
pub enum RoleError {
    NotFound,
    /// Create failed (any DB error, typically a duplicate name).
    NameInUse,
    SuperadminLocked,
    RoleInUse,
    /// Creating an is_superadmin role is itself a privilege escalation.
    SuperadminRequired,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for RoleError {
    fn from(e: sqlx::Error) -> Self {
        RoleError::Db(e)
    }
}

impl RoleError {
    /// Go's `err.Error()` text for the variants the handlers echo back.
    pub fn message(&self) -> &'static str {
        match self {
            RoleError::NotFound => "role not found",
            RoleError::NameInUse => "failed to create role (name may already be in use)",
            RoleError::SuperadminLocked => "superadmin role is protected from this action",
            RoleError::RoleInUse => "role is still assigned to one or more users",
            RoleError::SuperadminRequired => "only a superadmin can create a superadmin role",
            RoleError::Db(_) => "database error",
        }
    }
}

pub struct RoleInput {
    pub name: String,
    pub description: String,
    pub is_superadmin: bool,
    pub actor_id: Option<i64>,
    /// The caller's own status (not the role's).
    pub actor_is_superadmin: bool,
}

pub async fn list(db: &PgPool, p: &Pagination) -> Result<(Vec<Role>, i64), sqlx::Error> {
    repo::list(db, p).await
}

pub async fn get(db: &PgPool, uuid: &str) -> Result<(Role, Vec<PermissionRow>), RoleError> {
    let role = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(RoleError::NotFound)?;
    let perms = repo::permissions(db, role.id).await?;
    Ok((role, perms))
}

pub async fn create(db: &PgPool, input: RoleInput) -> Result<Role, RoleError> {
    if input.is_superadmin && !input.actor_is_superadmin {
        return Err(RoleError::SuperadminRequired);
    }
    repo::create(db, &input.name, &input.description, input.is_superadmin, input.actor_id).await.map_err(|_| RoleError::NameInUse)
}

pub async fn update(db: &PgPool, uuid: &str, input: RoleInput) -> Result<(Role, Role), RoleError> {
    let before = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(RoleError::NotFound)?;
    if before.is_superadmin && !input.is_superadmin {
        return Err(RoleError::SuperadminLocked);
    }
    let after = repo::save(db, before.id, &input.name, &input.description, input.actor_id).await?;
    flush_auth_cache();
    Ok((before, after))
}

pub async fn delete(db: &PgPool, uuid: &str, actor: Option<i64>) -> Result<Role, RoleError> {
    let role = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(RoleError::NotFound)?;
    if role.is_superadmin {
        return Err(RoleError::SuperadminLocked);
    }
    if repo::user_count(db, role.id).await? > 0 {
        return Err(RoleError::RoleInUse);
    }
    repo::delete(db, role.id, actor).await?;
    flush_auth_cache();
    Ok(role)
}

pub async fn permissions_of(db: &PgPool, uuid: &str) -> Result<Vec<PermissionRow>, RoleError> {
    let role = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(RoleError::NotFound)?;
    Ok(repo::permissions(db, role.id).await?)
}

pub struct PermissionInput {
    pub menu_uuid: String,
    pub can_view: bool,
    pub can_create: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}

pub async fn update_permissions(db: &PgPool, uuid: &str, items: &[PermissionInput]) -> Result<(), RoleError> {
    let role = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(RoleError::NotFound)?;
    for item in items {
        // Unknown menus are skipped and upsert errors ignored, as in Go.
        let Ok(Some(menu_id)) = repo::menu_id_by_uuid(db, &item.menu_uuid).await else { continue };
        let _ = permissions::upsert(db, role.id, menu_id, item.can_view, item.can_create, item.can_edit, item.can_delete).await;
    }
    // Permissions are cached per user for a few seconds: apply the edit now.
    flush_auth_cache();
    Ok(())
}
