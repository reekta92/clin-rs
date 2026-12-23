use super::*;

fn fixture(root: &Path) -> Storage {
    Storage {
        data_dir: root.to_owned(),
        notes_dir: root.to_owned(),
        config_dir: root.join("config"),
        templates_dir: root.join("templates"),
        skip_dir_patterns: Vec::new(),
        frontmatter_policy: crate::frontmatter::WritePolicy::default(),
    }
}

#[test]
fn summaries_reject_files_over_the_document_limit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    let path = root.path().join("large.md");
    let file = fs::File::create(path)?;
    file.set_len(16 * 1024 * 1024 + 1)?;
    assert!(storage.load_note_summary("large.md").is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn scans_and_document_reads_reject_named_pipes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    let path = root.path().join("pipe.md");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()?
            .success()
    );
    assert_eq!(storage.list_note_ids(false, false)?, Vec::<String>::new());
    assert_eq!(storage.list_note_ids(false, true)?, Vec::<String>::new());
    assert!(storage.load_note_summary("pipe.md").is_err());
    assert!(storage.load_document("pipe.md").is_err());
    Ok(())
}

#[test]
fn keybinds_follow_the_active_configuration_directory() -> Result<()> {
    let _guard = crate::config::ConfigTestGuard::lock();
    let root = tempfile::tempdir()?;
    let profile = root.path().join("profile");
    crate::config::set_config_path_override(profile.join("custom.toml"));
    let mut config = ClinConfig::default();
    config.core.storage_path = Some(root.path().join("vault"));
    config.save()?;
    let (storage, _) = Storage::init();
    let storage = storage?;
    assert_eq!(storage.config_dir, profile);
    let preset = crate::config::KeybindPreset::Vim;
    storage.save_keybinds_for_preset(&preset.base_keybinds(), preset)?;
    assert_eq!(
        storage.keybinds_path_for_preset(preset),
        profile.join("keybinds/vim.toml")
    );
    assert!(profile.join("keybinds/vim.toml").is_file());
    Ok(())
}

#[test]
fn legacy_keybinding_migration_keeps_its_original_source() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    fs::create_dir_all(&storage.config_dir)?;
    let legacy = storage.config_dir.join("keybinds.toml");
    let source = "# retained legacy source\n[list]\nquit = ['Ctrl+q']\n";
    fs::write(&legacy, source)?;
    let (keybinds, warnings) =
        storage.load_keybinds_with_preset(crate::config::KeybindPreset::Default);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        keybinds.to_toml().list[&crate::keybinds::ListAction::Quit],
        ["Ctrl+q"]
    );
    assert_eq!(fs::read_to_string(legacy)?, source);
    assert!(
        storage
            .keybinds_path_for_preset(crate::config::KeybindPreset::Default)
            .is_file()
    );
    Ok(())
}

