//! `multipart/form-data` uploads into a job workspace (workflow runs and resumes).

use std::collections::HashSet;

use axum::extract::Multipart;
use caviar_core::files::sanitize_filename;
use caviar_core::workspace::WorkspaceHandle;
use caviar_protocol::jobs::UploadedFileDto;

use crate::error::ApiError;

/// Workspace folder that receives uploads.
pub const UPLOAD_DIR: &str = "uploads";

/// Fields of an upload: the JSON field (if sent) and the files saved.
pub struct Upload {
    pub json: Option<serde_json::Value>,
    pub files: Vec<UploadedFileDto>,
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::unprocessable("invalid_upload", message)
}

/// Client file names are names, not paths: separators and `..` are refused.
fn checked_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(invalid("uploaded files need a file name"));
    }
    if name.contains(['/', '\\', '\0']) || name == "." || name == ".." || name.starts_with("..") {
        return Err(invalid(format!("`{name}` is not a plain file name")));
    }
    Ok(sanitize_filename(name))
}

fn unique(taken: &mut HashSet<String>, name: String) -> String {
    if taken.insert(name.to_lowercase()) {
        return name;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), format!(".{ext}")),
        _ => (name.clone(), String::new()),
    };
    (2..)
        .map(|n| format!("{stem}-{n}{ext}"))
        .find(|c| taken.insert(c.to_lowercase()))
        .expect("an unused name exists")
}

/// Saves every file part under `uploads/` and parses the text field `json_field` as JSON.
/// Other text fields are ignored.
pub async fn read_upload(
    multipart: &mut Multipart,
    workspace: &WorkspaceHandle,
    json_field: &str,
) -> Result<Upload, ApiError> {
    let mut json = None;
    let mut files = Vec::new();
    let mut taken = HashSet::new();
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(e) => return Err(ApiError::new(e.status(), "invalid_upload", e.body_text())),
        };
        let file_name = field.file_name().map(str::to_owned);
        let field_name = field.name().unwrap_or_default().to_owned();
        let bytes = field
            .bytes()
            .await
            .map_err(|e| ApiError::new(e.status(), "invalid_upload", e.body_text()))?;
        match file_name {
            Some(raw) => {
                let name = unique(&mut taken, checked_name(&raw)?);
                let rel_path = format!("{UPLOAD_DIR}/{name}");
                workspace
                    .write_bytes(&rel_path, &bytes)
                    .await
                    .map_err(ApiError::internal)?;
                files.push(UploadedFileDto {
                    filename: raw.trim().to_owned(),
                    rel_path,
                    size_bytes: bytes.len() as u64,
                });
            }
            None if field_name == json_field => {
                let text = String::from_utf8(bytes.to_vec())
                    .map_err(|_| invalid(format!("`{json_field}` must be UTF-8 JSON")))?;
                if !text.trim().is_empty() {
                    json =
                        Some(serde_json::from_str(&text).map_err(|e| {
                            invalid(format!("`{json_field}` is not valid JSON: {e}"))
                        })?);
                }
            }
            None => {}
        }
    }
    Ok(Upload { json, files })
}

/// `value` (default `{}`) with `files` added; it must be a JSON object.
pub fn with_files(
    value: Option<serde_json::Value>,
    files: &[UploadedFileDto],
    what: &str,
) -> Result<serde_json::Value, ApiError> {
    let mut value = value.unwrap_or_else(|| serde_json::json!({}));
    if files.is_empty() {
        return Ok(value);
    }
    let Some(map) = value.as_object_mut() else {
        return Err(invalid(format!(
            "`{what}` must be a JSON object when files are uploaded"
        )));
    };
    map.insert(
        "files".into(),
        serde_json::to_value(files).map_err(ApiError::internal)?,
    );
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_and_unique() {
        assert!(checked_name("  ").is_err());
        assert!(checked_name("../etc/passwd").is_err());
        assert!(checked_name("a\\b.pdf").is_err());
        assert!(checked_name("..hidden").is_err());
        assert_eq!(checked_name("Fatura Jan.pdf").unwrap(), "Fatura_Jan.pdf");
        let mut taken = HashSet::new();
        assert_eq!(unique(&mut taken, "a.csv".into()), "a.csv");
        assert_eq!(unique(&mut taken, "a.csv".into()), "a-2.csv");
    }
}
