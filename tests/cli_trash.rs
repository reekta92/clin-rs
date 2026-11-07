#![allow(clippy::unwrap_used)]

#[cfg(target_os = "linux")]
mod linux {
    use serde_json::{Value, json};
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    struct Vault {
        directory: tempfile::TempDir,
        root: PathBuf,
        config: PathBuf,
        trash: PathBuf,
    }

    impl Vault {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().join("vault");
            let config = directory.path().join("config.toml");
            let trash = directory.path().join("data/Trash");
            for path in [&root, &trash.join("files"), &trash.join("info")] {
                fs::create_dir_all(path).unwrap();
            }
            fs::write(&config, "[features]\ngoals = false\n").unwrap();
            Self {
                directory,
                root,
                config,
                trash,
            }
        }

        fn command(&self) -> Command {
            let mut command = Command::new(env!("CARGO_BIN_EXE_clin"));
            command
                .arg("--config")
                .arg(&self.config)
                .arg("--vault")
                .arg(&self.root)
                .arg("--json")
                .env("XDG_DATA_HOME", self.directory.path().join("data"))
                .env("XDG_CONFIG_HOME", self.directory.path().join("config"))
                .env("XDG_CACHE_HOME", self.directory.path().join("cache"))
                .env("XDG_STATE_HOME", self.directory.path().join("state"))
                .stdin(Stdio::null());
            command
        }

        fn run(&self, args: &[&str]) -> Output {
            self.command().args(args).output().unwrap()
        }

