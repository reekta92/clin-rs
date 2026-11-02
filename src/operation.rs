//! Stable failures shared by saved-data commands and live control.
use serde::Serialize;
use serde_json::Value;
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Internal,
    InvalidInput,
    NotFound,
    StaleRevision,
    DestinationExists,
    AmbiguousTarget,
    Busy,
    RecoveryRequired,
    Unsupported,
    FeatureDisabled,
    PartialCompletion,
    PermissionDenied,
    Timeout,
    ProtocolMismatch,
    Interrupted,
}

impl ErrorCode {
    pub fn exit_status(self) -> u8 {
        match self {
            Self::Internal => 1,
            Self::InvalidInput => 2,
            Self::NotFound => 3,
            Self::StaleRevision | Self::DestinationExists | Self::AmbiguousTarget => 4,
            Self::Busy | Self::RecoveryRequired => 5,
            Self::Unsupported | Self::FeatureDisabled => 6,
            Self::PartialCompletion => 7,
            Self::PermissionDenied => 8,
            Self::Timeout => 9,
            Self::ProtocolMismatch => 10,
            Self::Interrupted => 130,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct OperationError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    pub details: Value,
}

impl OperationError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: code == ErrorCode::Busy,
            details: serde_json::json!({}),
        }
    }
}

impl fmt::Display for OperationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for OperationError {}

pub fn error_code(error: &anyhow::Error) -> ErrorCode {
    if let Some(error) = error.downcast_ref::<OperationError>() {
        return error.code;
    }
    if let Some(std::fs::TryLockError::WouldBlock) = error.downcast_ref::<std::fs::TryLockError>() {
        return ErrorCode::Busy;
    }
    if let Some(error) = error.downcast_ref::<std::io::Error>() {
        return match error.kind() {
            std::io::ErrorKind::NotFound => ErrorCode::NotFound,
            std::io::ErrorKind::AlreadyExists => ErrorCode::DestinationExists,
            std::io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
            std::io::ErrorKind::WouldBlock => ErrorCode::Busy,
            std::io::ErrorKind::InvalidInput | std::io::ErrorKind::InvalidData => {
                ErrorCode::InvalidInput
            }
            std::io::ErrorKind::TimedOut => ErrorCode::Timeout,
            std::io::ErrorKind::Interrupted => ErrorCode::Interrupted,
            std::io::ErrorKind::Unsupported => ErrorCode::Unsupported,
            _ => ErrorCode::Internal,
        };
    }
    ErrorCode::Internal
}
