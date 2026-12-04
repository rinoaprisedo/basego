use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::postgres::PgRow;
use sqlx::{FromRow, Row};
use uuid::Uuid;

// Option lists double as validation; the admin form and the Claude CLI both
// read them from GET /dev-tickets/meta.
pub const PLATFORMS: &[&str] = &["Android", "iOS", "Website", "Web Admin", "Backend"];
pub const ROLES: &[&str] = &["User", "Admin", "Super Admin", "Guest"];
pub const PRIORITIES: &[&str] = &["Low", "Medium", "High", "Critical"];
pub const CATEGORIES: &[&str] = &["Bug", "Request", "Improvement"];

pub const STATUS_OPEN: &str = "open";
pub const STATUS_IN_PROGRESS: &str = "in_progress";
pub const STATUS_NEED_INFO: &str = "need_info";
pub const STATUS_DONE_DEV: &str = "done_dev";
pub const STATUS_DEPLOYED: &str = "deployed";
pub const STATUS_CLOSED: &str = "closed";
pub const STATUS_REOPEN: &str = "reopen";
pub const STATUS_ON_HOLD: &str = "on_hold";

/// Display order.
pub const STATUSES: &[&str] = &[
    STATUS_OPEN, STATUS_IN_PROGRESS, STATUS_NEED_INFO, STATUS_DONE_DEV, STATUS_DEPLOYED, STATUS_CLOSED, STATUS_REOPEN, STATUS_ON_HOLD,
];

pub fn status_label(s: &str) -> &'static str {
    match s {
        STATUS_OPEN => "Open",
        STATUS_IN_PROGRESS => "In Progress",
        STATUS_NEED_INFO => "Need Info",
        STATUS_DONE_DEV => "Done Dev",
        STATUS_DEPLOYED => "Ready to Test",
        STATUS_CLOSED => "Closed",
        STATUS_REOPEN => "Re Open",
        STATUS_ON_HOLD => "On Hold",
        _ => "",
    }
}

/// Claude may only move a ticket through its own work.
pub const CLAUDE_STATUSES: &[&str] = &[STATUS_IN_PROGRESS, STATUS_NEED_INFO, STATUS_DONE_DEV];

pub fn contains(list: &[&str], v: &str) -> bool {
    list.contains(&v)
}

fn parse_list(raw: Option<String>) -> Option<Vec<String>> {
    raw.and_then(|s| serde_json::from_str::<Option<Vec<String>>>(&s).ok().flatten())
}

pub fn encode_list(list: &Option<Vec<String>>) -> String {
    serde_json::to_string(list).unwrap_or_else(|_| "null".into())
}

/// One QC finding; its number is the primary key.
#[derive(Serialize, Clone, Debug)]
pub struct Ticket {
    #[serde(rename = "number")]
    pub id: i64,
    pub uuid: Uuid,
    pub reported_on: DateTime<Utc>,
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
    pub dev_note: String,
    pub dev_by: String,
    pub dev_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    pub reporter_id: Option<i64>,
    pub reporter: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub const TICKET_COLS: &str = "id, uuid, reported_on, platform, role, module, issue, COALESCE(steps,'') AS steps, COALESCE(expected,'') AS expected, \
     attachments, priority, category, status, COALESCE(dev_note,'') AS dev_note, COALESCE(dev_by,'') AS dev_by, dev_at, reporter_id, \
     COALESCE(reporter,'') AS reporter, created_at, updated_at";

impl<'r> FromRow<'r, PgRow> for Ticket {
    fn from_row(r: &'r PgRow) -> Result<Self, sqlx::Error> {
        Ok(Ticket {
            id: r.try_get("id")?,
            uuid: r.try_get("uuid")?,
            reported_on: r.try_get("reported_on")?,
            platform: r.try_get("platform")?,
            role: r.try_get("role")?,
            module: r.try_get("module")?,
            issue: r.try_get("issue")?,
            steps: r.try_get("steps")?,
            expected: r.try_get("expected")?,
            attachments: parse_list(r.try_get("attachments")?),
            priority: r.try_get("priority")?,
            category: r.try_get("category")?,
            status: r.try_get("status")?,
            dev_note: r.try_get("dev_note")?,
            dev_by: r.try_get("dev_by")?,
            dev_at: r.try_get("dev_at")?,
            reporter_id: r.try_get("reporter_id")?,
            reporter: r.try_get("reporter")?,
            created_at: r.try_get("created_at")?,
            updated_at: r.try_get("updated_at")?,
        })
    }
}

/// The ticket timeline: notes, Claude's reports and automatic status entries (kind "status").
#[derive(Serialize, Clone, Debug)]
pub struct Comment {
    #[serde(skip)]
    pub id: i64,
    pub uuid: Uuid,
    #[serde(skip)]
    pub ticket_id: i64,
    pub kind: String,
    pub author: String,
    pub is_claude: bool,
    pub body: String,
    pub attachments: Option<Vec<String>>,
    pub created_at: DateTime<Utc>,
}

pub const COMMENT_COLS: &str = "id, uuid, ticket_id, kind, author, is_claude, body, attachments, created_at";

impl<'r> FromRow<'r, PgRow> for Comment {
    fn from_row(r: &'r PgRow) -> Result<Self, sqlx::Error> {
        Ok(Comment {
            id: r.try_get("id")?,
            uuid: r.try_get("uuid")?,
            ticket_id: r.try_get("ticket_id")?,
            kind: r.try_get("kind")?,
            author: r.try_get("author")?,
            is_claude: r.try_get("is_claude")?,
            body: r.try_get("body")?,
            attachments: parse_list(r.try_get("attachments")?),
            created_at: r.try_get("created_at")?,
        })
    }
}

/// Lets a Claude Code session read tickets and report progress over HTTP.
/// Only the sha256 is stored; the plain token is shown once on creation.
#[derive(Serialize, Clone, Debug, FromRow)]
pub struct ApiToken {
    #[serde(skip)]
    pub id: i64,
    pub uuid: Uuid,
    pub name: String,
    #[serde(skip)]
    pub token_hash: String,
    pub prefix: String,
    pub created_by: String,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

pub const TOKEN_COLS: &str = "id, uuid, name, token_hash, prefix, COALESCE(created_by,'') AS created_by, last_used_at, created_at";
