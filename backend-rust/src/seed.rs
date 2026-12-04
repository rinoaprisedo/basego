//! Idempotent default data: superadmin role/user, menus, permissions, settings.
use rand::RngCore;
use sqlx::PgPool;
use uuid::Uuid;

use crate::utils::validate_password_policy;

struct MenuDef {
    name: &'static str,
    icon: &'static str,
    path: &'static str,
}

struct SectionDef {
    name: &'static str,
    icon: &'static str,
    order: i64,
    menus: &'static [MenuDef],
}

const SECTIONS: &[SectionDef] = &[
    SectionDef { name: "Dashboard", icon: "LayoutDashboard", order: 1, menus: &[MenuDef { name: "Dashboard", icon: "LayoutDashboard", path: "/" }] },
    SectionDef {
        name: "User Management",
        icon: "Users",
        order: 2,
        menus: &[MenuDef { name: "Users", icon: "User", path: "users" }, MenuDef { name: "Roles", icon: "Shield", path: "roles" }],
    },
    SectionDef {
        name: "System",
        icon: "Settings",
        order: 3,
        menus: &[
            MenuDef { name: "Menus", icon: "Menu", path: "menus" },
            MenuDef { name: "Settings", icon: "Settings", path: "settings" },
            MenuDef { name: "Activity Logs", icon: "History", path: "activity-logs" },
        ],
    },
    SectionDef { name: "Development", icon: "Code", order: 4, menus: &[MenuDef { name: "Dev Tickets", icon: "Ticket", path: "dev-tickets" }] },
];

/// (key, value, type)
const SETTINGS: &[(&str, &str, &str)] = &[
    ("app_name", "BaseGO", "string"),
    ("app_logo", "", "file"),
    ("app_favicon", "", "file"),
    ("primary_color", "#5f9d0b", "string"),
    ("sidebar_color", "#161a19", "string"),
    ("primary_color_dark", "#c6f24e", "string"),
    ("sidebar_color_dark", "#161a19", "string"),
    ("maintenance_mode", "false", "boolean"),
];

pub async fn run(db: &PgPool) -> Result<(), sqlx::Error> {
    let role_id = seed_superadmin_role(db).await?;
    seed_superadmin_user(db, role_id).await?;
    let menu_ids = seed_menus(db).await?;
    seed_permissions(db, role_id, &menu_ids).await?;
    seed_settings(db).await?;
    tracing::info!("seed completed successfully");
    Ok(())
}

async fn seed_superadmin_role(db: &PgPool) -> Result<i64, sqlx::Error> {
    if let Some(id) = sqlx::query_scalar::<_, i64>("SELECT id FROM roles WHERE name = 'Superadmin' AND deleted_at IS NULL LIMIT 1").fetch_optional(db).await? {
        return Ok(id);
    }
    sqlx::query_scalar(
        "INSERT INTO roles (uuid, name, description, is_superadmin, created_at, updated_at) \
         VALUES ($1, 'Superadmin', 'Full system access. Cannot be deleted or demoted.', TRUE, NOW(), NOW()) RETURNING id",
    )
    .bind(Uuid::new_v4())
    .fetch_one(db)
    .await
}

async fn seed_superadmin_user(db: &PgPool, role_id: i64) -> Result<(), sqlx::Error> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE email = 'admin@example.com' AND deleted_at IS NULL)").fetch_one(db).await?;
    if exists {
        return Ok(());
    }
    // No hardcoded default credential: use SEED_ADMIN_PASSWORD, or a random one printed once.
    let (password, generated) = match std::env::var("SEED_ADMIN_PASSWORD") {
        Ok(p) if !p.is_empty() => {
            if let Err(e) = validate_password_policy(&p) {
                tracing::error!("SEED_ADMIN_PASSWORD rejected: {e}");
                std::process::exit(1);
            }
            (p, false)
        }
        _ => (generate_password(), true),
    };
    let pw = password.clone();
    let hashed = tokio::task::spawn_blocking(move || bcrypt::hash(pw, 12)).await.expect("bcrypt task").expect("failed to hash superadmin password");
    sqlx::query(
        "INSERT INTO users (uuid, name, email, password, status, role_id, created_at, updated_at) \
         VALUES ($1, 'Super Admin', 'admin@example.com', $2, 'active', $3, NOW(), NOW())",
    )
    .bind(Uuid::new_v4())
    .bind(hashed)
    .bind(role_id)
    .execute(db)
    .await?;
    if generated {
        tracing::info!("seeded superadmin admin@example.com with generated password: {password} (shown once — change it after first login)");
    }
    Ok(())
}

