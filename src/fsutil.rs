use anyhow::{Context, Result};
use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

/// True when `hard_link` failed because the filesystem does not support hard links.
fn is_hard_link_unsupported(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::Unsupported
            | std::io::ErrorKind::PermissionDenied
            | std::io::ErrorKind::CrossesDevices
    )
}

/// Publish `source` to `target` without overwriting an existing file.
/// Prefers `fs::hard_link`; falls back to exclusive creation (`create_new`) when
/// the filesystem does not support hard links (e.g. Rclone Mount, FAT, SMB).
fn publish_new_with(
    source: &Path,
    target: &Path,
    mode: Option<u32>,
    link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<()> {
    match link(source, target) {
        Ok(()) => Ok(()),
        Err(error) if is_hard_link_unsupported(&error) => {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(mode.unwrap_or(0o666));
            }
            #[cfg(not(unix))]
            let _ = mode;
            let mut dest = options.open(target)?;
            let copy_result = (|| -> Result<()> {
                #[cfg(unix)]
                if let Some(mode) = mode {
                    use std::os::unix::fs::PermissionsExt;
                    dest.set_permissions(fs::Permissions::from_mode(mode))
                        .context("failed to set permissions on destination file")?;
                }
                let mut src = fs::File::open(source)?;
                std::io::copy(&mut src, &mut dest)?;
                dest.sync_all().context("failed to sync destination file")?;
                Ok(())
            })();
            drop(dest);
            if let Err(err) = copy_result {
                let _ = fs::remove_file(target);
                return Err(err);
            }
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

/// Publish `source` at `target` without overwriting an existing file, falling back
/// to exclusive copy when hard links are unsupported by the filesystem.
pub fn link_or_copy_new(source: &Path, target: &Path) -> Result<()> {
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(fs::metadata(source)?.permissions().mode())
    };
    #[cfg(not(unix))]
    let mode = None;
    publish_new_with(source, target, mode, |src, dst| fs::hard_link(src, dst))
}

/// Core atomic write: write data to a temp file in the same directory,
/// sync it (unix only), optionally set permissions (unix only), then
/// atomically rename over `path`.
fn atomic_publish(
    path: &Path,
    mode: Option<u32>,
    replace: bool,
    write: impl FnOnce(&mut fs::File) -> Result<()>,
) -> Result<()> {
    #[cfg(unix)]
    let mut mode = mode;
    if replace {
        match fs::metadata(path) {
            Ok(metadata) => {
                if metadata.permissions().readonly() {
                    return Err(crate::operation::OperationError::new(
                        crate::operation::ErrorCode::PermissionDenied,
                        format!("file is read-only: {}", path.display()),
                    )
                    .into());
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    mode = mode.or(Some(metadata.permissions().mode()));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("failed to inspect replacement destination"),
        }
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("tmp"),
        uuid::Uuid::new_v4()
    ));
    let _guard = TempFileGuard::new(tmp.clone());
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode.unwrap_or(0o666));
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options
        .open(&tmp)
        .with_context(|| format!("failed to create {}", tmp.display()))?;
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(mode))
            .context("failed to set permissions on temp file")?;
    }
    write(&mut file).with_context(|| format!("failed to write {}", tmp.display()))?;
    file.sync_all().context("failed to sync temp file")?;
    drop(file);

    if replace {
        fs::rename(&tmp, path).map_err(anyhow::Error::from)
    } else {
        // Prefer hard link for atomic non-replacing publish; fall back to create_new on
        // filesystems without hard-link support (e.g. Rclone Mount).
        publish_new_with(&tmp, path, mode, |src, dst| fs::hard_link(src, dst))
    }
    .with_context(|| format!("failed to publish {}", path.display()))?;
    #[cfg(unix)]
    if let Err(error) = fs::File::open(parent).and_then(|directory| directory.sync_all()) {
        let mut failure = crate::operation::OperationError::new(
            crate::operation::ErrorCode::PartialCompletion,
            "Bytes were published, but syncing the publication directory failed.",
        );
        failure.details = serde_json::json!({"published": true, "path": path});
        return Err(anyhow::Error::new(failure).context(error));
    }
    Ok(())
}

