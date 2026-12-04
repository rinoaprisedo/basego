use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction};
use uuid::Uuid;

use super::model::*;
use crate::response::{ApiError, Pagination};
use crate::storage::LocalStorage;

pub const ATTACHMENT_FOLDER: &str = "dev_tickets";
const MAX_ATTACHMENTS: usize = 10;

pub fn wib() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).unwrap()
}

/// Validation failures are 400s with the message shown to the user; DB errors are 500s.
#[derive(Debug)]
pub enum SvcErr {
    Invalid(String),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for SvcErr {
    fn from(e: sqlx::Error) -> Self {
        SvcErr::Db(e)
    }
}

impl SvcErr {
    /// `respondErr`: validation message as 400, anything else the fallback as 500.
    pub fn into_api(self, fallback: &str) -> ApiError {
        match self {
            SvcErr::Invalid(m) => ApiError::bad_request(m),
            SvcErr::Db(e) => {
                tracing::error!("dev_tickets: {e}");
                ApiError::internal(fallback)
            }
        }
    }
}

fn invalid<T>(msg: impl Into<String>) -> Result<T, SvcErr> {
    Err(SvcErr::Invalid(msg.into()))
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct TicketInput {
    /// RFC 3339 or YYYY-MM-DD HH:mm, empty = now
    pub reported_on: String,
    pub platform: String,
    pub role: String,
    pub module: String,
    pub issue: String,
    pub steps: String,
    pub expected: String,
    pub attachments: Option<Vec<String>>,
    pub priority: String,
    pub category: String,
    pub status: String,
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

fn valid_attachment(p: &str) -> bool {
    p.starts_with(&format!("{ATTACHMENT_FOLDER}/")) && !p.contains("..")
}

impl TicketInput {
    pub fn normalize(&mut self) -> Result<(), SvcErr> {
        self.role = self.role.trim().to_string();
        self.module = self.module.trim().to_string();
        self.issue = self.issue.trim().to_string();
        self.steps = self.steps.trim().to_string();
        self.expected = self.expected.trim().to_string();
        if self.status.is_empty() {
            self.status = STATUS_OPEN.to_string();
        }
        let (platform, ok) = normalize_platforms(&self.platform);
        self.platform = platform;
        let atts = self.attachments.as_deref().unwrap_or(&[]);
        if !ok {
            return invalid(format!("Platform wajib diisi, pilih dari: {}", PLATFORMS.join(", ")));
        } else if !self.role.is_empty() && !contains(ROLES, &self.role) {
            return invalid(format!("Role harus salah satu dari: {}", ROLES.join(", ")));
        } else if self.module.is_empty() || chars(&self.module) > 120 {
            return invalid("Modul wajib diisi (maks 120 karakter)");
        } else if self.issue.is_empty() || chars(&self.issue) > 5000 {
            return invalid("Issue wajib diisi (maks 5000 karakter)");
        } else if chars(&self.steps) > 5000 || chars(&self.expected) > 5000 {
            return invalid("Langkah / hasil yang diharapkan maks 5000 karakter");
        } else if !contains(PRIORITIES, &self.priority) {
            return invalid(format!("Priority harus salah satu dari: {}", PRIORITIES.join(", ")));
        } else if !contains(CATEGORIES, &self.category) {
            return invalid(format!("Category harus salah satu dari: {}", CATEGORIES.join(", ")));
        } else if !contains(STATUSES, &self.status) {
            return invalid("Status tidak dikenal");
        } else if atts.len() > MAX_ATTACHMENTS {
            return invalid(format!("Maksimal {MAX_ATTACHMENTS} lampiran"));
        }
        // Only files uploaded through this module may be attached, so a ticket
        // can't be used to expose another private file via /files.
        if atts.iter().any(|p| !valid_attachment(p)) {
            return invalid("Lampiran tidak valid");
        }
        if self.attachments.is_none() {
            self.attachments = Some(vec![]);
        }
        Ok(())
    }

    fn reported_on(&self) -> Result<DateTime<Utc>, SvcErr> {
        if self.reported_on.trim().is_empty() {
            return Ok(Utc::now());
        }
        match parse_date(&self.reported_on) {
            Some(d) => Ok(d),
            None => invalid("Tanggal & jam tidak valid (YYYY-MM-DD HH:mm)"),
        }
    }
}

/// "ios,Android" → "Android, iOS": known names only, deduplicated, in PLATFORMS order.
pub fn normalize_platforms(raw: &str) -> (String, bool) {
    let mut picked: Vec<&str> = vec![];
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut found = false;
        for p in PLATFORMS {
            if p.eq_ignore_ascii_case(part) {
                picked.push(p);
                found = true;
            }
        }
        if !found {
            return (String::new(), false);
        }
    }
    let out: Vec<&str> = PLATFORMS.iter().copied().filter(|p| picked.contains(p)).collect();
    (out.join(", "), !out.is_empty())
}

/// RFC 3339, local date-times and the dd/mm/yyyy [HH:mm] the QC sheets use.
/// Values without a zone are read as WIB; a date alone means 00:00.
pub fn parse_date(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    for layout in ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M", "%d/%m/%Y %H:%M"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, layout) {
            return wib().from_local_datetime(&n).single().map(|d| d.with_timezone(&Utc));
        }
    }
    for layout in ["%Y-%m-%d", "%d/%m/%Y", "%d-%m-%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, layout) {
            let n = d.and_hms_opt(0, 0, 0)?;
            return wib().from_local_datetime(&n).single().map(|d| d.with_timezone(&Utc));
        }
    }
    None
}