#[test]
fn attachment_paths_stay_in_the_public_vault() -> Result<()> {
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let storage = fixture(root.path());
    let source = outside.path().join("source.png");
    fs::write(&source, b"image bytes")?;
    let id = storage.import_attachment(&source, "attachments/nested")?;
    assert_eq!(
        fs::read(storage.resolve_attachment(&id).unwrap())?,
        b"image bytes"
    );
    fs::create_dir_all(root.path().join(".clin"))?;
    fs::write(root.path().join(".clin/private.png"), b"private")?;
    for id in [
        "../outside.png",
        source.to_str().unwrap(),
        ".clin/private.png",
        "attachments",
    ] {
        assert!(storage.resolve_attachment(id).is_none(), "{id}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(outside.path(), root.path().join("escape"))?;
        symlink(root.path().join(".clin"), root.path().join("private"))?;
        for folder in ["escape", "private"] {
            assert!(storage.import_attachment(&source, folder).is_err());
        }
        assert!(storage.resolve_attachment("escape/source.png").is_none());
        assert!(storage.resolve_attachment("private/private.png").is_none());
        assert_eq!(fs::read_dir(outside.path())?.count(), 1);
        symlink(root.path().join("attachments"), root.path().join("alias"))?;
        assert!(storage.import_attachment(&source, "alias").is_ok());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn scoped_scans_keep_vault_relative_ids_under_an_aliased_root() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let vault = dir.path().join("vault");
    fs::create_dir_all(vault.join("attachments"))?;
    fs::write(vault.join("attachments/photo.png"), "image")?;
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(vault, &alias)?;
    let scan = fixture(&alias).scan_public_folder("attachments")?;
    assert_eq!(scan.files.len(), 1);
    assert_eq!(scan.files[0].id, "attachments/photo.png");
    Ok(())
}

#[test]
fn attachment_publication_shares_the_writer_and_preflights_missing_sources() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    assert!(
        storage
            .import_attachment(&root.path().join("missing"), "absent")
            .is_err()
    );
    assert!(!root.path().join("absent").exists());
    assert!(storage.import_attachment(root.path(), "absent").is_err());
    assert!(!root.path().join("absent").exists());
    let source = root.path().join("input.bin");
    fs::write(&source, [0, 255, 1])?;
    let writer = storage.saved_data_writer()?;
    let error = storage
        .import_attachment(&source, "attachments")
        .unwrap_err();
    assert_eq!(crate::operation::error_code(&error), ErrorCode::Busy);
    let id = writer.import_attachment(&source, "attachments")?;
    assert_eq!(
        fs::read(storage.resolve_attachment(&id).unwrap())?,
        [0, 255, 1]
    );
    assert_eq!(storage.scan_public_folder("attachments")?.files.len(), 1);
    assert_eq!(storage.scan_public_folder("absent")?.files.len(), 0);
    assert!(!root.path().join("absent").exists());
    Ok(())
}

#[test]
fn stale_subnote_edits_cannot_replace_another_windows_save() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let before = vec![SubNote {
        id: "child".into(),
        title: "Original".into(),
        content: "body".into(),
        updated_at: 1,
    }];
    storage.set_subnotes("note.md", &before)?;
    let mut first = before.clone();
    first[0].content = "first window".into();
    storage.replace_subnotes("note.md", &before, &first)?;
    storage.replace_subnotes("note.md", &before, &first)?;
    let mut second = before.clone();
    second[0].title = "second window".into();
    assert!(
        storage
            .replace_subnotes("note.md", &before, &second)
            .is_err()
    );
    assert_eq!(storage.get_subnotes("note.md")?, first);
    storage.replace_subnotes("other.md", &[], &second)?;
    Ok(())
}

#[test]
fn guarded_subnote_writes_preserve_opaque_records_and_skip_identical_saves() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    let opaque = vec![0, 255, 7, 123];
    let db = HashMap::from([(
        "legacy.clin".into(),
        SubNotePayload::LegacyEncrypted(opaque.clone()),
    )]);
    storage.save_subnotes_db(&db)?;
    let child = SubNote {
        id: "existing-string-id".into(),
        title: "Child".into(),
        content: "body".into(),
        updated_at: 1,
    };
    let writer = storage.saved_data_writer()?;
    writer.replace_subnotes("parent.md", &[], std::slice::from_ref(&child))?;
    assert!(storage.write_guard().is_err());
    drop(writer);
    let path = storage.subnotes_db_path();
    let bytes = fs::read(&path)?;
    let modified = fs::metadata(&path)?.modified()?;
    storage.replace_subnotes("parent.md", &[], std::slice::from_ref(&child))?;
    assert_eq!(fs::read(&path)?, bytes);
    assert_eq!(fs::metadata(&path)?.modified()?, modified);
    let error = storage.replace_subnotes("parent.md", &[], &[]).unwrap_err();
    assert_eq!(
        crate::operation::error_code(&error),
        ErrorCode::StaleRevision
    );
    let error = storage.get_subnotes("legacy.clin").unwrap_err();
    assert_eq!(crate::operation::error_code(&error), ErrorCode::Unsupported);
    assert!(matches!(storage.load_subnotes_db()?.get("legacy.clin"),
        Some(SubNotePayload::LegacyEncrypted(bytes)) if bytes == &opaque));
    assert_eq!(storage.scan_subnotes()?.unsupported_parents, 1);
    Ok(())
}

