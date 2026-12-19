//! `EngineError` and its single mapping to the UI-facing `AppError` (ARCHITECTURE §9).

use std::io;

use sb_core::api::{AppError, ErrorCode};

/// Engine failures. Messages never carry URLs, tokens or file contents.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// A failure that needs no extra data (`not_found`, `probe_timeout`, `session_busy`, …).
    #[error("{0:?}")]
    Code(ErrorCode),
    /// Request field that failed validation.
    #[error("invalid input: {0}")]
    InvalidInput(&'static str),
    /// Remote answered 4xx/5xx.
    #[error("http status {0}")]
    HttpStatus(u16),
    /// Helper could not start or apply changes; the reason is a code-like string.
    #[error("helper failed: {0}")]
    HelperFailed(String),
    /// The platform could not bind a socket to the channel's adapter.
    #[error("socket bind to channel failed")]
    BindFailed,
    #[error("tls: {0}")]
    Tls(#[from] rustls::Error),
    #[error("io: {0}")]
    Io(#[from] io::Error),
    /// Validation result from sb-core, passed through unchanged.
    #[error(transparent)]
    App(#[from] AppError),
    /// Unexpected; the context is logged, the UI sees `internal`.
    #[error("internal: {0}")]
    Internal(&'static str),
}

impl From<ErrorCode> for EngineError {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}

impl From<EngineError> for AppError {
    fn from(err: EngineError) -> Self {
        match err {
            EngineError::Code(code) => AppError::new(code),
            EngineError::InvalidInput(field) => AppError::invalid_input(field),
            EngineError::HttpStatus(status) => {
                AppError::new(ErrorCode::HttpStatus).with_param("status", i64::from(status))
            }
            EngineError::HelperFailed(reason) => {
                AppError::new(ErrorCode::HelperFailed).with_param("reason", reason.as_str())
            }
            EngineError::BindFailed => AppError::new(ErrorCode::ConnectFailed),
            EngineError::Tls(_) => AppError::new(ErrorCode::TlsFailed),
            EngineError::Io(e) => AppError::new(io_code(&e)),
            EngineError::App(app) => app,
            EngineError::Internal(context) => {
                tracing::error!(context, "internal engine error");
                AppError::new(ErrorCode::Internal)
            }
        }
    }
}

/// Disk-full and permission errors keep their meaning; a TLS failure wrapped in io stays `tls_failed`.
fn io_code(err: &io::Error) -> ErrorCode {
    if err
        .get_ref()
        .is_some_and(|inner| inner.is::<rustls::Error>())
    {
        return ErrorCode::TlsFailed;
    }
    match err.kind() {
        io::ErrorKind::StorageFull => ErrorCode::DiskFull,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            ErrorCode::NoWritePermission
        }
        kind => {
            tracing::error!(?kind, "unmapped io error");
            ErrorCode::Internal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(err: EngineError) -> ErrorCode {
        AppError::from(err).code
    }

    #[test]
    fn io_and_tls_errors_map_to_codes() {
        let full = io::Error::from(io::ErrorKind::StorageFull);
        assert_eq!(code(full.into()), ErrorCode::DiskFull);
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(code(denied.into()), ErrorCode::NoWritePermission);
        let tls = rustls::Error::General("bad cert".into());
        assert_eq!(code(tls.clone().into()), ErrorCode::TlsFailed);
        let wrapped = io::Error::new(io::ErrorKind::InvalidData, tls);
        assert_eq!(code(wrapped.into()), ErrorCode::TlsFailed);
        assert_eq!(code(EngineError::Internal("x")), ErrorCode::Internal);
    }

    #[test]
    fn status_and_reason_become_params() {
        let app = AppError::from(EngineError::HttpStatus(404));
        assert_eq!(
            app,
            AppError::new(ErrorCode::HttpStatus).with_param("status", 404_i64)
        );
        let helper = AppError::from(EngineError::HelperFailed("pipe_denied".into()));
        assert_eq!(helper.code, ErrorCode::HelperFailed);
        assert_eq!(code(ErrorCode::NotFound.into()), ErrorCode::NotFound);
    }
}
