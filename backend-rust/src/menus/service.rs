use std::collections::HashSet;

use chrono::{DateTime, TimeZone, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::model::{Menu, MenuSection, SectionWithMenus};
use super::repository as repo;
use crate::authcache::flush_auth_cache;

#[derive(Debug)]
pub enum MenuError {
    NotFound,
    InvalidSectionRef,
    SectionNotFound,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for MenuError {
    fn from(e: sqlx::Error) -> Self {
        MenuError::Db(e)
    }
}

/// Menus grouped by section. A menu whose section was deleted is surfaced under
/// a synthetic "Uncategorized" group instead of silently disappearing.
pub async fn tree(db: &PgPool, is_active: &str, section_uuid: &str) -> Result<Vec<SectionWithMenus>, sqlx::Error> {
    let sections = repo::list_sections(db).await?;
    let all_menus = repo::list_menus(db, is_active, section_uuid).await?;

    let mut matched: HashSet<i64> = HashSet::with_capacity(all_menus.len());
    let mut result = Vec::with_capacity(sections.len());
    for sec in sections {
        let mut menus = Vec::new();
        for m in &all_menus {
            if m.menu_section_id == sec.id {
                let mut m = m.clone();
                m.menu_section_uuid = sec.uuid.to_string();
                matched.insert(m.id);
                menus.push(m);
            }
        }
        result.push(SectionWithMenus { section: sec, menus });
    }

    let orphaned: Vec<Menu> = all_menus.into_iter().filter(|m| !matched.contains(&m.id)).collect();
    if !orphaned.is_empty() {
        // Zero values, like Go's empty MenuSection{Name, Icon}.
        let zero: Option<DateTime<Utc>> = Utc.with_ymd_and_hms(1, 1, 1, 0, 0, 0).single();
        result.push(SectionWithMenus {
            section: MenuSection { id: 0, uuid: Uuid::nil(), created_at: zero, updated_at: zero, name: "Uncategorized".into(), icon: "FolderOpen".into(), order: 0 },
            menus: orphaned,
        });
    }
    Ok(result)
}

pub async fn get(db: &PgPool, uuid: &str) -> Result<Menu, MenuError> {
    let mut menu = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(MenuError::NotFound)?;
    if let Ok(Some(su)) = repo::section_uuid_by_id(db, menu.menu_section_id).await {
        menu.menu_section_uuid = su;
    }
    Ok(menu)
}

pub struct MenuInput {
    pub menu_section_uuid: String,
    pub name: String,
    pub icon: String,
    pub path: String,
    pub order: i64,
    pub is_active: bool,
    pub actor_id: Option<i64>,
}

pub async fn create(db: &PgPool, input: MenuInput) -> Result<Menu, MenuError> {
    let section_id = repo::section_id_by_uuid(db, &input.menu_section_uuid).await.ok().flatten().ok_or(MenuError::InvalidSectionRef)?;
    let mut menu = repo::create_menu(db, section_id, &input.name, &input.icon, &input.path, input.order, input.actor_id).await?;
    menu.menu_section_uuid = input.menu_section_uuid;
    Ok(menu)
}

pub async fn update(db: &PgPool, uuid: &str, input: MenuInput) -> Result<(Menu, Menu), MenuError> {
    let before = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(MenuError::NotFound)?;
    let mut section_id = before.menu_section_id;
    let mut section_uuid = String::new();
    if !input.menu_section_uuid.is_empty() {
        section_id = repo::section_id_by_uuid(db, &input.menu_section_uuid).await.ok().flatten().ok_or(MenuError::InvalidSectionRef)?;
        section_uuid = input.menu_section_uuid.clone();
    }
    let mut after = repo::save_menu(db, before.id, section_id, &input.name, &input.icon, &input.path, input.order, input.is_active, input.actor_id).await?;
    after.menu_section_uuid = section_uuid;
    // Permission checks join on menus.path, which is cached per user.
    flush_auth_cache();
    Ok((before, after))
}

pub async fn delete(db: &PgPool, uuid: &str, actor: Option<i64>) -> Result<Menu, MenuError> {
    let menu = repo::find_by_uuid(db, uuid).await.ok().flatten().ok_or(MenuError::NotFound)?;
    repo::delete_menu(db, menu.id, actor).await?;
    flush_auth_cache();
    Ok(menu)
}

pub struct ReorderItem {
    pub uuid: String,
    pub order: i64,
}

pub async fn reorder(db: &PgPool, items: &[ReorderItem]) {
    for i in items {
        let _ = repo::update_order(db, &i.uuid, i.order).await;
    }
}

// ---- sections ----

pub async fn list_sections(db: &PgPool) -> Result<Vec<MenuSection>, sqlx::Error> {
    repo::list_sections(db).await
}

pub async fn get_section(db: &PgPool, uuid: &str) -> Result<MenuSection, MenuError> {
    repo::find_section_by_uuid(db, uuid).await.ok().flatten().ok_or(MenuError::SectionNotFound)
}

pub struct SectionInput {
    pub name: String,
    pub icon: String,
    pub order: i64,
    pub actor_id: Option<i64>,
}

pub async fn create_section(db: &PgPool, input: SectionInput) -> Result<MenuSection, sqlx::Error> {
    repo::create_section(db, &input.name, &input.icon, input.order, input.actor_id).await
}

pub async fn update_section(db: &PgPool, uuid: &str, input: SectionInput) -> Result<(MenuSection, MenuSection), MenuError> {
    let before = repo::find_section_by_uuid(db, uuid).await.ok().flatten().ok_or(MenuError::SectionNotFound)?;
    let after = repo::save_section(db, before.id, &input.name, &input.icon, input.order, input.actor_id).await?;
    Ok((before, after))
}

pub async fn delete_section(db: &PgPool, uuid: &str, actor: Option<i64>) -> Result<MenuSection, MenuError> {
    let section = repo::find_section_by_uuid(db, uuid).await.ok().flatten().ok_or(MenuError::SectionNotFound)?;
    repo::delete_section(db, section.id, actor).await?;
    Ok(section)
}

pub async fn reorder_sections(db: &PgPool, items: &[ReorderItem]) {
    for i in items {
        let _ = repo::update_section_order(db, &i.uuid, i.order).await;
    }
}
