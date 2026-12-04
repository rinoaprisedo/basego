use axum::extract::{Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use rust_xlsxwriter::Workbook;
use std::collections::HashMap;

use super::model::User;
use super::service::Service;
use crate::response::{ApiError, ApiResult};
use crate::state::AppState;

pub const EXPORT_COLUMNS: [&str; 6] = ["Name", "Email", "Status", "Role", "Last Login", "Created At"];
const TS_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

pub fn export_row(u: &User) -> Vec<String> {
    let role = u.role.as_ref().map(|r| r.name.as_str()).unwrap_or("");
    let last_login = u.last_login_at.map(|t| t.format(TS_FORMAT).to_string()).unwrap_or_default();
    let created = u.created_at.map(|t| t.format(TS_FORMAT).to_string()).unwrap_or_default();
    vec![safe_cell(&u.name), safe_cell(&u.email), u.status.clone(), safe_cell(role), last_login, created]
}

/// Neutralises spreadsheet formula injection (CWE-1236) with a leading apostrophe.
pub fn safe_cell(v: &str) -> String {
    match v.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{v}"),
        _ => v.to_string(),
    }
}

/// Mirrors Go's encoding/csv quoting rules.
fn csv_field(f: &str, out: &mut String) {
    let needs = f == "\\."
        || f.contains([',', '"', '\r', '\n'])
        || f.chars().next().map(char::is_whitespace).unwrap_or(false);
    if !needs {
        out.push_str(f);
        return;
    }
    out.push('"');
    out.push_str(&f.replace('"', "\"\""));
    out.push('"');
}

fn csv_line(fields: &[String], out: &mut String) {
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        csv_field(f, out);
    }
    out.push('\n');
}

fn filters(q: &HashMap<String, String>) -> (String, String, String) {
    let g = |k: &str| q.get(k).cloned().unwrap_or_default();
    (g("search"), g("status"), g("role"))
}

fn attachment(body: Vec<u8>, filename: &str, content_type: &'static str) -> Response {
    let mut resp = (StatusCode::OK, body).into_response();
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename={filename}")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    resp
}

pub async fn export_csv(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let (search, status, role) = filters(&q);
    let list = Service::new(st).list_all(&search, &status, &role).await.map_err(|_| ApiError::internal("failed to export users"))?;
    let mut out = String::new();
    csv_line(&EXPORT_COLUMNS.map(String::from), &mut out);
    for u in &list {
        csv_line(&export_row(u), &mut out);
    }
    let filename = format!("users_{}.csv", Utc::now().format("%Y%m%d_%H%M%S"));
    Ok(attachment(out.into_bytes(), &filename, "text/csv; charset=utf-8"))
}

pub async fn export_excel(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let (search, status, role) = filters(&q);
    let list = Service::new(st).list_all(&search, &status, &role).await.map_err(|_| ApiError::internal("failed to export users"))?;
    let build = || -> Result<Vec<u8>, rust_xlsxwriter::XlsxError> {
        let mut wb = Workbook::new();
        let ws = wb.add_worksheet();
        ws.set_name("Users")?;
        for (i, col) in EXPORT_COLUMNS.iter().enumerate() {
            ws.write_string(0, i as u16, *col)?;
        }
        for (r, u) in list.iter().enumerate() {
            for (i, v) in export_row(u).iter().enumerate() {
                ws.write_string(r as u32 + 1, i as u16, v)?;
            }
        }
        wb.save_to_buffer()
    };
    let bytes = build().map_err(|_| ApiError::internal("failed to export users"))?;
    let filename = format!("users_{}.xlsx", Utc::now().format("%Y%m%d_%H%M%S"));
    Ok(attachment(bytes, &filename, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_cell_cases() {
        let cases = [
            ("", ""),
            ("Alice", "Alice"),
            ("=1+1", "'=1+1"),
            ("+cmd", "'+cmd"),
            ("-2", "'-2"),
            ("@SUM(A1)", "'@SUM(A1)"),
            ("\tx", "'\tx"),
            ("bob@example.com", "bob@example.com"),
            ("x=1", "x=1"),
        ];
        for (i, want) in cases {
            assert_eq!(safe_cell(i), want, "safe_cell({i:?})");
        }
    }

    #[test]
    fn csv_quoting() {
        let mut s = String::new();
        csv_line(&["a".into(), "b,c".into(), "d\"e".into(), " lead".into()], &mut s);
        assert_eq!(s, "a,\"b,c\",\"d\"\"e\",\" lead\"\n");
    }
}
