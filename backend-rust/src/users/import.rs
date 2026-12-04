//! Bulk import (insert / update-by-email). The file is validated first as a
//! background job whose progress the admin UI polls; nothing is written unless
//! every row is valid, and the write is one transaction.
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Multipart, Path, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::response::IntoResponse;
use calamine::{Data, Reader};
use futures_util::stream::{self, StreamExt};
use rand::RngCore;
use rust_xlsxwriter::{Color, Format, Workbook, XlsxError};
use serde::Serialize;
use serde_json::json;

use super::model::{valid_status, STATUS_ACTIVE};
use super::service::{valid_email, Service};
use crate::activity_logs::{log_activity, ACTION_CREATE, ACTION_UPDATE};
use crate::authcache::flush_auth_cache;
use crate::ctx::{user_agent, AuthUser, ClientIp};
use crate::response::{success, ApiError, ApiResult};
use crate::state::AppState;
use crate::utils::validate_password_policy;

pub const MAX_IMPORT_ROWS: usize = 2000;
pub const MAX_IMPORT_BYTES: usize = 5 << 20;
const MAX_SHOWN_ERRORS: usize = 500;
const IMPORT_TTL: Duration = Duration::from_secs(3600);

pub const IMPORT_INSERT: &str = "insert";
pub const IMPORT_UPDATE: &str = "update";

const JOB_VALIDATING: &str = "validating";
const JOB_INVALID: &str = "invalid";
const JOB_VALID: &str = "valid";
const JOB_IMPORTING: &str = "importing";
const JOB_DONE: &str = "done";
const JOB_FAILED: &str = "failed";

const IMPORT_COLUMNS: [&str; 5] = ["Name", "Email", "Password", "Status", "Role"];
const UPDATABLE_FIELDS: [&str; 4] = ["name", "password", "status", "role"];

