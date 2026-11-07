#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const STROKE: &str = r#"{"Stroke":{"points":[[1,2],[3,4]],"color":[1,2,3]}}"#;
const TEXT: &str = r#"{"Text":{"content":"keep","x":1,"y":2,"color":[4,5,6]}}"#;

struct Vault {
    directory: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Vault {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("vault");
        let config = directory.path().join("config.toml");
        fs::create_dir(&root).unwrap();
        fs::write(&config, "# unchanged\n[features]\ngoals = false\n").unwrap();
        Self {
            directory,
            root,
            config,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clin"));
        command
            .arg("--config")
            .arg(&self.config)
            .arg("--vault")
            .arg(&self.root)
            .env("XDG_CONFIG_HOME", self.directory.path().join("config"))
            .env("XDG_DATA_HOME", self.directory.path().join("data"))
            .env("XDG_CACHE_HOME", self.directory.path().join("cache"))
            .env("XDG_STATE_HOME", self.directory.path().join("state"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.run(&[&["--json"][..], args].concat());
        success(output)
    }
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(envelope["schema_version"], 1);
    envelope["data"].clone()
}

fn error(output: Output, exit: i32, code: &str) {
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, Vec::<u8>::new());
    let envelope: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(envelope["error"]["code"], code);
}

fn snapshot(path: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut paths: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
        .into_iter()
        .flat_map(|path| {
            let mut result = vec![(
                path.clone(),
                if path.is_file() {
                    fs::read(&path).unwrap()
                } else {
                    Vec::new()
                },
            )];
            if path.is_dir() {
                result.extend(snapshot(&path));
            }
            result
        })
        .collect()
}

#[test]
fn draw_cli_crud_transforms_and_pagination_preserve_native_identity_and_order() {
    let vault = Vault::new();
    let created = vault.json(&["draw", "create", "art.draw"]);
    assert_eq!(created["changed"], true);
    let added = vault.json(&[
        "draw",
        "items",
        "add",
        "art.draw",
        "--body",
        STROKE,
        "--if-match",
        created["revision"].as_str().unwrap(),
    ]);
    let id = added["id"].as_str().unwrap();
    assert_eq!(uuid::Uuid::parse_str(id).unwrap().get_version_num(), 4);
    let input = vault.directory.path().join("text.json");
    fs::write(&input, TEXT).unwrap();
    let second = vault.json(&[
        "draw",
        "items",
        "add",
        "art.draw",
        "--input",
        input.to_str().unwrap(),
    ]);
    let text_id = second["id"].as_str().unwrap();
    assert_ne!(id, text_id);
    let list = vault.json(&["draw", "items", "list", "art.draw", "--limit", "1"]);
    assert_eq!(list["total"], 2);
    assert_eq!(list["items"][0]["id"], id);
    assert_eq!(list["next_offset"], 1);
    assert_eq!(
        vault.json(&["draw", "items", "list", "art.draw", "--offset", "1"])["items"][0]["id"],
        text_id
    );
    let mut item = vault.json(&["draw", "items", "get", "art.draw", id])["item"].clone();
    item["element"]["Stroke"]["color"] = json!([7, 8, 9]);
    let updated = vault.json(&[
        "draw",
        "items",
        "update",
        "art.draw",
        id,
        "--if-match",
        second["revision"].as_str().unwrap(),
        "--body",
        &item.to_string(),
    ]);
    let mut transform = item["transform"].clone();
    transform["rotation_degrees"] = json!(45);
    transform["scale"] = json!(2);
    transform["translate_x"] = json!(10);
    let transformed = vault.json(&[
        "draw",
        "items",
        "transform",
        "art.draw",
        id,
        "--if-match",
        updated["revision"].as_str().unwrap(),
        "--body",
        &transform.to_string(),
    ]);
    let inspected = vault.json(&["draw", "get", "art.draw"]);
    assert_eq!(inspected["document"]["elements"][0]["id"], id);
    assert_eq!(inspected["document"]["elements"][1]["id"], text_id);
    assert_eq!(
        inspected["document"]["elements"][0]["transform"]["rotation_degrees"],
        45.0
    );
    assert_eq!(
        inspected["document"]["elements"][0]["element"]["Stroke"]["color"],
        json!([7, 8, 9])
    );
    let reopened: draw::DrawData =
        serde_json::from_slice(&fs::read(vault.root.join("art.draw")).unwrap()).unwrap();
    assert_eq!(reopened.elements[0].id.as_str(), id);
    assert_eq!(vault.json(&["draw", "validate", "art.draw"])["valid"], true);
    let deleted = vault.json(&[
        "draw",
        "items",
        "delete",
        "art.draw",
        id,
        "--if-match",
        transformed["revision"].as_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(deleted["changed"], true);
    assert_eq!(
        vault.json(&["draw", "items", "list", "art.draw"])["items"][0]["id"],
        text_id
    );
    error(
        vault.run(&["--json", "draw", "items", "get", "art.draw", id]),
        3,
        "not_found",
    );
}

#[test]
fn draw_cli_no_ops_preserve_exact_bytes_and_stale_or_invalid_edits_never_write() {
    let vault = Vault::new();
    vault.json(&["draw", "create", "art.draw"]);
    let added = vault.json(&["draw", "items", "add", "art.draw", "--body", TEXT]);
    let id = added["id"].as_str().unwrap();
    let document = vault.json(&["draw", "get", "art.draw"])["document"].clone();
    let source = format!("  {}\r\n", serde_json::to_string_pretty(&document).unwrap());
    fs::write(vault.root.join("art.draw"), &source).unwrap();
    let current = vault.json(&["draw", "get", "art.draw"]);
    let revision = current["revision"].as_str().unwrap();
    let item = &current["document"]["elements"][0];
    let transform = item["transform"].to_string();
    let item_source = item.to_string();
    let before = snapshot(vault.directory.path());
    let unchanged = vault.json(&[
        "draw",
        "items",
        "update",
        "art.draw",
        id,
        "--if-match",
        revision,
        "--body",
        &item_source,
    ]);
    assert_eq!(unchanged["changed"], false);
    assert_eq!(unchanged["revision"], revision);
    assert_eq!(
        vault.json(&[
            "draw",
            "items",
            "transform",
            "art.draw",
            id,
            "--if-match",
            revision,
            "--body",
            &transform
        ])["changed"],
        false
    );
    for command in [
        vec![
            "draw",
            "items",
            "add",
            "art.draw",
            "--body",
            STROKE,
            "--if-match",
            added["revision"].as_str().unwrap(),
        ],
        vec![
            "draw",
            "items",
            "update",
            "art.draw",
            id,
            "--body",
            &item_source,
            "--if-match",
            added["revision"].as_str().unwrap(),
        ],
        vec![
            "draw",
            "items",
            "transform",
            "art.draw",
            id,
            "--body",
            &transform,
            "--if-match",
            added["revision"].as_str().unwrap(),
        ],
        vec![
            "draw",
            "items",
            "delete",
            "art.draw",
            id,
            "--yes",
            "--if-match",
            added["revision"].as_str().unwrap(),
        ],
    ] {
        error(
            vault.run(&[&["--json"][..], &command].concat()),
            4,
            "stale_revision",
        );
    }
    let mut wrong_id = item.clone();
    wrong_id["id"] = json!(uuid::Uuid::new_v4().to_string());
    error(
        vault.run(&[
            "--json",
            "draw",
            "items",
            "update",
            "art.draw",
            id,
            "--if-match",
            revision,
            "--body",
            &wrong_id.to_string(),
        ]),
        2,
        "invalid_input",
    );
    let mut invalid_transform = item["transform"].clone();
    for (field, value) in [("rotation_degrees", 1), ("scale", 2), ("scale", 0)] {
        invalid_transform[field] = json!(value);
        error(
            vault.run(&[
                "--json",
                "draw",
                "items",
                "transform",
                "art.draw",
                id,
                "--if-match",
                revision,
                "--body",
                &invalid_transform.to_string(),
            ]),
            2,
            "invalid_input",
        );
        invalid_transform = item["transform"].clone();
    }
    error(
        vault.run(&[
            "--json",
            "draw",
            "items",
            "delete",
            "art.draw",
            id,
            "--if-match",
            revision,
        ]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&[
            "--json",
            "draw",
            "items",
            "delete",
            "art.draw",
            "missing",
            "--if-match",
            revision,
            "--yes",
        ]),
        3,
        "not_found",
    );
    error(
        vault.run(&["--json", "draw", "create", "art.draw"]),
        4,
        "destination_exists",
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    assert_eq!(
        fs::read_to_string(vault.root.join("art.draw")).unwrap(),
        source
    );
}

#[test]
fn draw_cli_raw_preserves_legacy_unsupported_and_malformed_documents() {
    let vault = Vault::new();
    for (index, source) in [
        r#"{"version":1,"elements":[]}"#,
        r#"{"version":1,"elements":[{"Image":{"path":"keep.png"}}]}"#,
        r#"{"version":3,"elements":[],"future":"keep"}"#,
        r#"{"version":2,"elements":[],"extension":"keep"}"#,
        r#"{"version":2,"version":2,"elements":[]}"#,
        "malformed\r\n",
    ]
    .into_iter()
    .enumerate()
    {
        let path = format!("source-{index}.draw");
        fs::write(vault.root.join(&path), source).unwrap();
        let before = snapshot(vault.directory.path());
        let raw = vault.run(&["draw", "get", &path, "--raw"]);
        assert!(raw.status.success());
        assert_eq!(raw.stdout, source.as_bytes());
        for args in [
            vec!["draw", "get", &path],
            vec!["draw", "validate", &path],
            vec!["draw", "items", "list", &path],
        ] {
            assert!(!vault.run(&args).status.success());
        }
        assert_eq!(snapshot(vault.directory.path()), before);
        assert!(
            !vault
                .run(&["draw", "items", "add", &path, "--body", STROKE])
                .status
                .success()
        );
        assert_eq!(fs::read_to_string(vault.root.join(&path)).unwrap(), source);
    }
    assert!(
        !vault
            .run(&["--json", "draw", "get", "source-0.draw", "--raw"])
            .status
            .success()
    );
}

#[test]
fn draw_cli_explicit_stdin_and_json_export_use_saved_bytes_and_safe_destinations() {
    let vault = Vault::new();
    vault.json(&["draw", "create", "art.draw"]);
    let mut child = vault
        .command()
        .args(["--json", "draw", "items", "add", "art.draw", "--stdin"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(STROKE.as_bytes())
        .unwrap();
    success(child.wait_with_output().unwrap());
    let output = vault.directory.path().join("export.json");
    let before = snapshot(&vault.root);
    let export = vault.json(&[
        "draw",
        "export",
        "art.draw",
        "--output",
        output.to_str().unwrap(),
    ]);
    assert_eq!(export["persisted"], true);
    assert_eq!(
        fs::read(&output).unwrap(),
        fs::read(vault.root.join("art.draw")).unwrap()
    );
    fs::write(&output, "keep").unwrap();
    error(
        vault.run(&[
            "--json",
            "draw",
            "export",
            "art.draw",
            "--output",
            output.to_str().unwrap(),
        ]),
        4,
        "destination_exists",
    );
    assert_eq!(fs::read_to_string(&output).unwrap(), "keep");
    vault.json(&[
        "draw",
        "export",
        "art.draw",
        "--output",
        output.to_str().unwrap(),
        "--overwrite",
    ]);
    assert_eq!(
        fs::read(&output).unwrap(),
        fs::read(vault.root.join("art.draw")).unwrap()
    );
    assert_eq!(snapshot(&vault.root), before);
}

#[test]
fn draw_cli_feature_paths_and_recovery_use_existing_storage_guards() {
    let vault = Vault::new();
    vault.json(&["draw", "create", "art.draw"]);
    let added = vault.json(&["draw", "items", "add", "art.draw", "--body", TEXT]);
    let source = fs::read(vault.root.join("art.draw")).unwrap();
    for path in ["../escape.draw", ".clin/private.draw", "/tmp/escape.draw"] {
        error(
            vault.run(&["--json", "draw", "get", path]),
            2,
            "invalid_input",
        );
    }
    error(
        vault.run(&["--json", "draw", "create", "wrong.md"]),
        6,
        "unsupported",
    );
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(vault.root.join(".clin/write.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    error(
        vault.run(&[
            "--json", "draw", "items", "add", "art.draw", "--body", STROKE,
        ]),
        5,
        "busy",
    );
    drop(lock);
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "keep",
    )
    .unwrap();
    let before = snapshot(vault.directory.path());
    vault.json(&["draw", "get", "art.draw"]);
    assert_eq!(snapshot(vault.directory.path()), before);
    error(
        vault.run(&[
            "--json",
            "draw",
            "items",
            "delete",
            "art.draw",
            added["id"].as_str().unwrap(),
            "--if-match",
            added["revision"].as_str().unwrap(),
            "--yes",
        ]),
        5,
        "recovery_required",
    );
    assert_eq!(fs::read(vault.root.join("art.draw")).unwrap(), source);
    fs::write(&vault.config, "[features]\ndraw_view = false\n").unwrap();
    error(
        vault.run(&["--json", "draw", "get", "art.draw"]),
        6,
        "feature_disabled",
    );
}

#[cfg(unix)]
#[test]
fn draw_cli_edits_preserve_permissions_and_refuse_readonly_documents() {
    use std::os::unix::fs::PermissionsExt;
    let vault = Vault::new();
    vault.json(&["draw", "create", "art.draw"]);
    let path = vault.root.join("art.draw");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    vault.json(&["draw", "items", "add", "art.draw", "--body", STROKE]);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    let original = fs::read(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o440)).unwrap();
    error(
        vault.run(&["--json", "draw", "items", "add", "art.draw", "--body", TEXT]),
        8,
        "permission_denied",
    );
    vault.json(&["draw", "get", "art.draw"]);
    assert_eq!(fs::read(path).unwrap(), original);
}