#[derive(Default, Debug)]
pub struct ListFilter {
    pub platform: String,
    pub role: String,
    pub priority: String,
    pub category: String,
    pub status: Vec<String>,
    pub module: String,
}

fn sort_expr(by: &str) -> &'static str {
    match by {
        "reported_on" => "reported_on",
        "module" => "module",
        "updated_at" => "updated_at",
        "priority" => "CASE priority WHEN 'Critical' THEN 4 WHEN 'High' THEN 3 WHEN 'Medium' THEN 2 ELSE 1 END",
        _ => "id", // "number" and anything unknown
    }
}

/// Reads "12", "#12" or "T-12" as a ticket number.
pub fn ticket_number(s: &str) -> Option<i64> {
    let up = s.trim().to_uppercase();
    let s = up.strip_prefix("T-").unwrap_or(&up);
    let s = s.strip_prefix('#').unwrap_or(s).trim();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = s.parse().ok()?;
    if n.to_string() != s {
        return None;
    }
    i64::try_from(n).ok()
}

fn push_filters<'a>(qb: &mut QueryBuilder<'a, Postgres>, p: &'a Pagination, f: &'a ListFilter) {
    qb.push(" WHERE deleted_at IS NULL");
    if !f.platform.is_empty() {
        qb.push(" AND ").push_bind(&f.platform).push(" = ANY(string_to_array(platform, ', '))");
    }
    for (col, v) in [("role", &f.role), ("priority", &f.priority), ("category", &f.category), ("module", &f.module)] {
        if !v.is_empty() {
            qb.push(format!(" AND {col} = ")).push_bind(v);
        }
    }
    if !f.status.is_empty() {
        qb.push(" AND status = ANY(").push_bind(&f.status[..]).push(")");
    }
    let t = p.search.trim();
    if !t.is_empty() {
        if let Some(n) = ticket_number(t) {
            qb.push(" AND id = ").push_bind(n);
        } else {
            let like = format!("%{}%", t.replace('%', "\\%").replace('_', "\\_"));
            qb.push(" AND concat_ws(' ', module, issue, steps, expected, dev_note, reporter) ILIKE ").push_bind(like);
        }
    }
}

pub async fn list(db: &PgPool, p: &Pagination, f: &ListFilter) -> Result<(Vec<Ticket>, i64), sqlx::Error> {
    let mut cq = QueryBuilder::new("SELECT COUNT(*) FROM dev_tickets");
    push_filters(&mut cq, p, f);
    let total: i64 = cq.build_query_scalar().fetch_one(db).await?;

    let dir = if p.sort_dir == "asc" { "ASC" } else { "DESC" };
    let mut q = QueryBuilder::new(format!("SELECT {TICKET_COLS} FROM dev_tickets"));
    push_filters(&mut q, p, f);
    q.push(format!(" ORDER BY {} {dir}, id DESC LIMIT ", sort_expr(&p.sort_by))).push_bind(p.limit).push(" OFFSET ").push_bind(p.offset);
    let list = q.build_query_as::<Ticket>().fetch_all(db).await?;
    Ok((list, total))
}

#[derive(Serialize, Debug)]
pub struct Counts {
    pub total: i64,
    pub status: HashMap<String, i64>,
    /// High/Critical not finished yet
    pub open_high: i64,
}

