use sqlx::PgPool;
use uuid::Uuid;

use super::model::{Menu, MenuSection};

const SECTION_COLS: &str = "id, uuid, created_at, updated_at, name, COALESCE(icon, '') AS icon, COALESCE(\"order\", 0) AS \"order\"";
const MENU_COLS: &str = "id, menu_section_id, uuid, created_at, updated_at, name, COALESCE(icon, '') AS icon, COALESCE(path, '') AS path, \
     COALESCE(\"order\", 0) AS \"order\", COALESCE(is_active, TRUE) AS is_active";

fn parse(u: &str) -> Option<Uuid> {
    Uuid::parse_str(u).ok()
}

pub async fn list_sections(db: &PgPool) -> Result<Vec<MenuSection>, sqlx::Error> {
    sqlx::query_as(&format!("SELECT {SECTION_COLS} FROM menu_sections WHERE deleted_at IS NULL ORDER BY \"order\" ASC")).fetch_all(db).await
}

pub async fn list_menus(db: &PgPool, is_active: &str, section_uuid: &str) -> Result<Vec<Menu>, sqlx::Error> {
    let mut sql = format!("SELECT {MENU_COLS} FROM menus WHERE deleted_at IS NULL");
    if !is_active.is_empty() {
        sql.push_str(if is_active == "true" { " AND is_active = TRUE" } else { " AND is_active = FALSE" });
    }
    // An unknown section uuid leaves the list unfiltered, as in Go.
    let mut section_id = None;
    if !section_uuid.is_empty() {
        if let Some(sec) = find_section_by_uuid(db, section_uuid).await? {
            section_id = Some(sec.id);
            sql.push_str(" AND menu_section_id = $1");
        }
    }
    sql.push_str(" ORDER BY \"order\" ASC");
    let mut q = sqlx::query_as::<_, Menu>(&sql);
    if let Some(id) = section_id {
        q = q.bind(id);
    }
    q.fetch_all(db).await
}

pub async fn find_by_uuid(db: &PgPool, uuid: &str) -> Result<Option<Menu>, sqlx::Error> {
    let Some(u) = parse(uuid) else { return Ok(None) };
    sqlx::query_as(&format!("SELECT {MENU_COLS} FROM menus WHERE uuid = $1 AND deleted_at IS NULL LIMIT 1")).bind(u).fetch_optional(db).await
}

pub async fn section_id_by_uuid(db: &PgPool, uuid: &str) -> Result<Option<i64>, sqlx::Error> {
    Ok(find_section_by_uuid(db, uuid).await?.map(|s| s.id))
}

pub async fn section_uuid_by_id(db: &PgPool, id: i64) -> Result<Option<String>, sqlx::Error> {
    let u: Option<Uuid> = sqlx::query_scalar("SELECT uuid FROM menu_sections WHERE id = $1 AND deleted_at IS NULL").bind(id).fetch_optional(db).await?;
    Ok(u.map(|u| u.to_string()))
}

/// GORM omits a zero-value field that has a `default` tag, so `is_active:false`
/// was stored as the column default (TRUE) by the Go backend. Kept as is.
pub async fn create_menu(db: &PgPool, section_id: i64, name: &str, icon: &str, path: &str, order: i64, actor: Option<i64>) -> Result<Menu, sqlx::Error> {
    sqlx::query_as(&format!(
        "INSERT INTO menus (uuid, menu_section_id, name, icon, path, \"order\", is_active, created_by, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, TRUE, $7, NOW(), NOW()) RETURNING {MENU_COLS}"
    ))
    .bind(Uuid::new_v4())
    .bind(section_id)
    .bind(name)
    .bind(icon)
    .bind(path)
    .bind(order)
    .bind(actor)
    .fetch_one(db)
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn save_menu(db: &PgPool, id: i64, section_id: i64, name: &str, icon: &str, path: &str, order: i64, is_active: bool, actor: Option<i64>) -> Result<Menu, sqlx::Error> {
    sqlx::query_as(&format!(
        "UPDATE menus SET menu_section_id = $1, name = $2, icon = $3, path = $4, \"order\" = $5, is_active = $6, updated_by = $7, updated_at = NOW() \
         WHERE id = $8 RETURNING {MENU_COLS}"
    ))
    .bind(section_id)
    .bind(name)
    .bind(icon)
    .bind(path)
    .bind(order)
    .bind(is_active)
    .bind(actor)
    .bind(id)
    .fetch_one(db)
    .await
}

pub async fn delete_menu(db: &PgPool, id: i64, actor: Option<i64>) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE menus SET deleted_by = COALESCE($1, deleted_by), deleted_at = NOW() WHERE id = $2 AND deleted_at IS NULL")
        .bind(actor)
        .bind(id)
        .execute(db)
        .await
        .map(|_| ())
}

pub async fn update_order(db: &PgPool, uuid: &str, order: i64) -> Result<(), sqlx::Error> {
    let Some(u) = parse(uuid) else { return Ok(()) };
    sqlx::query("UPDATE menus SET \"order\" = $1, updated_at = NOW() WHERE uuid = $2 AND deleted_at IS NULL").bind(order).bind(u).execute(db).await.map(|_| ())
}

pub async fn find_section_by_uuid(db: &PgPool, uuid: &str) -> Result<Option<MenuSection>, sqlx::Error> {
    let Some(u) = parse(uuid) else { return Ok(None) };
    sqlx::query_as(&format!("SELECT {SECTION_COLS} FROM menu_sections WHERE uuid = $1 AND deleted_at IS NULL LIMIT 1")).bind(u).fetch_optional(db).await
}

pub async fn create_section(db: &PgPool, name: &str, icon: &str, order: i64, actor: Option<i64>) -> Result<MenuSection, sqlx::Error> {
    sqlx::query_as(&format!(
        "INSERT INTO menu_sections (uuid, name, icon, \"order\", created_by, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, NOW(), NOW()) RETURNING {SECTION_COLS}"
    ))
    .bind(Uuid::new_v4())
    .bind(name)
    .bind(icon)
    .bind(order)
    .bind(actor)
    .fetch_one(db)
    .await
}

pub async fn save_section(db: &PgPool, id: i64, name: &str, icon: &str, order: i64, actor: Option<i64>) -> Result<MenuSection, sqlx::Error> {
    sqlx::query_as(&format!(
        "UPDATE menu_sections SET name = $1, icon = $2, \"order\" = $3, updated_by = $4, updated_at = NOW() WHERE id = $5 RETURNING {SECTION_COLS}"
    ))
    .bind(name)
    .bind(icon)
    .bind(order)
    .bind(actor)
    .bind(id)
    .fetch_one(db)
    .await
}

pub async fn delete_section(db: &PgPool, id: i64, actor: Option<i64>) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE menu_sections SET deleted_by = COALESCE($1, deleted_by), deleted_at = NOW() WHERE id = $2 AND deleted_at IS NULL")
        .bind(actor)
        .bind(id)
        .execute(db)
        .await
        .map(|_| ())
}

pub async fn update_section_order(db: &PgPool, uuid: &str, order: i64) -> Result<(), sqlx::Error> {
    let Some(u) = parse(uuid) else { return Ok(()) };
    sqlx::query("UPDATE menu_sections SET \"order\" = $1, updated_at = NOW() WHERE uuid = $2 AND deleted_at IS NULL").bind(order).bind(u).execute(db).await.map(|_| ())
}