        fn json(&self, args: &[&str]) -> Value {
            let result = self.run(args);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(
                result.stderr.is_empty(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            serde_json::from_slice::<Value>(&result.stdout).unwrap()["data"].clone()
        }

        fn info(&self, name: &str, original: &Path) {
            let original = original
                .to_str()
                .unwrap()
                .replace('%', "%25")
                .replace(' ', "%20");
            fs::write(
                self.trash.join("info").join(format!("{name}.trashinfo")),
                format!("[Trash Info]\nPath={original}\nDeletionDate=2026-11-07T12:00:00\n"),
            )
            .unwrap();
        }

        fn file(&self, name: &str, original: &Path, content: &str) {
            self.info(name, original);
            fs::write(self.trash.join("files").join(name), content).unwrap();
        }

        fn listed(&self, path: &str) -> Value {
            self.json(&["trash", "list"])["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["path"] == path)
                .unwrap()
                .clone()
        }
    }

    fn error(output: Output, status: i32, code: &str) {
        assert_eq!(
            output.status.code(),
            Some(status),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stdout.is_empty(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stderr).unwrap()["error"]["code"],
            code
        );
    }

    fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut result = Vec::new();
        let mut children: Vec<_> = fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        children.sort();
        for path in children {
            let metadata = fs::symlink_metadata(&path).unwrap();
            let bytes = if metadata.file_type().is_symlink() {
                fs::read_link(&path)
                    .unwrap()
                    .as_os_str()
                    .as_encoded_bytes()
                    .to_vec()
            } else if metadata.is_file() {
                fs::read(&path).unwrap()
            } else {
                Vec::new()
            };
            result.push((path.clone(), bytes));
            if metadata.is_dir() {
                result.extend(snapshot(&path));
            }
        }
        result
    }

    #[test]
    fn trash_inventory_is_public_vault_scoped_paginated_and_read_only() {
        let vault = Vault::new();
        vault.file("first", &vault.root.join("same.md"), "first");
        vault.file("second", &vault.root.join("same.md"), "second");
        vault.file(
            "outside",
            &vault.directory.path().join("other-vault/secret.md"),
            "outside",
        );
        vault.file("private", &vault.root.join(".clin/secret.md"), "private");
        vault.file("legacy", &vault.root.join("secret.clin"), "legacy");
        vault.file("hidden", &vault.root.join(".hidden.md"), "hidden");
        vault.file("vault-root", &vault.root, "not a public child");
        vault.info("folder", &vault.root.join("folder"));
        fs::create_dir(vault.trash.join("files/folder")).unwrap();
        fs::write(vault.trash.join("files/folder/public.md"), "nested").unwrap();
        vault.info("private-tree", &vault.root.join("private-tree"));
        fs::create_dir(vault.trash.join("files/private-tree")).unwrap();
        fs::write(
            vault.trash.join("files/private-tree/.private.md"),
            "private",
        )
        .unwrap();
        vault.info("symlink", &vault.root.join("symlink.md"));
        symlink(
            vault.trash.join("files/outside"),
            vault.trash.join("files/symlink"),
        )
        .unwrap();
        fs::create_dir(vault.directory.path().join("outside")).unwrap();
        symlink(
            vault.directory.path().join("outside"),
            vault.root.join("alias"),
        )
        .unwrap();
        vault.file(
            "alias",
            &vault.root.join("alias/secret.md"),
            "private alias",
        );
        let before = snapshot(vault.directory.path());
        let result = vault.json(&["trash", "list"]);
        assert_eq!(result["complete"], true);
        assert_eq!(result["total"], 3);
        assert_eq!(result["items"][0]["path"], "folder");
        assert_eq!(result["items"][0]["kind"], "directory");
        assert_eq!(result["items"][0]["size_bytes"], 6);
        assert_eq!(result["items"][1]["path"], "same.md");
        assert_ne!(result["items"][1]["id"], result["items"][2]["id"]);
        assert_eq!(vault.json(&["trash", "list"]), result);
        let page = vault.json(&["trash", "list", "--limit", "1", "--offset", "1"]);
        assert_eq!(page["items"], json!([result["items"][1]]));
        assert_eq!(page["next_offset"], 2);
        let serialized = result.to_string();
        assert!(!serialized.contains("trashinfo"));
        assert!(!serialized.contains(vault.directory.path().to_str().unwrap()));
        assert_eq!(snapshot(vault.directory.path()), before);
        assert!(!vault.root.join(".clin").exists());
    }

    #[test]
    fn trash_restore_requires_exact_identity_and_preserves_colliding_destinations() {
        let vault = Vault::new();
        vault.file("first", &vault.root.join("same.md"), "first");
        vault.file("second", &vault.root.join("same.md"), "second");
        fs::set_permissions(
            vault.trash.join("files/first"),
            fs::Permissions::from_mode(0o640),
        )
        .unwrap();
        let listed = vault.json(&["trash", "list"]);
        let first = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .min_by_key(|item| item["size_bytes"].as_u64().unwrap())
            .unwrap();
        let id = first["id"].as_str().unwrap();
        let revision = first["revision"].as_str().unwrap();
        fs::write(vault.root.join("same.md"), "keep existing").unwrap();
        error(
            vault.run(&["trash", "restore", id, "--if-match", revision]),
            4,
            "destination_exists",
        );
        assert_eq!(
            fs::read_to_string(vault.root.join("same.md")).unwrap(),
            "keep existing"
        );
        fs::remove_file(vault.root.join("same.md")).unwrap();
        let restored = vault.json(&["trash", "restore", id, "--if-match", revision]);
        assert_eq!(restored["persisted"], true);
        let content = fs::read_to_string(vault.root.join("same.md")).unwrap();
        assert_eq!(content, "first");
        assert_eq!(
            fs::metadata(vault.root.join("same.md"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
        assert_eq!(vault.json(&["trash", "list"])["total"], 1);
        error(
            vault.run(&["trash", "restore", id, "--if-match", revision]),
            3,
            "not_found",
        );
        vault.info("folder", &vault.root.join("new-parent/folder"));
        fs::create_dir(vault.trash.join("files/folder")).unwrap();
        fs::write(vault.trash.join("files/folder/note.md"), "nested").unwrap();
        let folder = vault.listed("new-parent/folder");
        fs::write(vault.trash.join("files/folder/note.md"), "edited").unwrap();
        error(
            vault.run(&[
                "trash",
                "restore",
                folder["id"].as_str().unwrap(),
                "--if-match",
                folder["revision"].as_str().unwrap(),
            ]),
            4,
            "stale_revision",
        );
        let folder = vault.listed("new-parent/folder");
        vault.json(&[
            "trash",
            "restore",
            folder["id"].as_str().unwrap(),
            "--if-match",
            folder["revision"].as_str().unwrap(),
        ]);
        assert_eq!(
            fs::read_to_string(vault.root.join("new-parent/folder/note.md")).unwrap(),
            "edited"
        );
    }

    #[test]
    fn trash_stale_bytes_confirmation_and_cross_vault_ids_cannot_redirect_purge() {
        let vault = Vault::new();
        vault.file("target", &vault.root.join("target.md"), "old");
        vault.file("keep", &vault.root.join("keep.md"), "keep");
        let item = vault.listed("target.md");
        let id = item["id"].as_str().unwrap();
        let revision = item["revision"].as_str().unwrap();
        error(
            vault.run(&["trash", "restore", "target.md", "--if-match", revision]),
            2,
            "invalid_input",
        );
        error(
            vault.run(&["trash", "restore", id, "--if-match", "invalid"]),
            2,
            "invalid_input",
        );
        error(
            vault.run(&["trash", "purge", id, "--if-match", revision]),
            2,
            "invalid_input",
        );
        fs::write(vault.trash.join("files/target"), "new").unwrap();
        error(
            vault.run(&["trash", "restore", id, "--if-match", revision]),
            4,
            "stale_revision",
        );
        error(
            vault.run(&["trash", "purge", id, "--if-match", revision, "--yes"]),
            4,
            "stale_revision",
        );
        let fresh = vault.listed("target.md");
        assert_eq!(fresh["id"], item["id"]);
        assert_ne!(fresh["revision"], item["revision"]);
        let other = vault.directory.path().join("other-vault");
        fs::create_dir(&other).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_clin"));
        command
            .arg("--config")
            .arg(&vault.config)
            .arg("--vault")
            .arg(other)
            .arg("--json")
            .env("XDG_DATA_HOME", vault.directory.path().join("data"));
        error(
            command
                .args([
                    "trash",
                    "purge",
                    id,
                    "--if-match",
                    fresh["revision"].as_str().unwrap(),
                    "--yes",
                ])
                .output()
                .unwrap(),
            3,
            "not_found",
        );
        vault.json(&[
            "trash",
            "purge",
            id,
            "--if-match",
            fresh["revision"].as_str().unwrap(),
            "--yes",
        ]);
        assert!(!vault.trash.join("files/target").exists());
        assert!(!vault.trash.join("info/target.trashinfo").exists());
        assert_eq!(
            fs::read_to_string(vault.trash.join("files/keep")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn trash_mutations_obey_recovery_locks_features_and_destination_symlink_guards() {
        let vault = Vault::new();
        vault.file("target", &vault.root.join("folder/target.md"), "keep");
        let item = vault.listed("folder/target.md");
        let id = item["id"].as_str().unwrap();
        let revision = item["revision"].as_str().unwrap();
        fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
        fs::write(
            vault.root.join(".clin/document-recovery-v2/pending.bin"),
            "retain",
        )
        .unwrap();
        error(
            vault.run(&["trash", "restore", id, "--if-match", revision]),
            5,
            "recovery_required",
        );
        vault.json(&["trash", "list"]);
        fs::remove_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(vault.root.join(".clin/write.lock"))
            .unwrap();
        lock.lock().unwrap();
        error(
            vault.run(&["trash", "purge", id, "--if-match", revision, "--yes"]),
            5,
            "busy",
        );
        lock.unlock().unwrap();
        fs::write(&vault.config, "[features]\ntrash = false\n").unwrap();
        error(vault.run(&["trash", "list"]), 6, "feature_disabled");
        fs::write(&vault.config, "[features]\ngoals = false\n").unwrap();
        let outside = vault.directory.path().join("outside");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, vault.root.join("folder")).unwrap();
        error(
            vault.run(&["trash", "restore", id, "--if-match", revision]),
            3,
            "not_found",
        );
        assert_eq!(
            fs::read_to_string(vault.trash.join("files/target")).unwrap(),
            "keep"
        );
        assert!(!outside.join("target.md").exists());
    }

    #[test]
    fn oversized_trash_items_are_retained_and_listing_reports_partial_results() {
        let vault = Vault::new();
        vault.file("keep", &vault.root.join("keep.md"), "keep");
        vault.info("oversized", &vault.root.join("large.bin"));
        fs::File::create(vault.trash.join("files/oversized"))
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        let output = vault.run(&["trash", "list"]);
        assert_eq!(output.status.code(), Some(7));
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["data"]["complete"], false);
        assert_eq!(result["data"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(result["data"]["items"][0]["path"], "keep.md");
        assert!(result["warnings"][0].as_str().unwrap().contains("64 MiB"));
        assert_eq!(
            fs::metadata(vault.trash.join("files/oversized"))
                .unwrap()
                .len(),
            64 * 1024 * 1024 + 1
        );
        assert!(!vault.root.join(".clin").exists());
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[test]
fn guarded_trash_commands_report_unsupported_without_initializing_a_vault() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_clin"))
        .arg("--config")
        .arg(config)
        .arg("--vault")
        .arg(root.path().join("missing"))
        .args(["--json", "trash", "list"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(6));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stderr).unwrap()["error"]["code"],
        "unsupported"
    );
    assert!(!root.path().join("missing").exists());
}