#[test]
fn subnote_revisions_cover_parent_order_ids_title_content_and_timestamps() -> Result<()> {
    let child = SubNote {
        id: "non-uuid-id".into(),
        title: "Title".into(),
        content: "Body\r\n".into(),
        updated_at: 1,
    };
    let revision = subnotes_revision("a.md", std::slice::from_ref(&child))?;
    assert_ne!(
        revision,
        subnotes_revision("b.md", std::slice::from_ref(&child))?
    );
    for field in 0..4 {
        let mut changed = child.clone();
        match field {
            0 => changed.id.push('x'),
            1 => changed.title.push('x'),
            2 => changed.content.push('x'),
            _ => changed.updated_at += 1,
        }
        assert_ne!(revision, subnotes_revision("a.md", &[changed])?);
    }
    let mut other = child.clone();
    other.id = "other".into();
    assert_ne!(
        subnotes_revision("a.md", &[child.clone(), other.clone()])?,
        subnotes_revision("a.md", &[other, child])?
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn subnotes_reads_and_writes_reject_symlinks_without_initializing_private_data() -> Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    assert_eq!(storage.get_subnotes("parent.md")?, Vec::<SubNote>::new());
    assert!(!root.path().join(".clin").exists());
    fs::write(outside.path().join("subnotes.bin"), b"retain")?;
    symlink(outside.path(), root.path().join(".clin"))?;
    assert!(storage.get_subnotes("parent.md").is_err());
    assert!(storage.get_all_subnotes().is_err());
    assert!(storage.set_subnotes("parent.md", &[]).is_err());
    fs::remove_file(root.path().join(".clin"))?;
    fs::create_dir(root.path().join(".clin"))?;
    symlink(
        outside.path().join("subnotes.bin"),
        storage.subnotes_db_path(),
    )?;
    assert!(storage.get_subnotes("parent.md").is_err());
    assert!(storage.set_subnotes("parent.md", &[]).is_err());
    assert_eq!(fs::read(outside.path().join("subnotes.bin"))?, b"retain");
    fs::remove_file(storage.subnotes_db_path())?;
    fs::create_dir(storage.subnotes_db_path())?;
    assert!(storage.get_subnotes("parent.md").is_err());
    Ok(())
}

#[test]
fn oversized_subnote_saves_keep_the_existing_database_readable() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let mut notes = vec![SubNote {
        id: "child".into(),
        title: "Child".into(),
        content: "keep".into(),
        updated_at: 1,
    }];
    storage.set_subnotes("note.md", &notes)?;
    let before = fs::read(storage.subnotes_db_path())?;
    notes[0].content = "x".repeat(SUBNOTES_MAX_BYTES);
    assert!(storage.set_subnotes("large.md", &notes).is_err());
    assert_eq!(fs::read(storage.subnotes_db_path())?, before);
    assert_eq!(storage.get_subnotes("note.md")?[0].content, "keep");
    Ok(())
}

#[test]
fn pinning_rejects_structured_documents_without_changing_bytes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    for id in ["board.canvas", "art.draw", "table.base", "data.json"] {
        let source = "{\"nodes\":[],\"edges\":[]}";
        fs::write(root.path().join(id), source)?;
        assert!(storage.toggle_pin(id).is_err(), "{id}");
        assert_eq!(fs::read_to_string(root.path().join(id))?, source);
    }
    Ok(())
}

#[test]
fn extension_migration_requires_drawing_structure() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let canvas = r#"{"nodes":[{"text":"version"}],"edges":[]}"#;
    for (id, source) in [
        ("board.canvas", canvas),
        ("empty.canvas", "{}"),
        ("broken.canvas", "{\"elements\": ["),
        ("legacy.canvas", "{\"elements\":[]}"),
        ("current.canvas", "{\"version\":2,\"elements\":[]}"),
        ("future.canvas", "{\"version\":255,\"elements\":[]}"),
        ("collision.canvas", "{\"elements\":[]}"),
        ("collision.draw", "existing"),
    ] {
        fs::write(root.path().join(id), source)?;
    }
    let children = vec![SubNote {
        id: "child".into(),
        title: "Child".into(),
        content: "keep".into(),
        updated_at: 1,
    }];
    storage.set_subnotes("legacy.canvas", &children)?;
    storage.migrate_extensions()?;
    assert_eq!(storage.get_subnotes("legacy.draw")?, children);
    assert_eq!(
        storage.get_subnotes("legacy.canvas")?,
        Vec::<SubNote>::new()
    );
    assert_eq!(
        fs::read_to_string(root.path().join("collision.draw"))?,
        "existing"
    );
    assert!(root.path().join("collision.canvas").exists());
    assert_eq!(
        fs::read_to_string(root.path().join("board.canvas"))?,
        canvas
    );
    for id in [
        "empty.canvas",
        "broken.canvas",
        "future.canvas",
        "legacy.draw",
        "current.draw",
    ] {
        assert!(root.path().join(id).is_file(), "{id}");
    }
    Ok(())
}

