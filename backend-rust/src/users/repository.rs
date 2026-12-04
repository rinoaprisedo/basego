use sqlx::postgres::Postgres;
use sqlx::{PgPool, QueryBuilder};
use uuid::Uuid;

use super::model::{user_from_row, RoleBrief, User, USER_COLS, USER_FROM};
use crate::response::Pagination;

/// All SQL for the users module.
pub struct Repository {
    pub db: PgPool,
}

fn push_filters(qb: &mut QueryBuilder<'_, Postgres>, search: &str, status: &str, role_uuid: &str) {
    qb.push(" WHERE users.deleted_at IS NULL");
    if !search.is_empty() {
        let like = format!("%{search}%");
        qb.push(" AND (users.name ILIKE ").push_bind(like.clone()).push(" OR users.email ILIKE ").push_bind(like).push(")");
    }
    if !status.is_empty() {
        qb.push(" AND users.status = ").push_bind(status.to_string());
    }
    if !role_uuid.is_empty() {
        // An unparsable UUID can't match any role.
        qb.push(" AND roles.uuid = ").push_bind(Uuid::parse_str(role_uuid).unwrap_or(Uuid::nil()));
    }
}

/// `sort_by` already matched the identifier whitelist; bare names are qualified so the roles join can't make them ambiguous.
fn order_column(sort_by: &str) -> String {
    if sort_by.contains('.') { sort_by.to_string() } else { format!("users.{sort_by}") }
}

impl Repository {
    pub async fn list(&self, p: &Pagination, status: &str, role_uuid: &str) -> Result<(Vec<User>, i64), sqlx::Error> {
        let mut c = QueryBuilder::<Postgres>::new(format!("SELECT COUNT(*) {USER_FROM}"));
        push_filters(&mut c, &p.search, status, role_uuid);
        let total: i64 = c.build_query_scalar().fetch_one(&self.db).await?;

        let mut q = QueryBuilder::<Postgres>::new(format!("SELECT {USER_COLS} {USER_FROM}"));
        push_filters(&mut q, &p.search, status, role_uuid);
        q.push(format!(" ORDER BY {} {}", order_column(&p.sort_by), p.sort_dir));
        q.push(" OFFSET ").push_bind(p.offset).push(" LIMIT ").push_bind(p.limit);
        let rows = q.build().fetch_all(&self.db).await?;
        let list = rows.iter().map(user_from_row).collect::<Result<Vec<_>, _>>()?;
        Ok((list, total))
    }

    /// Every user matching the filters, unpaginated, for export.
    pub async fn list_all(&self, search: &str, status: &str, role_uuid: &str) -> Result<Vec<User>, sqlx::Error> {
        let mut q = QueryBuilder::<Postgres>::new(format!("SELECT {USER_COLS} {USER_FROM}"));
        push_filters(&mut q, search, status, role_uuid);
        q.push(" ORDER BY users.created_at DESC");
        let rows = q.build().fetch_all(&self.db).await?;
        rows.iter().map(user_from_row).collect()
    }

    pub async fn find_by_uuid(&self, uuid_str: &str) -> Result<Option<User>, sqlx::Error> {
        let Ok(id) = Uuid::parse_str(uuid_str) else { return Ok(None) };
        let sql = format!("SELECT {USER_COLS} {USER_FROM} WHERE users.uuid = $1 AND users.deleted_at IS NULL LIMIT 1");
        match sqlx::query(&sql).bind(id).fetch_optional(&self.db).await? {
            Some(r) => Ok(Some(user_from_row(&r)?)),
            None => Ok(None),
        }
    }

    /// Inserts the user (without role) and returns it with its generated id/uuid.
    pub async fn create(&self, name: &str, email: &str, password_hash: &str, status: &str, created_by: Option<i64>) -> Result<User, sqlx::Error> {
        let sql = format!(
            "WITH ins AS (INSERT INTO users (uuid, name, email, password, status, created_by, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW()) RETURNING *) \
             SELECT {} FROM ins AS users LEFT JOIN roles ON roles.id = users.role_id AND roles.deleted_at IS NULL",
            USER_COLS
        );
        let row = sqlx::query(&sql)
            .bind(Uuid::new_v4())
            .bind(name)
            .bind(email)
            .bind(password_hash)
            .bind(status)
            .bind(created_by)
            .fetch_one(&self.db)
            .await?;
        user_from_row(&row)
    }

