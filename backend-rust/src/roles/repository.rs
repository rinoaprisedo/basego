use sqlx::PgPool;
use uuid::Uuid;

use super::model::{PermissionRow, Role};
use crate::response::Pagination;

pub const ROLE_COLS: &str =
    "id, uuid, created_at, updated_at, name, COALESCE(description, '') AS description, COALESCE(is_superadmin, FALSE) AS is_superadmin";

pub async fn list(db: &PgPool, p: &Pagination) -> Result<(Vec<Role>, i64), sqlx::Error> {
    let (where_sql, like) = if p.search.is_empty() {
        ("deleted_at IS NULL", None)
    } else {
        ("deleted_at IS NULL AND name ILIKE $1", Some(format!("%{}%", p.search)))
    };
    let count_sql = format!("SELECT COUNT(*) FROM roles WHERE {where_sql}");
    let mut cq = sqlx::query_scalar::<_, i64>(&count_sql);
    if let Some(l) = &like {
        cq = cq.bind(l);
    }
    let total = cq.fetch_one(db).await?;

    // sort_by is validated as an identifier by Pagination.
    let list_sql = format!(
        "SELECT {ROLE_COLS} FROM roles WHERE {where_sql} ORDER BY {} {} LIMIT {} OFFSET {}",
        p.sort_by, p.sort_dir, p.limit, p.offset
    );
    let mut lq = sqlx::query_as::<_, Role>(&list_sql);
    if let Some(l) = &like {
        lq = lq.bind(l);
    }
    Ok((lq.fetch_all(db).await?, total))
}

pub async fn find_by_uuid(db: &PgPool, uuid: &str) -> Result<Option<Role>, sqlx::Error> {
    let Ok(u) = Uuid::parse_str(uuid) else { return Ok(None) };
    sqlx::query_as::<_, Role>(&format!("SELECT {ROLE_COLS} FROM roles WHERE uuid = $1 AND deleted_at IS NULL LIMIT 1"))
        .bind(u)
        .fetch_optional(db)
        .await
}

pub async fn create(db: &PgPool, name: &str, description: &str, is_superadmin: bool, actor: Option<i64>) -> Result<Role, sqlx::Error> {
    sqlx::query_as::<_, Role>(&format!(
        "INSERT INTO roles (uuid, name, description, is_superadmin, created_by, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, NOW(), NOW()) RETURNING {ROLE_COLS}"
    ))
    .bind(Uuid::new_v4())
    .bind(name)
    .bind(description)
    .bind(is_superadmin)
    .bind(actor)
    .fetch_one(db)
    .await
}

pub async fn save(db: &PgPool, id: i64, name: &str, description: &str, actor: Option<i64>) -> Result<Role, sqlx::Error> {
    sqlx::query_as::<_, Role>(&format!(
        "UPDATE roles SET name = $1, description = $2, updated_by = $3, updated_at = NOW() WHERE id = $4 RETURNING {ROLE_COLS}"
    ))
    .bind(name)
    .bind(description)
    .bind(actor)
    .bind(id)
    .fetch_one(db)
    .await
}

pub async fn delete(db: &PgPool, id: i64, actor: Option<i64>) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE roles SET deleted_by = COALESCE($1, deleted_by), deleted_at = NOW() WHERE id = $2 AND deleted_at IS NULL")
        .bind(actor)
        .bind(id)
        .execute(db)
        .await
        .map(|_| ())
}

pub async fn permissions(db: &PgPool, role_id: i64) -> Result<Vec<PermissionRow>, sqlx::Error> {
    sqlx::query_as::<_, PermissionRow>(
        "SELECT menus.uuid::text AS menu_uuid, menus.name AS menu_name, \
         COALESCE(permissions.can_view, FALSE) AS can_view, COALESCE(permissions.can_create, FALSE) AS can_create, \
         COALESCE(permissions.can_edit, FALSE) AS can_edit, COALESCE(permissions.can_delete, FALSE) AS can_delete \
         FROM permissions JOIN menus ON menus.id = permissions.menu_id WHERE permissions.role_id = $1",
    )
    .bind(role_id)
    .fetch_all(db)
    .await
}

/// How many non-deleted users currently reference this role.
pub async fn user_count(db: &PgPool, role_id: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role_id = $1 AND deleted_at IS NULL").bind(role_id).fetch_one(db).await
}

/// Like Go's raw `menus` lookup: soft-deleted menus still resolve.
pub async fn menu_id_by_uuid(db: &PgPool, menu_uuid: &str) -> Result<Option<i64>, sqlx::Error> {
    let Ok(u) = Uuid::parse_str(menu_uuid) else { return Ok(None) };
    sqlx::query_scalar("SELECT id FROM menus WHERE uuid = $1 LIMIT 1").bind(u).fetch_optional(db).await
}