#[test]
fn folder_moves_preserve_subnotes_and_reject_record_collisions() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    fs::create_dir_all(root.path().join("old/nested"))?;
    fs::write(root.path().join("old/nested/note.md"), "body")?;
    let notes = vec![SubNote {
        id: "child".into(),
        title: "Child".into(),
        content: "keep".into(),
        updated_at: 1,
    }];
    storage.set_subnotes("old/nested/note.md", &notes)?;
    storage.set_subnotes("new/nested/note.md", &notes)?;
    assert!(storage.rename_folder("old", "new").is_err());
    assert!(root.path().join("old/nested/note.md").exists());
    storage.set_subnotes("new/nested/note.md", &[])?;
    storage.rename_folder("old", "new")?;
    assert_eq!(storage.get_subnotes("new/nested/note.md")?, notes);
    assert_eq!(
        storage.get_subnotes("old/nested/note.md")?,
        Vec::<SubNote>::new()
    );
    assert_eq!(
        fs::read_to_string(root.path().join("new/nested/note.md"))?,
        "body"
    );
    assert!(storage.rename_folder("new", "new/child").is_err());
    Ok(())
}

#[test]
fn exact_folder_copies_preserve_subnotes_and_preflight_record_collisions() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    fs::create_dir_all(root.path().join("original/nested"))?;
    fs::write(root.path().join("original/nested/a.md"), "body")?;
    let children = vec![SubNote {
        id: "child".into(),
        title: "Child".into(),
        content: "keep".into(),
        updated_at: 1,
    }];
    storage.set_subnotes("original/nested/a.md", &children)?;
    storage.set_subnotes("copy/nested/a.md", &children)?;
    assert!(storage.copy_folder_to("original", "copy").is_err());
    assert!(!root.path().join("copy").exists());
    storage.set_subnotes("copy/nested/a.md", &[])?;
    storage
        .saved_data_writer()?
        .copy_folder_to("original", "copy")?;
    assert_eq!(storage.get_subnotes("original/nested/a.md")?, children);
    assert_eq!(storage.get_subnotes("copy/nested/a.md")?, children);
    assert_eq!(fs::read(root.path().join("copy/nested/a.md"))?, b"body");
    assert!(storage.copy_folder_to("original", "copy").is_err());
    assert!(
        storage
            .copy_folder_to("original", "original/inside")
            .is_err()
    );
    storage.duplicate_folder("original", "")?;
    assert_eq!(
        storage.get_subnotes("original (Copy)/nested/a.md")?,
        children
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn folder_copy_retains_private_permissions_and_moves_reject_readonly_descendants() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    fs::create_dir_all(root.path().join("source/nested"))?;
    fs::write(root.path().join("source/nested/a.md"), "body")?;
    fs::set_permissions(
        root.path().join("source"),
        fs::Permissions::from_mode(0o700),
    )?;
    fs::set_permissions(
        root.path().join("source/nested"),
        fs::Permissions::from_mode(0o700),
    )?;
    fs::set_permissions(
        root.path().join("source/nested/a.md"),
        fs::Permissions::from_mode(0o400),
    )?;
    assert!(storage.rename_folder("source", "moved").is_err());
    assert!(storage.trash_folder("source").is_err());
    storage.copy_folder_to("source", "copy")?;
    for path in ["copy", "copy/nested"] {
        assert_eq!(
            fs::metadata(root.path().join(path))?.permissions().mode() & 0o777,
            0o700
        );
    }
    assert_eq!(
        fs::metadata(root.path().join("copy/nested/a.md"))?
            .permissions()
            .mode()
            & 0o777,
        0o400
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn folder_operations_never_follow_outside_or_recursive_symlinks() -> Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let storage = fixture(root.path());
    fs::create_dir_all(outside.path().join("nested"))?;
    fs::write(outside.path().join("secret.md"), "private")?;
    fs::create_dir(root.path().join("source"))?;
    symlink(outside.path(), root.path().join("source/outside"))?;
    symlink(root.path().join("source"), root.path().join("source/cycle"))?;
    assert_eq!(storage.list_folders(false)?, ["source"]);
    assert!(storage.duplicate_folder("source", "copies").is_err());
    assert!(!root.path().join("copies/source/outside/secret.md").exists());
    assert!(storage.create_folder("source/outside/new").is_err());
    assert!(
        storage
            .rename_folder("source/outside/nested", "renamed")
            .is_err()
    );
    assert!(storage.trash_folder("source/outside/nested").is_err());
    assert!(outside.path().join("nested").is_dir());
    Ok(())
}

fn recovery_count(root: &Path) -> usize {
    fs::read_dir(root.join(".clin/document-recovery-v2"))
        .unwrap()
        .count()
}

#[test]
fn ordinary_saves_reject_external_body_and_frontmatter_changes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let path = root.path().join("stable.md");
    fs::write(&path, "---\ntitle: Original\ncustom: retained\n---\nbefore")?;
    let mut note = storage.load_note("stable.md")?;
    note.content = "my edits".into();
    let external = "---\ntitle: Other editor\ncustom: external\n---\nexternal edits";
    fs::write(&path, external)?;
    assert!(storage.save_note("stable.md", &note).is_err());
    assert_eq!(fs::read_to_string(path)?, external);
    Ok(())
}

