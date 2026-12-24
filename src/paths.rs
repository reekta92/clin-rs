pub use clin_core::paths::*;

pub(crate) fn discover(config_file: std::path::PathBuf) -> anyhow::Result<AppPaths> {
    #[cfg(not(test))]
    {
        AppPaths::discover(config_file)
    }
    #[cfg(test)]
    {
        static SUPPORT: std::sync::LazyLock<tempfile::TempDir> =
            std::sync::LazyLock::new(|| tempfile::tempdir().expect("isolated test support paths"));
        let root = SUPPORT
            .path()
            .join(format!("{:016x}", vault_cache_digest(&config_file)));
        AppPaths::from_roots(
            config_file,
            root.join("config"),
            root.join("data"),
            root.join("cache"),
        )
    }
}