/// Random password satisfying the policy (upper, digit, symbol, 24 chars).
fn generate_password() -> String {
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    format!("Aa1!{}", &hex::encode(b)[..20])
}

async fn seed_menus(db: &PgPool) -> Result<Vec<i64>, sqlx::Error> {
    remove_merged_menus(db).await?;
    let mut ids = Vec::new();
    for s in SECTIONS {
        let section_id: i64 = match sqlx::query_scalar("SELECT id FROM menu_sections WHERE name = $1 AND deleted_at IS NULL LIMIT 1").bind(s.name).fetch_optional(db).await? {
            Some(id) => id,
            None => {
                sqlx::query_scalar(
                    "INSERT INTO menu_sections (uuid, name, icon, \"order\", created_at, updated_at) VALUES ($1, $2, $3, $4, NOW(), NOW()) RETURNING id",
                )
                .bind(Uuid::new_v4())
                .bind(s.name)
                .bind(s.icon)
                .bind(s.order)
                .fetch_one(db)
                .await?
            }
        };
        for (i, m) in s.menus.iter().enumerate() {
            let id: i64 = match sqlx::query_scalar("SELECT id FROM menus WHERE path = $1 AND deleted_at IS NULL LIMIT 1").bind(m.path).fetch_optional(db).await? {
                Some(id) => id,
                None => {
                    sqlx::query_scalar(
                        "INSERT INTO menus (uuid, menu_section_id, name, icon, path, \"order\", is_active, created_at, updated_at) \
                         VALUES ($1, $2, $3, $4, $5, $6, TRUE, NOW(), NOW()) RETURNING id",
                    )
                    .bind(Uuid::new_v4())
                    .bind(section_id)
                    .bind(m.name)
                    .bind(m.icon)
                    .bind(m.path)
                    .bind((i + 1) as i64)
                    .fetch_one(db)
                    .await?
                }
            };
            ids.push(id);
        }
    }
    Ok(ids)
}

async fn seed_permissions(db: &PgPool, role_id: i64, menu_ids: &[i64]) -> Result<(), sqlx::Error> {
    for &menu_id in menu_ids {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM permissions WHERE role_id = $1 AND menu_id = $2)").bind(role_id).bind(menu_id).fetch_one(db).await?;
        if !exists {
            sqlx::query(
                "INSERT INTO permissions (uuid, role_id, menu_id, can_view, can_create, can_edit, can_delete, created_at, updated_at) \
                 VALUES ($1, $2, $3, TRUE, TRUE, TRUE, TRUE, NOW(), NOW())",
            )
            .bind(Uuid::new_v4())
            .bind(role_id)
            .bind(menu_id)
            .execute(db)
            .await?;
        }
    }
    Ok(())
}

async fn seed_settings(db: &PgPool) -> Result<(), sqlx::Error> {
    for (key, value, ty) in SETTINGS {
        sqlx::query("INSERT INTO settings (uuid, key, value, type, updated_at) VALUES ($1, $2, $3, $4, NOW()) ON CONFLICT (key) DO NOTHING")
            .bind(Uuid::new_v4())
            .bind(key)
            .bind(value)
            .bind(ty)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Drops the standalone "menu-sections" menu (now a tab of Menus) and its permission rows.
async fn remove_merged_menus(db: &PgPool) -> Result<(), sqlx::Error> {
    let Some(old) = sqlx::query_scalar::<_, i64>("SELECT id FROM menus WHERE path = 'menu-sections' AND deleted_at IS NULL LIMIT 1").fetch_optional(db).await? else {
        return Ok(());
    };
    sqlx::query("DELETE FROM permissions WHERE menu_id = $1").bind(old).execute(db).await?;
    sqlx::query("UPDATE menus SET deleted_at = NOW() WHERE id = $1").bind(old).execute(db).await?;
    Ok(())
}