#[test]
fn title_edits_keep_filename_and_unknown_properties() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    fs::write(
        root.path().join("linked.md"),
        "---\ntitle: Old title\ncustom: keep-me\n---\nbefore",
    )?;
    let mut note = storage.load_note("linked.md")?;
    note.title = "Different title".into();
    note.content = "after".into();
    assert_eq!(storage.save_note("linked.md", &note)?, "linked.md");
    assert!(!root.path().join("Different title.md").exists());
    let source = fs::read_to_string(root.path().join("linked.md"))?;
    assert!(source.contains("keep-me"));
    assert_eq!(storage.load_note("linked.md")?.content, "after");
    Ok(())
}

#[test]
fn unchanged_note_save_preserves_raw_frontmatter_and_comments() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let source = "---\n# preserve formatting\ntitle: 'Untouched'\ncustom: [a, b]\n---\nbody\n";
    fs::write(root.path().join("untouched.md"), source)?;
    let note = storage.load_note("untouched.md")?;
    storage.save_note("untouched.md", &note)?;
    assert_eq!(
        fs::read_to_string(root.path().join("untouched.md"))?,
        source
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn note_save_preserves_private_mode_and_rejects_readonly_replacement() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let path = root.path().join("private.md");
    fs::write(&path, "before")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let mut note = storage.load_note("private.md")?;
    note.content = "first edit".into();
    storage.save_note("private.md", &note)?;
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    let mut note = storage.load_note("private.md")?;
    note.content = "must not replace readonly".into();
    let before = fs::read(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
    assert!(storage.save_note("private.md", &note).is_err());
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o400);
    Ok(())
}

#[test]
fn failed_and_conflicting_recovery_retains_original_records() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    let path = root.path().join("conflict.md");
    fs::write(&path, "before")?;
    let baseline = storage.load_document("conflict.md")?;
    storage.write_document_draft(&baseline, "my draft")?;
    fs::write(&path, "external edits")?;
    assert_ne!(storage.recover_documents()?, Vec::<String>::new());
    assert_eq!(fs::read_to_string(&path)?, "external edits");
    assert_eq!(recovery_count(root.path()), 1);
    fs::write(&path, "before")?;
    assert_eq!(storage.recover_documents()?, Vec::<String>::new());
    assert_eq!(fs::read_to_string(&path)?, "my draft");
    assert_eq!(recovery_count(root.path()), 0);
    Ok(())
}