pub async fn counts(db: &PgPool) -> Result<Counts, sqlx::Error> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT status, count(*) FROM dev_tickets WHERE deleted_at IS NULL GROUP BY status").fetch_all(db).await?;
    let mut c = Counts { total: 0, status: HashMap::new(), open_high: 0 };
    for (k, n) in rows {
        c.status.insert(k, n);
        c.total += n;
    }
    c.open_high = sqlx::query_scalar(
        "SELECT count(*) FROM dev_tickets WHERE deleted_at IS NULL AND priority = ANY($1) AND status <> ALL($2)",
    )
    .bind(&["High", "Critical"][..])
    .bind(&[STATUS_DONE_DEV, STATUS_DEPLOYED, STATUS_CLOSED][..])
    .fetch_one(db)
    .await?;
    Ok(c)
}

pub async fn modules(db: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT DISTINCT module FROM dev_tickets WHERE deleted_at IS NULL ORDER BY module").fetch_all(db).await
}

pub async fn find(db: &PgPool, number: i64) -> Result<Option<Ticket>, sqlx::Error> {
    sqlx::query_as(&format!("SELECT {TICKET_COLS} FROM dev_tickets WHERE id = $1 AND deleted_at IS NULL")).bind(number).fetch_optional(db).await
}

pub async fn comments(db: &PgPool, ticket_id: i64) -> Result<Vec<Comment>, sqlx::Error> {
    sqlx::query_as(&format!("SELECT {COMMENT_COLS} FROM dev_ticket_comments WHERE ticket_id = $1 ORDER BY created_at ASC, id ASC"))
        .bind(ticket_id)
        .fetch_all(db)
        .await
}

async fn insert_ticket(tx: &mut Transaction<'_, Postgres>, t: &mut Ticket) -> Result<(), sqlx::Error> {
    let now = Utc::now();
    let (id, uuid): (i64, Uuid) = sqlx::query_as(
        "INSERT INTO dev_tickets (uuid, reported_on, platform, role, module, issue, steps, expected, attachments, priority, category, status, \
         dev_note, dev_by, dev_at, reporter_id, reporter, created_at, updated_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$18) RETURNING id, uuid",
    )
    .bind(Uuid::new_v4())
    .bind(t.reported_on)
    .bind(&t.platform)
    .bind(&t.role)
    .bind(&t.module)
    .bind(&t.issue)
    .bind(&t.steps)
    .bind(&t.expected)
    .bind(encode_list(&t.attachments))
    .bind(&t.priority)
    .bind(&t.category)
    .bind(&t.status)
    .bind(&t.dev_note)
    .bind(&t.dev_by)
    .bind(t.dev_at)
    .bind(t.reporter_id)
    .bind(&t.reporter)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    t.id = id;
    t.uuid = uuid;
    t.created_at = now;
    t.updated_at = now;
    Ok(())
}

fn ticket_from_input(in_: &TicketInput, day: DateTime<Utc>, reporter_id: Option<i64>, reporter: &str) -> Ticket {
    let now = Utc::now();
    Ticket {
        id: 0,
        uuid: Uuid::nil(),
        reported_on: day,
        platform: in_.platform.clone(),
        role: in_.role.clone(),
        module: in_.module.clone(),
        issue: in_.issue.clone(),
        steps: in_.steps.clone(),
        expected: in_.expected.clone(),
        attachments: in_.attachments.clone(),
        priority: in_.priority.clone(),
        category: in_.category.clone(),
        status: in_.status.clone(),
        dev_note: String::new(),
        dev_by: String::new(),
        dev_at: None,
        reporter_id,
        reporter: reporter.to_string(),
        created_at: now,
        updated_at: now,
    }
}

pub async fn create(db: &PgPool, mut in_: TicketInput, reporter_id: Option<i64>, reporter: &str) -> Result<Ticket, SvcErr> {
    in_.normalize()?;
    let day = in_.reported_on()?;
    let mut t = ticket_from_input(&in_, day, reporter_id, reporter);
    let mut tx = db.begin().await?;
    insert_ticket(&mut tx, &mut t).await?;
    tx.commit().await?;
    Ok(t)
}

