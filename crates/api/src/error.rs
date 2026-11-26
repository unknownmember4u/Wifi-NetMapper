use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use database::DbError;
use scanner::interface::ScannerError;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct ErrorDetail {
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub error: ErrorDetail,
}

/// Sanitized API error type.
///
/// Internal details (filesystem paths, SQLite error strings, OS errors) are logged
/// internally via `tracing` and never leaked in HTTP responses.
#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    PayloadTooLarge(String),
    NetworkUnavailable(String),
    GatewayTimeout(String),
    Internal(String),
}

impl ApiError {
    pub fn from_db(err: DbError) -> Self {
        match err {
            DbError::NotFound(_) => Self::NotFound("Device not found".to_string()),
            other => {
                tracing::error!("Database error in API handler: {}", other);
                Self::Internal("Database operation failed".to_string())
            }
        }
    }

    pub fn from_scanner(err: ScannerError) -> Self {
        match err {
            ScannerError::NoActiveInterface
            | ScannerError::GatewayNotFound
            | ScannerError::InvalidNetwork => {
                Self::NetworkUnavailable("Active network context is unavailable".to_string())
            }
            other => {
                tracing::warn!("Scanner context unavailable: {}", other);
                Self::NetworkUnavailable("Active network context is unavailable".to_string())
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            ApiError::BadRequest(msg) => (StatusCode::BAD_REQUEST, "bad_request", msg),
            ApiError::NotFound(msg) => (StatusCode::NOT_FOUND, "not_found", msg),
            ApiError::Conflict(msg) => (StatusCode::CONFLICT, "scan_in_progress", msg),
            ApiError::PayloadTooLarge(msg) => {
                (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large", msg)
            }
            ApiError::NetworkUnavailable(msg) => {
                (StatusCode::SERVICE_UNAVAILABLE, "network_unavailable", msg)
            }
            ApiError::GatewayTimeout(msg) => (StatusCode::GATEWAY_TIMEOUT, "scan_timeout", msg),
            ApiError::Internal(msg) => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error", msg),
        };

        let body = Json(ErrorResponse {
            error: ErrorDetail { code, message },
        });
        (status, body).into_response()
    }
}