#[cfg(unix)]
#[test]
fn failed_readonly_recovery_keeps_private_draft_until_retry_succeeds() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    let path = root.path().join("readonly.md");
    fs::write(&path, "before")?;
    storage.write_document_draft(&storage.load_document("readonly.md")?, "after")?;
    let directory = root.path().join(".clin/document-recovery-v2");
    assert_eq!(
        fs::metadata(&directory)?.permissions().mode() & 0o777,
        0o700
    );
    let record = fs::read_dir(&directory)?.next().unwrap()?.path();
    assert_eq!(fs::metadata(&record)?.permissions().mode() & 0o777, 0o600);
    let original_record = fs::read(&record)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
    assert_ne!(storage.recover_documents()?, Vec::<String>::new());
    assert_eq!(fs::read_to_string(&path)?, "before");
    assert_eq!(fs::read(&record)?, original_record);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    assert_eq!(storage.recover_documents()?, Vec::<String>::new());
    assert_eq!(fs::read_to_string(path)?, "after");
    assert!(!record.exists());
    Ok(())
}

#[test]
fn malformed_recovery_and_legacy_data_remain_untouched() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let directory = root.path().join(".clin/document-recovery-v2");
    fs::create_dir_all(&directory)?;
    fs::create_dir_all(root.path().join(".clin/document-recovery"))?;
    fs::create_dir_all(root.path().join(".git"))?;
    let files = [
        "legacy.CLIN",
        "key.bin",
        ".clin/editor_draft.bin",
        ".clin/document-recovery/old.bin",
        ".git/marker",
        ".clin/document-recovery-v2/corrupt.bin",
    ];
    for id in files {
        fs::write(root.path().join(id), b"opaque legacy or corrupt data\xff")?;
    }
    assert_ne!(storage.recover_documents()?, Vec::<String>::new());
    assert!(storage.load_note("legacy.CLIN").is_err());
    assert!(storage.rename_note("legacy.CLIN", "new name").is_err());
    assert!(storage.duplicate_note("legacy.CLIN", "").is_err());
    for id in files {
        assert_eq!(
            fs::read(root.path().join(id))?,
            b"opaque legacy or corrupt data\xff"
        );
    }
    Ok(())
}

#[test]
fn corrupt_subnotes_database_is_never_reset_by_plaintext_writes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    fs::create_dir_all(root.path().join(".clin"))?;
    let path = storage.subnotes_db_path();
    let corrupt = b"not a subnotes database\xff";
    fs::write(&path, corrupt)?;
    assert!(storage.set_subnotes("plain.md", &[]).is_err());
    assert_eq!(fs::read(&path)?, corrupt);
    Ok(())
}

#[test]
fn unrelated_plaintext_subnote_writes_preserve_opaque_legacy_payloads() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    fs::create_dir_all(root.path().join(".clin"))?;
    let payload = vec![255, 0, 42, 127];
    let map = HashMap::from([(
        "renamed.md".to_owned(),
        SubNotePayload::LegacyEncrypted(payload.clone()),
    )]);
    let mut bytes = bincode::serde::encode_to_vec(&map, bincode::config::standard())?;
    obfuscate(&mut bytes);
    fs::write(storage.subnotes_db_path(), &bytes)?;
    assert!(storage.set_subnotes("renamed.md", &[]).is_err());
    assert_eq!(fs::read(storage.subnotes_db_path())?, bytes);
    storage.set_subnotes(
        "plain.md",
        &[SubNote {
            id: "sub".into(),
            title: "Plain".into(),
            content: "body".into(),
            updated_at: 1,
        }],
    )?;
    let mut after = fs::read(storage.subnotes_db_path())?;
    obfuscate(&mut after);
    let (map, _): (HashMap<String, SubNotePayload>, _) =
        bincode::serde::decode_from_slice(&after, bincode::config::standard())?;
    assert!(
        matches!(map.get("renamed.md"), Some(SubNotePayload::LegacyEncrypted(bytes)) if bytes == &payload)
    );
    assert!(storage.set_subnotes("legacy.CLIN", &[]).is_err());
    Ok(())
}

