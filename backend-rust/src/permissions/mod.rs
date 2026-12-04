//! Permission rows (role × menu → can_view/create/edit/delete). The table is
//! read by `authcache` and edited through the roles module.
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Permission {
    #[serde(skip)]
    pub id: i64,
    pub uuid: Uuid,
    #[serde(skip)]
    pub role_id: i64,
    #[serde(skip)]
    pub menu_id: i64,
    pub can_view: bool,
    pub can_create: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}

/// Creates or updates the (role, menu) permission row.
pub async fn upsert(db: &PgPool, role_id: i64, menu_id: i64, view: bool, create: bool, edit: bool, delete: bool) -> Result<(), sqlx::Error> {
    let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM permissions WHERE role_id = $1 AND menu_id = $2 ORDER BY id LIMIT 1")
        .bind(role_id)
        .bind(menu_id)
        .fetch_optional(db)
        .await?;
    match existing {
        Some(id) => {
            sqlx::query("UPDATE permissions SET can_view = $1, can_create = $2, can_edit = $3, can_delete = $4, updated_at = NOW() WHERE id = $5")
                .bind(view)
                .bind(create)
                .bind(edit)
                .bind(delete)
                .bind(id)
                .execute(db)
                .await?;
        }
        None => {
            sqlx::query(
                "INSERT INTO permissions (uuid, role_id, menu_id, can_view, can_create, can_edit, can_delete, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, NOW(), NOW())",
            )
            .bind(Uuid::new_v4())
            .bind(role_id)
            .bind(menu_id)
            .bind(view)
            .bind(create)
            .bind(edit)
            .bind(delete)
            .execute(db)
            .await?;
        }
    }
    Ok(())
}