#[derive(Clone, Debug, Default)]
pub struct ImportRow {
    pub line: usize, // spreadsheet row number (header = 1)
    pub name: String,
    pub email: String,
    pub password: String,
    pub status: String,
    pub role: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RowError {
    pub row: usize,
    pub field: String,
    pub message: String,
}

// ---- parsing ---------------------------------------------------------------

/// Trims a cell and undoes the apostrophe `safe_cell` adds on export.
pub fn clean_cell(v: &str) -> String {
    let v = v.trim();
    let mut ch = v.chars();
    if ch.next() == Some('\'') {
        if let Some(c) = ch.next() {
            if matches!(c, '=' | '+' | '-' | '@') {
                return v[1..].to_string();
            }
        }
    }
    v.to_string()
}

/// Maps the sheet to rows by header name (any order/case). Blank rows are skipped.
pub fn parse_import_rows(sheet: &[Vec<String>]) -> Result<Vec<ImportRow>, String> {
    if sheet.is_empty() {
        return Err("file kosong".into());
    }
    let mut idx: HashMap<String, usize> = HashMap::new();
    for (i, h) in sheet[0].iter().enumerate() {
        idx.insert(h.trim().to_lowercase(), i);
    }
    if !idx.contains_key("email") {
        return Err("kolom \"Email\" tidak ditemukan di baris pertama — gunakan template".into());
    }
    let get = |r: &Vec<String>, col: &str| -> String {
        match idx.get(col) {
            Some(&i) if i < r.len() => clean_cell(&r[i]),
            _ => String::new(),
        }
    };
    let mut rows = Vec::new();
    for (n, r) in sheet[1..].iter().enumerate() {
        let row = ImportRow {
            line: n + 2,
            name: get(r, "name"),
            email: get(r, "email"),
            password: get(r, "password"),
            status: get(r, "status").to_lowercase(),
            role: get(r, "role"),
        };
        if row.name.is_empty() && row.email.is_empty() && row.password.is_empty() && row.status.is_empty() && row.role.is_empty() {
            continue;
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err("tidak ada baris data di file".into());
    }
    if rows.len() > MAX_IMPORT_ROWS {
        return Err(format!("maksimal {MAX_IMPORT_ROWS} baris per import (file ini {} baris)", rows.len()));
    }
    Ok(rows)
}

fn cell_to_string(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// First sheet of an .xlsx as rows of strings, anchored at A1 like Excel (leading blank rows/cols kept).
fn read_sheet(data: Vec<u8>) -> Result<Vec<Vec<String>>, &'static str> {
    let mut wb = calamine::open_workbook_auto_from_rs(Cursor::new(data)).map_err(|_| "file bukan Excel (.xlsx) yang valid")?;
    let names = wb.sheet_names();
    if names.is_empty() {
        return Err("file tidak punya sheet");
    }
    let range = wb.worksheet_range(&names[0]).map_err(|_| "gagal membaca sheet")?;
    let (r0, c0) = range.start().map(|(r, c)| (r as usize, c as usize)).unwrap_or((0, 0));
    let mut out: Vec<Vec<String>> = vec![Vec::new(); r0];
    for row in range.rows() {
        let mut cells = vec![String::new(); c0];
        cells.extend(row.iter().map(cell_to_string));
        while cells.last().map(|c| c.is_empty()).unwrap_or(false) {
            cells.pop();
        }
        out.push(cells);
    }
    Ok(out)
}

// ---- validation ------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ExistingUser {
    pub id: i64,
    pub status: String,
    pub role_id: Option<i64>,
    pub is_superadmin: bool,
}

#[derive(Clone, Debug)]
pub struct RoleInfo {
    pub id: i64,
    pub is_superadmin: bool,
}

#[derive(Default)]
pub struct Lookups {
    pub users: HashMap<String, ExistingUser>, // lower(email)
    pub roles: HashMap<String, RoleInfo>,     // lower(name)
}

fn has_field(fields: &[String], f: &str) -> bool {
    fields.iter().any(|x| x == f)
}

/// Problems of one row; `seen` tracks emails already used earlier in the file.
pub fn validate_row(r: &ImportRow, mode: &str, fields: &[String], lk: &Lookups, actor_super: bool, seen: &mut HashMap<String, usize>) -> Vec<RowError> {
    let mut errs = Vec::new();
    let mut add = |field: &str, msg: String| errs.push(RowError { row: r.line, field: field.to_string(), message: msg });
    let insert = mode == IMPORT_INSERT;
    let wants = |f: &str| insert || has_field(fields, f);

    let email = r.email.to_lowercase();
    if r.email.is_empty() {
        add("Email", "wajib diisi".into());
    } else if r.email.len() > 255 {
        add("Email", "maksimal 255 karakter".into());
    } else if !valid_email(&r.email) {
        add("Email", "format email tidak valid".into());
    } else if let Some(first) = seen.get(&email) {
        add("Email", format!("duplikat dengan baris {first} di file"));
    } else {
        seen.insert(email.clone(), r.line);
        let existing = lk.users.get(&email);
        if insert && existing.is_some() {
            add("Email", "sudah terdaftar".into());
        }
        if !insert {
            match existing {
                None => add("Email", "tidak ditemukan — user dengan email ini belum ada".into()),
                Some(u) if !actor_super && u.is_superadmin => add("Email", "akun superadmin hanya bisa diubah oleh superadmin".into()),
                _ => {}
            }
        }
    }

    if wants("name") {
        if r.name.is_empty() {
            add("Name", "wajib diisi".into());
        } else if r.name.chars().count() > 255 {
            add("Name", "maksimal 255 karakter".into());
        }
    }
    if wants("password") {
        if r.password.is_empty() {
            add("Password", "wajib diisi".into());
        } else if let Err(e) = validate_password_policy(&r.password) {
            add("Password", e.to_string());
        }
    }
    if wants("status") {
        if r.status.is_empty() {
            if !insert {
                add("Status", "wajib diisi (active, inactive atau suspended)".into());
            } // empty = active on insert
        } else if !valid_status(&r.status) {
            add("Status", "harus active, inactive atau suspended".into());
        }
    }
    if wants("role") && !r.role.is_empty() {
        match lk.roles.get(&r.role.to_lowercase()) {
            None => add("Role", format!("role {:?} tidak ditemukan", r.role)),
            Some(role) if role.is_superadmin && !actor_super => add("Role", "hanya superadmin yang boleh memberi role superadmin".into()),
            _ => {}
        }
    }
    errs
}

// ---- job store (in memory; passwords never leave the process) ----------------

#[derive(Default)]
struct JobState {
    status: String,
    checked: usize,
    errors: Vec<RowError>,
    error_count: usize,
    processed: usize,
    created: usize,
    updated: usize,
    message: String,
}

pub struct ImportJob {
    token: String,
    actor_id: i64,
    actor_super: bool,
    mode: String,
    fields: Vec<String>,
    rows: Vec<ImportRow>,
    expires: Instant,
    state: Mutex<JobState>,
}

#[derive(Serialize)]
pub struct ImportJobView {
    token: String,
    mode: String,
    status: String,
    total: usize,
    checked: usize,
    processed: usize,
    errors: Vec<RowError>,
    error_count: usize,
    created: usize,
    updated: usize,
    message: String,
}

impl ImportJob {
    fn view(&self) -> ImportJobView {
        let s = self.state.lock().unwrap();
        ImportJobView {
            token: self.token.clone(),
            mode: self.mode.clone(),
            status: s.status.clone(),
            total: self.rows.len(),
            checked: s.checked,
            processed: s.processed,
            errors: s.errors.clone(),
            error_count: s.error_count,
            created: s.created,
            updated: s.updated,
            message: s.message.clone(),
        }
    }