#[test]
fn file_rename_updates_title_and_migrates_plain_subnotes_without_overwriting_records() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let source = "---\n# retained\ntitle: 'Display title'\ncustom: [a, b]\n---\nbody\n";
    fs::write(root.path().join("old.md"), source)?;
    let notes = [SubNote {
        id: "sub".into(),
        title: "Attached".into(),
        content: "body".into(),
        updated_at: 1,
    }];
    storage.set_subnotes("old.md", &notes)?;
    let renamed = storage.rename_note("old.md", "new")?;
    let expected = source.replace("'Display title'", "\"new\"");
    assert_eq!(renamed, "new.md");
    assert_eq!(fs::read_to_string(root.path().join(&renamed))?, expected);
    assert_eq!(storage.get_subnotes(&renamed)?.len(), 1);
    assert_eq!(storage.get_subnotes("old.md")?.len(), 0);
    assert!(!root.path().join("old.md").exists());
    storage.set_subnotes("collision.md", &notes)?;
    assert!(storage.rename_note(&renamed, "collision").is_err());
    assert_eq!(fs::read_to_string(root.path().join(&renamed))?, expected);
    assert_eq!(storage.get_subnotes(&renamed)?.len(), 1);
    assert_eq!(storage.get_subnotes("collision.md")?.len(), 1);
    fs::write(storage.subnotes_db_path(), b"corrupt")?;
    assert!(storage.rename_note(&renamed, "other").is_err());
    assert!(storage.move_note(&renamed, "folder").is_err());
    assert_eq!(fs::read_to_string(root.path().join(renamed))?, expected);
    Ok(())
}

#[test]
fn body_edits_preserve_frontmatter_comments_quotes_and_unknown_values() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let source = "---\r\n# keep header\r\ntitle: 'Display title' # keep quote\r\ncustom: [a, b] # plugin data\r\n---\r\nbody\r\n";
    fs::write(root.path().join("note.md"), source)?;
    let mut note = storage.load_note("note.md")?;
    note.content = "edited body\n".into();
    storage.save_note("note.md", &note)?;
    let saved = fs::read_to_string(root.path().join("note.md"))?;
    assert!(saved.contains("# keep header\r\n"));
    assert!(saved.contains("title: 'Display title' # keep quote\r\n"));
    assert!(saved.contains("custom: [a, b] # plugin data\r\n"));
    assert!(saved.ends_with("---\r\nedited body\r\n"));
    Ok(())
}

#[test]
fn format_migration_never_touches_git_history_or_private_legacy_records() -> Result<()> {
    let root = tempfile::tempdir()?;
    let storage = fixture(root.path());
    for directory in [".git/refs/heads", ".clin/document-recovery"] {
        fs::create_dir_all(root.path().join(directory))?;
        fs::write(root.path().join(directory).join("legacy.pinstar"), "opaque")?;
    }
    storage.migrate_extensions()?;
    for directory in [".git/refs/heads", ".clin/document-recovery"] {
        assert_eq!(
            fs::read_to_string(root.path().join(directory).join("legacy.pinstar"))?,
            "opaque"
        );
        assert!(!root.path().join(directory).join("legacy.canvas").exists());
    }
    Ok(())
}

#[test]
fn issue_181_body_edit_preserves_schema_and_missing_managed_fields() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut storage = fixture(root.path());
    let header = "---\r\n# user schema\r\nid: CL-01\r\ntype: claim\r\nstatus: 'supported'\r\nconfidence: high\r\ncreated: 2026-07-20\r\nupdated: 2026-09-19\r\n\r\n---\r\n";
    fs::write(root.path().join("CL-01.md"), format!("{header}Before"))?;
    let mut note = storage.load_note("CL-01.md")?;
    note.content = "After [[CL-02]] [[CL-02|again]] [[CL-03]]".into();
    assert_eq!(storage.save_note("CL-01.md", &note)?, "CL-01.md");
    assert_eq!(
        fs::read_to_string(root.path().join("CL-01.md"))?,
        format!("{header}{}", note.content)
    );
    assert_eq!(
        storage.load_note_summary("CL-01.md")?.links,
        ["CL-02", "CL-03"]
    );
    Ok(())
}