    /// Writes the editable columns (like GORM Save).
    pub async fn save(&self, u: &User, updated_by: Option<i64>) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE users SET name = $1, email = $2, password = $3, status = $4, updated_by = $5, updated_at = NOW() WHERE id = $6")
            .bind(&u.name)
            .bind(&u.email)
            .bind(&u.password)
            .bind(&u.status)
            .bind(updated_by)
            .bind(u.id)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    pub async fn set_avatar(&self, id: i64, path: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE users SET avatar = $1, updated_at = NOW() WHERE id = $2").bind(path).bind(id).execute(&self.db).await.map(|_| ())
    }

    pub async fn set_status(&self, id: i64, status: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE users SET status = $1, updated_at = NOW() WHERE id = $2").bind(status).bind(id).execute(&self.db).await.map(|_| ())
    }

    pub async fn delete(&self, id: i64, actor_id: Option<i64>) -> Result<(), sqlx::Error> {
        if let Some(a) = actor_id {
            let _ = sqlx::query("UPDATE users SET deleted_by = $1 WHERE id = $2").bind(a).bind(id).execute(&self.db).await;
        }
        sqlx::query("UPDATE users SET deleted_at = NOW() WHERE id = $1 AND deleted_at IS NULL").bind(id).execute(&self.db).await.map(|_| ())
    }

    /// Resolves a role UUID and assigns it; empty clears the role. Unknown UUID = Ok(false), nothing changed.
    pub async fn set_role(&self, user_id: i64, role_uuid: &str) -> Result<bool, sqlx::Error> {
        if role_uuid.is_empty() {
            sqlx::query("UPDATE users SET role_id = NULL, updated_at = NOW() WHERE id = $1").bind(user_id).execute(&self.db).await?;
            return Ok(true);
        }
        let Ok(rid) = Uuid::parse_str(role_uuid) else { return Ok(false) };
        let role: Option<i64> = sqlx::query_scalar("SELECT id FROM roles WHERE uuid = $1 AND deleted_at IS NULL LIMIT 1").bind(rid).fetch_optional(&self.db).await?;
        match role {
            Some(id) => {
                sqlx::query("UPDATE users SET role_id = $1, updated_at = NOW() WHERE id = $2").bind(id).bind(user_id).execute(&self.db).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn role_is_superadmin(&self, role_uuid: &str) -> bool {
        let Ok(rid) = Uuid::parse_str(role_uuid) else { return false };
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM roles WHERE uuid = $1 AND is_superadmin = TRUE AND deleted_at IS NULL")
            .bind(rid)
            .fetch_one(&self.db)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    pub async fn delete_all_sessions(&self, user_id: i64) {
        let _ = sqlx::query("DELETE FROM sessions WHERE user_id = $1").bind(user_id).execute(&self.db).await;
    }

    /// All non-deleted roles (import name lookup).
    pub async fn all_roles(&self) -> Result<Vec<RoleBrief>, sqlx::Error> {
        let rows: Vec<(i64, uuid::Uuid, String, bool)> =
            sqlx::query_as("SELECT id, uuid, name, COALESCE(is_superadmin, FALSE) FROM roles WHERE deleted_at IS NULL").fetch_all(&self.db).await?;
        Ok(rows
            .into_iter()
            .map(|(id, uuid, name, is_superadmin)| RoleBrief { id, uuid, created_at: None, updated_at: None, name, description: String::new(), is_superadmin })
            .collect())
    }

    /// Users whose lower(email) is in `emails`, with roles.
    pub async fn users_by_emails(&self, emails: &[String]) -> Result<Vec<User>, sqlx::Error> {
        let sql = format!("SELECT {USER_COLS} {USER_FROM} WHERE users.deleted_at IS NULL AND lower(users.email) = ANY($1)");
        let rows = sqlx::query(&sql).bind(emails).fetch_all(&self.db).await?;
        rows.iter().map(user_from_row).collect()
    }
}