    fn fail(&self, msg: &str) {
        let mut s = self.state.lock().unwrap();
        s.status = JOB_FAILED.into();
        s.message = msg.into();
    }
}

static JOBS: LazyLock<Mutex<HashMap<String, Arc<ImportJob>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn new_import_job(actor_id: i64, actor_super: bool, mode: &str, fields: Vec<String>, rows: Vec<ImportRow>) -> Arc<ImportJob> {
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    let job = Arc::new(ImportJob {
        token: hex::encode(b),
        actor_id,
        actor_super,
        mode: mode.to_string(),
        fields,
        rows,
        expires: Instant::now() + IMPORT_TTL,
        state: Mutex::new(JobState { status: JOB_VALIDATING.into(), ..Default::default() }),
    });
    let mut jobs = JOBS.lock().unwrap();
    let now = Instant::now();
    jobs.retain(|_, v| now <= v.expires); // drop expired jobs (and their cached passwords)
    jobs.insert(job.token.clone(), job.clone());
    job
}

fn find_import_job(token: &str, actor_id: i64) -> Option<Arc<ImportJob>> {
    let jobs = JOBS.lock().unwrap();
    jobs.get(token).filter(|j| j.actor_id == actor_id && Instant::now() <= j.expires).cloned()
}

// ---- service ---------------------------------------------------------------

impl Service {
    async fn load_import_lookups(&self, rows: &[ImportRow]) -> Result<Lookups, sqlx::Error> {
        let repo = self.repo();
        let mut lk = Lookups::default();
        let emails: Vec<String> = rows.iter().filter(|r| !r.email.is_empty()).map(|r| r.email.to_lowercase()).collect();
        if !emails.is_empty() {
            for u in repo.users_by_emails(&emails).await? {
                lk.users.insert(
                    u.email.to_lowercase(),
                    ExistingUser { id: u.id, status: u.status.clone(), role_id: u.role_id, is_superadmin: u.is_superadmin() },
                );
            }
        }
        for r in repo.all_roles().await? {
            lk.roles.insert(r.name.to_lowercase(), RoleInfo { id: r.id, is_superadmin: r.is_superadmin });
        }
        Ok(lk)
    }

    async fn run_import_validation(&self, j: Arc<ImportJob>) {
        let Ok(lk) = self.load_import_lookups(&j.rows).await else {
            j.fail("gagal memeriksa data");
            return;
        };
        let mut seen = HashMap::new();
        for (i, r) in j.rows.iter().enumerate() {
            let mut errs = validate_row(r, &j.mode, &j.fields, &lk, j.actor_super, &mut seen);
            let mut s = j.state.lock().unwrap();
            s.error_count += errs.len();
            let room = MAX_SHOWN_ERRORS.saturating_sub(s.errors.len());
            if room > 0 {
                errs.truncate(room);
                s.errors.extend(errs);
            }
            s.checked = i + 1;
        }
        let mut s = j.state.lock().unwrap();
        s.status = if s.error_count > 0 { JOB_INVALID } else { JOB_VALID }.into();
    }

