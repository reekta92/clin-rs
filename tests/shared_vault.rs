use clin::{config::ClinConfig, storage::Storage};

#[test]
fn public_clin_imports_use_shared_types() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let config = ClinConfig::default();
    let storage: clin_core::storage::Storage =
        Storage::open_existing(&config, root.path(), &root.path().join("config.toml"))?;
    assert_eq!(storage.list_note_ids(false, false)?, Vec::<String>::new());
    assert!(!root.path().join(".clin").exists());
    Ok(())
}
