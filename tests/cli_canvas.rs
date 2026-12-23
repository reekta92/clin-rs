#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Vault {
    temp: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Vault {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("vault");
        let config = temp.path().join("config.toml");
        fs::create_dir(&root).unwrap();
        fs::write(&config, "[features]\ngoals = false\n").unwrap();
        Self { temp, root, config }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_clin"))
            .args([
                "--config",
                self.config.to_str().unwrap(),
                "--vault",
                self.root.to_str().unwrap(),
            ])
            .args(args)
            .env("XDG_CONFIG_HOME", self.temp.path().join("config"))
            .env("XDG_DATA_HOME", self.temp.path().join("data"))
            .env("XDG_CACHE_HOME", self.temp.path().join("cache"))
            .env("XDG_STATE_HOME", self.temp.path().join("state"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut options = vec!["--json"];
        options.extend(args);
        let output = self.run(&options);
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
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["data"].clone()
    }
}

fn failure(output: Output, code: &str) {
    assert!(!output.status.success());
    assert!(
        output.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], code, "{error}");
}

fn board() -> Value {
    json!({"rootExtra": {"nested": [1,2]}, "nodes": [
        {"id":"a","type":"text","x":0,"y":0,"width":100,"height":50,"text":"original","extension":{"keep":true}},
        {"id":"b","type":"group","x":0,"y":0,"width":200,"height":100,"label":"group","extra":[3]}
    ], "edges":[{"id":"ab","fromNode":"a","toNode":"b","fromEnd":"none","toEnd":"arrow","extra":[4]}]})
}

#[test]
fn canvas_edits_preserve_extensions_layout_ids_order_and_exact_noops() {
    let vault = Vault::new();
    let source = serde_json::to_string_pretty(&board()).unwrap() + "\n";
    fs::write(vault.root.join("board.canvas"), &source).unwrap();
    let initial = vault.json(&["canvas", "get", "board.canvas"]);
    assert_eq!(initial["document"]["nodes"][1]["x"], 0);
    assert_eq!(
        fs::read_to_string(vault.root.join("board.canvas")).unwrap(),
        source
    );
    assert!(!vault.root.join(".clin").exists());
    let revision = initial["revision"].as_str().unwrap();
    let noop = vault.json(&[
        "canvas",
        "nodes",
        "update",
        "board.canvas",
        "a",
        "--if-match",
        revision,
        "--body",
        r#"{"text":"original"}"#,
    ]);
    assert_eq!(noop["changed"], false);
    assert_eq!(noop["revision"], revision);
    assert_eq!(
        fs::read_to_string(vault.root.join("board.canvas")).unwrap(),
        source
    );
    let changed = vault.json(&[
        "canvas",
        "nodes",
        "update",
        "board.canvas",
        "a",
        "--if-match",
        revision,
        "--body",
        r#"{"text":"updated","title":"title","x":-2.5}"#,
    ]);
    assert_eq!(changed["changed"], true);
    failure(
        vault.run(&[
            "--json",
            "canvas",
            "nodes",
            "update",
            "board.canvas",
            "a",
            "--if-match",
            revision,
            "--body",
            r#"{"text":"stale"}"#,
        ]),
        "stale_revision",
    );
    let revision = changed["revision"].as_str().unwrap();
    let item = vault.json(&["canvas", "nodes", "get", "board.canvas", "a"]);
    assert_eq!(item["item"]["extension"]["keep"], true);
    let page = vault.json(&[
        "canvas",
        "nodes",
        "list",
        "board.canvas",
        "--limit",
        "1",
        "--offset",
        "1",
    ]);
    assert_eq!(page["items"][0]["id"], "b");
    assert_eq!(page["total"], 2);
    let file: Value =
        serde_json::from_slice(&fs::read(vault.root.join("board.canvas")).unwrap()).unwrap();
    assert_eq!(file["rootExtra"], board()["rootExtra"]);
    for field in ["id", "fromNode", "toNode", "fromEnd", "toEnd", "extra"] {
        assert_eq!(file["edges"][0][field], board()["edges"][0][field]);
    }
    failure(
        vault.run(&[
            "--json",
            "canvas",
            "nodes",
            "delete",
            "board.canvas",
            "a",
            "--if-match",
            revision,
        ]),
        "invalid_input",
    );
    failure(
        vault.run(&[
            "--json",
            "canvas",
            "nodes",
            "delete",
            "board.canvas",
            "a",
            "--if-match",
            revision,
            "--yes",
        ]),
        "invalid_input",
    );
    let deleted = vault.json(&[
        "canvas",
        "nodes",
        "delete",
        "board.canvas",
        "a",
        "--if-match",
        revision,
        "--yes",
        "--cascade",
    ]);
    assert_eq!(deleted["changed"], true);
    let remaining = vault.json(&["canvas", "get", "board.canvas"]);
    assert_eq!(remaining["document"]["nodes"][0]["id"], "b");
    assert_eq!(remaining["document"]["nodes"][0]["extra"], json!([3]));
    assert_eq!(remaining["document"]["edges"], json!([]));
}