    /// bcrypt (cost 12 ≈ 250ms) every needed row in parallel.
    async fn hash_passwords(&self, j: &Arc<ImportJob>, insert: bool) -> Result<Vec<String>, ()> {
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8);
        let todo: Vec<usize> = (0..j.rows.len()).filter(|&i| insert || (has_field(&j.fields, "password") && !j.rows[i].password.is_empty())).collect();
        let results: Vec<(usize, Result<String, ()>)> = stream::iter(todo)
            .map(|i| {
                let pw = j.rows[i].password.clone();
                let j = j.clone();
                async move {
                    let h = tokio::task::spawn_blocking(move || bcrypt::hash(pw, 12)).await;
                    let r = match h {
                        Ok(Ok(h)) => {
                            j.state.lock().unwrap().processed += 1;
                            Ok(h)
                        }
                        _ => Err(()),
                    };
                    (i, r)
                }
            })
            .buffer_unordered(workers)
            .collect()
            .await;
        let mut hashes = vec![String::new(); j.rows.len()];
        for (i, r) in results {
            hashes[i] = r?;
        }
        Ok(hashes)
    }

    async fn run_import_commit(&self, j: Arc<ImportJob>) {
        let insert = j.mode == IMPORT_INSERT;
        let Ok(hashes) = self.hash_passwords(&j, insert).await else {
            j.fail("gagal memproses password");
            return;
        };
        let Ok(lk) = self.load_import_lookups(&j.rows).await else {
            j.fail("gagal membaca data");
            return;
        };
        let actor = j.actor_id;
        let mut touched: Vec<i64> = Vec::new();
        let (mut created, mut updated) = (0usize, 0usize);

        let result: Result<(), String> = async {
            let mut tx = self.st.db.begin().await.map_err(|e| e.to_string())?;
            for (i, r) in j.rows.iter().enumerate() {
                let role = lk.roles.get(&r.role.to_lowercase());
                if insert {
                    let status = if r.status.is_empty() { STATUS_ACTIVE } else { &r.status };
                    let res = sqlx::query(
                        "INSERT INTO users (uuid, name, email, password, status, role_id, created_by, created_at, updated_at) \
                         VALUES ($1, $2, $3, $4, $5, $6, $7, NOW(), NOW())",
                    )
                    .bind(uuid::Uuid::new_v4())
                    .bind(&r.name)
                    .bind(&r.email)
                    .bind(&hashes[i])
                    .bind(status)
                    .bind(role.map(|x| x.id))
                    .bind(actor)
                    .execute(&mut *tx)
                    .await;
                    if res.is_err() {
                        return Err(format!("baris {}: gagal membuat user (email mungkin sudah dipakai)", r.line));
                    }
                    created += 1;
                    continue;
                }
                let Some(u) = lk.users.get(&r.email.to_lowercase()) else { continue };
                let mut session_affecting = false;
                let mut sets: Vec<&str> = Vec::new();
                let mut new_status = u.status.clone();
                let mut new_role = u.role_id;
                if has_field(&j.fields, "name") {
                    sets.push("name");
                }
                if has_field(&j.fields, "password") {
                    sets.push("password");
                    session_affecting = true;
                }
                if has_field(&j.fields, "status") {
                    if r.status != u.status {
                        session_affecting = true;
                    }
                    new_status = r.status.clone();
                    sets.push("status");
                }
                if has_field(&j.fields, "role") {
                    let target = role.map(|x| x.id);
                    if target != u.role_id {
                        session_affecting = true;
                    }
                    new_role = target;
                    sets.push("role_id");
                }
                let mut qb = sqlx::QueryBuilder::<sqlx::Postgres>::new("UPDATE users SET updated_by = ");
                qb.push_bind(actor).push(", updated_at = NOW()");
                for s in &sets {
                    match *s {
                        "name" => qb.push(", name = ").push_bind(r.name.clone()),
                        "password" => qb.push(", password = ").push_bind(hashes[i].clone()),
                        "status" => qb.push(", status = ").push_bind(new_status.clone()),
                        _ => qb.push(", role_id = ").push_bind(new_role),
                    };
                }
                qb.push(" WHERE id = ").push_bind(u.id);
                if qb.build().execute(&mut *tx).await.is_err() {
                    return Err(format!("baris {}: gagal menyimpan user", r.line));
                }
                updated += 1;
                if session_affecting {
                    touched.push(u.id);
                }
            }
            tx.commit().await.map_err(|e| e.to_string())
        }
        .await;

        if let Err(msg) = result {
            j.fail(&msg);
            return;
        }
        flush_auth_cache();
        for id in touched {
            // Same rule as Update: privilege/credential changes end old sessions.
            self.invalidate_sessions(id).await;
        }
        let mut s = j.state.lock().unwrap();
        s.status = JOB_DONE.into();
        s.created = created;
        s.updated = updated;
        s.processed = j.rows.len();
    }
}

