//! Serves private uploads to staff whose role may view the menu that owns the folder.
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::guard::{authenticate, check_permission};
use crate::response::error_response;
use crate::state::AppState;
use crate::storage::{is_image_path, StorageError};

/// Private folder -> menu path whose "view" permission unlocks it.
const FOLDER_MENUS: &[(&str, &str)] = &[("dev_tickets", "dev-tickets")];

pub fn router(_st: &AppState) -> Router<AppState> {
    Router::new().route("/files/{*path}", get(serve))
}

async fn serve(State(st): State<AppState>, Path(path): Path<String>, headers: HeaderMap) -> Response {
    let rel = path.trim_start_matches('/').to_string();
    let folder = rel.split('/').next().unwrap_or("");
    let menu = FOLDER_MENUS.iter().find(|(f, _)| *f == folder).map(|(_, m)| *m);
    let Some(menu) = menu.filter(|_| !rel.contains("..")) else {
        return error_response(404, "file not found");
    };
    let user = match authenticate(&st, &headers).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    if let Err(r) = check_permission(&st, &user, menu, "view").await {
        return r;
    }

    let (data, _modified) = match st.private_storage.read(&rel).await {
        Ok(v) => v,
        Err(e) => {
            if !matches!(e, StorageError::NotFound) {
                tracing::error!("files {rel}: {e}");
            }
            return error_response(404, "file not found");
        }
    };

    let mime = mime_guess::from_path(&rel).first_or_octet_stream().to_string();
    let total = data.len();
    let (status, body, content_range) = match parse_range(headers.get(header::RANGE).and_then(|v| v.to_str().ok()), total) {
        RangeResult::None => (StatusCode::OK, data, None),
        RangeResult::Partial(s, e) => (StatusCode::PARTIAL_CONTENT, data[s..=e].to_vec(), Some(format!("bytes {s}-{e}/{total}"))),
        RangeResult::Unsatisfiable => {
            let mut r = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total}")) {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return r;
        }
    };

    let mut resp = (status, body).into_response();
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; sandbox"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if !is_image_path(&rel) {
        h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    }
    if let Some(cr) = content_range.and_then(|c| HeaderValue::from_str(&c).ok()) {
        h.insert(header::CONTENT_RANGE, cr);
    }
    resp
}

#[derive(Debug, PartialEq)]
enum RangeResult {
    None,
    Partial(usize, usize),
    Unsatisfiable,
}

/// Single `bytes=a-b` / `a-` / `-n` range; multi-range requests get the full body.
fn parse_range(h: Option<&str>, total: usize) -> RangeResult {
    let Some(spec) = h.and_then(|h| h.strip_prefix("bytes=")) else { return RangeResult::None };
    if spec.contains(',') {
        return RangeResult::None;
    }
    let Some((a, b)) = spec.split_once('-') else { return RangeResult::None };
    let (start, end) = if a.is_empty() {
        let Ok(n) = b.parse::<usize>() else { return RangeResult::None };
        if n == 0 || total == 0 {
            return RangeResult::Unsatisfiable;
        }
        (total.saturating_sub(n), total - 1)
    } else {
        let Ok(s) = a.parse::<usize>() else { return RangeResult::None };
        let e = if b.is_empty() {
            total.saturating_sub(1)
        } else {
            match b.parse::<usize>() {
                Ok(e) => e.min(total.saturating_sub(1)),
                Err(_) => return RangeResult::None,
            }
        };
        (s, e)
    };
    if start >= total || start > end {
        return RangeResult::Unsatisfiable;
    }
    RangeResult::Partial(start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range(None, 10), RangeResult::None);
        assert_eq!(parse_range(Some("bytes=0-3"), 10), RangeResult::Partial(0, 3));
        assert_eq!(parse_range(Some("bytes=5-"), 10), RangeResult::Partial(5, 9));
        assert_eq!(parse_range(Some("bytes=-3"), 10), RangeResult::Partial(7, 9));
        assert_eq!(parse_range(Some("bytes=20-30"), 10), RangeResult::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=0-1,3-4"), 10), RangeResult::None);
    }
}