fn atomic_write_impl(path: &Path, data: &[u8], mode: Option<u32>, replace: bool) -> Result<()> {
    atomic_publish(path, mode, replace, |file| {
        std::io::Write::write_all(file, data)?;
        Ok(())
    })
}

/// Stream a regular file into an atomic publication, retaining source permissions.
pub fn atomic_copy(source: &Path, destination: &Path, replace: bool) -> Result<()> {
    atomic_copy_impl(source, destination, replace, None)
}

pub(crate) fn atomic_copy_checked(
    source: &Path,
    destination: &Path,
    replace: bool,
    expected: &[u8; 32],
) -> Result<()> {
    atomic_copy_impl(source, destination, replace, Some(expected))
}

fn atomic_copy_impl(
    source: &Path,
    destination: &Path,
    replace: bool,
    expected: Option<&[u8; 32]>,
) -> Result<()> {
    anyhow::ensure!(
        fs::symlink_metadata(source)?.is_file(),
        "copy source must be a regular non-symlink file"
    );
    let mut source = fs::File::open(source)?;
    let before = source.metadata()?;
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        let mut mode = source.metadata()?.permissions().mode();
        if replace {
            match fs::metadata(destination) {
                Ok(metadata) => mode &= metadata.permissions().mode(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Some(mode)
    };
    #[cfg(not(unix))]
    let mode = None;
    atomic_publish(destination, mode, replace, |file| {
        let copied = if let Some(expected) = expected {
            use std::io::{Read, Write};
            let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
            let mut buffer = [0; 16 * 1024];
            let mut copied = 0u64;
            loop {
                let count = source.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                digest.update(&buffer[..count]);
                file.write_all(&buffer[..count])?;
                copied += count as u64;
            }
            anyhow::ensure!(
                digest.finish().as_ref() == expected,
                crate::operation::OperationError::new(
                    crate::operation::ErrorCode::StaleRevision,
                    "Copy source changed; destination retained."
                )
            );
            copied
        } else {
            std::io::copy(&mut source, file)?
        };
        let after = source.metadata()?;
        anyhow::ensure!(
            copied == before.len()
                && after.len() == before.len()
                && after.modified().ok() == before.modified().ok(),
            crate::operation::OperationError::new(
                crate::operation::ErrorCode::StaleRevision,
                "Copy source changed during reading; destination retained."
            )
        );
        Ok(())
    })
}

/// Write `data` to `path` atomically using a temp file + rename.
/// On unix the temp file is synced before rename; permissions are umask-default.
pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    atomic_write_impl(path, data, None, true)
}

/// Publish complete bytes as a new file; never replace an existing destination.
pub fn atomic_create(path: &Path, data: &[u8]) -> Result<()> {
    atomic_write_impl(path, data, None, false)
}

/// Create a private temporary source without replacing an existing file.
pub(crate) fn atomic_create_private(path: &Path, data: &[u8]) -> Result<()> {
    #[cfg(unix)]
    let mode = Some(0o600);
    #[cfg(not(unix))]
    let mode = None;
    atomic_write_impl(path, data, mode, false)
}

/// Replace an existing file while preserving its Unix permission bits.
pub fn atomic_write_preserving_permissions(path: &Path, data: &[u8]) -> Result<()> {
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(fs::metadata(path)?.permissions().mode())
    };
    #[cfg(not(unix))]
    let mode = None;
    atomic_write_impl(path, data, mode, true)
}

/// Publish a duplicate without broadening its source's Unix permissions.
pub fn atomic_create_preserving_permissions(path: &Path, source: &Path, data: &[u8]) -> Result<()> {
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(fs::metadata(source)?.permissions().mode())
    };
    #[cfg(not(unix))]
    let mode = {
        let _ = source;
        None
    };
    atomic_write_impl(path, data, mode, false)
}

/// Write the string `s` to `path` atomically via [`atomic_write`].
pub fn atomic_write_str(path: &Path, s: &str) -> Result<()> {
    atomic_write(path, s.as_bytes())
}

