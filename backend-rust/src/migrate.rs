//! Idempotent schema setup. Table/column/index names match what GORM
//! AutoMigrate produced for the Go backend, so both backends can share one DB.
use sqlx::PgPool;

const AUDIT: &str = "id BIGSERIAL PRIMARY KEY, uuid UUID NOT NULL, created_by BIGINT, updated_by BIGINT, deleted_by BIGINT, \
     created_at TIMESTAMPTZ, updated_at TIMESTAMPTZ, deleted_at TIMESTAMPTZ";

fn tables() -> Vec<String> {
    vec![
        format!(
            "CREATE TABLE IF NOT EXISTS roles ({AUDIT}, name VARCHAR(255) NOT NULL, description TEXT, is_superadmin BOOLEAN DEFAULT FALSE)"
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS users ({AUDIT}, name VARCHAR(255) NOT NULL, email VARCHAR(255) NOT NULL, \
             password VARCHAR(255) NOT NULL, avatar VARCHAR(255), status VARCHAR(20) DEFAULT 'active', \
             last_login_at TIMESTAMPTZ, role_id BIGINT)"
        ),
        "CREATE TABLE IF NOT EXISTS sessions (id BIGSERIAL PRIMARY KEY, uuid UUID, user_id BIGINT, token VARCHAR(255), \
         ip_address VARCHAR(64), user_agent TEXT, expired_at TIMESTAMPTZ, created_at TIMESTAMPTZ)"
            .into(),
        "CREATE TABLE IF NOT EXISTS password_reset_tokens (id BIGSERIAL PRIMARY KEY, email VARCHAR(255), token VARCHAR(255), \
         expired_at TIMESTAMPTZ, used_at TIMESTAMPTZ, created_at TIMESTAMPTZ)"
            .into(),
        "CREATE TABLE IF NOT EXISTS password_histories (id BIGSERIAL PRIMARY KEY, user_id BIGINT, password VARCHAR(255), created_at TIMESTAMPTZ)".into(),
        format!("CREATE TABLE IF NOT EXISTS menu_sections ({AUDIT}, name VARCHAR(255) NOT NULL, icon VARCHAR(100), \"order\" BIGINT DEFAULT 0)"),
        format!(
            "CREATE TABLE IF NOT EXISTS menus ({AUDIT}, menu_section_id BIGINT NOT NULL, name VARCHAR(255) NOT NULL, \
             icon VARCHAR(100), path VARCHAR(255), \"order\" BIGINT DEFAULT 0, is_active BOOLEAN DEFAULT TRUE)"
        ),
        "CREATE TABLE IF NOT EXISTS permissions (id BIGSERIAL PRIMARY KEY, uuid UUID NOT NULL, role_id BIGINT NOT NULL, menu_id BIGINT NOT NULL, \
         can_view BOOLEAN DEFAULT FALSE, can_create BOOLEAN DEFAULT FALSE, can_edit BOOLEAN DEFAULT FALSE, can_delete BOOLEAN DEFAULT FALSE, \
         created_at TIMESTAMPTZ, updated_at TIMESTAMPTZ)"
            .into(),
        "CREATE TABLE IF NOT EXISTS settings (id BIGSERIAL PRIMARY KEY, uuid UUID NOT NULL, key VARCHAR(100) NOT NULL, value TEXT, \
         type VARCHAR(20) DEFAULT 'string', updated_at TIMESTAMPTZ)"
            .into(),
        "CREATE TABLE IF NOT EXISTS activity_logs (id BIGSERIAL PRIMARY KEY, uuid UUID NOT NULL, user_id BIGINT, action VARCHAR(20) NOT NULL, \
         module VARCHAR(100), record_id VARCHAR(100), old_value JSONB, new_value JSONB, ip_address VARCHAR(64), user_agent TEXT, created_at TIMESTAMPTZ)"
            .into(),
        "CREATE TABLE IF NOT EXISTS dev_tickets (id BIGSERIAL PRIMARY KEY, uuid UUID NOT NULL, reported_on TIMESTAMPTZ NOT NULL, \
         platform VARCHAR(60) NOT NULL, role VARCHAR(20) NOT NULL, module VARCHAR(120) NOT NULL, issue TEXT NOT NULL, steps TEXT, expected TEXT, \
         attachments TEXT, priority VARCHAR(10) NOT NULL, category VARCHAR(20) NOT NULL, status VARCHAR(20) NOT NULL, dev_note TEXT, \
         dev_by VARCHAR(100), dev_at TIMESTAMPTZ, reporter_id BIGINT, reporter VARCHAR(255), created_at TIMESTAMPTZ, updated_at TIMESTAMPTZ, deleted_at TIMESTAMPTZ)"
            .into(),
        "CREATE TABLE IF NOT EXISTS dev_ticket_comments (id BIGSERIAL PRIMARY KEY, uuid UUID NOT NULL, ticket_id BIGINT NOT NULL, kind VARCHAR(10) NOT NULL, \
         author VARCHAR(255) NOT NULL, is_claude BOOLEAN NOT NULL DEFAULT FALSE, body TEXT NOT NULL, attachments TEXT, created_at TIMESTAMPTZ)"
            .into(),
        "CREATE TABLE IF NOT EXISTS dev_api_tokens (id BIGSERIAL PRIMARY KEY, uuid UUID NOT NULL, name VARCHAR(100) NOT NULL, token_hash VARCHAR(64) NOT NULL, \
         prefix VARCHAR(16) NOT NULL, created_by VARCHAR(255), last_used_at TIMESTAMPTZ, created_at TIMESTAMPTZ)"
            .into(),
    ]
}

