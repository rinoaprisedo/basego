use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MenuSection {
    #[serde(skip)]
    pub id: i64,
    pub uuid: Uuid,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: String,
    pub icon: String,
    pub order: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Menu {
    #[serde(skip)]
    pub id: i64,
    #[serde(skip)]
    pub menu_section_id: i64,
    pub uuid: Uuid,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub name: String,
    pub icon: String,
    pub path: String,
    pub order: i64,
    pub is_active: bool,
    /// Filled by the service (not a column).
    #[sqlx(skip)]
    pub menu_section_uuid: String,
}

/// A section with its menus, as returned by GET /menus.
#[derive(Debug, Serialize)]
pub struct SectionWithMenus {
    #[serde(flatten)]
    pub section: MenuSection,
    pub menus: Vec<Menu>,
}