async fn save_ticket(tx: &mut Transaction<'_, Postgres>, t: &mut Ticket) -> Result<(), sqlx::Error> {
    t.updated_at = Utc::now();
    sqlx::query(
        "UPDATE dev_tickets SET reported_on=$1, platform=$2, role=$3, module=$4, issue=$5, steps=$6, expected=$7, attachments=$8, priority=$9, \
         category=$10, status=$11, dev_note=$12, dev_by=$13, dev_at=$14, updated_at=$15 WHERE id=$16",
    )
    .bind(t.reported_on)
    .bind(&t.platform)
    .bind(&t.role)
    .bind(&t.module)
    .bind(&t.issue)
    .bind(&t.steps)
    .bind(&t.expected)
    .bind(encode_list(&t.attachments))
    .bind(&t.priority)
    .bind(&t.category)
    .bind(&t.status)
    .bind(&t.dev_note)
    .bind(&t.dev_by)
    .bind(t.dev_at)
    .bind(t.updated_at)
    .bind(t.id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn insert_comment(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: i64,
    kind: &str,
    author: &str,
    is_claude: bool,
    body: &str,
    attachments: Option<Vec<String>>,
) -> Result<Comment, sqlx::Error> {
    let now = Utc::now();
    let uuid = Uuid::new_v4();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO dev_ticket_comments (uuid, ticket_id, kind, author, is_claude, body, attachments, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",
    )
    .bind(uuid)
    .bind(ticket_id)
    .bind(kind)
    .bind(author)
    .bind(is_claude)
    .bind(body)
    .bind(encode_list(&attachments))
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    Ok(Comment { id, uuid, ticket_id, kind: kind.into(), author: author.into(), is_claude, body: body.into(), attachments, created_at: now })
}

async fn apply_status(tx: &mut Transaction<'_, Postgres>, t: &mut Ticket, status: &str, note: &str, author: &str, is_claude: bool) -> Result<(), sqlx::Error> {
    let mut lines: Vec<String> = vec![];
    if status != t.status {
        lines.push(format!("Status: {} → {}", status_label(&t.status), status_label(status)));
        t.status = status.to_string();
        t.dev_by = author.to_string();
        t.dev_at = Some(Utc::now());
    }
    if !note.is_empty() {
        t.dev_note = note.to_string();
    }
    if !lines.is_empty() {
        insert_comment(tx, t.id, "status", author, is_claude, &lines.join("\n"), None).await?;
    }
    if !note.is_empty() {
        insert_comment(tx, t.id, "comment", author, is_claude, note, None).await?;
    }
    Ok(())
}

/// Edits the ticket fields; status changes are written to the timeline too.
/// Returns (before, after).
pub async fn update(db: &PgPool, store: &LocalStorage, t: Ticket, mut in_: TicketInput, author: &str) -> Result<(Ticket, Ticket), SvcErr> {
    in_.normalize()?;
    let day = in_.reported_on()?;
    let before = t.clone();
    let new_atts = in_.attachments.clone().unwrap_or_default();
    let removed: Vec<String> = t.attachments.clone().unwrap_or_default().into_iter().filter(|p| !new_atts.contains(p)).collect();
    let mut t = t;
    let mut tx = db.begin().await?;
    t.reported_on = day;
    t.platform = in_.platform;
    t.role = in_.role;
    t.module = in_.module;
    t.issue = in_.issue;
    t.steps = in_.steps;
    t.expected = in_.expected;
    t.attachments = in_.attachments;
    t.priority = in_.priority;
    t.category = in_.category;
    apply_status(&mut tx, &mut t, &in_.status, "", author, false).await?;
    save_ticket(&mut tx, &mut t).await?;
    tx.commit().await?;
    for p in removed {
        let _ = store.delete(&p).await;
    }
    Ok((before, t))
}

/// Changes the ticket status (empty = unchanged) and records a timeline entry;
/// `note` is kept as the latest development note. Returns (before, after).
pub async fn set_status(db: &PgPool, t: Ticket, status: &str, note: &str, author: &str, is_claude: bool) -> Result<(Ticket, Ticket), SvcErr> {
    if !status.is_empty() && !contains(STATUSES, status) {
        return invalid("Status tidak dikenal");
    }
    if is_claude && !status.is_empty() && !contains(CLAUDE_STATUSES, status) {
        return invalid(format!("Claude hanya boleh set status: {}", CLAUDE_STATUSES.join(", ")));
    }
    let note = note.trim();
    if chars(note) > 20000 {
        return invalid("Catatan maks 20000 karakter");
    }
    let before = t.clone();
    let mut t = t;
    let status = if status.is_empty() { t.status.clone() } else { status.to_string() };
    let mut tx = db.begin().await?;
    apply_status(&mut tx, &mut t, &status, note, author, is_claude).await?;
    save_ticket(&mut tx, &mut t).await?;
    tx.commit().await?;
    Ok((before, t))
}

pub async fn add_comment(db: &PgPool, t: &Ticket, body: &str, attachments: Option<Vec<String>>, author: &str, is_claude: bool) -> Result<Comment, SvcErr> {
    let body = body.trim();
    let n = attachments.as_ref().map_or(0, Vec::len);
    if (body.is_empty() && n == 0) || chars(body) > 20000 {
        return invalid("Komentar atau lampiran wajib diisi (maks 20000 karakter)");
    }
    if n > MAX_ATTACHMENTS {
        return invalid(format!("Maksimal {MAX_ATTACHMENTS} lampiran"));
    }
    if attachments.iter().flatten().any(|p| !valid_attachment(p)) {
        return invalid("Lampiran tidak valid");
    }
    let attachments = Some(attachments.unwrap_or_default());
    let mut tx = db.begin().await?;
    let c = insert_comment(&mut tx, t.id, "comment", author, is_claude, body, attachments).await?;
    sqlx::query("UPDATE dev_tickets SET updated_at = $1 WHERE id = $2").bind(Utc::now()).bind(t.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(c)
}

pub async fn delete(db: &PgPool, t: &Ticket) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE dev_tickets SET deleted_at = $1 WHERE id = $2 AND deleted_at IS NULL").bind(Utc::now()).bind(t.id).execute(db).await?;
    Ok(())
}

/// Creates tickets from rows pasted from the QC spreadsheet, all or nothing.
pub async fn import(db: &PgPool, rows: Vec<TicketInput>, reporter_id: Option<i64>, reporter: &str) -> Result<usize, SvcErr> {
    let mut tickets = Vec::with_capacity(rows.len());
    for (i, row) in rows.into_iter().enumerate() {
        let mut in_ = row;
        in_.attachments = None;
        let row_err = |e: SvcErr| match e {
            SvcErr::Invalid(m) => SvcErr::Invalid(format!("Baris {}: {}", i + 1, m)),
            other => other,
        };
        in_.normalize().map_err(row_err)?;
        let day = in_.reported_on().map_err(row_err)?;
        tickets.push(ticket_from_input(&in_, day, reporter_id, reporter));
    }
    if tickets.is_empty() {
        return invalid("Tidak ada baris untuk diimpor");
    }
    let n = tickets.len();
    let mut tx = db.begin().await?;
    for t in tickets.iter_mut() {
        insert_ticket(&mut tx, t).await?;
    }
    tx.commit().await?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_platforms_cases() {
        let cases = [
            ("Android", "Android", true),
            ("ios, android", "Android, iOS", true),
            ("Backend,Website,Backend", "Website, Backend", true),
            (" Web Admin , ", "Web Admin", true),
            ("", "", false),
            (" , ", "", false),
            ("Android, Desktop", "", false),
        ];
        for (inp, want, ok) in cases {
            assert_eq!(normalize_platforms(inp), (want.to_string(), ok), "{inp:?}");
        }
    }

    #[test]
    fn ticket_numbers() {
        assert_eq!(ticket_number("12"), Some(12));
        assert_eq!(ticket_number("#12"), Some(12));
        assert_eq!(ticket_number("t-12"), Some(12));
        assert_eq!(ticket_number("012"), None);
        assert_eq!(ticket_number("12a"), None);
        assert_eq!(ticket_number("login"), None);
    }

    #[test]
    fn dates_default_to_wib() {
        let d = parse_date("2026-01-02 10:00").unwrap();
        assert_eq!(d.to_rfc3339(), "2026-01-02T03:00:00+00:00");
        assert_eq!(parse_date("02/01/2026").unwrap().to_rfc3339(), "2026-01-01T17:00:00+00:00");
        assert!(parse_date("2026-01-02T10:00:00Z").is_some());
        assert!(parse_date("nope").is_none());
    }

    #[test]
    fn normalize_validates() {
        let mut ok = TicketInput { platform: "android".into(), module: "Login".into(), issue: "x".into(), priority: "High".into(), category: "Bug".into(), ..Default::default() };
        assert!(ok.normalize().is_ok());
        assert_eq!(ok.status, "open");
        assert_eq!(ok.attachments, Some(vec![]));
        let mut bad = ok.clone();
        bad.attachments = Some(vec!["users/../x".into()]);
        assert!(matches!(bad.normalize(), Err(SvcErr::Invalid(_))));
    }
}