/// Like [`atomic_write`] but sets file permissions to `mode` before syncing.
#[cfg(unix)]
pub fn atomic_write_with_mode(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    atomic_write_impl(path, data, Some(mode), true)
}

#[cfg(not(unix))]
pub fn atomic_write_with_mode(path: &Path, data: &[u8], _mode: u32) -> Result<()> {
    atomic_write(path, data)
}

/// Best-effort removal of orphaned clin plaintext temp files from a previous
/// crashed session. Removes files in temp_dir matching prefix `clin_` whose
/// mtime is older than 24h. Ignores all errors. Safe under concurrent clin
/// instances (24h threshold never touches an active session's fresh file).
pub fn cleanup_orphaned_temp_files() {
    const MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 3600);
    let now = std::time::SystemTime::now();
    let clin_temp = std::env::temp_dir().join("clin");
    let _ = std::fs::create_dir_all(&clin_temp);
    let Ok(entries) = std::fs::read_dir(&clin_temp) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with("clin_") {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && let Ok(mtime) = meta.modified()
            && now
                .duration_since(mtime)
                .map(|d| d < MAX_AGE)
                .unwrap_or(true)
        {
            continue; // too fresh — may belong to a running session
        }
        // matches both `clin_{uuid}.md` and `clin_md_<rand>` (tempfile prefix)
        let _ = std::fs::remove_file(entry.path());
    }
}

/// Unique temp-file path in the clin temp dir (`<tmp>/clin/`), cleaned by
/// `cleanup_orphaned_temp_files` after 24h if a session crashes.
pub fn unique_temp_path(suffix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("clin");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!(
        "clin_{}.{}",
        uuid::Uuid::new_v4(),
        suffix.trim_start_matches('.')
    ))
}

/// RAII guard: removes a non-secret temp file on drop.
pub struct TempFileGuard(PathBuf);

impl TempFileGuard {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// RAII guard: zero-fills then removes a file containing secret plaintext on drop.
pub struct SecretTempFile(Option<PathBuf>);

/// Parse the configured editor using the same whitespace convention as the TUI.
pub(crate) fn external_command(specification: &str) -> std::process::Command {
    let mut parts = specification.split_whitespace();
    let mut command = std::process::Command::new(parts.next().unwrap_or("vi"));
    command.args(parts);
    command
}

impl SecretTempFile {
    pub fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    /// Retain failed editor output, outside the orphan-cleanup filename prefix.
    pub fn persist(mut self) -> PathBuf {
        let path = self.0.take().expect("temporary file is owned");
        let retained = path.with_file_name(format!("retained-{}.md", uuid::Uuid::new_v4()));
        match fs::rename(&path, &retained) {
            Ok(()) => retained,
            Err(_) => path,
        }
    }
}

impl Drop for SecretTempFile {
    fn drop(&mut self) {
        let Some(path) = &self.0 else {
            return;
        };
        if let Ok(len) = std::fs::metadata(path).map(|m| m.len()) {
            let _ = std::fs::write(path, vec![0u8; len as usize]);
        }
        let _ = std::fs::remove_file(path);
    }
}

/// Remove a file, returning `true` if it existed.
pub fn remove_file_if_exists(path: &Path) -> std::io::Result<bool> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// True when both paths resolve to the same file (device+inode / file index).
/// False on any error — callers treat "unknown" as "different file".
pub fn is_same_file(a: &Path, b: &Path) -> bool {
    same_file::is_same_file(a, b).unwrap_or(false)
}

/// Strip ASCII/Unicode control characters from a string destined for the
/// terminal. Borrows the input when it is already clean.
pub fn sanitize_for_terminal(s: &str) -> Cow<'_, str> {
    let needs_sanitization = s.chars().any(char::is_control);
    if needs_sanitization {
        Cow::Owned(s.chars().filter(|c| !c.is_control()).collect())
    } else {
        Cow::Borrowed(s)
    }
}