#[test]
fn canvas_crud_rejects_invalid_geometry_references_and_edit_fields_transactionally() {
    let vault = Vault::new();
    vault.json(&["canvas", "create", "new.canvas"]);
    for (id, kind, field) in [("a", "text", "text"), ("b", "link", "url")] {
        let value = json!({"id":id,"type":kind,"x":0,"y":0,"width":100,"height":50,field:"http://127.0.0.1:9/no-fetch"});
        vault.json(&[
            "canvas",
            "nodes",
            "add",
            "new.canvas",
            "--body",
            &value.to_string(),
        ]);
    }
    let edge = r#"{"id":"e","fromNode":"a","toNode":"b","fromSide":"right","toSide":"left"}"#;
    let added = vault.json(&["canvas", "edges", "add", "new.canvas", "--body", edge]);
    let revision = added["revision"].as_str().unwrap();
    let before = fs::read(vault.root.join("new.canvas")).unwrap();
    for body in [
        r#"{"width":0}"#,
        r#"{"height":-2}"#,
        r#"{"x":1e999}"#,
        r#"{"id":"changed"}"#,
        r#"{"type":"group"}"#,
        r#"{"texxt":"typo"}"#,
    ] {
        failure(
            vault.run(&[
                "--json",
                "canvas",
                "nodes",
                "update",
                "new.canvas",
                "a",
                "--if-match",
                revision,
                "--body",
                body,
            ]),
            "invalid_input",
        );
        assert_eq!(fs::read(vault.root.join("new.canvas")).unwrap(), before);
    }
    for body in [
        r#"{"toNode":"missing"}"#,
        r#"{"fromSide":"center"}"#,
        r#"{"labell":"typo"}"#,
    ] {
        failure(
            vault.run(&[
                "--json",
                "canvas",
                "edges",
                "update",
                "new.canvas",
                "e",
                "--if-match",
                revision,
                "--body",
                body,
            ]),
            "invalid_input",
        );
        assert_eq!(fs::read(vault.root.join("new.canvas")).unwrap(), before);
    }
    failure(
        vault.run(&[
            "--json",
            "canvas",
            "edges",
            "add",
            "new.canvas",
            "--body",
            edge,
        ]),
        "invalid_input",
    );
    let updated = vault.json(&[
        "canvas",
        "edges",
        "update",
        "new.canvas",
        "e",
        "--if-match",
        revision,
        "--body",
        r#"{"label":"connection","style":"dashed"}"#,
    ]);
    let item = vault.json(&["canvas", "edges", "get", "new.canvas", "e"]);
    assert_eq!(item["item"]["label"], "connection");
    vault.json(&[
        "canvas",
        "edges",
        "delete",
        "new.canvas",
        "e",
        "--if-match",
        updated["revision"].as_str().unwrap(),
        "--yes",
    ]);
    let valid = vault.json(&["canvas", "validate", "new.canvas"]);
    assert_eq!(valid["edges"], 0);
    assert_eq!(valid["nodes"], 2);
}