// ---- handlers --------------------------------------------------------------

const XLSX_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

fn build_template() -> Result<Vec<u8>, XlsxError> {
    let mut wb = Workbook::new();
    let hdr = Format::new().set_bold().set_background_color(Color::RGB(0xE8E8E8));
    {
        let ws = wb.add_worksheet();
        ws.set_name("Users")?;
        for (i, col) in IMPORT_COLUMNS.iter().enumerate() {
            ws.write_string_with_format(0, i as u16, *col, &hdr)?;
        }
        for (i, v) in ["Budi Santoso", "budi@example.com", "Rahasia#123", "active", "Admin"].iter().enumerate() {
            ws.write_string(1, i as u16, *v)?;
        }
        ws.set_column_range_width(0, 4, 26)?;
    }
    let ws = wb.add_worksheet();
    ws.set_name("Petunjuk")?;
    let notes: [[&str; 2]; 8] = [
        ["Kolom", "Aturan"],
        ["Name", "Wajib. Maks 255 karakter."],
        ["Email", "Wajib, format email valid dan unik. Dipakai sebagai kunci saat Update."],
        ["Password", "Wajib untuk Insert. Min 8 karakter, ada huruf besar, angka dan simbol. Untuk Update hanya dipakai jika kolom Password dicentang."],
        ["Status", "active, inactive atau suspended. Kosong = active (Insert)."],
        ["Role", "Nama role persis seperti di menu Roles. Boleh kosong."],
        ["", ""],
        ["Catatan", "Hapus baris contoh sebelum import. Maksimal 2000 baris, 5 MB. Jika ada satu saja baris yang tidak sesuai, tidak ada data yang diproses."],
    ];
    for (r, row) in notes.iter().enumerate() {
        for (i, v) in row.iter().enumerate() {
            if !v.is_empty() {
                ws.write_string(r as u32, i as u16, *v)?;
            }
        }
    }
    ws.set_column_width(0, 14)?;
    ws.set_column_width(1, 110)?;
    wb.save_to_buffer()
}

pub async fn import_template() -> ApiResult {
    let bytes = build_template().map_err(|_| ApiError::internal("failed to build template"))?;
    let mut resp = bytes.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment; filename=users_import_template.xlsx"));
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(XLSX_CT));
    Ok(resp)
}

