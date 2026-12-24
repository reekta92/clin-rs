use clin::config::ClinConfig;
use clin::operation::{ErrorCode, error_code};
use clin::storage::Storage;
use std::fs;

#[test]
fn inspection_and_competing_clients() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let profile = root.path().join("profile/config.toml");
    let config = ClinConfig::read_existing(&profile, true)?;
    let vault = root.path().join("vault");
    let open = || Storage::open_existing(&config, &vault, &profile);
    assert!(open().is_err());
    assert!(!vault.exists());
    fs::create_dir(&vault)?;
    let path = vault.join("one.md");
    let original = "\u{feff}# One\r\n[[Two]]\r\n";
    fs::write(&path, original)?;
    let (a, b) = (open()?, open()?);
    assert_eq!(a.list_note_ids(false, false)?, ["one.md"]);
    let first = a.load_note("one.md")?.baseline.expect("first revision");
    let second = b.load_note("one.md")?.baseline.expect("second revision");
    assert_eq!(first.source(), original);
    assert_eq!(fs::read_to_string(&path)?, original);
    assert_eq!(fs::read_dir(&vault)?.count(), 1);
    assert_eq!(fs::read_dir(root.path())?.count(), 1);

    a.saved_data_writer()?.save_document(&first, "winner\n")?;
    let working = String::from("unsaved\n");
    let stale = b.save_document(&second, &working).unwrap_err();
    assert_eq!(error_code(&stale), ErrorCode::StaleRevision);
    assert_eq!(fs::read_to_string(&path)?, "winner\n");
    let current = b.load_note("one.md")?.baseline.expect("reloaded revision");
    b.save_document(&current, &working)?;
    assert_eq!(fs::read_to_string(&path)?, working);
    Ok(())
}