const INDEXES: &[&str] = &[
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_uuid ON users (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_users_deleted_at ON users (deleted_at)",
    "CREATE INDEX IF NOT EXISTS idx_users_role_id ON users (role_id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_roles_uuid ON roles (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_roles_deleted_at ON roles (deleted_at)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_sessions_uuid ON sessions (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_sessions_token ON sessions (token)",
    "CREATE INDEX IF NOT EXISTS idx_password_reset_tokens_email ON password_reset_tokens (email)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_password_reset_tokens_token ON password_reset_tokens (token)",
    "CREATE INDEX IF NOT EXISTS idx_password_histories_user_id ON password_histories (user_id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_menu_sections_uuid ON menu_sections (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_menu_sections_deleted_at ON menu_sections (deleted_at)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_menus_uuid ON menus (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_menus_deleted_at ON menus (deleted_at)",
    "CREATE INDEX IF NOT EXISTS idx_menus_menu_section_id ON menus (menu_section_id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_permissions_uuid ON permissions (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_permissions_role_id ON permissions (role_id)",
    "CREATE INDEX IF NOT EXISTS idx_permissions_menu_id ON permissions (menu_id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_settings_uuid ON settings (uuid)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_settings_key ON settings (key)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_activity_logs_uuid ON activity_logs (uuid)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_dev_tickets_uuid ON dev_tickets (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_dev_tickets_reported_on ON dev_tickets (reported_on)",
    "CREATE INDEX IF NOT EXISTS idx_dev_tickets_platform ON dev_tickets (platform)",
    "CREATE INDEX IF NOT EXISTS idx_dev_tickets_priority ON dev_tickets (priority)",
    "CREATE INDEX IF NOT EXISTS idx_dev_tickets_category ON dev_tickets (category)",
    "CREATE INDEX IF NOT EXISTS idx_dev_tickets_status ON dev_tickets (status)",
    "CREATE INDEX IF NOT EXISTS idx_dev_tickets_deleted_at ON dev_tickets (deleted_at)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_dev_ticket_comments_uuid ON dev_ticket_comments (uuid)",
    "CREATE INDEX IF NOT EXISTS idx_dev_ticket_comments_ticket_id ON dev_ticket_comments (ticket_id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_dev_api_tokens_uuid ON dev_api_tokens (uuid)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_dev_api_tokens_token_hash ON dev_api_tokens (token_hash)",
    // Uniqueness only among non-deleted rows, so a deleted email/name can be reused.
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_active ON users (email) WHERE deleted_at IS NULL",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_roles_name_active ON roles (name) WHERE deleted_at IS NULL",
    // List-endpoint performance indexes.
    "CREATE INDEX IF NOT EXISTS idx_users_created_at_active ON users (created_at DESC) WHERE deleted_at IS NULL",
    "CREATE INDEX IF NOT EXISTS idx_activity_logs_created_at ON activity_logs (created_at DESC)",
    "CREATE INDEX IF NOT EXISTS idx_activity_logs_user_id ON activity_logs (user_id)",
    "CREATE INDEX IF NOT EXISTS idx_activity_logs_module_action ON activity_logs (module, action)",
    "CREATE INDEX IF NOT EXISTS idx_permissions_role_menu ON permissions (role_id, menu_id)",
    "CREATE INDEX IF NOT EXISTS idx_menus_path ON menus (path) WHERE deleted_at IS NULL",
];

const TRIGRAM_INDEXES: &[&str] = &[
    "CREATE INDEX IF NOT EXISTS idx_users_name_trgm ON users USING gin (name gin_trgm_ops)",
    "CREATE INDEX IF NOT EXISTS idx_users_email_trgm ON users USING gin (email gin_trgm_ops)",
    "CREATE INDEX IF NOT EXISTS idx_activity_logs_ip_trgm ON activity_logs USING gin (ip_address gin_trgm_ops)",
];

pub async fn run(db: &PgPool) -> Result<(), sqlx::Error> {
    migrate_ticket_status(db).await?;
    for t in tables() {
        sqlx::query(&t).execute(db).await?;
    }
    sqlx::query(
        "DO $$ BEGIN IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'fk_users_role') THEN \
         ALTER TABLE users ADD CONSTRAINT fk_users_role FOREIGN KEY (role_id) REFERENCES roles(id); END IF; END $$",
    )
    .execute(db)
    .await?;
    for i in INDEXES {
        sqlx::query(i).execute(db).await?;
    }
    // pg_trgm needs privileges; without it search is correct, just slower.
    if let Err(e) = sqlx::query("CREATE EXTENSION IF NOT EXISTS pg_trgm").execute(db).await {
        tracing::warn!("pg_trgm unavailable, search stays unindexed: {e}");
    } else {
        for i in TRIGRAM_INDEXES {
            if let Err(e) = sqlx::query(i).execute(db).await {
                tracing::warn!("trigram index failed ({i}): {e}");
            }
        }
    }
    tracing::info!("migrations applied successfully");
    Ok(())
}

/// Folds the legacy qc_status + dev_status columns into `status` (no-op once dev_status is gone).
async fn migrate_ticket_status(db: &PgPool) -> Result<(), sqlx::Error> {
    let has: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'dev_tickets' AND column_name = 'dev_status')",
    )
    .fetch_one(db)
    .await?;
    if !has {
        return Ok(());
    }
    for stmt in [
        "ALTER TABLE dev_tickets ADD COLUMN IF NOT EXISTS status varchar(20)",
        "UPDATE dev_tickets SET status = CASE
            WHEN qc_status = 'Closed' OR dev_status = 'wont_fix' THEN 'closed'
            WHEN qc_status = 'Reopen' AND dev_status IN ('todo', 'done', 'done_by_claude') THEN 'reopen'
            WHEN dev_status = 'in_progress' THEN 'in_progress'
            WHEN dev_status = 'need_info' THEN 'need_info'
            WHEN dev_status = 'done_by_claude' THEN 'done_dev'
            WHEN dev_status = 'done' THEN 'deployed'
            ELSE 'open' END
            WHERE status IS NULL",
        "ALTER TABLE dev_tickets ALTER COLUMN status SET NOT NULL",
        "ALTER TABLE dev_tickets DROP COLUMN qc_status",
        "ALTER TABLE dev_tickets DROP COLUMN dev_status",
    ] {
        sqlx::query(stmt).execute(db).await?;
    }
    tracing::info!("dev_tickets: merged qc_status + dev_status into status");
    Ok(())
}
