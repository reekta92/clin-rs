use crate::operation::{ErrorCode, OperationError};
use anyhow::{Context, Result};
use clap::Args;
use std::path::PathBuf;

pub(crate) const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Args, Debug, Default)]
#[group(multiple = false)]
pub struct ContentInput {
    /// Literal UTF-8 body content.
    #[arg(long, allow_hyphen_values = true)]
    pub body: Option<String>,
    /// Read UTF-8 content from this file (at most 16 MiB).
    #[arg(long)]
    pub input: Option<PathBuf>,
    /// Read UTF-8 content from stdin explicitly (at most 16 MiB).
    #[arg(long)]
    pub stdin: bool,
}

impl ContentInput {
    pub fn read(self) -> Result<Option<String>> {
        let content = if let Some(body) = self.body {
            Some(body)
        } else if let Some(path) = self.input {
            Some(crate::storage::documents::read_bounded_text(
                &path,
                MAX_TEXT_BYTES,
            )?)
        } else if self.stdin {
            Some(read_note_stdin(std::io::stdin().lock())?)
        } else {
            None
        };
        if content
            .as_ref()
            .is_some_and(|content| content.len() > MAX_TEXT_BYTES)
        {
            return Err(OperationError::new(
                ErrorCode::InvalidInput,
                "Note content exceeds 16 MiB safety limit.",
            )
            .into());
        }
        Ok(content)
    }

    pub fn read_required(self) -> Result<String> {
        self.read()?.ok_or_else(|| {
            OperationError::new(
                ErrorCode::InvalidInput,
                "Provide --body, --input FILE, or --stdin.",
            )
            .into()
        })
    }
}

fn read_note_stdin(input: impl std::io::Read) -> Result<String> {
    use std::io::Read;
    let mut text = String::new();
    input
        .take(MAX_TEXT_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .context("failed to read UTF-8 note body from stdin")?;
    if text.len() > MAX_TEXT_BYTES {
        return Err(OperationError::new(
            ErrorCode::InvalidInput,
            "stdin note body exceeds 16 MiB safety limit",
        )
        .into());
    }
    Ok(text)
}

/// Keep child editor output away from the command's result stream.
pub(crate) fn editor_stdout_to_stderr(command: &mut std::process::Command) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        command.stdout(std::io::stderr().as_fd().try_clone_to_owned()?);
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle;
        command.stdout(std::io::stderr().as_handle().try_clone_to_owned()?);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../stdin_tests.rs"]
mod stdin_tests;
