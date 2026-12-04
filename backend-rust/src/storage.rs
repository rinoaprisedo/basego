//! Local-disk file storage (public /uploads store and the private store).
use std::path::{Component, Path, PathBuf};

use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("file not found")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// An uploaded file: the original client name plus its bytes.
pub struct Upload<'a> {
    pub filename: &'a str,
    pub data: &'a [u8],
}

pub struct LocalStorage {
    pub base_path: PathBuf,
    pub base_url: String,
    pub max_size: i64,
}

const ALLOWED_FILE_EXT: &[&str] = &[
    ".pdf", ".txt", ".log", ".csv", ".json", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".zip", ".mp4", ".mov", ".apk",
];

fn image_ext(content_type: &str) -> Option<&'static str> {
    match content_type {
        "image/jpeg" => Some(".jpg"),
        "image/png" => Some(".png"),
        "image/webp" => Some(".webp"),
        _ => None,
    }
}

/// Whether a stored path is one of the image types.
pub fn is_image_path(p: &str) -> bool {
    matches!(Path::new(p).extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref(), Some("jpg") | Some("png") | Some("webp"))
}

impl LocalStorage {
    pub fn new(base_path: &str, base_url: &str, max_size: i64) -> LocalStorage {
        let _ = std::fs::create_dir_all(base_path);
        LocalStorage { base_path: PathBuf::from(base_path), base_url: base_url.to_string(), max_size }
    }

    /// Stores an image (jpeg/png/webp, type sniffed from content) as `<folder>/<uuid>.<ext>`
    /// and returns the relative path with forward slashes.
    pub async fn upload(&self, up: &Upload<'_>, folder: &str) -> Result<String, StorageError> {
        if up.data.len() as i64 > self.max_size {
            return Err(StorageError::Invalid(format!("file exceeds max size of {} bytes", self.max_size)));
        }
        let ct = infer::get(up.data).map(|t| t.mime_type()).unwrap_or("application/octet-stream");
        // Never trust the client extension: the type decides it.
        let Some(ext) = image_ext(ct) else {
            return Err(StorageError::Invalid(format!("unsupported file type: {ct}")));
        };
        self.write(folder, &format!("{}{}", Uuid::new_v4(), ext), up.data).await
    }

    /// Like `upload`, or a document whose extension is allowed, stored as `<uuid>_<name>.<ext>`.
    pub async fn upload_file(&self, up: &Upload<'_>, folder: &str) -> Result<String, StorageError> {
        let p = Path::new(up.filename);
        let ext = p.extension().and_then(|e| e.to_str()).map(|e| format!(".{}", e.to_lowercase())).unwrap_or_default();
        if !ALLOWED_FILE_EXT.contains(&ext.as_str()) {
            return self.upload(up, folder).await;
        }
        if up.data.len() as i64 > self.max_size {
            return Err(StorageError::Invalid(format!("file exceeds max size of {} bytes", self.max_size)));
        }
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let mut base: String = stem
            .chars()
            .map(|r| if matches!(r, '-' | '_' | ' ' | '.') || r.is_ascii_alphanumeric() { r } else { '_' })
            .collect();
        base.truncate(80);
        self.write(folder, &format!("{}_{}{}", Uuid::new_v4(), base, ext), up.data).await
    }

    async fn write(&self, folder: &str, filename: &str, data: &[u8]) -> Result<String, StorageError> {
        let dir = self.base_path.join(folder);
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(dir.join(filename), data).await?;
        Ok(format!("{}/{}", folder.trim_matches('/'), filename))
    }

    pub async fn delete(&self, rel: &str) -> Result<(), StorageError> {
        match tokio::fs::remove_file(self.resolve(rel)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn get_url(&self, rel: &str) -> String {
        format!("{}/{}", self.base_url.trim_end_matches('/'), rel.trim_start_matches('/'))
    }

    /// Reads a stored file; "../" can't climb out of the base path.
    pub async fn read(&self, rel: &str) -> Result<(Vec<u8>, std::time::SystemTime), StorageError> {
        let full = self.resolve(rel);
        let meta = tokio::fs::metadata(&full).await.map_err(|_| StorageError::NotFound)?;
        if meta.is_dir() {
            return Err(StorageError::NotFound);
        }
        let data = tokio::fs::read(&full).await.map_err(|_| StorageError::NotFound)?;
        Ok((data, meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH)))
    }

    fn resolve(&self, rel: &str) -> PathBuf {
        let mut out = self.base_path.clone();
        for c in Path::new(rel).components() {
            if let Component::Normal(p) = c {
                out.push(p);
            }
        }
        out
    }
}
