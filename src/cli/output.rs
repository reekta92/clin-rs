use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use std::io::{self, Write};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize)]
struct Envelope<T> {
    schema_version: u32,
    data: T,
    warnings: Vec<String>,
}

pub(crate) struct Output {
    pub data: Value,
    pub text: String,
    pub warnings: Vec<String>,
    pub partial: bool,
}

impl Output {
    pub fn new(data: impl Serialize, text: impl Into<String>) -> Result<Self> {
        Ok(Self {
            data: serde_json::to_value(data)?,
            text: text.into(),
            warnings: Vec::new(),
            partial: false,
        })
    }

    pub fn write(self, json: bool) -> Result<()> {
        let mut stdout = io::stdout().lock();
        if json {
            serde_json::to_writer(
                &mut stdout,
                &Envelope {
                    schema_version: SCHEMA_VERSION,
                    data: self.data,
                    warnings: self.warnings,
                },
            )?;
            writeln!(stdout)?;
        } else {
            stdout.write_all(self.text.as_bytes())?;
            for warning in self.warnings {
                writeln!(io::stderr().lock(), "warning: {warning}")?;
            }
        }
        stdout.flush()?;
        if self.partial {
            return Err(OperationError::new(
                ErrorCode::PartialCompletion,
                "Operation incomplete; inspect the returned results and warnings.",
            )
            .into());
        }
        Ok(())
    }
}

pub fn error_code(error: &anyhow::Error) -> ErrorCode {
    if let Some(error) = error.downcast_ref::<OperationError>() {
        return error.code;
    }
    if let Some(std::fs::TryLockError::WouldBlock) = error.downcast_ref::<std::fs::TryLockError>() {
        return ErrorCode::Busy;
    }
    if let Some(error) = error.downcast_ref::<io::Error>() {
        return match error.kind() {
            io::ErrorKind::NotFound => ErrorCode::NotFound,
            io::ErrorKind::AlreadyExists => ErrorCode::DestinationExists,
            io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
            io::ErrorKind::WouldBlock => ErrorCode::Busy,
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => ErrorCode::InvalidInput,
            io::ErrorKind::TimedOut => ErrorCode::Timeout,
            io::ErrorKind::Interrupted => ErrorCode::Interrupted,
            io::ErrorKind::Unsupported => ErrorCode::Unsupported,
            _ => ErrorCode::Internal,
        };
    }
    ErrorCode::Internal
}

pub(crate) fn write_error(error: &anyhow::Error, json: bool) -> u8 {
    let code = error_code(error);
    if let Some(partial) = error.downcast_ref::<OperationError>()
        && partial.code == ErrorCode::PartialCompletion
        && partial.details.get("published").is_some()
        && let Ok(output) = Output::new(&partial.details, format!("{}\n", partial.details))
    {
        let _ = output.write(json);
    }
    let mut stderr = io::stderr().lock();
    if json {
        let fallback = OperationError::new(
            code,
            match code {
                ErrorCode::NotFound => "Requested path was not found.",
                ErrorCode::DestinationExists => "Destination already exists.",
                ErrorCode::PermissionDenied => "Access denied or document is read-only.",
                ErrorCode::Busy => "Another operation holds the required lock; retry shortly.",
                ErrorCode::InvalidInput => "Input is invalid; check its format and encoding.",
                _ => "Operation failed.",
            },
        );
        let detail = error.downcast_ref::<OperationError>().unwrap_or(&fallback);
        let _ = serde_json::to_writer(
            &mut stderr,
            &serde_json::json!({
                "schema_version": SCHEMA_VERSION, "error": detail,
            }),
        );
        let _ = writeln!(stderr);
    } else {
        let _ = writeln!(stderr, "error: {error:#}");
    }
    code.exit_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_classification_preserves_typed_causes_without_matching_messages() {
        let error = anyhow::Error::new(OperationError::new(ErrorCode::StaleRevision, "detail"))
            .context("additional context");
        assert_eq!(error_code(&error), ErrorCode::StaleRevision);
        let error = anyhow::Error::new(io::Error::from(io::ErrorKind::PermissionDenied))
            .context("additional context");
        assert_eq!(error_code(&error), ErrorCode::PermissionDenied);
        assert_eq!(
            error_code(&anyhow::anyhow!(
                "not found; permission denied; changed on disk"
            )),
            ErrorCode::Internal
        );
    }
}