#[test]
fn canvas_public_references_match_native_paths_and_reject_private_or_external_files() {
    let vault = Vault::new();
    fs::create_dir(vault.root.join("nested")).unwrap();
    fs::create_dir(vault.root.join(".private")).unwrap();
    fs::write(vault.root.join("image.png"), b"not decoded").unwrap();
    vault.json(&["canvas", "create", "nested/board.canvas"]);
    for (id, file) in [
        ("relative", "../image.png".to_owned()),
        (
            "absolute",
            vault
                .root
                .join("image.png")
                .canonicalize()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned(),
        ),
    ] {
        let node = json!({"type":"file","id":id,"x":0,"y":0,"width":10,"height":10,"file":file});
        vault.json(&[
            "canvas",
            "nodes",
            "add",
            "nested/board.canvas",
            "--body",
            &node.to_string(),
        ]);
    }
    let before = fs::read(vault.root.join("nested/board.canvas")).unwrap();
    for file in [
        "../.private/secret.png",
        "../../outside.png",
        "../x.clin",
        "/etc/passwd",
        "",
        "..\\private",
    ] {
        let node = json!({"type":"file","id":"bad","x":0,"y":0,"width":10,"height":10,"file":file});
        let output = vault.run(&[
            "--json",
            "canvas",
            "nodes",
            "add",
            "nested/board.canvas",
            "--body",
            &node.to_string(),
        ]);
        assert!(!output.status.success(), "accepted {file}");
        assert_eq!(
            fs::read(vault.root.join("nested/board.canvas")).unwrap(),
            before
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(vault.root.join(".private"), vault.root.join("alias")).unwrap();
        let node = json!({"type":"file","id":"bad","x":0,"y":0,"width":10,"height":10,"file":"../alias/secret.png"});
        failure(
            vault.run(&[
                "--json",
                "canvas",
                "nodes",
                "add",
                "nested/board.canvas",
                "--body",
                &node.to_string(),
            ]),
            "invalid_input",
        );
        let outside = vault.temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, vault.root.join("outside_alias")).unwrap();
        let node = json!({"type":"file","id":"bad","x":0,"y":0,"width":10,"height":10,
            "file":"../outside_alias/../image.png"});
        failure(
            vault.run(&[
                "--json",
                "canvas",
                "nodes",
                "add",
                "nested/board.canvas",
                "--body",
                &node.to_string(),
            ]),
            "invalid_input",
        );
    }
}

#[test]
fn canvas_creation_export_raw_repair_and_feature_gate_preserve_sources() {
    let vault = Vault::new();
    let source = serde_json::to_string(&board()).unwrap() + "\n";
    let input = vault.temp.path().join("input.canvas");
    fs::write(&input, &source).unwrap();
    vault.json(&[
        "canvas",
        "create",
        "board.canvas",
        "--input",
        input.to_str().unwrap(),
    ]);
    failure(
        vault.run(&["--json", "canvas", "create", "board.canvas"]),
        "destination_exists",
    );
    let export = vault.temp.path().join("export.canvas");
    vault.json(&[
        "canvas",
        "export",
        "board.canvas",
        "--output",
        export.to_str().unwrap(),
    ]);
    assert_eq!(fs::read_to_string(&export).unwrap(), source);
    failure(
        vault.run(&[
            "--json",
            "canvas",
            "export",
            "board.canvas",
            "--output",
            export.to_str().unwrap(),
        ]),
        "destination_exists",
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&export, fs::Permissions::from_mode(0o600)).unwrap();
    }
    vault.json(&[
        "canvas",
        "export",
        "board.canvas",
        "--output",
        export.to_str().unwrap(),
        "--overwrite",
    ]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&export).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let unsupported = "{\"nodes\":[{\"type\":\"future\"}],\"edges\":[]}\n";
    fs::write(vault.root.join("broken.canvas"), unsupported).unwrap();
    let raw = vault.run(&["canvas", "get", "broken.canvas", "--raw"]);
    assert!(raw.status.success());
    assert_eq!(raw.stdout, unsupported.as_bytes());
    failure(
        vault.run(&["--json", "canvas", "validate", "broken.canvas"]),
        "invalid_input",
    );
    failure(
        vault.run(&["--json", "canvas", "get", "../input.canvas"]),
        "invalid_input",
    );
    fs::write(&vault.config, "[features]\ncanvas_view = false\n").unwrap();
    failure(
        vault.run(&["--json", "canvas", "get", "board.canvas"]),
        "feature_disabled",
    );
    assert_eq!(
        fs::read_to_string(vault.root.join("board.canvas")).unwrap(),
        source
    );
}