/// Truncate `s` to at most `max` bytes (ellipsis included) on a char boundary,
/// appending `…`. Returns the input unchanged when it already fits.
pub fn truncate_ellipsis(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    if end == 0 {
        return String::new();
    }
    let mut end = end.saturating_sub(1);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    if end == 0 {
        return s
            .chars()
            .next()
            .map(|c| format!("{c}…"))
            .unwrap_or_default();
    }
    format!("{}…", &s[..end])
}
/// Return true if `bin` exists and is executable on PATH.
pub fn can_run(bin: &str) -> bool {
    which::which(bin).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_copy_does_not_publish_bytes_outside_the_expected_revision() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        let destination = root.path().join("destination");
        fs::write(&source, b"new bytes")?;
        fs::write(&destination, b"retained")?;
        assert!(atomic_copy_checked(&source, &destination, true, &[0; 32]).is_err());
        assert_eq!(fs::read(&destination)?, b"retained");
        let digest = ring::digest::digest(&ring::digest::SHA256, b"new bytes");
        atomic_copy_checked(
            &source,
            &destination,
            true,
            &digest.as_ref().try_into().unwrap(),
        )?;
        assert_eq!(fs::read(destination)?, b"new bytes");
        Ok(())
    }

    #[test]
    fn atomic_copies_preserve_bytes_permissions_and_existing_destinations() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        let destination = root.path().join("destination");
        fs::write(&source, b"original")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&source, fs::Permissions::from_mode(0o600))?;
        }
        atomic_copy(&source, &destination, false)?;
        assert_eq!(fs::read(&destination)?, b"original");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&destination)?.permissions().mode() & 0o777,
                0o600
            );
        }
        fs::write(&source, b"new")?;
        assert!(atomic_copy(&source, &destination, false).is_err());
        assert_eq!(fs::read(&destination)?, b"original");
        atomic_copy(&source, &destination, true)?;
        assert_eq!(fs::read(&destination)?, b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&source, fs::Permissions::from_mode(0o644))?;
            atomic_copy(&source, &destination, true)?;
            assert_eq!(
                fs::metadata(&destination)?.permissions().mode() & 0o777,
                0o600
            );
        }
        Ok(())
    }

    #[test]
    fn atomic_write_with_mode_sets_perms_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("clin_fsutil_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret.txt");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            atomic_write_with_mode(&path, b"hello", 0o600).unwrap();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        }

        #[cfg(not(unix))]
        {
            atomic_write(&path, b"hello").unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_create_does_not_replace_or_leave_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.base");
        atomic_create(&path, b"original").unwrap();
        assert!(atomic_create(&path, b"replacement").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn publish_new_falls_back_when_hard_link_unsupported_and_preserves_collision_guard() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join(".src.tmp");
        let dst = dir.path().join("note.md");
        fs::write(&src, b"hello vault").unwrap();

        let err_eperm = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let err_unsup = || std::io::Error::from(std::io::ErrorKind::Unsupported);

        #[cfg(unix)]
        let mode = Some(0o600);
        #[cfg(not(unix))]
        let mode = None;

        publish_new_with(&src, &dst, mode, |_, _| Err(err_eperm())).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"hello vault");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        // Must never overwrite an existing destination even in fallback mode.
        fs::write(&src, b"overwrite attempt").unwrap();
        let collision = publish_new_with(&src, &dst, mode, |_, _| Err(err_unsup()));
        assert!(collision.is_err());
        assert_eq!(fs::read(&dst).unwrap(), b"hello vault");

        // Cleans up destination if reading source fails during fallback copy.
        let missing = dir.path().join("missing.tmp");
        let dst2 = dir.path().join("note2.md");
        assert!(publish_new_with(&missing, &dst2, None, |_, _| Err(err_eperm())).is_err());
        assert!(!dst2.exists());
    }

    #[test]
    fn sanitize_strips_control_chars() {
        assert_eq!(sanitize_for_terminal("a\nb\tc\x07d"), "abcd");
        assert_eq!(sanitize_for_terminal("café 日本語"), "café 日本語");
    }

    #[test]
    fn truncate_ellipsis_respects_bytes_and_char_boundaries() {
        assert_eq!(truncate_ellipsis("hello", 4), "hel…");
        assert_eq!(truncate_ellipsis("hello", 10), "hello");
        assert_eq!(truncate_ellipsis("hello", 0), "");
        assert_eq!(truncate_ellipsis("café", 4), "ca…");
    }
}
