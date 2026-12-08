//! `/api/v1/files`: upload, download and delete persistent files by id.

use axum::Json;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use caviar_core::files::{FileError, sanitize_filename};
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::files::StoredFileDto;
use caviar_storage::files::StoredFile;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, parse_id};

/// Maximum request body for file uploads.
pub const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;

/// Types safe to render inline on our own origin. Anything else (HTML, SVG, XML…) is
/// served as an attachment so it can never run script with the user's session.
const INLINE_TYPES: &[&str] = &[
    "application/pdf",
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "text/plain",
    "text/csv",
    "application/json",
];

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .merge(
            OpenApiRouter::new()
                .routes(routes!(upload))
                .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES)),
        )
        .routes(routes!(download, remove))
        .routes(routes!(metadata))
}

pub fn stored_file_dto(file: StoredFile) -> StoredFileDto {
    StoredFileDto {
        id: file.id,
        original_filename: file.original_filename,
        mime_type: file.mime_type,
        size_bytes: file.size_bytes,
        sha256: file.sha256,
        created_at: file.created_at,
    }
}

impl From<FileError> for ApiError {
    fn from(err: FileError) -> Self {
        match err {
            FileError::MissingOnDisk(_) => {
                tracing::error!("{err}");
                ApiError::new(StatusCode::GONE, "file_missing", "File content is missing")
            }
            other => ApiError::internal(other),
        }
    }
}

/// `POST /files` form: any number of file parts.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct UploadFilesForm {
    #[schema(value_type = Vec<String>, format = Binary)]
    files: Vec<Vec<u8>>,
}

/// Saves every file part of a `multipart/form-data` body; returns them in order.
#[utoipa::path(post, path = "/files", request_body(content_type = "multipart/form-data", content = UploadFilesForm), responses((status = 201, body = Vec<StoredFileDto>), (status = 422, body = ApiErrorResponse)), tag = "files")]
async fn upload(
    State(state): State<AppState>,
    _auth: RequireFull,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<Vec<StoredFileDto>>), ApiError> {
    let mut saved = Vec::new();
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(err) => {
                return Err(ApiError::new(
                    err.status(),
                    "invalid_upload",
                    err.body_text(),
                ));
            }
        };
        let Some(filename) = field.file_name().map(str::to_owned) else {
            continue; // Plain form fields are ignored.
        };
        let mime = field.content_type().unwrap_or_default().to_owned();
        let bytes = field
            .bytes()
            .await
            .map_err(|err| ApiError::new(err.status(), "invalid_upload", err.body_text()))?;
        let file = state.files.save_bytes(&filename, &mime, &bytes).await?;
        tracing::info!(file_id = %file.id, size = file.size_bytes, "file uploaded");
        saved.push(stored_file_dto(file));
    }
    if saved.is_empty() {
        return Err(ApiError::unprocessable(
            "no_files",
            "The upload contained no file parts",
        ));
    }
    Ok((StatusCode::CREATED, Json(saved)))
}

/// `Content-Disposition` value with a filename that cannot break out of the header.
pub fn content_disposition(kind: &str, filename: &str) -> HeaderValue {
    let safe = sanitize_filename(filename);
    HeaderValue::from_str(&format!("{kind}; filename=\"{safe}\""))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

#[utoipa::path(get, path = "/files/{id}", params(("id" = Uuid, Path)), responses((status = 200, description = "File content", content_type = "application/octet-stream", body = String), (status = 404, body = ApiErrorResponse)), tag = "files")]
async fn download(
    State(state): State<AppState>,
    _auth: RequireRead,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let id = parse_id(&id)?;
    let (meta, bytes) = state
        .files
        .read_bytes(id)
        .await?
        .ok_or_else(|| ApiError::not_found("File not found"))?;

    Ok(file_response(
        bytes,
        &meta.mime_type,
        &meta.original_filename,
    ))
}

/// A file's name, type and size without its content.
#[utoipa::path(get, path = "/files/{id}/meta", tag = "files",
    params(("id" = uuid::Uuid, Path)),
    responses((status = 200, body = StoredFileDto), (status = 404, body = ApiErrorResponse)))]
async fn metadata(
    State(state): State<AppState>,
    _auth: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<StoredFileDto>, ApiError> {
    let meta = state
        .files
        .get_meta(parse_id(&id)?)
        .await?
        .ok_or_else(|| ApiError::not_found("File not found"))?;
    Ok(Json(stored_file_dto(meta)))
}

/// A download response: safe types inline, everything else as an attachment, never
/// sniffed.
pub fn file_response(bytes: Vec<u8>, mime: &str, filename: &str) -> Response {
    let mime = mime.to_ascii_lowercase();
    let inline = INLINE_TYPES.contains(&mime.as_str());
    let content_type = HeaderValue::from_str(&mime)
        .ok()
        .filter(|_| inline)
        .unwrap_or_else(|| HeaderValue::from_static("application/octet-stream"));

    let mut response = Body::from(bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, content_type);
    headers.insert(
        header::CONTENT_DISPOSITION,
        content_disposition(if inline { "inline" } else { "attachment" }, filename),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    response
}

#[utoipa::path(delete, path = "/files/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "files")]
async fn remove(
    State(state): State<AppState>,
    _auth: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    if state.files.delete(id).await? {
        tracing::info!(file_id = %id, "file deleted");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("File not found"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disposition_cannot_inject_headers() {
        let v = content_disposition("inline", "evil\"\r\nSet-Cookie: x=1.pdf");
        assert_eq!(
            v.to_str().unwrap(),
            "inline; filename=\"evil_Set-Cookie_x_1.pdf\""
        );
    }
}