async fn validate(mode: &'static str, st: AppState, user: AuthUser, mut mp: Multipart) -> ApiResult {
    let mut file: Option<Vec<u8>> = None;
    let mut fields_raw: Vec<String> = Vec::new();
    while let Ok(Some(field)) = mp.next_field().await {
        match field.name() {
            Some("file") if file.is_none() => match field.bytes().await {
                Ok(b) => file = Some(b.to_vec()),
                Err(_) => return Err(ApiError::bad_request("gagal membaca file")),
            },
            Some("fields") => {
                if let Ok(t) = field.text().await {
                    fields_raw.push(t);
                }
            }
            _ => {}
        }
    }
    let data = file.ok_or_else(|| ApiError::bad_request("file wajib diisi"))?;
    if data.len() > MAX_IMPORT_BYTES {
        return Err(ApiError::bad_request("ukuran file maksimal 5 MB"));
    }
    let mut fields: Vec<String> = Vec::new();
    if mode == IMPORT_UPDATE {
        for f in fields_raw {
            if UPDATABLE_FIELDS.contains(&f.as_str()) && !fields.contains(&f) {
                fields.push(f);
            }
        }
        if fields.is_empty() {
            return Err(ApiError::bad_request("pilih minimal satu kolom yang akan diperbarui"));
        }
    }
    let sheet = tokio::task::spawn_blocking(move || read_sheet(data)).await.map_err(|_| ApiError::bad_request("gagal membaca file"))?.map_err(ApiError::bad_request)?;
    let rows = parse_import_rows(&sheet).map_err(ApiError::bad_request)?;
    let job = new_import_job(user.user_id, user.is_superadmin, mode, fields, rows);
    let svc = Service::new(st);
    let j = job.clone();
    tokio::spawn(async move { svc.run_import_validation(j).await });
    Ok(success(202, "memeriksa data", job.view()))
}

pub async fn import_validate_insert(State(st): State<AppState>, user: AuthUser, mp: Multipart) -> ApiResult {
    validate(IMPORT_INSERT, st, user, mp).await
}

pub async fn import_validate_update(State(st): State<AppState>, user: AuthUser, mp: Multipart) -> ApiResult {
    validate(IMPORT_UPDATE, st, user, mp).await
}

pub async fn import_status(user: AuthUser, Path(token): Path<String>) -> ApiResult {
    let job = find_import_job(&token, user.user_id).ok_or_else(|| ApiError::not_found("sesi import tidak ditemukan atau sudah kedaluwarsa"))?;
    Ok(success(200, "ok", job.view()))
}

async fn commit(mode: &'static str, st: AppState, user: AuthUser, ip: String, ua: String, token: String) -> ApiResult {
    let job = find_import_job(&token, user.user_id).filter(|j| j.mode == mode).ok_or_else(|| ApiError::not_found("sesi import tidak ditemukan atau sudah kedaluwarsa"))?;
    {
        let mut s = job.state.lock().unwrap();
        if s.status != JOB_VALID {
            let status = s.status.clone();
            return Err(ApiError::conflict(format!("data belum valid atau sudah diproses (status: {status})")));
        }
        s.status = JOB_IMPORTING.into();
        s.processed = 0;
    }
    let svc = Service::new(st);
    let j = job.clone();
    let actor = user.user_id;
    tokio::spawn(async move {
        svc.run_import_commit(j.clone()).await;
        let v = j.view();
        if v.status == JOB_DONE {
            let action = if mode == IMPORT_UPDATE { ACTION_UPDATE } else { ACTION_CREATE };
            log_activity(
                Some(actor),
                action,
                "users",
                "",
                None,
                Some(json!({"import": mode, "created": v.created, "updated": v.updated, "fields": j.fields})),
                &ip,
                &ua,
            );
        }
    });
    Ok(success(202, "import diproses", job.view()))
}

pub async fn import_commit_insert(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(token): Path<String>) -> ApiResult {
    commit(IMPORT_INSERT, st, user, ip, user_agent(&headers), token).await
}

