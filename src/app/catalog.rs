pub use clin_core::catalog::*;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Storage;
    use anyhow::Result;
    use std::sync::mpsc::sync_channel;
    use std::{path::Path, sync::atomic::Ordering, time::Duration};
    use tempfile::TempDir;

    fn make_test_storage(dir: &Path) -> Storage {
        Storage {
            data_dir: dir.to_path_buf(),
            config_dir: dir.to_path_buf(),
            notes_dir: dir.to_path_buf(),
            templates_dir: dir.to_path_buf(),
            skip_dir_patterns: vec![],
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        }
    }

    #[test]
    fn cancelled_batches_are_reconciled_even_after_the_worker_cached_them() -> Result<()> {
        let _guard = crate::config::ConfigTestGuard::lock();
        let root = TempDir::new()?;
        crate::config::set_config_path_override(root.path().join("config.toml"));
        let storage = make_test_storage(root.path());
        storage.create_document("removed.md", "before")?;
        let mut app = crate::app::App::new(storage.clone())?;
        std::fs::remove_file(root.path().join("removed.md"))?;
        storage.create_document("new.md", "new body")?;
        app.request_notes_reconcile();
        let mut queued = Vec::new();
        let mut saw_add = false;
        let mut saw_remove = false;
        while !saw_add || !saw_remove {
            let event = app.catalog_event_rx.recv_timeout(Duration::from_secs(5))?;
            if let CatalogEvent::Delta {
                upserts, removed, ..
            } = &event
            {
                saw_add |= upserts.iter().any(|(note, _)| note.id == "new.md");
                saw_remove |= removed.iter().any(|id| id == "removed.md");
            }
            queued.push(event);
        }
        app.request_notes_reconcile();
        for event in queued {
            app.handle_catalog_event(event);
        }
        for _ in 0..2 {
            loop {
                let event = app.catalog_event_rx.recv_timeout(Duration::from_secs(5))?;
                let finished = matches!(&event, CatalogEvent::Finished { generation, .. }
                    if *generation == app.catalog_generation.load(Ordering::SeqCst));
                app.handle_catalog_event(event);
                if finished {
                    break;
                }
            }
            assert_eq!(
                app.notes
                    .iter()
                    .map(|note| note.id.as_str())
                    .collect::<Vec<_>>(),
                ["new.md"]
            );
            app.request_notes_reconcile();
        }
        Ok(())
    }

    #[test]
    fn a_full_command_queue_retries_the_latest_reconciliation() -> Result<()> {
        let _guard = crate::config::ConfigTestGuard::lock();
        let root = TempDir::new()?;
        let mut app = crate::app::App::new(make_test_storage(root.path()))?;
        let (sender, receiver) = sync_channel(1);
        app.catalog_cmd_tx = sender;
        app.request_notes_reconcile();
        app.list.show_hidden_files = true;
        app.request_notes_reconcile();
        assert!(app.catalog_reconcile_pending);
        let _ = receiver.recv()?;
        app.retry_catalog_reconcile();
        assert!(!app.catalog_reconcile_pending);
        let CatalogCommand::Reconcile {
            generation,
            show_hidden,
            ..
        } = receiver.recv()?
        else {
            panic!("expected reconciliation");
        };
        assert_eq!(generation, app.catalog_generation.load(Ordering::SeqCst));
        assert!(show_hidden);
        Ok(())
    }

    #[test]
    fn file_extension_overrides_agree_on_startup_rename_and_filename_search() -> Result<()> {
        let _guard = crate::config::ConfigTestGuard::lock();
        let root = TempDir::new()?;
        let config = root.path().join("config.toml");
        std::fs::write(&config, "[list]\nfile_extensions = [\"odt\"]\n")?;
        crate::config::set_config_path_override(config);
        std::fs::create_dir(root.path().join("office"))?;
        std::fs::write(root.path().join("office/Before.ODT"), [0, 255])?;
        std::fs::write(root.path().join("ignored.docx"), [0, 255])?;
        let mut app = crate::app::App::new(make_test_storage(root.path()))?;
        assert_eq!(app.notes.len(), 1);
        assert_eq!(app.notes[0].id, "office/Before.ODT");

        std::fs::rename(
            root.path().join("office/Before.ODT"),
            root.path().join("office/After.ODT"),
        )?;
        app.send_catalog_paths(vec![
            PathChange::Remove("office/Before.ODT".into()),
            PathChange::Upsert("ignored.docx".into()),
            PathChange::Upsert("office/After.ODT".into()),
        ]);
        for _ in 0..2 {
            let event = app.catalog_event_rx.recv_timeout(Duration::from_secs(5))?;
            app.handle_catalog_event(event);
        }
        assert_eq!(app.notes.len(), 1);
        assert_eq!(app.notes[0].id, "office/After.ODT");

        app.begin_search();
        let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active else {
            panic!("search popup missing");
        };
        popup.input.insert_str("After");
        app.update_search();
        let Some(crate::popups::ActivePopup::Search(popup)) = &app.popups.active else {
            panic!("search popup missing");
        };
        assert_eq!(popup.title_result_ids.len(), 1);
        assert_eq!(&*popup.title_result_ids[0], "office/After.ODT");
        Ok(())
    }
}
