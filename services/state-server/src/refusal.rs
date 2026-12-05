//! Requests that fail.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use qordia_auth::TokenError;
use qordia_core::{Classify, CoreError, ErrorCode};
use qordia_runtime::to_platform_error;
use qordia_workspace::StoreError;

/// Why a request failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refusal {
    #[error("the request has no access token")]
    NoToken,
    #[error(transparent)]
    Token(#[from] TokenError),
    #[error("the sign-in provider's keys are not here yet")]
    NoKeys,
    #[error("there is no such place")]
    NoPlace,
    #[error("the path is malformed: {0}")]
    Path(String),
    #[error("the user has too many streams of changes open: {0}")]
    Streams(CoreError),
    #[error("the body is no document: {0}")]
    Body(String),
    #[error("the body is too long")]
    TooLong,
    #[error("there is no such document")]
    NotFound,
    #[error(
        "the request needs an `If-Match` with an ETag, or `If-None-Match: *` for a new document"
    )]
    Unconditional,
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Classify for Refusal {
    fn code(&self) -> ErrorCode {
        match self {
            Self::NoToken | Self::Token(_) => ErrorCode::Unauthenticated,
            Self::NoKeys => ErrorCode::Unavailable,
            Self::NoPlace | Self::Path(_) | Self::Body(_) | Self::Unconditional => {
                ErrorCode::InvalidInput
            }
            Self::TooLong | Self::Streams(_) => ErrorCode::LimitExceeded,
            Self::NotFound => ErrorCode::NotFound,
            Self::Store(error) => error.code(),
        }
    }
}

impl Refusal {
    fn status(&self) -> StatusCode {
        match self.code() {
            _ if matches!(self, Self::Unconditional) => StatusCode::PRECONDITION_REQUIRED,
            _ if matches!(self, Self::Streams(_)) => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::InvalidInput => StatusCode::BAD_REQUEST,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::PermissionDenied => StatusCode::FORBIDDEN,
            ErrorCode::Unauthenticated => StatusCode::UNAUTHORIZED,
            ErrorCode::LimitExceeded => StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::Conflict => StatusCode::PRECONDITION_FAILED,
            ErrorCode::Timeout | ErrorCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let status = self.status();
        let mut error = to_platform_error(&self);
        if status.is_server_error() {
            // It may say more of the database than users should know.
            tracing::error!(error = error.message, "a request failed");
            "the state service has a problem".clone_into(&mut error.message);
        }
        let mut response = (status, Json(error)).into_response();
        if status == StatusCode::UNAUTHORIZED {
            let scheme = HeaderValue::from_static("Bearer");
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, scheme);
        }
        response
    }
}