pub async fn import_commit_update(State(st): State<AppState>, user: AuthUser, ClientIp(ip): ClientIp, headers: HeaderMap, Path(token): Path<String>) -> ApiResult {
    commit(IMPORT_UPDATE, st, user, ip, user_agent(&headers), token).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookups() -> Lookups {
        let mut lk = Lookups::default();
        lk.users.insert("ada@example.com".into(), ExistingUser { id: 1, status: "active".into(), role_id: None, is_superadmin: false });
        lk.users.insert("root@example.com".into(), ExistingUser { id: 2, status: "active".into(), role_id: Some(9), is_superadmin: true });
        lk.roles.insert("admin".into(), RoleInfo { id: 1, is_superadmin: false });
        lk.roles.insert("owner".into(), RoleInfo { id: 2, is_superadmin: true });
        lk
    }

    fn fields_of(errs: &[RowError]) -> String {
        errs.iter().map(|e| e.field.as_str()).collect::<Vec<_>>().join(",")
    }

    fn row(line: usize, name: &str, email: &str, password: &str, status: &str, role: &str) -> ImportRow {
        ImportRow { line, name: name.into(), email: email.into(), password: password.into(), status: status.into(), role: role.into() }
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parse_rows() {
        let sheet = vec![s(&["email", "NAME", "Role"]), s(&["a@x.com", "Ann", "Admin"]), s(&["", "", ""]), s(&["'=evil@x.com", "'=Bob"])];
        let rows = parse_import_rows(&sheet).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].line, rows[1].line), (2, 4));
        assert_eq!(rows[1].name, "=Bob");
        assert!(parse_import_rows(&[s(&["Name"]), s(&["x"])]).is_err());
        assert!(parse_import_rows(&[s(&["Email"])]).is_err());
    }

    #[test]
    fn validate_insert() {
        let lk = lookups();
        let mut seen = HashMap::new();
        let ok = row(2, "New", "new@example.com", "Passw0rd!", "", "admin");
        assert!(validate_row(&ok, IMPORT_INSERT, &[], &lk, false, &mut seen).is_empty());
        let cases = [
            ("missing everything", row(3, "", "", "", "", ""), "Email,Name,Password"),
            ("bad email", row(3, "x", "nope", "Passw0rd!", "", ""), "Email"),
            ("existing email", row(3, "x", "ADA@example.com", "Passw0rd!", "", ""), "Email"),
            ("weak password", row(3, "x", "w@example.com", "weak", "", ""), "Password"),
            ("bad status", row(3, "x", "s@example.com", "Passw0rd!", "gone", ""), "Status"),
            ("unknown role", row(3, "x", "r@example.com", "Passw0rd!", "", "ghost"), "Role"),
            ("superadmin role by non-superadmin", row(3, "x", "o@example.com", "Passw0rd!", "", "Owner"), "Role"),
            ("duplicate in file", row(5, "x", "new@example.com", "Passw0rd!", "", ""), "Email"),
        ];
        for (name, r, want) in cases {
            assert_eq!(fields_of(&validate_row(&r, IMPORT_INSERT, &[], &lk, false, &mut seen)), want, "{name}");
        }
        let owner = row(9, "x", "o2@example.com", "Passw0rd!", "", "Owner");
        assert!(validate_row(&owner, IMPORT_INSERT, &[], &lk, true, &mut seen).is_empty());
    }

    #[test]
    fn validate_update() {
        let lk = lookups();
        let fresh = || HashMap::new();
        // Only ticked columns are checked: password is junk but not ticked.
        let r = row(2, "Ada", "ada@example.com", "x", "", "");
        assert!(validate_row(&r, IMPORT_UPDATE, &s(&["name"]), &lk, false, &mut fresh()).is_empty());
        assert_eq!(fields_of(&validate_row(&r, IMPORT_UPDATE, &s(&["name", "password"]), &lk, false, &mut fresh())), "Password");
        assert_eq!(fields_of(&validate_row(&row(2, "", "ghost@example.com", "", "", ""), IMPORT_UPDATE, &s(&["role"]), &lk, false, &mut fresh())), "Email");
        // empty status errors on update, empty role is allowed (clears it)
        assert_eq!(fields_of(&validate_row(&row(2, "", "ada@example.com", "", "", ""), IMPORT_UPDATE, &s(&["status", "role"]), &lk, false, &mut fresh())), "Status");
        // superadmin accounts are protected
        let su = row(2, "Root", "root@example.com", "", "", "");
        assert_eq!(fields_of(&validate_row(&su, IMPORT_UPDATE, &s(&["name"]), &lk, false, &mut fresh())), "Email");
        assert!(validate_row(&su, IMPORT_UPDATE, &s(&["name"]), &lk, true, &mut fresh()).is_empty());
    }
}
