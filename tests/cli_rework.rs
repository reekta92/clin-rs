#![allow(clippy::unwrap_used)]

use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const TEST_CONFIG: &str = "# keep config unchanged\n[features]\ngoals = false\n";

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
        fs::create_dir(directory.path().join("tmp")).unwrap();
        fs::write(&config, TEST_CONFIG).unwrap();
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
            .env("HOME", self.directory.path())
            .env("XDG_CONFIG_HOME", self.directory.path().join("config"))
            .env("XDG_DATA_HOME", self.directory.path().join("data"))
            .env("XDG_CACHE_HOME", self.directory.path().join("cache"))
            .env("XDG_STATE_HOME", self.directory.path().join("state"))
            .env("TMPDIR", self.directory.path().join("tmp"))
            .env("TMP", self.directory.path().join("tmp"))
            .env("TEMP", self.directory.path().join("tmp"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.command().arg("--json").args(args).output().unwrap();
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
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["schema_version"], 1);
        result["data"].clone()
    }
}

fn error(output: Output, exit: i32, code: &str) -> Value {
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let failure: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(failure["schema_version"], 1);
    assert_eq!(failure["error"]["code"], code);
    failure["error"].clone()
}

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut paths = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    paths.sort();
    paths
        .into_iter()
        .flat_map(|path| {
            let mut entries = vec![(
                path.clone(),
                if path.is_file() {
                    fs::read(&path).unwrap()
                } else {
                    Vec::new()
                },
            )];
            if path.is_dir() {
                entries.extend(snapshot(&path));
            }
            entries
        })
        .collect()
}

#[test]
fn graph_queries_use_public_path_identities_and_shared_link_resolution_without_writes() {
    use serde_json::json;
    let vault = Vault::new();
    for directory in ["a", "b", "folder", ".clin"] {
        fs::create_dir(vault.root.join(directory)).unwrap();
    }
    for (path, source) in [
        (
            "root.md",
            "---\nrelated: '[[b/Same]]'\n---\n[[Same]] [[a/Same|alias]] [[a/Same|again]]\n[encoded](folder/Note%20A.md#section)\n[[folder/source]]\n![picture](asset.png)\n[[root#Self]] [[missing]] [[secret.clin]] [[.clin/private]]\n[external](https://example.com/) `[[not-a-link]]`\n",
        ),
        ("a/Same.md", "# Same title\n"),
        ("b/Same.md", "# Same title\n"),
        ("folder/Note A.md", "# Encoded path\n"),
        (
            "folder/source.md",
            "[back](../root.md) [local](Note%20A.md)\n",
        ),
        (".clin/private.md", "# Private\n"),
        (".hidden.md", "# Hidden\n"),
        ("secret.clin", "retained legacy payload"),
    ] {
        fs::write(vault.root.join(path), source).unwrap();
    }
    fs::write(vault.root.join("asset.png"), [0, 255, 1]).unwrap();
    let before = snapshot(vault.directory.path());
    let nodes = vault.json(&["graph", "nodes"]);
    let paths: Vec<_> = nodes["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "a/Same.md",
            "asset.png",
            "b/Same.md",
            "folder/Note A.md",
            "folder/source.md",
            "root.md"
        ]
    );
    assert_eq!(nodes["total"], 6);
    assert_eq!(nodes["complete"], true);
    let first = vault.json(&["graph", "nodes", "--limit", "2"]);
    let second = vault.json(&["graph", "nodes", "--limit", "2", "--offset", "2"]);
    assert_eq!(
        first["items"],
        json!(&nodes["items"].as_array().unwrap()[..2])
    );
    assert_eq!(first["next_offset"], 2);
    assert_eq!(
        second["items"],
        json!(&nodes["items"].as_array().unwrap()[2..4])
    );

    let edges = vault.json(&["graph", "edges"]);
    let items = edges["items"].as_array().unwrap();
    assert_eq!(edges, vault.json(&["graph", "edges"]));
    let relation = |source: &str, target: &str, kind: &str| {
        items
            .iter()
            .filter(|edge| {
                edge["source"] == source && edge["target"] == target && edge["kind"] == kind
            })
            .count()
    };
    assert_eq!(relation("root.md", "a/Same.md", "link"), 1);
    assert_eq!(relation("root.md", "b/Same.md", "link"), 1);
    assert_eq!(relation("root.md", "folder/Note A.md", "link"), 1);
    assert_eq!(relation("root.md", "asset.png", "embed"), 1);
    assert_eq!(relation("root.md", "root.md", "link"), 1);
    assert_eq!(relation("folder/source.md", "root.md", "link"), 1);
    assert_eq!(relation("folder/source.md", "folder/Note A.md", "link"), 1);
    for link in ["Same", "missing", "secret.clin", ".clin/private"] {
        assert!(items.iter().any(|edge| edge["source"] == "root.md"
            && edge["link"] == link
            && edge["target"].is_null()));
    }
    assert!(
        !items
            .iter()
            .any(|edge| edge["link"] == "not-a-link" || edge["link"] == "https://example.com/")
    );
    for edge in items {
        if let Some(target) = edge["target"].as_str() {
            assert!(paths.contains(&target));
        }
    }
    assert_eq!(
        vault.json(&["graph", "edges", "--limit", "2", "--offset", "1"])["items"],
        json!(&items[1..3])
    );
    let neighbors = vault.json(&["graph", "neighbors", "root.md"]);
    let neighbors = neighbors["items"].as_array().unwrap();
    assert_eq!(neighbors.len(), 6);
    assert!(neighbors.contains(&json!({"path":"root.md","incoming":true,"outgoing":true})));
    assert!(
        neighbors.contains(&json!({"path":"folder/source.md","incoming":true,"outgoing":true}))
    );
    assert!(neighbors.contains(&json!({"path":"asset.png","incoming":false,"outgoing":true})));
    assert_eq!(
        vault.json(&[
            "graph",
            "neighbors",
            "root.md",
            "--limit",
            "2",
            "--offset",
            "1"
        ])["items"],
        json!(&neighbors[1..3])
    );
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn graph_export_preserves_partial_truth_and_requires_explicit_replacement() {
    let vault = Vault::new();
    fs::write(vault.root.join("good.md"), "# Good\n").unwrap();
    fs::write(
        vault.root.join("broken.md"),
        "---\nvalue: [\n---\n[[good]]\n",
    )
    .unwrap();
    let before = snapshot(&vault.root);
    let output = vault.run(&["--json", "graph", "nodes"]);
    assert_eq!(output.status.code(), Some(7));
    let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(envelope["data"]["complete"], false);
    assert_eq!(envelope["data"]["total"], Value::Null);
    assert_eq!(envelope["data"]["items"].as_array().unwrap().len(), 2);
    assert_ne!(
        envelope["warnings"].as_array().unwrap().as_slice(),
        &[] as &[Value]
    );
    let path = vault.directory.path().join("graph.json");
    let arguments = [
        "--json",
        "graph",
        "export",
        "--output",
        path.to_str().unwrap(),
    ];
    let exported = vault.run(&arguments);
    assert_eq!(exported.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&exported.stdout).unwrap();
    assert_eq!(result["data"]["persisted"], true);
    assert_eq!(result["data"]["nodes"], 2);
    assert_eq!(result["data"]["complete"], false);
    let document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(document["schema_version"], 1);
    assert_eq!(document["complete"], false);
    assert_eq!(document["nodes"].as_array().unwrap().len(), 2);
    assert_ne!(
        document["warnings"].as_array().unwrap().as_slice(),
        &[] as &[Value]
    );
    fs::write(&path, "retain this until explicit overwrite").unwrap();
    error(vault.run(&arguments), 4, "destination_exists");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "retain this until explicit overwrite"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let overwritten = vault
        .command()
        .args(arguments)
        .arg("--overwrite")
        .output()
        .unwrap();
    assert_eq!(overwritten.status.code(), Some(7));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        document
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
    assert_eq!(snapshot(&vault.root), before);
}

#[test]
fn graph_export_includes_all_nodes_and_edges_beyond_the_default_page() {
    let vault = Vault::new();
    let mut source = String::new();
    for index in 0..205 {
        let path = format!("target-{index:03}.md");
        fs::write(vault.root.join(&path), "# Target\n").unwrap();
        source.push_str(&format!("[[{path}]]\n"));
    }
    fs::write(vault.root.join("root.md"), source).unwrap();
    let nodes = vault.json(&["graph", "nodes"]);
    assert_eq!(nodes["total"], 206);
    assert_eq!(nodes["items"].as_array().unwrap().len(), 200);
    let edges = vault.json(&["graph", "edges"]);
    assert_eq!(edges["total"], 205);
    assert_eq!(edges["items"].as_array().unwrap().len(), 200);
    let path = vault.directory.path().join("complete-graph.json");
    let result = vault.json(&["graph", "export", "--output", path.to_str().unwrap()]);
    assert_eq!(result["nodes"], 206);
    assert_eq!(result["edges"], 205);
    let exported: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(exported["nodes"].as_array().unwrap().len(), 206);
    assert_eq!(exported["edges"].as_array().unwrap().len(), 205);
    assert_eq!(exported["complete"], true);
    assert!(!vault.root.join(".clin").exists());
}

#[test]
fn graph_commands_validate_targets_features_and_do_not_initialize_empty_vaults() {
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    assert_eq!(vault.json(&["graph", "nodes"])["total"], 0);
    assert_eq!(vault.json(&["graph", "edges"])["total"], 0);
    error(
        vault.run(&["--json", "graph", "neighbors", "missing.md"]),
        3,
        "not_found",
    );
    error(
        vault.run(&["--json", "graph", "neighbors", "../outside.md"]),
        2,
        "invalid_input",
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    let commands = vault.json(&["capabilities"]);
    for name in [
        "graph nodes",
        "graph edges",
        "graph neighbors",
        "graph export",
    ] {
        assert!(
            commands["commands"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["command"] == name && entry["json"] == true)
        );
    }
    fs::write(&vault.config, "[features]\ngraph_view=false\n").unwrap();
    let before = snapshot(vault.directory.path());
    error(
        vault.run(&["--json", "graph", "nodes"]),
        6,
        "feature_disabled",
    );
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[cfg(unix)]
#[test]
fn graph_queries_exclude_symlinks_private_aliases_and_legacy_payloads() {
    use std::os::unix::fs::symlink;
    let vault = Vault::new();
    let outside = tempfile::tempdir().unwrap();
    fs::create_dir(vault.root.join(".clin")).unwrap();
    fs::write(outside.path().join("outside.md"), "# Outside\n").unwrap();
    fs::write(vault.root.join(".clin/private.md"), "# Private\n").unwrap();
    fs::write(
        vault.root.join("good.md"),
        "[[alias]] [[private/private]] [[escape/outside]] [[secret.clin]]\n",
    )
    .unwrap();
    fs::write(vault.root.join("secret.clin"), "legacy payload retained").unwrap();
    symlink("good.md", vault.root.join("alias.md")).unwrap();
    symlink(".clin", vault.root.join("private")).unwrap();
    symlink(outside.path(), vault.root.join("escape")).unwrap();
    let nodes = vault.json(&["graph", "nodes"]);
    assert_eq!(nodes["total"], 1);
    assert_eq!(nodes["items"][0]["path"], "good.md");
    let edges = vault.json(&["graph", "edges"]);
    assert!(
        edges["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|edge| edge["target"].is_null())
    );
    error(
        vault.run(&["--json", "graph", "neighbors", "alias.md"]),
        3,
        "not_found",
    );
    for path in [
        "private/private.md",
        "escape/outside.md",
        ".clin/private.md",
    ] {
        error(
            vault.run(&["--json", "graph", "neighbors", path]),
            2,
            "invalid_input",
        );
    }
    error(
        vault.run(&["--json", "graph", "neighbors", "secret.clin"]),
        6,
        "unsupported",
    );
    assert_eq!(
        fs::read_to_string(vault.root.join("secret.clin")).unwrap(),
        "legacy payload retained"
    );
}

#[test]
fn calendar_sync_validates_account_selection_and_configuration_without_writes() {
    let missing = Vault::new();
    fs::remove_file(&missing.config).unwrap();
    let before = snapshot(missing.directory.path());
    error(missing.run(&["--json", "calendar", "sync"]), 3, "not_found");
    assert_eq!(snapshot(missing.directory.path()), before);
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    let failure = error(
        vault.run(&["--json", "calendar", "sync"]),
        2,
        "invalid_input",
    );
    assert_eq!(failure["details"]["published"], false);
    assert_eq!(failure["details"]["result"]["remote_writes"], 0);
    assert_eq!(snapshot(vault.directory.path()), before);

    for (config, args, exit, code) in [
        (
            "[[calendar.caldav]]\nname='Work'\nurl='http://127.0.0.1:1/'\n",
            vec!["--account", "work"],
            3,
            "not_found",
        ),
        (
            "[[calendar.caldav]]\nname='Work'\nurl='http://127.0.0.1:1/'\n[[calendar.caldav]]\nname='Work'\nurl='http://127.0.0.1:2/'\n",
            vec!["--account", "Work"],
            4,
            "ambiguous_target",
        ),
        (
            "[[calendar.caldav]]\nname='One'\nurl='https://EXAMPLE.test:443/calendar'\n[[calendar.caldav]]\nname='Two'\nurl='https://example.test/calendar/'\n",
            vec![],
            4,
            "ambiguous_target",
        ),
        (
            "[[calendar.caldav]]\nname='One'\nurl='http://127.0.0.1:1/'\n[[calendar.caldav]]\nname='Two'\nurl='https://example.test/'\nusername='incomplete'\n",
            vec![],
            2,
            "invalid_input",
        ),
        (
            "[[calendar.caldav]]\nname='Work'\nurl='https://user:secret-password@example.test/'\n",
            vec![],
            2,
            "invalid_input",
        ),
        (
            "[[calendar.caldav]]\nname='Work'\nurl='http://127.0.0.1:1/'\nusername='user'\npassword_env='CLIN_CALDAV_TEST_MISSING_PASSWORD'\n",
            vec![],
            8,
            "permission_denied",
        ),
    ] {
        fs::write(&vault.config, config).unwrap();
        let before = snapshot(vault.directory.path());
        let output = vault
            .command()
            .env_remove("CLIN_CALDAV_TEST_MISSING_PASSWORD")
            .args(["--json", "calendar", "sync"])
            .args(args)
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&output.stderr).contains("secret-password"));
        error(output, exit, code);
        assert_eq!(snapshot(vault.directory.path()), before);
    }
}

#[test]
fn calendar_sync_timeout_bounds_feature_gate_and_recovery_preflight() {
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    for timeout in ["0", "3601", "-1", "invalid"] {
        let output = vault.run(&["calendar", "sync", "--timeout", timeout]);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, [] as [u8; 0]);
        assert!(String::from_utf8_lossy(&output.stderr).contains("error:"));
    }
    for timeout in ["1", "3600"] {
        error(
            vault.run(&["--json", "calendar", "sync", "--timeout", timeout]),
            2,
            "invalid_input",
        );
    }
    assert_eq!(snapshot(vault.directory.path()), before);
    fs::write(&vault.config, "[features]\ncalendar=false\n").unwrap();
    let before = snapshot(vault.directory.path());
    error(
        vault.run(&["--json", "calendar", "sync"]),
        6,
        "feature_disabled",
    );
    assert_eq!(snapshot(vault.directory.path()), before);

    // A refused loopback port makes an accidental network call fail differently.
    fs::write(&vault.config, "[[calendar.caldav]]\nname='Work'\nurl='http://127.0.0.1:1/'\n[[calendar.caldav]]\nname='Other'\nurl='http://127.0.0.1:2/'\nusername='user'\npassword_env='CLIN_CALDAV_TEST_MISSING_PASSWORD'\n").unwrap();
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "retain",
    )
    .unwrap();
    // The shared preflight owns these coordination files, not saved Calendar data.
    for lock in ["recovery.lock", "write.lock"] {
        fs::write(vault.root.join(".clin").join(lock), "").unwrap();
    }
    let before = snapshot(vault.directory.path());
    error(
        vault
            .command()
            .env_remove("CLIN_CALDAV_TEST_MISSING_PASSWORD")
            .args(["--json", "calendar", "sync", "--account", "Work"])
            .output()
            .unwrap(),
        5,
        "recovery_required",
    );
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn calendar_import_export_preserves_components_and_rejects_uid_collisions_as_a_batch() {
    let vault = Vault::new();
    let source = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\nX-CUSTOM:zone\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:z-first\r\nSUMMARY:First\r\nDTSTART;VALUE=DATE:20261106\r\nDTEND;VALUE=DATE:20261107\r\nX-CUSTOM:event\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:z-second\r\nSUMMARY:Second\r\nDTSTART:20261106T120000Z\r\nDTEND:20261106T130000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let input = vault.directory.path().join("events.ics");
    fs::write(&input, source).unwrap();
    let first = vault.json(&["calendar", "import", input.to_str().unwrap()]);
    assert_eq!(first["imported"], 2);
    assert_eq!(first["ids"].as_array().unwrap().len(), 2);
    let path = vault.root.join(".clin/calendar.json");
    let before = fs::read(&path).unwrap();
    let repeated = vault.json(&[
        "calendar",
        "import",
        input.to_str().unwrap(),
        "--if-match",
        first["revision"].as_str().unwrap(),
    ]);
    assert_eq!(repeated["imported"], 0);
    assert_eq!(repeated["changed"], false);
    assert_eq!(fs::read(&path).unwrap(), before);
    let output = vault.directory.path().join("export.ics");
    let args = ["calendar", "export", "--output", output.to_str().unwrap()];
    assert_eq!(vault.json(&args)["events"], 2);
    let exported = fs::read_to_string(&output).unwrap();
    assert_eq!(exported.matches("BEGIN:VTIMEZONE").count(), 1);
    assert!(exported.contains("X-CUSTOM:event") && exported.contains("X-CUSTOM:zone"));
    error(
        vault.command().arg("--json").args(args).output().unwrap(),
        4,
        "destination_exists",
    );
    fs::write(&output, "retain until explicit overwrite").unwrap();
    assert!(
        vault
            .command()
            .args(args)
            .arg("--overwrite")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&output).unwrap(), exported);
    fs::write(
        &input,
        source
            .replace("UID:z-second", "UID:a-new")
            .replace("SUMMARY:First", "SUMMARY:Conflict"),
    )
    .unwrap();
    error(
        vault.run(&["--json", "calendar", "import", input.to_str().unwrap()]),
        4,
        "stale_revision",
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(vault.json(&["calendar", "events", "list"])["total"], 2);
    fs::write(&input, "invalid calendar").unwrap();
    error(
        vault.run(&["--json", "calendar", "import", input.to_str().unwrap()]),
        2,
        "invalid_input",
    );
    std::fs::File::create(&input)
        .unwrap()
        .set_len(16 * 1024 * 1024 + 1)
        .unwrap();
    error(
        vault.run(&["--json", "calendar", "import", input.to_str().unwrap()]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let mut duplicate: Value = serde_json::from_slice(&before).unwrap();
    let mut item = duplicate["resources"][0].clone();
    item["id"] = serde_json::json!("00000000-0000-4000-8000-000000000001");
    duplicate["resources"].as_array_mut().unwrap().push(item);
    fs::write(&path, serde_json::to_vec(&duplicate).unwrap()).unwrap();
    let missing = vault.directory.path().join("ambiguous.ics");
    error(
        vault.run(&[
            "--json",
            "calendar",
            "export",
            "--output",
            missing.to_str().unwrap(),
        ]),
        4,
        "ambiguous_target",
    );
    assert!(!missing.exists());
}

#[test]
#[ignore = "requires CLIN_CALDAV_TEST_URL pointing to postman/simulations/calendar.sim.yaml"]
fn calendar_sync_cli_simulation() {
    use reqwest::Method;
    use serde_json::json;
    use std::time::{Duration, Instant};

    let base = std::env::var("CLIN_CALDAV_TEST_URL").unwrap();
    let base = base.trim_end_matches('/');
    let url = reqwest::Url::parse(base).unwrap();
    assert_eq!(url.scheme(), "http");
    assert!(matches!(
        url.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]")
    ));
    assert_eq!(url.path(), "/caldav");
    assert!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let control = |method: Method, path: &str, body: Value| -> Value {
        runtime.block_on(async {
            let response = client
                .request(method, format!("{base}/{path}"))
                // Preserve raw JSON for the fixture's req.body parser under Postman interception.
                .header("Content-Type", "text/plain")
                .body(body.to_string())
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
            let bytes = response.bytes().await.unwrap();
            if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap()
            }
        })
    };
    control(Method::POST, "__reset", json!({}));
    let vault = Vault::new();
    fs::write(
        &vault.config,
        format!("{TEST_CONFIG}\n[[calendar.caldav]]\nname='Fixture'\nurl='{base}/'\n"),
    )
    .unwrap();
    let config = fs::read(&vault.config).unwrap();
    let initial = vault.json(&["calendar", "sync", "--account", "Fixture"]);
    assert_eq!(initial["collections"], 1);
    assert_eq!(initial["conflicts"], 0);
    assert_eq!(initial["remote_writes"], 0);
    let collection = vault.json(&["calendar", "collections"])["items"][0]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let create = || {
        vault.json(&[
            "calendar",
            "events",
            "create",
            "--collection",
            &collection,
            "--body",
            r#"{"title":"Local fixture","start":"2026-11-06","end":"2026-11-07"}"#,
        ])
    };
    let update = |id: &str, title: &str| {
        let revision = vault.json(&["calendar", "events", "get", id])["revision"]
            .as_str()
            .unwrap()
            .to_owned();
        vault.json(&[
            "calendar",
            "events",
            "update",
            id,
            "--if-match",
            &revision,
            "--body",
            &json!({"title":title}).to_string(),
        ])
    };
    let created = create();
    let id = created["id"].as_str().unwrap();
    assert_eq!(vault.json(&["calendar", "sync"])["remote_writes"], 1);
    assert_eq!(
        vault.json(&["calendar", "events", "get", id])["pending_sync"],
        false
    );
    update(id, "Conditional update");
    assert_eq!(vault.json(&["calendar", "sync"])["remote_writes"], 1);
    let event = vault.json(&["calendar", "events", "get", id]);
    vault.json(&[
        "calendar",
        "events",
        "delete",
        id,
        "--if-match",
        event["revision"].as_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(vault.json(&["calendar", "sync"])["remote_writes"], 1);
    let state = control(Method::GET, "__state", Value::Null);
    assert_eq!(state["writes"], 3);
    assert_eq!(state["events"].as_object().unwrap().len(), 1);

    let path = vault.root.join(".clin/calendar.json");
    let before = fs::read(&path).unwrap();
    for (controls, exit, code, status) in [
        (json!({"auth_failure":true}), 8, "permission_denied", 401),
        (
            json!({"auth_failure":false,"fail_method":"REPORT"}),
            1,
            "internal",
            503,
        ),
    ] {
        control(Method::POST, "__configure", controls);
        let failure = error(vault.run(&["--json", "calendar", "sync"]), exit, code);
        assert_eq!(failure["details"]["http_status"], status);
        assert_eq!(failure["details"]["published"], false);
        assert_eq!(failure["details"]["result"]["remote_writes"], 0);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(control(Method::GET, "__state", Value::Null)["writes"], 3);
    }
    control(
        Method::POST,
        "__configure",
        json!({"fail_method":null,"delay_ms":1500,"delay_method":"REPORT"}),
    );
    let started = Instant::now();
    let failure = error(
        vault.run(&["--json", "calendar", "sync", "--timeout", "1"]),
        9,
        "timeout",
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(failure["details"]["published"], false);
    assert_eq!(
        failure["details"]["result"]["remote_outcome_uncertain"],
        false
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    control(Method::POST, "__configure", json!({"delay_ms":0}));

    // The PUT persists remotely before the fixture delays its response.
    let created = create();
    let id = created["id"].as_str().unwrap();
    let before = fs::read(&path).unwrap();
    control(
        Method::POST,
        "__configure",
        json!({"delay_ms":1500,"delay_method":"PUT"}),
    );
    let failure = error(
        vault.run(&["--json", "calendar", "sync", "--timeout", "1"]),
        9,
        "timeout",
    );
    assert_eq!(failure["details"]["published"], false);
    assert_eq!(
        failure["details"]["result"]["remote_outcome_uncertain"],
        true
    );
    assert_eq!(failure["details"]["result"]["pending_resource"], id);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(
        vault.json(&["calendar", "events", "get", id])["pending_sync"],
        true
    );
    let state = control(Method::GET, "__state", Value::Null);
    assert_eq!(state["writes"], 4);
    assert!(
        state["events"]
            .as_object()
            .unwrap()
            .keys()
            .any(|href| href.ends_with(&format!("{id}.ics")))
    );
    control(Method::POST, "__configure", json!({"delay_ms":0}));
    // Explicit reconciliation discovers the applied create without replaying it.
    assert_eq!(vault.json(&["calendar", "sync"])["remote_writes"], 0);
    assert_eq!(control(Method::GET, "__state", Value::Null)["writes"], 4);

    // The first write checkpoints; a second PUT fails without hiding that revision.
    let first = create();
    let second = create();
    control(
        Method::POST,
        "__configure",
        json!({"fail_method":"PUT","fail_after_writes":5}),
    );
    let failure = error(vault.run(&["--json", "calendar", "sync"]), 1, "internal");
    assert_eq!(failure["details"]["http_status"], 503);
    assert_eq!(failure["details"]["published"], true);
    assert_eq!(failure["details"]["result"]["changed"], true);
    assert_eq!(failure["details"]["result"]["remote_writes"], 1);
    let saved = vault.json(&["calendar", "events", "get", first["id"].as_str().unwrap()]);
    assert_eq!(failure["details"]["result"]["revision"], saved["revision"]);
    assert_eq!(saved["pending_sync"], false);
    assert_eq!(
        failure["details"]["result"]["pending_resource"],
        second["id"]
    );
    assert_eq!(
        vault.json(&["calendar", "events", "get", second["id"].as_str().unwrap()])["pending_sync"],
        true
    );
    assert_eq!(control(Method::GET, "__state", Value::Null)["writes"], 5);
    control(
        Method::POST,
        "__configure",
        json!({"fail_method":null,"fail_after_writes":null}),
    );
    vault.json(&["calendar", "sync"]);

    // A conditional update race retains a saved conflict and reports partial success.
    update(id, "Local race loser");
    control(Method::POST, "__race", json!({}));
    for _ in 0..2 {
        let output = vault.run(&["--json", "calendar", "sync"]);
        assert_eq!(
            output.status.code(),
            Some(7),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(envelope["data"]["conflicts"], 1);
        assert_ne!(
            envelope["warnings"].as_array().unwrap().as_slice(),
            &[] as &[Value]
        );
        assert_eq!(
            vault.json(&["calendar", "events", "get", id])["conflict"],
            true
        );
    }

    #[cfg(unix)]
    {
        control(
            Method::POST,
            "__configure",
            json!({"delay_ms":3000,"delay_method":"PROPFIND"}),
        );
        let before = fs::read(&path).unwrap();
        let mut child = vault
            .command()
            .args(["--json", "calendar", "sync"])
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        vault.json(&[
            "notes",
            "create",
            "during-sync.md",
            "--body",
            "Saved during sync",
        ]);
        error(vault.run(&["--json", "calendar", "sync"]), 5, "busy");
        error(
            vault.run(&[
                "--json",
                "calendar",
                "events",
                "create",
                "--body",
                r#"{"title":"Blocked","start":"2026-11-06","end":"2026-11-07"}"#,
            ]),
            5,
            "busy",
        );
        assert!(
            Command::new("kill")
                .args(["-INT", &child.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if child.try_wait().unwrap().is_none() {
            child.kill().unwrap();
            panic!("Calendar sync did not cancel");
        }
        let failure = error(child.wait_with_output().unwrap(), 130, "interrupted");
        assert_eq!(failure["details"]["published"], false);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(
            fs::read_to_string(vault.root.join("during-sync.md"))
                .unwrap()
                .contains("Saved during sync")
        );
        fs::remove_file(vault.root.join("during-sync.md")).unwrap();
        control(Method::POST, "__configure", json!({"delay_ms":0}));
    }
    assert_eq!(fs::read(&vault.config).unwrap(), config);
    assert_eq!(fs::read_dir(&vault.root).unwrap().count(), 1);
}

#[test]
fn calendar_note_links_are_guarded_idempotent_setters_and_can_remove_orphans() {
    let vault = Vault::new();
    let event = vault.json(&[
        "calendar",
        "events",
        "create",
        "--body",
        r#"{"title":"Link","start":"2026-11-06","end":"2026-11-07"}"#,
    ]);
    let id = event["id"].as_str().unwrap();
    let original = "\u{feff}---\r\n# retain\r\ncustom: {kept: true}\r\n---\r\nBody\tline\r\n";
    let note = vault.root.join("note.md");
    fs::write(&note, original).unwrap();
    let initial = vault.json(&["notes", "get", "note.md"]);
    let linked = vault.json(&[
        "calendar",
        "links",
        "add",
        id,
        "note.md",
        "--if-match",
        initial["revision"].as_str().unwrap(),
    ]);
    assert_eq!(linked["changed"], true);
    assert_eq!(linked["calendar_revision"], event["revision"]);
    assert_eq!(
        linked["revision"],
        vault.json(&["notes", "get", "note.md"])["revision"]
    );
    let before = fs::read(&note).unwrap();
    assert_eq!(
        vault.json(&["calendar", "links", "add", id, "note.md"])["changed"],
        false
    );
    assert_eq!(fs::read(&note).unwrap(), before);
    error(
        vault.run(&[
            "--json",
            "calendar",
            "links",
            "remove",
            id,
            "note.md",
            "--if-match",
            initial["revision"].as_str().unwrap(),
        ]),
        4,
        "stale_revision",
    );
    vault.json(&[
        "calendar",
        "links",
        "remove",
        id,
        "note.md",
        "--if-match",
        linked["revision"].as_str().unwrap(),
    ]);
    let unlinked = fs::read_to_string(&note).unwrap();
    assert!(
        unlinked.contains("# retain")
            && unlinked.contains("custom: {kept: true}")
            && unlinked.ends_with("Body\tline\r\n")
    );
    assert!(!unlinked.contains("calendar-events"));
    assert_eq!(
        vault.json(&["calendar", "links", "remove", id, "note.md"])["changed"],
        false
    );
    vault.json(&["calendar", "links", "add", id, "note.md"]);
    vault.json(&[
        "calendar",
        "events",
        "delete",
        id,
        "--if-match",
        event["revision"].as_str().unwrap(),
        "--yes",
    ]);
    vault.json(&["calendar", "links", "remove", id, "note.md"]);
    let before = fs::read(&note).unwrap();
    error(
        vault.run(&["--json", "calendar", "links", "add", id, "note.md"]),
        3,
        "not_found",
    );
    assert_eq!(fs::read(&note).unwrap(), before);
    fs::write(&note, "---\ncalendar-events: [3]\n---\nBody").unwrap();
    let before = fs::read(&note).unwrap();
    error(
        vault.run(&["--json", "calendar", "links", "remove", id, "note.md"]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(&note).unwrap(), before);
    let event = vault.json(&[
        "calendar",
        "events",
        "create",
        "--body",
        r#"{"title":"Type validation","start":"2026-11-06","end":"2026-11-07"}"#,
    ]);
    fs::write(&note, original).unwrap();
    fs::create_dir(vault.root.join(".obsidian")).unwrap();
    fs::write(
        vault.root.join(".obsidian/types.json"),
        r#"{"types":{"calendar-events":"number"}}"#,
    )
    .unwrap();
    error(
        vault.run(&[
            "--json",
            "calendar",
            "links",
            "add",
            event["id"].as_str().unwrap(),
            "note.md",
        ]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read_to_string(&note).unwrap(), original);
}

#[test]
fn calendar_event_writes_are_revision_checked_noops_and_explicitly_scoped() {
    let vault = Vault::new();
    let created = vault.json(&["calendar", "events", "create", "--body",
        r#"{"title":"Literal {date}","start":"2026-11-06","end":"2026-11-07","repeat":"FREQ=DAILY;COUNT=2"}"#]);
    let id = created["id"].as_str().unwrap();
    let first_revision = created["revision"].as_str().unwrap();
    let path = vault.root.join(".clin/calendar.json");
    let before = fs::read(&path).unwrap();
    error(
        vault.run(&[
            "--json",
            "calendar",
            "events",
            "update",
            id,
            "--if-match",
            first_revision,
            "--body",
            r#"{"title":"Changed"}"#,
        ]),
        2,
        "invalid_input",
    );
    let unchanged = vault.json(&[
        "calendar",
        "events",
        "update",
        id,
        "--if-match",
        first_revision,
        "--scope",
        "series",
        "--body",
        r#"{"title":"Literal {date}"}"#,
    ]);
    assert_eq!(unchanged["changed"], false);
    assert_eq!(unchanged["revision"], created["revision"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    for input in [
        r#"{"title":null}"#,
        r#"{"unknown":true}"#,
        r#"{"end":"2026-11-05"}"#,
    ] {
        error(
            vault.run(&[
                "--json",
                "calendar",
                "events",
                "update",
                id,
                "--if-match",
                first_revision,
                "--scope",
                "series",
                "--body",
                input,
            ]),
            2,
            "invalid_input",
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    let changed = vault.json(&[
        "calendar",
        "events",
        "update",
        id,
        "--if-match",
        first_revision,
        "--scope",
        "series",
        "--body",
        r#"{"title":"Changed","description":"line one\nline two"}"#,
    ]);
    assert_eq!(changed["changed"], true);
    assert_ne!(changed["revision"], created["revision"]);
    assert_eq!(
        vault.json(&["calendar", "events", "get", id])["event"]["title"],
        "Changed"
    );
    error(
        vault.run(&[
            "--json",
            "calendar",
            "events",
            "delete",
            id,
            "--if-match",
            first_revision,
            "--scope",
            "series",
            "--yes",
        ]),
        4,
        "stale_revision",
    );
    let revision = changed["revision"].as_str().unwrap();
    error(
        vault.run(&[
            "--json",
            "calendar",
            "events",
            "delete",
            id,
            "--if-match",
            revision,
            "--scope",
            "series",
        ]),
        2,
        "invalid_input",
    );
    vault.json(&[
        "calendar",
        "events",
        "delete",
        id,
        "--if-match",
        revision,
        "--scope",
        "series",
        "--yes",
    ]);
    assert_eq!(vault.json(&["calendar", "events", "list"])["total"], 0);
}

#[test]
fn calendar_mutations_preserve_extensions_and_require_recovery_and_writable_collections() {
    let vault = Vault::new();
    let id = "00000000-0000-4000-8000-000000000001";
    let source = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:preserve\r\nSUMMARY:Original\r\nDTSTART;VALUE=DATE:20261106\r\nDTEND;VALUE=DATE:20261107\r\nX-CUSTOM:retain\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nDESCRIPTION:Reminder\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    fs::create_dir(vault.root.join(".clin")).unwrap();
    let path = vault.root.join(".clin/calendar.json");
    let mut data = serde_json::json!({"version":1,"resources":[{"id":id,"source":source,"collection":null,
        "remote":null,"deleted":false,"conflict":null}],"collections":[]});
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let revision = vault.json(&["calendar", "events", "get", id])["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    vault.json(&[
        "calendar",
        "events",
        "update",
        id,
        "--if-match",
        &revision,
        "--body",
        r#"{"title":"Updated"}"#,
    ]);
    let updated = vault.json(&["calendar", "events", "get", id]);
    let source = updated["source"].as_str().unwrap();
    assert!(
        source.contains("X-CUSTOM:retain")
            && source.contains("BEGIN:VALARM")
            && source.contains("UID:preserve")
    );
    data = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data["resources"][0]["collection"] = serde_json::json!("https://calendar.example/events/");
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let revision = vault.json(&["calendar", "events", "get", id])["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = fs::read(&path).unwrap();
    error(
        vault.run(&[
            "--json",
            "calendar",
            "events",
            "update",
            id,
            "--if-match",
            &revision,
            "--body",
            r#"{"title":"Forbidden"}"#,
        ]),
        8,
        "permission_denied",
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "retain",
    )
    .unwrap();
    error(
        vault.run(&[
            "--json",
            "calendar",
            "events",
            "create",
            "--body",
            r#"{"title":"Blocked","start":"2026-11-06","end":"2026-11-07"}"#,
        ]),
        5,
        "recovery_required",
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn calendar_conflict_choices_preserve_local_edits_and_remote_deletions() {
    let vault = Vault::new();
    let id = "00000000-0000-4000-8000-000000000001";
    let local = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:conflict\r\nSUMMARY:Local\r\nDTSTART;VALUE=DATE:20261106\r\nDTEND;VALUE=DATE:20261107\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let remote = local.replace("SUMMARY:Local", "SUMMARY:Remote");
    fs::create_dir(vault.root.join(".clin")).unwrap();
    let path = vault.root.join(".clin/calendar.json");
    for choice in ["local", "remote", "deleted"] {
        let incoming = if choice == "deleted" {
            Value::Null
        } else {
            serde_json::json!({"href":"/events/a.ics","etag":"\"new\"","source":remote})
        };
        let data = serde_json::json!({"version":1,"collections":[],"resources":[{
            "id":id,"source":local,"collection":null,"remote":null,"deleted":false,"conflict":{"remote":incoming}
        }]});
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        let revision = vault.json(&["calendar", "events", "get", id])["revision"]
            .as_str()
            .unwrap()
            .to_owned();
        error(
            vault.run(&[
                "--json",
                "calendar",
                "events",
                "update",
                id,
                "--if-match",
                &revision,
                "--body",
                r#"{"title":"Blocked"}"#,
            ]),
            4,
            "stale_revision",
        );
        vault.json(&[
            "calendar",
            "conflicts",
            "resolve",
            id,
            "--if-match",
            &revision,
            "--choice",
            if choice == "deleted" {
                "remote"
            } else {
                choice
            },
        ]);
        assert_eq!(vault.json(&["calendar", "conflicts", "list"])["total"], 0);
        if choice == "deleted" {
            assert_eq!(vault.json(&["calendar", "events", "list"])["total"], 0);
        } else {
            assert_eq!(
                vault.json(&["calendar", "events", "get", id])["source"],
                if choice == "local" { local } else { &remote }
            );
        }
    }
}

#[test]
fn calendar_reads_are_headless_preserve_resources_and_use_bounded_half_open_ranges() {
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    assert_eq!(vault.json(&["calendar", "events", "list"])["total"], 0);
    assert_eq!(vault.json(&["calendar", "collections"])["total"], 0);
    assert_eq!(vault.json(&["calendar", "conflicts", "list"])["total"], 0);
    assert_eq!(
        vault.json(&[
            "calendar",
            "occurrences",
            "--from",
            "2026-10-01",
            "--until",
            "2026-11-01"
        ])["total"],
        0
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    let id = "00000000-0000-4000-8000-000000000001";
    let source = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:all-day\r\nSUMMARY:All day\r\nDTSTART;VALUE=DATE:20261001\r\nDTEND;VALUE=DATE:20261002\r\nRRULE:FREQ=DAILY;COUNT=2\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    fs::create_dir(vault.root.join(".clin")).unwrap();
    let resource = serde_json::json!({"id": id, "source": source, "collection": null,
        "remote": null, "deleted": false, "conflict": null});
    fs::write(
        vault.root.join(".clin/calendar.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": 1, "resources": [resource], "collections": []
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        vault.root.join("linked.md"),
        format!("---\ncalendar-events: ['{id}']\n---\nBody"),
    )
    .unwrap();
    let before = snapshot(vault.directory.path());
    let listed = vault.json(&["calendar", "events", "list"]);
    assert_eq!(listed["items"][0]["id"], id);
    assert_eq!(listed["items"][0]["event"]["title"], "All day");
    assert_eq!(
        vault.json(&["calendar", "events", "get", id])["source"],
        source
    );
    let raw = vault.run(&["calendar", "events", "get", id, "--raw"]);
    assert_eq!(raw.stdout, source.as_bytes());
    let occurrences = vault.json(&[
        "calendar",
        "occurrences",
        "--from",
        "2026-10-02",
        "--until",
        "2026-10-03",
    ]);
    assert_eq!(occurrences["total"], 1);
    assert_eq!(occurrences["items"][0]["start"], "2026-10-02");
    assert_eq!(occurrences["items"][0]["end"], "2026-10-03");
    assert_eq!(
        occurrences["items"][0]["linked_notes"],
        serde_json::json!(["linked.md"])
    );
    assert_eq!(occurrences["revision"], listed["revision"]);
    error(
        vault.run(&[
            "--json",
            "calendar",
            "occurrences",
            "--from",
            "2026-10-03",
            "--until",
            "2026-10-02",
        ]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "calendar", "events", "get", "missing"]),
        3,
        "not_found",
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    vault.json(&["config", "set", "features.calendar", "--value", "false"]);
    error(
        vault.run(&["--json", "calendar", "events", "list"]),
        6,
        "feature_disabled",
    );
}

#[cfg(unix)]
#[test]
fn calendar_occurrences_report_dst_offsets_and_partial_expansion_without_rewriting() {
    let vault = Vault::new();
    let timed = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:dst\r\nSUMMARY:DST\r\nDTSTART:20261025T003000Z\r\nDTEND:20261025T023000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let limited = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:limited\r\nDTSTART:20261025T000000Z\r\nRRULE:FREQ=SECONDLY;COUNT=10000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let resources: Vec<_> = [timed, limited].iter().enumerate().map(|(index, source)| serde_json::json!({
        "id": format!("00000000-0000-4000-8000-00000000000{}", index + 1),
        "source": source, "collection": null, "remote": null, "deleted": false, "conflict": null,
    })).collect();
    fs::create_dir(vault.root.join(".clin")).unwrap();
    fs::write(
        vault.root.join(".clin/calendar.json"),
        serde_json::to_vec(&serde_json::json!({
            "version": 1, "resources": resources, "collections": [],
        }))
        .unwrap(),
    )
    .unwrap();
    let before = snapshot(vault.directory.path());
    let output = vault
        .command()
        .env("TZ", "Europe/Berlin")
        .args([
            "--json",
            "calendar",
            "occurrences",
            "--from",
            "2026-10-25",
            "--until",
            "2026-10-26",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    let failure: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(failure["error"]["code"], "partial_completion");
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(result["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        result["data"]["items"][0]["start"],
        "2026-10-25T02:30:00+02:00"
    );
    assert_eq!(
        result["data"]["items"][0]["end"],
        "2026-10-25T03:30:00+01:00"
    );
    assert_eq!(
        result["data"]["items"][0]["start_utc"],
        "2026-10-25T00:30:00+00:00"
    );
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[cfg(unix)]
#[test]
fn calendar_reads_reject_private_directory_aliases_and_unsupported_store_versions() {
    use std::os::unix::fs::symlink;
    let vault = Vault::new();
    let outside = vault.directory.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("calendar.json"), "sensitive fixture").unwrap();
    symlink(&outside, vault.root.join(".clin")).unwrap();
    error(
        vault.run(&["--json", "calendar", "events", "list"]),
        2,
        "invalid_input",
    );
    fs::remove_file(vault.root.join(".clin")).unwrap();
    fs::create_dir(vault.root.join(".clin")).unwrap();
    fs::write(
        vault.root.join(".clin/calendar.json"),
        r#"{"version":99,"resources":[],"collections":[]}"#,
    )
    .unwrap();
    error(
        vault.run(&["--json", "calendar", "events", "list"]),
        6,
        "unsupported",
    );
    assert_eq!(
        fs::read(outside.join("calendar.json")).unwrap(),
        b"sensitive fixture"
    );
}

#[test]
fn bases_authoring_is_lossless_revision_checked_and_retains_unrelated_invalid_views() {
    let vault = Vault::new();
    let path = vault.root.join("board.base");
    fs::write(&path, "# retain comment\nviews:\n  - type: table\n    name: Table\n    order: [file.name]\nunknown: {kept: true}\n").unwrap();
    let first = vault.json(&["bases", "get", "board.base"]);
    vault.json(&[
        "bases",
        "views",
        "add",
        "board.base",
        "Cards",
        "--layout",
        "cards",
    ]);
    let views = vault.json(&["bases", "views", "list", "board.base"]);
    assert_eq!(views["items"][1]["name"], "Cards");
    vault.json(&[
        "bases",
        "views",
        "add",
        "board.base",
        "Other",
        "--layout",
        "table",
    ]);
    vault.json(&[
        "bases",
        "views",
        "set",
        "board.base",
        "Table",
        "name",
        "--value",
        "\"table\"",
    ]);
    error(
        vault.run(&[
            "--json",
            "bases",
            "views",
            "unset",
            "board.base",
            "Other",
            "name",
        ]),
        4,
        "ambiguous_target",
    );
    vault.json(&[
        "bases",
        "views",
        "set",
        "board.base",
        "table",
        "name",
        "--value",
        "\"Table\"",
    ]);
    vault.json(&["bases", "views", "remove", "board.base", "Other", "--yes"]);
    error(
        vault.run(&[
            "--json",
            "bases",
            "views",
            "set",
            "board.base",
            "Table",
            "name",
            "--value",
            "\"Changed\"",
            "--if-match",
            first["revision"].as_str().unwrap(),
        ]),
        4,
        "stale_revision",
    );
    error(
        vault.run(&[
            "--json",
            "bases",
            "views",
            "set",
            "board.base",
            "Table",
            "name",
            "--value",
            "\"Cards\"",
        ]),
        4,
        "ambiguous_target",
    );
    vault.json(&["bases", "formulas", "set", "board.base", "score", "2 + 3"]);
    assert_eq!(
        vault.json(&["bases", "formulas", "list", "board.base"])["formulas"]["score"],
        "2 + 3"
    );
    vault.json(&[
        "bases",
        "views",
        "set",
        "board.base",
        "Table",
        "order",
        "--value",
        "[\"file.name\",\"formula.score\"]",
    ]);
    let before = fs::read(&path).unwrap();
    error(
        vault.run(&[
            "--json",
            "bases",
            "formulas",
            "set",
            "board.base",
            "score",
            "1 +",
        ]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    vault.json(&[
        "bases",
        "fields",
        "set",
        "board.base",
        "filters",
        "--value",
        "\"file.ext == \\\"md\\\"\"",
    ]);
    vault.json(&["bases", "fields", "unset", "board.base", "filters"]);
    vault.json(&["bases", "views", "unset", "board.base", "Table", "order"]);
    vault.json(&["bases", "formulas", "remove", "board.base", "score"]);
    assert_eq!(
        vault.json(&["bases", "formulas", "remove", "board.base", "score"])["changed"],
        false
    );
    error(
        vault.run(&["--json", "bases", "views", "remove", "board.base", "Cards"]),
        2,
        "invalid_input",
    );
    vault.json(&["bases", "views", "remove", "board.base", "Cards", "--yes"]);
    error(
        vault.run(&[
            "--json",
            "bases",
            "views",
            "remove",
            "board.base",
            "Table",
            "--yes",
        ]),
        2,
        "invalid_input",
    );
    let source = fs::read_to_string(&path).unwrap();
    assert!(source.contains("# retain comment") && source.contains("unknown: {kept: true}"));
    fs::write(
        &path,
        source.replace(
            "unknown:",
            "  - type: table\n    name: Broken\n    filters: '1 +'\nunknown:",
        ),
    )
    .unwrap();
    vault.json(&[
        "bases",
        "views",
        "set",
        "board.base",
        "Table",
        "name",
        "--value",
        "\"Renamed\"",
    ]);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("filters: '1 +'")
    );
}

#[test]
fn bases_bulk_properties_validate_every_revision_type_and_recovery_before_writing() {
    let vault = Vault::new();
    for path in ["a.md", "b.md"] {
        fs::write(
            vault.root.join(path),
            "---\n# retain\nscore: 1\nobsolete: true\nunknown: {kept: true}\n---\nBody\n",
        )
        .unwrap();
    }
    fs::create_dir(vault.root.join(".obsidian")).unwrap();
    fs::write(
        vault.root.join(".obsidian/types.json"),
        "{\"types\":{\"score\":\"number\"}}",
    )
    .unwrap();
    let targets = || {
        ["a.md", "b.md"]
            .iter()
            .map(|path| {
                let note = vault.json(&["notes", "get", path]);
                serde_json::json!({"path": path, "revision": note["revision"]})
            })
            .collect::<Vec<_>>()
    };
    let payload =
        serde_json::json!({"targets": targets(), "set": {"score": 2}, "remove": ["obsolete"]})
            .to_string();
    let result = vault.json(&["bases", "properties", "apply", "--body", &payload]);
    assert_eq!(result["items"].as_array().unwrap().len(), 2);
    assert_eq!(result["changed"], true);
    let before = ["a.md", "b.md"].map(|path| fs::read(vault.root.join(path)).unwrap());
    for source in &before {
        let source = std::str::from_utf8(source).unwrap();
        assert!(
            source.contains("# retain")
                && source.contains("unknown: {kept: true}")
                && source.ends_with("Body\n")
        );
        assert!(!source.contains("obsolete"));
    }
    error(
        vault.run(&["--json", "bases", "properties", "apply", "--body", &payload]),
        4,
        "stale_revision",
    );
    let payload =
        serde_json::json!({"targets": targets(), "set": {"score": 2}, "remove": ["obsolete"]})
            .to_string();
    assert_eq!(
        vault.json(&["bases", "properties", "apply", "--body", &payload])["changed"],
        false
    );
    for changes in [
        serde_json::json!({"score": "bad"}),
        serde_json::json!({"formula.score": 2}),
    ] {
        let payload = serde_json::json!({"targets": targets(), "set": changes}).to_string();
        error(
            vault.run(&["--json", "bases", "properties", "apply", "--body", &payload]),
            2,
            "invalid_input",
        );
    }
    let mut stale = targets();
    stale[1]["revision"] = serde_json::json!(
        "sha256:0000000000000000000000000000000000000000000000000000000000000000"
    );
    let payload = serde_json::json!({"targets": stale, "set": {"score": 3}}).to_string();
    error(
        vault.run(&["--json", "bases", "properties", "apply", "--body", &payload]),
        4,
        "stale_revision",
    );
    for (index, path) in ["a.md", "b.md"].iter().enumerate() {
        assert_eq!(fs::read(vault.root.join(path)).unwrap(), before[index]);
    }
    let payload = serde_json::json!({"targets": [{"path": ".clin/private.md", "revision": "missing"}], "set": {"score": 3}}).to_string();
    error(
        vault.run(&["--json", "bases", "properties", "apply", "--body", &payload]),
        2,
        "invalid_input",
    );
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "retain",
    )
    .unwrap();
    let payload = serde_json::json!({"targets": targets(), "set": {"score": 3}}).to_string();
    error(
        vault.run(&["--json", "bases", "properties", "apply", "--body", &payload]),
        5,
        "recovery_required",
    );
}

#[test]
fn bases_queries_share_typed_public_results_and_non_overwriting_exports() {
    let vault = Vault::new();
    fs::write(
        vault.root.join("a.md"),
        "---\nscore: 2\ncategory: x\ntext: '=cmd()'\n---\nA",
    )
    .unwrap();
    fs::write(
        vault.root.join("b.md"),
        "---\nscore: 3\ncategory: x\ntext: '<script>|text'\n---\nB",
    )
    .unwrap();
    fs::create_dir(vault.root.join(".clin")).unwrap();
    fs::write(vault.root.join(".clin/private.md"), "private").unwrap();
    fs::write(vault.root.join("secret.clin"), "opaque").unwrap();
    let source = "# retain this comment\nfilters: 'file.ext == \"md\"'\nformulas:\n  total: 'note.score * 2'\nviews:\n  - type: table\n    name: Totals\n    order: [file.path, text, formula.total]\n    sort: [{property: formula.total, direction: DESC}]\n    groupBy: {property: category, direction: ASC}\n    summaries: {formula.total: Sum}\n  - type: list\n    name: Names\n    order: [file.name]\nunknown: retained\n";
    fs::write(vault.root.join("scores.base"), source).unwrap();
    let before = snapshot(vault.directory.path());
    assert_eq!(
        vault.json(&["bases", "list"])["items"][0]["path"],
        "scores.base"
    );
    assert_eq!(
        vault.json(&["bases", "validate", "scores.base"])["valid"],
        true
    );
    assert_eq!(
        vault.json(&["bases", "get", "scores.base"])["source"],
        source
    );
    let first = vault.json(&[
        "bases",
        "query",
        "scores.base",
        "--view",
        "Totals",
        "--limit",
        "1",
    ]);
    assert_eq!(first["items"][0]["path"], "b.md");
    assert_eq!(
        first["items"][0]["values"]["formula.total"],
        serde_json::json!({"type": "number", "value": 6.0})
    );
    assert_eq!(first["total"], 2);
    assert_eq!(first["next_offset"], 1);
    assert_eq!(first["summaries"]["formula.total"]["value"], 10.0);
    assert_eq!(first["groups"][0]["row_indexes"], serde_json::json!([0]));
    assert_eq!(
        vault.json(&["bases", "query", "scores.base", "--offset", "1"])["items"][0]["path"],
        "a.md"
    );
    assert_eq!(
        vault.json(&["bases", "query", "scores.base", "--view", "Names"])["view"]["layout"],
        "list"
    );
    assert_eq!(
        vault.json(&["bases", "query", "scores.base", "--search", "=cmd"])["total"],
        1
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    let output = vault.directory.path().join("export.csv");
    let output = output.to_str().unwrap();
    let args = [
        "bases",
        "export",
        "scores.base",
        "--format",
        "csv",
        "--output",
        output,
    ];
    assert_eq!(vault.json(&args)["rows"], 2);
    let csv = fs::read_to_string(output).unwrap();
    assert!(csv.contains("'=cmd()"));
    let mut command = vault.command();
    error(
        command.arg("--json").args(args).output().unwrap(),
        4,
        "destination_exists",
    );
    assert_eq!(fs::read_to_string(output).unwrap(), csv);
    let mut command = vault.command();
    assert!(
        command
            .args(args)
            .arg("--overwrite")
            .output()
            .unwrap()
            .status
            .success()
    );
    let markdown = vault.directory.path().join("export.md");
    vault.json(&[
        "bases",
        "export",
        "scores.base",
        "--format",
        "markdown",
        "--output",
        markdown.to_str().unwrap(),
    ]);
    assert!(
        fs::read_to_string(markdown)
            .unwrap()
            .contains("&lt;script&gt;\\|text")
    );
}

#[test]
fn bases_definition_writes_validate_and_reject_stale_private_and_unsupported_targets() {
    let vault = Vault::new();
    let created = vault.json(&["bases", "create", "new.base"]);
    let revision = created["revision"].as_str().unwrap();
    let source = fs::read_to_string(vault.root.join("new.base")).unwrap();
    error(
        vault.run(&["--json", "bases", "create", "new.base"]),
        4,
        "destination_exists",
    );
    error(
        vault.run(&[
            "--json",
            "bases",
            "replace",
            "new.base",
            "--if-match",
            revision,
            "--body",
            "views: [{type: table, filters: '1 +'}]",
        ]),
        2,
        "invalid_input",
    );
    assert_eq!(
        fs::read_to_string(vault.root.join("new.base")).unwrap(),
        source
    );
    let replaced = vault.json(&[
        "bases",
        "replace",
        "new.base",
        "--if-match",
        revision,
        "--body",
        "views: [{type: table, name: New}]\n",
    ]);
    assert_eq!(replaced["changed"], true);
    error(
        vault.run(&[
            "--json",
            "bases",
            "replace",
            "new.base",
            "--if-match",
            revision,
            "--body",
            &source,
        ]),
        4,
        "stale_revision",
    );
    error(
        vault.run(&["--json", "bases", "query", "new.base", "--view", "missing"]),
        3,
        "not_found",
    );
    error(
        vault.run(&["--json", "bases", "get", ".clin/private.base"]),
        2,
        "invalid_input",
    );
    fs::write(
        vault.root.join("plugin.base"),
        "views: [{type: plugin, name: Plugin}]\n",
    )
    .unwrap();
    error(
        vault.run(&["--json", "bases", "query", "plugin.base"]),
        6,
        "unsupported",
    );
    let validation = vault.run(&["--json", "bases", "validate", "plugin.base"]);
    assert_eq!(validation.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&validation.stdout).unwrap();
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    fs::write(
        vault.root.join("ambiguous.base"),
        "views: [{type: table, name: Same}, {type: list, name: Same}]",
    )
    .unwrap();
    error(
        vault.run(&[
            "--json",
            "bases",
            "query",
            "ambiguous.base",
            "--view",
            "Same",
        ]),
        4,
        "ambiguous_target",
    );
    fs::write(vault.root.join("invalid.base"), "invalid: [").unwrap();
    error(
        vault.run(&["--json", "bases", "validate", "invalid.base"]),
        2,
        "invalid_input",
    );
    assert_eq!(
        fs::read(vault.root.join("invalid.base")).unwrap(),
        b"invalid: ["
    );
    vault.json(&["config", "set", "features.bases_view", "--value", "false"]);
    error(
        vault.run(&["--json", "bases", "list"]),
        6,
        "feature_disabled",
    );
}

#[test]
fn note_rasterization_preserves_frontmatter_code_and_revision_preconditions() {
    let vault = Vault::new();
    let source = "---\n# keep this comment\ntitle: Literal\ncustom: [one, two]\n---\n\ntext  \n\n\n```text\n  code  \n\n\n```\n\n\nend  \n";
    fs::write(vault.root.join("note.md"), source).unwrap();
    let before = vault.json(&["notes", "get", "note.md"]);
    let revision = before["revision"].as_str().unwrap();
    let first = vault.json(&["notes", "rasterize", "note.md", "--if-match", revision]);
    assert_eq!(first["changed"], true);
    assert_eq!(
        fs::read_to_string(vault.root.join("note.md")).unwrap(),
        "---\n# keep this comment\ntitle: Literal\ncustom: [one, two]\n---\ntext\n\n```text\n  code  \n\n\n```\n\nend"
    );
    error(
        vault.run(&[
            "--json",
            "notes",
            "rasterize",
            "note.md",
            "--if-match",
            revision,
        ]),
        4,
        "stale_revision",
    );
    assert_eq!(
        vault.json(&["notes", "rasterize", "note.md"])["changed"],
        false
    );
    error(
        vault.run(&["--json", "notes", "rasterize", "private.clin"]),
        6,
        "unsupported",
    );
}

#[test]
fn attachments_copy_exact_bytes_without_overwrites_and_list_only_the_configured_folder() {
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    assert_eq!(
        vault.json(&["attachments", "list"])["items"],
        serde_json::json!([])
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    fs::write(vault.root.join("unrelated.md"), [0xff]).unwrap();
    let source = vault.directory.path().join("sample.png");
    fs::write(&source, [0, 255, 42]).unwrap();
    let source = source.to_str().unwrap();
    let first = vault.json(&["attachments", "add", source]);
    let second = vault.json(&["attachments", "add", source]);
    assert_eq!(first["persisted"], true);
    assert_eq!(first["path"], first["resolved_path"]);
    assert_ne!(first["path"], second["path"]);
    for result in [&first, &second] {
        let path = result["path"].as_str().unwrap();
        assert!(path.starts_with("attachments/") && path.ends_with(".png"));
        assert_eq!(fs::read(vault.root.join(path)).unwrap(), [0, 255, 42]);
    }
    assert_eq!(fs::read(source).unwrap(), [0, 255, 42]);
    let before = snapshot(vault.directory.path());
    let listed = vault.json(&["attachments", "list", "--limit", "1"]);
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["next_offset"], 1);
    assert_eq!(listed["items"][0]["size_bytes"], 3);
    assert_eq!(snapshot(vault.directory.path()), before);
    vault.json(&[
        "config",
        "set",
        "image.attachments_subdir",
        "--value",
        "\"media/nested\"",
    ]);
    assert_eq!(vault.json(&["attachments", "list"])["total"], 0);
    assert!(!vault.root.join("media").exists());
    let copied = vault.json(&["attachments", "add", source]);
    assert!(
        copied["path"]
            .as_str()
            .unwrap()
            .starts_with("media/nested/")
    );
    assert_eq!(vault.json(&["attachments", "list"])["total"], 1);
}

#[test]
fn attachments_reject_missing_sources_disabled_features_and_pending_recovery() {
    let vault = Vault::new();
    let missing = vault.directory.path().join("missing.bin");
    error(
        vault.run(&["--json", "attachments", "add", missing.to_str().unwrap()]),
        3,
        "not_found",
    );
    assert!(!vault.root.join("attachments").exists());
    let source = vault.directory.path().join("source.bin");
    fs::write(&source, "retain").unwrap();
    let source = source.to_str().unwrap();
    vault.json(&["config", "set", "features.images", "--value", "false"]);
    error(
        vault.run(&["--json", "attachments", "add", source]),
        6,
        "feature_disabled",
    );
    vault.json(&["config", "set", "features.images", "--value", "true"]);
    fs::create_dir(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "retain",
    )
    .unwrap();
    error(
        vault.run(&["--json", "attachments", "add", source]),
        5,
        "recovery_required",
    );
    assert_eq!(vault.json(&["attachments", "list"])["total"], 0);
    assert!(!vault.root.join("attachments").exists());
}

#[test]
fn import_files_use_native_converters_literal_titles_and_guarded_append() {
    let vault = Vault::new();
    let csv = vault.directory.path().join("input.csv");
    fs::write(&csv, "a,b\n1,2\n").unwrap();
    let made = vault.json(&[
        "import",
        "file",
        csv.to_str().unwrap(),
        "nested/import.md",
        "--title",
        "{date} literal",
    ]);
    assert_eq!(made["path"], "nested/import.md");
    assert_eq!(made["persisted"], true);
    let fetched = vault.json(&["notes", "get", "nested/import.md"]);
    assert_eq!(
        vault.json(&["notes", "properties", "get", "nested/import.md"])["properties"]["title"],
        "{date} literal"
    );
    assert!(fetched["content"].as_str().unwrap().contains("| 1 | 2 |"));
    let text = vault.directory.path().join("body.txt");
    fs::write(&text, "α\r\nβ\t\x07").unwrap();
    let revision = made["revision"].as_str().unwrap();
    let appended = vault.json(&[
        "import",
        "file",
        text.to_str().unwrap(),
        "nested/import.md",
        "--append",
        "--if-match",
        revision,
    ]);
    assert_ne!(appended["revision"], revision);
    let body = vault.json(&["notes", "get", "nested/import.md"])["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(body.ends_with("\n\nα\nβ\t"));
    error(
        vault.run(&[
            "--json",
            "import",
            "file",
            text.to_str().unwrap(),
            "nested/import.md",
            "--append",
            "--if-match",
            revision,
        ]),
        4,
        "stale_revision",
    );
    assert_eq!(
        vault.json(&["notes", "get", "nested/import.md"])["content"],
        body
    );
    let json = vault.directory.path().join("data.json");
    fs::write(&json, "[{\"x\":\"value\"}]").unwrap();
    vault.json(&["import", "file", json.to_str().unwrap(), "json.md"]);
    assert!(
        vault.json(&["notes", "get", "json.md"])["content"]
            .as_str()
            .unwrap()
            .contains("| value |")
    );
}

#[test]
fn imports_preflight_destinations_features_and_recovery_without_publishing_bad_input() {
    let vault = Vault::new();
    let missing = vault.directory.path().join("missing.pdf");
    let missing = missing.to_str().unwrap();
    fs::write(vault.root.join("existing.md"), "retain").unwrap();
    error(
        vault.run(&["--json", "import", "file", missing, "existing.md"]),
        4,
        "destination_exists",
    );
    error(
        vault.run(&[
            "--json",
            "import",
            "file",
            missing,
            "missing.md",
            "--append",
        ]),
        3,
        "not_found",
    );
    error(
        vault.run(&["--json", "import", "file", missing, "../outside.md"]),
        2,
        "invalid_input",
    );
    assert!(!vault.root.join(".clin").exists());
    error(
        vault.run(&["--json", "import", "file", missing, "new.md"]),
        3,
        "not_found",
    );
    let bad = vault.directory.path().join("bad.json");
    fs::write(&bad, "invalid JSON").unwrap();
    error(
        vault.run(&["--json", "import", "file", bad.to_str().unwrap(), "new.md"]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "import", "url", "file:///etc/passwd", "new.md"]),
        2,
        "invalid_input",
    );
    vault.json(&["config", "set", "features.import", "--value", "false"]);
    error(
        vault.run(&["--json", "import", "clipboard", "new.md"]),
        6,
        "feature_disabled",
    );
    vault.json(&["config", "set", "features.import", "--value", "true"]);
    fs::create_dir(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "retain",
    )
    .unwrap();
    error(
        vault.run(&["--json", "import", "file", bad.to_str().unwrap(), "new.md"]),
        5,
        "recovery_required",
    );
    assert!(!vault.root.join("new.md").exists());
    assert_eq!(fs::read(vault.root.join("existing.md")).unwrap(), b"retain");
}

#[cfg(unix)]
fn import_converter(vault: &Vault, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = vault.directory.path().join("converters");
    fs::create_dir_all(&bin).unwrap();
    let path = bin.join("markitdown");
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

#[cfg(unix)]
#[test]
fn ocr_imports_use_bounded_images_tesseract_and_captured_append_revisions() {
    let vault = Vault::new();
    let source = vault.directory.path().join("-source.png");
    image::DynamicImage::new_rgba8(1, 1).save(&source).unwrap();
    let source = source.to_str().unwrap();
    let bin = import_converter(&vault, "exit 1");
    let tesseract = bin.join("tesseract");
    fs::copy(bin.join("markitdown"), &tesseract).unwrap();
    let script = "#!/bin/sh\ncase \"$1\" in /*/image.png) ;; *) exit 11 ;; esac\n[ \"$2 $3 $4\" = '- -l eng' ] || exit 12\nprintf 'first\\nsecond\\tcolumn\\007\\n'\n";
    fs::write(&tesseract, script).unwrap();
    let run = |destination: &str, extra: &[&str]| {
        vault
            .command()
            .env("PATH", &bin)
            .args(["--json", "import", "ocr", source, destination])
            .args(extra)
            .output()
            .unwrap()
    };
    let created = run("ocr.md", &["--title", "{date} literal"]);
    assert!(created.status.success(), "{created:?}");
    let note = vault.json(&["notes", "get", "ocr.md"]);
    assert_eq!(note["content"], "first\nsecond\tcolumn");
    assert_eq!(
        vault.json(&["notes", "list"])["items"][0]["title"],
        "{date} literal"
    );
    let revision = note["revision"].as_str().unwrap();
    assert!(
        run("ocr.md", &["--append", "--if-match", revision])
            .status
            .success()
    );
    assert_eq!(
        vault.json(&["notes", "get", "ocr.md"])["content"],
        "first\nsecond\tcolumn\n\n---\n**OCR Extract:**\nfirst\nsecond\tcolumn"
    );
    error(
        run("ocr.md", &["--append", "--if-match", revision]),
        4,
        "stale_revision",
    );
    fs::write(
        &tesseract,
        "#!/bin/sh\nprintf external > \"$CLIN_TEST_NOTE\"\nprintf converted\n",
    )
    .unwrap();
    error(
        vault
            .command()
            .env("PATH", &bin)
            .env("CLIN_TEST_NOTE", vault.root.join("ocr.md"))
            .args(["--json", "import", "ocr", source, "ocr.md", "--append"])
            .output()
            .unwrap(),
        4,
        "stale_revision",
    );
    assert_eq!(fs::read(vault.root.join("ocr.md")).unwrap(), b"external");
    fs::write(&tesseract, "#!/bin/sh\nexit 0\n").unwrap();
    error(run("empty.md", &[]), 2, "invalid_input");
    fs::remove_file(&tesseract).unwrap();
    error(run("missing.md", &[]), 6, "unsupported");
    for bytes in [
        b"invalid image".as_slice(),
        include_bytes!("fixtures/image-limits/8193x1.png"),
        include_bytes!("fixtures/image-limits/4096x2048.png"),
    ] {
        fs::write(source, bytes).unwrap();
        error(run("bad.md", &[]), 2, "invalid_input");
    }
    std::fs::File::create(source)
        .unwrap()
        .set_len(16 * 1024 * 1024 + 1)
        .unwrap();
    error(run("large.md", &[]), 2, "invalid_input");
    assert_eq!(vault.json(&["notes", "list"])["total"], 1);
    assert_eq!(
        fs::read_dir(vault.directory.path().join("tmp"))
            .unwrap()
            .count(),
        0
    );
}

#[cfg(unix)]
#[test]
fn imports_recheck_captured_destinations_after_external_conversion() {
    let vault = Vault::new();
    let source = vault.directory.path().join("-source.pdf");
    fs::write(&source, "fixture").unwrap();
    let target = vault.root.join("target.md");
    fs::write(&target, "original").unwrap();
    let bin = import_converter(
        &vault,
        "case \"$1\" in /*) ;; *) exit 11 ;; esac\nprintf concurrent > \"$CLIN_TEST_NOTE\"\nprintf converted",
    );
    for append in [true, false] {
        if !append {
            fs::remove_file(&target).unwrap();
        }
        let mut command = vault.command();
        command
            .env("PATH", &bin)
            .env("CLIN_TEST_NOTE", &target)
            .args([
                "--json",
                "import",
                "file",
                source.to_str().unwrap(),
                "target.md",
            ]);
        if append {
            command.arg("--append");
        }
        error(
            command.output().unwrap(),
            4,
            if append {
                "stale_revision"
            } else {
                "destination_exists"
            },
        );
        assert_eq!(fs::read(&target).unwrap(), b"concurrent");
    }
    fs::write(
        bin.join("markitdown"),
        "#!/bin/sh\nprintf 'converted body'\n",
    )
    .unwrap();
    let output = vault
        .command()
        .env("PATH", &bin)
        .args([
            "--json",
            "import",
            "file",
            source.to_str().unwrap(),
            "new.md",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        vault.json(&["notes", "get", "new.md"])["content"],
        "converted body"
    );
    fs::remove_file(bin.join("markitdown")).unwrap();
    let failure = error(
        vault
            .command()
            .env("PATH", &bin)
            .args([
                "--json",
                "import",
                "file",
                source.to_str().unwrap(),
                "no-converter.md",
            ])
            .output()
            .unwrap(),
        6,
        "unsupported",
    );
    assert!(
        failure["message"]
            .as_str()
            .unwrap()
            .contains("markitdown or pandoc")
    );
    assert!(!vault.root.join("no-converter.md").exists());
}

#[cfg(unix)]
#[test]
fn imports_keep_the_opened_vault_when_its_selection_alias_changes_during_conversion() {
    use std::os::unix::fs::symlink;
    let vault = Vault::new();
    let original = vault.directory.path().join("original-vault");
    let other = vault.directory.path().join("other-vault");
    fs::rename(&vault.root, &original).unwrap();
    fs::create_dir(&other).unwrap();
    symlink(&original, &vault.root).unwrap();
    for root in [&original, &other] {
        fs::write(root.join("target.md"), "same baseline").unwrap();
    }
    let source = vault.directory.path().join("input.pdf");
    fs::write(&source, "fixture").unwrap();
    let bin = import_converter(
        &vault,
        "/bin/ln -sfn \"$CLIN_TEST_OTHER\" \"$CLIN_TEST_ALIAS\"\nprintf converted",
    );
    let output = vault
        .command()
        .env("PATH", bin)
        .env("CLIN_TEST_OTHER", &other)
        .env("CLIN_TEST_ALIAS", &vault.root)
        .args([
            "--json",
            "import",
            "file",
            source.to_str().unwrap(),
            "target.md",
            "--append",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(original.join("target.md"))
            .unwrap()
            .ends_with("\n\nconverted")
    );
    assert_eq!(fs::read(other.join("target.md")).unwrap(), b"same baseline");
    assert_eq!(
        vault.root.canonicalize().unwrap(),
        other.canonicalize().unwrap()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn explicit_clipboard_import_reports_unavailable_desktop_support() {
    let vault = Vault::new();
    error(
        vault
            .command()
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("XDG_RUNTIME_DIR", vault.directory.path().join("tmp"))
            .args(["--json", "import", "clipboard", "clipboard.md"])
            .output()
            .unwrap(),
        6,
        "unsupported",
    );
    assert!(!vault.root.join("clipboard.md").exists());
}

#[cfg(unix)]
#[test]
fn cancelling_import_stops_the_converter_without_publishing_a_note() {
    use std::time::{Duration, Instant};
    let vault = Vault::new();
    let source = vault.directory.path().join("input.pdf");
    fs::write(&source, "fixture").unwrap();
    let ready = vault.directory.path().join("ready");
    let bin = import_converter(
        &vault,
        "printf '%s' \"$$\" > \"$CLIN_TEST_READY\"\nwhile :; do :; done",
    );
    let mut child = vault
        .command()
        .env("PATH", bin)
        .env("CLIN_TEST_READY", &ready)
        .args([
            "--json",
            "import",
            "file",
            source.to_str().unwrap(),
            "cancelled.md",
        ])
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !ready.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if !ready.exists() {
        child.kill().unwrap();
        panic!("converter did not start");
    }
    assert!(
        Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if child.try_wait().unwrap().is_none() {
        child.kill().unwrap();
        panic!("import did not cancel");
    }
    error(child.wait_with_output().unwrap(), 130, "interrupted");
    assert!(!vault.root.join("cancelled.md").exists());
    let converter = fs::read_to_string(ready).unwrap();
    assert!(
        !Command::new("kill")
            .args(["-0", &converter])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
}

#[cfg(unix)]
#[test]
#[ignore = "requires the local imports Postman simulation"]
fn import_url_cli_simulation() {
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::var("CLIN_IMPORT_SIMULATION_URL").unwrap();
    let url = reqwest::Url::parse(&base).unwrap();
    assert!(matches!(url.host_str(), Some("127.0.0.1" | "localhost")));
    let vault = Vault::new();
    vault.json(&["import", "url", &format!("{base}/plain"), "remote.md"]);
    assert_eq!(
        vault.json(&["notes", "get", "remote.md"])["content"],
        "Remote α\nbody\n"
    );
    let before = vault.json(&["notes", "get", "remote.md"])["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    vault.json(&[
        "import",
        "url",
        &format!("{base}/plain"),
        "remote.md",
        "--append",
        "--if-match",
        &before,
    ]);
    assert_eq!(
        vault.json(&["notes", "get", "remote.md"])["content"],
        "Remote α\nbody\n\n\nRemote α\nbody\n"
    );
    let bin = import_converter(&vault, "printf 'fixture converted body'");
    let extractor = bin.join("trafilatura");
    fs::write(
        &extractor,
        "#!/bin/sh\nprintf 'fixture extraction failure' >&2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&extractor, fs::Permissions::from_mode(0o755)).unwrap();
    let output = vault
        .command()
        .env("PATH", &bin)
        .args([
            "--json",
            "import",
            "url",
            &format!("{base}/redirect"),
            "article.md",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output["data"]["path"], "article.md");
    assert!(
        output["warnings"][0]
            .as_str()
            .unwrap()
            .contains("Imported with general conversion")
    );
    assert_eq!(
        vault.json(&["notes", "get", "article.md"])["content"],
        "fixture converted body"
    );
    for (endpoint, exit, code) in [
        ("failed", 1, "internal"),
        ("loop", 1, "internal"),
        ("unsafe", 6, "unsupported"),
        ("oversized", 2, "invalid_input"),
        ("chunked", 2, "invalid_input"),
        ("empty", 2, "invalid_input"),
    ] {
        let destination = format!("{endpoint}.md");
        let response = vault
            .command()
            .env("PATH", &bin)
            .args([
                "--json",
                "import",
                "url",
                &format!("{base}/{endpoint}"),
                &destination,
            ])
            .output()
            .unwrap();
        assert_eq!(
            response.status.code(),
            Some(exit),
            "unexpected {endpoint} response: {}",
            String::from_utf8_lossy(&response.stdout)
        );
        error(response, exit, code);
        assert!(!vault.root.join(destination).exists());
    }
}

#[cfg(unix)]
#[test]
fn attachments_preserve_permissions_and_reject_private_or_external_folder_aliases() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let vault = Vault::new();
    let source = vault.directory.path().join("source.bin");
    fs::write(&source, "retained bytes").unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).unwrap();
    let copied = vault.json(&["attachments", "add", source.to_str().unwrap()]);
    assert_eq!(
        fs::metadata(vault.root.join(copied["path"].as_str().unwrap()))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
    symlink("attachments", vault.root.join("alias")).unwrap();
    vault.json(&[
        "config",
        "set",
        "image.attachments_subdir",
        "--value",
        "\"alias\"",
    ]);
    let copied = vault.json(&["attachments", "add", source.to_str().unwrap()]);
    assert!(copied["path"].as_str().unwrap().starts_with("alias/"));
    assert!(
        copied["resolved_path"]
            .as_str()
            .unwrap()
            .starts_with("attachments/")
    );
    assert_eq!(vault.json(&["attachments", "list"])["total"], 2);
    symlink(vault.directory.path(), vault.root.join("escape")).unwrap();
    for folder in ["escape", ".clin"] {
        vault.json(&[
            "config",
            "set",
            "image.attachments_subdir",
            "--value",
            &format!("\"{folder}\""),
        ]);
        error(
            vault.run(&["--json", "attachments", "add", source.to_str().unwrap()]),
            2,
            "invalid_input",
        );
        error(
            vault.run(&["--json", "attachments", "list"]),
            2,
            "invalid_input",
        );
    }
    assert_eq!(fs::read(source).unwrap(), b"retained bytes");
}

#[test]
fn subnotes_roundtrip_uses_parent_revisions_and_preserves_noop_bytes() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "parent bytes").unwrap();
    fs::write(vault.root.join("b.md"), "other parent").unwrap();
    let untouched = snapshot(vault.directory.path());
    let empty = vault.json(&["subnotes", "list", "a.md"]);
    assert_eq!(empty["items"], serde_json::json!([]));
    assert_eq!(snapshot(vault.directory.path()), untouched);
    let made = vault.json(&[
        "subnotes", "create", "a.md", "--title", "Same", "--body", "Body\r\n",
    ]);
    let id = made["id"].as_str().unwrap();
    let revision = made["revision"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok());
    let fetched = vault.json(&["subnotes", "get", "a.md", id]);
    assert_eq!(fetched["content"], "Body\r\n");
    assert_eq!(fetched["revision"], revision);
    assert_eq!(
        vault.run(&["subnotes", "get", "a.md", id, "--raw"]).stdout,
        b"Body\r\n"
    );
    let before = fs::read(vault.root.join(".clin/subnotes.bin")).unwrap();
    let noop = vault.json(&[
        "subnotes",
        "replace",
        "a.md",
        id,
        "--title",
        "Same",
        "--body",
        "Body\r\n",
        "--if-match",
        revision,
    ]);
    assert_eq!(noop["changed"], false);
    assert_eq!(noop["revision"], revision);
    assert_eq!(
        fs::read(vault.root.join(".clin/subnotes.bin")).unwrap(),
        before
    );
    assert_eq!(
        vault.json(&["subnotes", "get", "a.md", id])["updated_at"],
        fetched["updated_at"]
    );
    vault.json(&["subnotes", "create", "b.md", "--title", "Other"]);
    let changed = vault.json(&[
        "subnotes",
        "replace",
        "a.md",
        id,
        "--title",
        "Changed",
        "--body",
        "new",
        "--if-match",
        revision,
    ]);
    assert_eq!(changed["id"], id);
    assert_eq!(changed["changed"], true);
    assert_ne!(changed["revision"], revision);
    let before = fs::read(vault.root.join(".clin/subnotes.bin")).unwrap();
    error(
        vault.run(&[
            "--json",
            "subnotes",
            "replace",
            "a.md",
            id,
            "--title",
            "Lost",
            "--body",
            "lost",
            "--if-match",
            revision,
        ]),
        4,
        "stale_revision",
    );
    error(
        vault.run(&[
            "--json",
            "subnotes",
            "delete",
            "a.md",
            id,
            "--yes",
            "--if-match",
            revision,
        ]),
        4,
        "stale_revision",
    );
    error(
        vault.run(&[
            "--json",
            "subnotes",
            "create",
            "a.md",
            "--title",
            "Lost",
            "--if-match",
            revision,
        ]),
        4,
        "stale_revision",
    );
    error(
        vault.run(&["--json", "subnotes", "delete", "a.md", id]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "subnotes", "get", "b.md", id]),
        3,
        "not_found",
    );
    assert_eq!(
        fs::read(vault.root.join(".clin/subnotes.bin")).unwrap(),
        before
    );
    vault.json(&[
        "subnotes",
        "delete",
        "a.md",
        id,
        "--yes",
        "--if-match",
        changed["revision"].as_str().unwrap(),
    ]);
    assert_eq!(
        vault.json(&["subnotes", "list", "a.md"])["revision"],
        empty["revision"]
    );
    assert_eq!(fs::read(vault.root.join("a.md")).unwrap(), b"parent bytes");
    assert_eq!(
        vault.json(&["subnotes", "list", "b.md"])["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn subnotes_address_existing_string_ids_and_reject_duplicates() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), [0xff]).unwrap();
    let mut storage = clin::storage::Storage::open_existing(
        &clin::config::ClinConfig::default(),
        &vault.root,
        &vault.config,
    )
    .unwrap();
    let child = clin::storage::SubNote {
        id: "existing".into(),
        title: "Same".into(),
        content: "first".into(),
        updated_at: 1,
    };
    let mut second = child.clone();
    second.id = "another".into();
    second.content = "second".into();
    storage
        .set_subnotes("a.md", &[child.clone(), second])
        .unwrap();
    let list = vault.json(&["subnotes", "list", "a.md", "--limit", "1"]);
    assert_eq!(list["items"][0]["id"], "another");
    assert_eq!(list["next_offset"], 1);
    vault.json(&[
        "subnotes",
        "replace",
        "a.md",
        "existing",
        "--title",
        "Updated",
        "--body",
        "changed",
        "--if-match",
        list["revision"].as_str().unwrap(),
    ]);
    assert_eq!(
        vault.json(&["subnotes", "get", "a.md", "another"])["content"],
        "second"
    );
    storage
        .set_subnotes("a.md", &[child.clone(), child])
        .unwrap();
    let revision = vault.json(&["subnotes", "list", "a.md"])["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = fs::read(vault.root.join(".clin/subnotes.bin")).unwrap();
    for args in [
        vec!["--json", "subnotes", "get", "a.md", "existing"],
        vec!["--json", "subnotes", "delete", "a.md", "existing", "--yes"],
        vec![
            "--json",
            "subnotes",
            "replace",
            "a.md",
            "existing",
            "--title",
            "Lost",
            "--body",
            "lost",
            "--if-match",
            &revision,
        ],
    ] {
        error(vault.run(&args), 4, "ambiguous_target");
        assert_eq!(
            fs::read(vault.root.join(".clin/subnotes.bin")).unwrap(),
            before
        );
    }
}

#[test]
fn subnotes_search_matches_shared_text_rules_and_reports_missing_parents() {
    let vault = Vault::new();
    for path in ["a.md", "b.canvas"] {
        fs::write(vault.root.join(path), "saved source").unwrap();
    }
    let first = vault.json(&[
        "subnotes", "create", "a.md", "--title", "Needle", "--body", "alpha",
    ]);
    let second = vault.json(&[
        "subnotes",
        "create",
        "b.canvas",
        "--title",
        "Different",
        "--body",
        "NEEDLE body",
    ]);
    let before = snapshot(vault.directory.path());
    let found = vault.json(&["subnotes", "search", "needle", "--limit", "1"]);
    assert_eq!(found["total"], 2);
    assert_eq!(found["items"][0]["id"], first["id"]);
    assert_eq!(
        vault.json(&["subnotes", "search", "needle", "--offset", "1"])["items"][0]["id"],
        second["id"]
    );
    assert_eq!(
        vault.json(&[
            "subnotes", "search", "ndl", "--match", "fuzzy", "--parent", "b.canvas"
        ])["total"],
        1
    );
    assert_eq!(vault.json(&["subnotes", "search", "ndl"])["total"], 0);
    error(
        vault.run(&["--json", "subnotes", "search", " "]),
        2,
        "invalid_input",
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    fs::remove_file(vault.root.join("b.canvas")).unwrap();
    let before = snapshot(vault.directory.path());
    let output = vault.run(&["--json", "subnotes", "search", "needle"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(result["data"]["total"], Value::Null);
    assert_eq!(result["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn subnotes_honor_feature_configuration_recovery_and_database_locks() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "parent").unwrap();
    for path in ["missing.md", "../outside.md", ".clin/private.md"] {
        assert!(
            !vault
                .run(&["subnotes", "create", path, "--title", "No"])
                .status
                .success()
        );
    }
    assert!(!vault.root.join(".clin").exists());
    fs::write(&vault.config, "[features]\nsubnotes = 'disabled'\n").unwrap();
    error(
        vault.run(&["--json", "subnotes", "list", "a.md"]),
        6,
        "feature_disabled",
    );
    fs::write(&vault.config, "").unwrap();
    let made = vault.json(&["subnotes", "create", "a.md", "--title", "Saved"]);
    let database = vault.root.join(".clin/subnotes.bin");
    let before = fs::read(&database).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(vault.root.join(".clin/write.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    error(
        vault.run(&["--json", "subnotes", "create", "a.md", "--title", "Busy"]),
        5,
        "busy",
    );
    drop(lock);
    fs::create_dir(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "retain",
    )
    .unwrap();
    error(
        vault.run(&[
            "--json",
            "subnotes",
            "delete",
            "a.md",
            made["id"].as_str().unwrap(),
            "--yes",
        ]),
        5,
        "recovery_required",
    );
    assert_eq!(vault.json(&["subnotes", "list", "a.md"])["total"], 1);
    assert_eq!(fs::read(&database).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn subnotes_reject_symlink_parents_private_aliases_and_readonly_databases() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "parent").unwrap();
    symlink("a.md", vault.root.join("alias.md")).unwrap();
    error(
        vault.run(&["--json", "subnotes", "create", "alias.md", "--title", "No"]),
        2,
        "invalid_input",
    );
    vault.json(&["subnotes", "create", "a.md", "--title", "Saved"]);
    let database = vault.root.join(".clin/subnotes.bin");
    let before = fs::read(&database).unwrap();
    fs::set_permissions(&database, fs::Permissions::from_mode(0o400)).unwrap();
    error(
        vault.run(&["--json", "subnotes", "create", "a.md", "--title", "No"]),
        8,
        "permission_denied",
    );
    assert_eq!(fs::read(&database).unwrap(), before);
    fs::set_permissions(&database, fs::Permissions::from_mode(0o600)).unwrap();
    let outside = vault.directory.path().join("outside.bin");
    fs::rename(&database, &outside).unwrap();
    symlink(&outside, &database).unwrap();
    error(
        vault.run(&["--json", "subnotes", "list", "a.md"]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "subnotes", "create", "a.md", "--title", "No"]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(&outside).unwrap(), before);
}

#[test]
fn subnotes_reject_corrupt_databases_and_concurrent_stale_replacements() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "parent").unwrap();
    let made = vault.json(&["subnotes", "create", "a.md", "--title", "Saved"]);
    let id = made["id"].as_str().unwrap();
    let revision = made["revision"].as_str().unwrap();
    let children: Vec<_> = ["one", "two"]
        .into_iter()
        .map(|body| {
            vault
                .command()
                .args([
                    "--json",
                    "subnotes",
                    "replace",
                    "a.md",
                    id,
                    "--title",
                    "Changed",
                    "--body",
                    body,
                    "--if-match",
                    revision,
                ])
                .spawn()
                .unwrap()
        })
        .collect();
    let outcomes: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();
    assert_eq!(
        outcomes
            .iter()
            .filter(|output| output.status.success())
            .count(),
        1
    );
    let failure = outcomes
        .iter()
        .find(|output| !output.status.success())
        .unwrap();
    assert!(matches!(failure.status.code(), Some(4 | 5)));
    let body = vault.json(&["subnotes", "get", "a.md", id])["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(matches!(body.as_str(), "one" | "two"));
    let database = vault.root.join(".clin/subnotes.bin");
    fs::write(&database, b"corrupt").unwrap();
    error(
        vault.run(&["--json", "subnotes", "search", "needle"]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "subnotes", "create", "a.md", "--title", "No"]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(database).unwrap(), b"corrupt");
}

#[test]
fn tasks_list_all_supported_lines_without_initializing_missing_files() {
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    let missing = vault.json(&["tasks", "list"]);
    assert_eq!(missing["exists"], false);
    assert_eq!(missing["revision"], Value::Null);
    assert_eq!(missing["items"], serde_json::json!([]));
    assert_eq!(snapshot(vault.directory.path()), before);
    let source = "\u{feff}plain task\r\n\r\nx (A) 2024-05-02 2024-05-01 done\n(B) 2024-05-01 家  +项目 @iş due:yarın\n(é) malformed\n2024-02-30 invalid";
    fs::write(vault.root.join("todo.txt"), source).unwrap();
    let before = snapshot(vault.directory.path());
    let all = vault.json(&["tasks", "list"]);
    assert_eq!(all["total"], 5);
    assert_eq!(all["items"][0]["line"], 1);
    assert_eq!(all["items"][0]["text"], "plain task");
    assert_eq!(all["items"][1]["line"], 3);
    assert_eq!(all["items"][1]["completed"], true);
    assert_eq!(all["items"][1]["priority"], "A");
    assert_eq!(all["items"][1]["completion_date"], "2024-05-02");
    assert_eq!(all["items"][1]["creation_date"], "2024-05-01");
    let page = vault.json(&["tasks", "list", "--limit", "1", "--offset", "3"]);
    assert_eq!(page["items"][0]["text"], "(é) malformed");
    assert_eq!(page["next_offset"], 4);
    assert_eq!(page["revision"], all["revision"]);
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn tasks_mutations_preserve_lines_and_reject_stale_identity() {
    let vault = Vault::new();
    let made = vault.json(&["tasks", "add", "--body", "(A) 2024-05-01 duplicate"]);
    assert_eq!(made["line"], 1);
    let second = vault.json(&[
        "tasks",
        "add",
        "--body",
        "(A) 2024-05-01 duplicate\n",
        "--if-match",
        made["revision"].as_str().unwrap(),
    ]);
    assert_eq!(second["line"], 2);
    let revision = second["revision"].as_str().unwrap();
    let complete = vault.json(&["tasks", "complete", "2", "--if-match", revision]);
    let source = fs::read(vault.root.join("todo.txt")).unwrap();
    assert!(source.starts_with(b"(A) 2024-05-01 duplicate\n"));
    assert_eq!(
        vault.json(&["tasks", "list"])["items"][1]["completed"],
        true
    );
    let current = complete["revision"].as_str().unwrap();
    let noop = vault.json(&["tasks", "complete", "2", "--if-match", current]);
    assert_eq!(noop["changed"], false);
    assert_eq!(noop["revision"], current);
    assert_eq!(fs::read(vault.root.join("todo.txt")).unwrap(), source);
    error(
        vault.run(&[
            "--json",
            "tasks",
            "update",
            "2",
            "--if-match",
            revision,
            "--body",
            "lost",
        ]),
        4,
        "stale_revision",
    );
    let reopened = vault.json(&["tasks", "reopen", "2", "--if-match", current]);
    assert_eq!(reopened["revision"], revision);
    assert_eq!(
        vault.json(&["tasks", "reopen", "2", "--if-match", revision])["changed"],
        false
    );
    let updated = vault.json(&[
        "tasks",
        "update",
        "2",
        "--if-match",
        revision,
        "--body",
        " 家  +项目 @iş due:yarın",
    ]);
    assert_eq!(
        fs::read_to_string(vault.root.join("todo.txt")).unwrap(),
        "(A) 2024-05-01 duplicate\n 家  +项目 @iş due:yarın\n"
    );
    let revision = updated["revision"].as_str().unwrap();
    error(
        vault.run(&["--json", "tasks", "delete", "1", "--if-match", revision]),
        2,
        "invalid_input",
    );
    for line in ["3", "99"] {
        error(
            vault.run(&["--json", "tasks", "complete", line, "--if-match", revision]),
            3,
            "not_found",
        );
    }
    for input in ["", "one\ntwo", "one\r"] {
        error(
            vault.run(&[
                "--json",
                "tasks",
                "update",
                "2",
                "--if-match",
                revision,
                "--body",
                input,
            ]),
            2,
            "invalid_input",
        );
    }
    vault.json(&["tasks", "delete", "1", "--if-match", revision, "--yes"]);
    error(
        vault.run(&[
            "--json",
            "tasks",
            "update",
            "1",
            "--if-match",
            revision,
            "--body",
            "lost",
        ]),
        4,
        "stale_revision",
    );
    assert_eq!(
        fs::read_to_string(vault.root.join("todo.txt")).unwrap(),
        " 家  +项目 @iş due:yarın\n"
    );
}

#[test]
fn tasks_concurrent_updates_and_recovery_cannot_overwrite_saved_lines() {
    let vault = Vault::new();
    let made = vault.json(&["tasks", "add", "--body", "original"]);
    let revision = made["revision"].as_str().unwrap();
    let children: Vec<_> = ["one", "two"]
        .into_iter()
        .map(|body| {
            vault
                .command()
                .args([
                    "--json",
                    "tasks",
                    "update",
                    "1",
                    "--if-match",
                    revision,
                    "--body",
                    body,
                ])
                .spawn()
                .unwrap()
        })
        .collect();
    let outcomes: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();
    assert_eq!(
        outcomes
            .iter()
            .filter(|output| output.status.success())
            .count(),
        1
    );
    assert!(matches!(
        outcomes
            .iter()
            .find(|output| !output.status.success())
            .unwrap()
            .status
            .code(),
        Some(4 | 5)
    ));
    let before = fs::read(vault.root.join("todo.txt")).unwrap();
    fs::create_dir(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "retain",
    )
    .unwrap();
    assert_eq!(vault.json(&["tasks", "list"])["total"], 1);
    error(
        vault.run(&["--json", "tasks", "add", "--body", "lost"]),
        5,
        "recovery_required",
    );
    assert_eq!(fs::read(vault.root.join("todo.txt")).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn tasks_preserve_permissions_and_reject_aliases_and_invalid_utf8() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let vault = Vault::new();
    let path = vault.root.join("todo.txt");
    fs::write(&path, "first\r\nlast").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    vault.json(&["tasks", "add", "--body", "third"]);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "first\r\nlast\r\nthird\r\n"
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o440)).unwrap();
    error(
        vault.run(&["--json", "tasks", "add", "--body", "lost"]),
        8,
        "permission_denied",
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    fs::write(&path, [0xff]).unwrap();
    error(vault.run(&["--json", "tasks", "list"]), 2, "invalid_input");
    error(
        vault.run(&["--json", "tasks", "add", "--body", "lost"]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(&path).unwrap(), [0xff]);
    let target = vault.root.join("source.txt");
    fs::rename(&path, &target).unwrap();
    symlink(&target, &path).unwrap();
    error(vault.run(&["--json", "tasks", "list"]), 2, "invalid_input");
    error(
        vault.run(&["--json", "tasks", "add", "--body", "lost"]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(target).unwrap(), [0xff]);
}

#[cfg(target_os = "linux")]
#[test]
fn goals_queries_and_targets_need_no_vault_and_reset_only_daily_progress() {
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    let initial = vault.json(&["goals", "get"]);
    assert_eq!(initial["enabled"], false);
    let path = PathBuf::from(initial["state_path"].as_str().unwrap());
    assert!(path.starts_with(vault.directory.path()));
    assert_eq!(snapshot(vault.directory.path()), before);
    error(
        vault.run(&["--json", "goals", "reset", "--yes"]),
        6,
        "feature_disabled",
    );
    vault.json(&["config", "set", "features.goals", "--value", "true"]);
    fs::remove_dir(&vault.root).unwrap();
    let set = vault.json(&["goals", "set", "--words", "750", "--notes", "4"]);
    assert_eq!(set["targets"]["word_goal"], 750);
    assert_eq!(set["targets"]["note_goal"], 4);
    assert_eq!(
        vault.json(&["goals", "set", "--words", "750"])["changed"],
        false
    );
    assert!(
        fs::read_to_string(&vault.config)
            .unwrap()
            .contains("# keep config unchanged")
    );
    assert!(!path.exists());
    error(vault.run(&["--json", "goals", "reset"]), 2, "invalid_input");
    vault.json(&["goals", "reset", "--yes"]);
    let mut state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["goals"]["words_written"] = serde_json::json!(42);
    state["command_usage"] = serde_json::json!({"note.new": {"count": 7, "last_used": 1}});
    fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    assert_eq!(
        vault.json(&["goals", "get"])["progress"]["words_written"],
        42
    );
    vault.json(&["goals", "reset", "--yes"]);
    let state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(state["goals"]["words_written"], 0);
    assert_eq!(state["command_usage"]["note.new"]["count"], 7);
    assert!(!vault.root.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn goals_count_committed_bodies_once_and_skip_failures_noops_and_disabled_writes() {
    let vault = Vault::new();
    fs::write(&vault.config, "").unwrap();
    let initial = vault.json(&["goals", "get"]);
    let path = PathBuf::from(initial["state_path"].as_str().unwrap());
    assert!(path.starts_with(vault.directory.path()));
    let made = vault.json(&["notes", "create", "a.md", "--body", "one two"]);
    assert_eq!(made["goals_recorded"], true);
    assert_eq!(
        vault.json(&["goals", "get"])["progress"]["words_written"],
        2
    );
    let revision = made["revision"].as_str().unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(
        vault.json(&[
            "notes",
            "replace",
            "a.md",
            "--body",
            "one two",
            "--if-match",
            revision
        ])["changed"],
        false
    );
    error(
        vault.run(&["--json", "notes", "create", "a.md", "--body", "lost words"]),
        4,
        "destination_exists",
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let appended = vault.json(&["notes", "append", "a.md", "--body", " three"]);
    assert_eq!(
        vault.json(&["goals", "get"])["progress"]["words_written"],
        3
    );
    error(
        vault.run(&[
            "--json",
            "notes",
            "replace",
            "a.md",
            "--body",
            "lost words",
            "--if-match",
            revision,
        ]),
        4,
        "stale_revision",
    );
    vault.json(&[
        "notes",
        "replace",
        "a.md",
        "--body",
        "one",
        "--if-match",
        appended["revision"].as_str().unwrap(),
    ]);
    vault.json(&[
        "notes",
        "properties",
        "set",
        "a.md",
        "title",
        "--value",
        "\"Metadata only\"",
    ]);
    vault.json(&["tasks", "add", "--body", "two words"]);
    let progress = vault.json(&["goals", "get"])["progress"].clone();
    assert_eq!(progress["words_written"], 5);
    assert_eq!(progress["notes_modified"].as_array().unwrap().len(), 2);
    vault.json(&["config", "set", "features.goals", "--value", "false"]);
    let before = fs::read(&path).unwrap();
    vault.json(&["notes", "append", "a.md", "--body", " disabled words"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(vault.json(&["goals", "get"])["enabled"], false);
}

#[cfg(target_os = "linux")]
#[test]
fn goals_accounting_failures_report_committed_notes_and_preserve_bad_or_busy_state() {
    let vault = Vault::new();
    fs::write(&vault.config, "").unwrap();
    let path = PathBuf::from(
        vault.json(&["goals", "get"])["state_path"]
            .as_str()
            .unwrap(),
    );
    assert!(path.starts_with(vault.directory.path()));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"corrupt").unwrap();
    let output = vault.run(&["--json", "notes", "create", "a.md", "--body", "saved words"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["persisted"], true);
    assert_eq!(result["data"]["goals_recorded"], false);
    assert_eq!(result["data"]["goals_error"]["code"], "invalid_input");
    assert_eq!(fs::read(&path).unwrap(), b"corrupt");
    assert_eq!(
        vault.json(&["notes", "get", "a.md"])["content"],
        "saved words"
    );
    let revision = result["data"]["revision"].as_str().unwrap();
    assert_eq!(
        vault.json(&[
            "notes",
            "replace",
            "a.md",
            "--body",
            "saved words",
            "--if-match",
            revision
        ])["changed"],
        false
    );
    error(
        vault.run(&["--json", "goals", "reset", "--yes"]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(&path).unwrap(), b"corrupt");
    fs::remove_file(&path).unwrap();
    vault.json(&["goals", "reset", "--yes"]);
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path.with_extension("json.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let output = vault.run(&["--json", "notes", "append", "a.md", "--body", " additional"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["goals_error"]["code"], "busy");
    assert_eq!(
        vault.json(&["notes", "get", "a.md"])["content"],
        "saved words additional"
    );
    drop(lock);
    assert_eq!(
        vault.json(&["goals", "get"])["progress"]["words_written"],
        0
    );
}

#[test]
fn help_version_and_capabilities_do_not_read_configuration_or_initialize_vaults() {
    let vault = Vault::new();
    fs::write(&vault.config, "invalid [").unwrap();
    fs::remove_dir(&vault.root).unwrap();
    let before = snapshot(vault.directory.path());
    assert!(vault.run(&["--help"]).status.success());
    assert!(vault.run(&["--version"]).status.success());
    let capabilities = vault.json(&["capabilities"]);
    let commands = capabilities["commands"].as_array().unwrap();
    assert!(
        commands
            .iter()
            .any(|item| item["command"] == "notes replace" && item["json"] == true)
    );
    assert_eq!(capabilities["live_control"], false);
    assert!(
        !commands
            .iter()
            .any(|item| item["command"].as_str().unwrap().starts_with("session "))
    );
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn queries_preserve_vault_configuration_and_support_direct_raw_reads() {
    let vault = Vault::new();
    let source = "---\r\n# keep header\r\ntitle: '世界'\r\n---\r\nbody\r\n";
    fs::write(vault.root.join("a.md"), source).unwrap();
    fs::create_dir(vault.root.join(".clin")).unwrap();
    fs::write(vault.root.join(".clin/private.md"), "secret").unwrap();
    fs::write(vault.root.join("canvas.pinstar"), "{}").unwrap();
    let before = snapshot(vault.directory.path());
    let list = vault.json(&["notes", "list"]);
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["path"], "a.md");
    assert_eq!(list["items"][0]["title"], "世界");
    let output = vault.run(&["notes", "get", "a.md", "--source", "--raw"]);
    assert!(output.status.success());
    assert_eq!(output.stdout, source.as_bytes());
    assert_eq!(
        vault.run(&["notes", "get", "a.md", "--raw"]).stdout,
        b"body\r\n"
    );
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn management_queries_do_not_initialize_config_keybindings_or_vault_layout() {
    let vault = Vault::new();
    fs::write(vault.root.join("legacy.pinstar"), "{}").unwrap();
    let before = snapshot(vault.directory.path());
    for args in [
        vec!["storage", "show"],
        vec!["keybinds", "get"],
        vec!["keybinds", "export"],
        vec!["templates", "list"],
        vec!["config", "path"],
        vec!["cache", "status"],
        vec!["maintenance", "inspect"],
    ] {
        vault.json(&args);
    }
    assert_eq!(snapshot(vault.directory.path()), before);
    fs::write(&vault.config, "invalid [").unwrap();
    assert_eq!(
        vault.json(&["config", "path"])["path"],
        vault.config.to_string_lossy().as_ref()
    );
}

#[test]
fn configuration_queries_need_no_vault_and_never_resolve_credential_values() {
    let vault = Vault::new();
    fs::remove_dir(&vault.root).unwrap();
    fs::write(&vault.config, "[[calendar.caldav]]\nname = 'Example'\nurl = 'https://example.test/calendar/'\nusername = 'user'\npassword_env = 'CLIN_TEST_PASSWORD'\n").unwrap();
    let before = snapshot(vault.directory.path());
    let output = vault
        .command()
        .env("CLIN_TEST_PASSWORD", "do-not-output-this-secret")
        .args(["--json", "config", "get", "calendar.caldav"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        result["data"]["value"][0]["password_env"],
        "CLIN_TEST_PASSWORD"
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("do-not-output-this-secret"));
    assert_eq!(vault.json(&["config", "validate"])["valid"], true);
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn configuration_set_unset_and_reset_validate_before_preserving_publication() {
    let vault = Vault::new();
    fs::write(
        &vault.config,
        "# retain config\n[goals]\nword_goal = 500 # keep comment\n[custom]\nkeep = 'untouched'\n",
    )
    .unwrap();
    assert_eq!(
        vault.json(&["config", "set", "goals.word_goal", "--value", "650"])["changed"],
        true
    );
    assert_eq!(
        vault.json(&["config", "set", "goals.word_goal", "--value", "650"])["changed"],
        false
    );
    assert_eq!(
        vault.json(&["config", "get", "goals.word_goal"])["value"],
        650
    );
    assert_eq!(
        vault.json(&["config", "unset", "goals.word_goal"])["value"],
        500
    );
    let source = fs::read(&vault.config).unwrap();
    assert!(String::from_utf8_lossy(&source).contains("keep = 'untouched'"));
    assert!(String::from_utf8_lossy(&source).contains("# retain config"));
    for args in [
        vec!["config", "set", "goals.word_goal", "--value", "\"invalid\""],
        vec!["config", "set", "core.unknown", "--value", "true"],
        vec!["config", "set", "core", "--value", "{\"unknown\":true}"],
        vec!["config", "set", "list.skip_dirs", "--value", "[\"[\"]"],
        vec!["config", "set", "core.mouse_enabled", "--value", "null"],
        vec!["config", "reset"],
    ] {
        let mut arguments = vec!["--json"];
        arguments.extend(args);
        error(vault.run(&arguments), 2, "invalid_input");
        assert_eq!(fs::read(&vault.config).unwrap(), source);
    }
    vault.json(&[
        "config",
        "set",
        "editor.external_command",
        "--value",
        "\"nvim\"",
    ]);
    assert_eq!(
        vault.json(&["config", "get", "editor.external_command"])["value"],
        "nvim"
    );
    assert_eq!(vault.json(&["config", "reset", "--yes"])["changed"], true);
    assert_eq!(vault.json(&["config", "reset", "--yes"])["changed"], false);
    assert!(fs::read_dir(&vault.root).unwrap().next().is_none());
}

#[test]
fn configuration_writes_report_busy_while_reads_remain_available() {
    let vault = Vault::new();
    let lock_path = vault.directory.path().join(".config.toml.lock");
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)
        .unwrap();
    lock.try_lock().unwrap();
    vault.json(&["config", "get"]);
    error(
        vault.run(&["--json", "config", "set", "goals.note_goal", "--value", "8"]),
        5,
        "busy",
    );
    lock.unlock().unwrap();
    vault.json(&["config", "set", "goals.note_goal", "--value", "8"]);
}

#[test]
fn keybinding_queries_and_mutations_need_no_vault_and_preserve_other_presets() {
    let vault = Vault::new();
    fs::remove_dir(&vault.root).unwrap();
    let before = snapshot(vault.directory.path());
    let queried = vault.json(&["keybinds", "get"]);
    vault.json(&["keybinds", "export", "--preset", "vim"]);
    assert_eq!(snapshot(vault.directory.path()), before);
    let path = PathBuf::from(queried["path"].as_str().unwrap());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        "# retain keybindings\n[list]\nquit = ['q'] # preserve comment\n",
    )
    .unwrap();
    let original_config = fs::read(&vault.config).unwrap();
    assert_eq!(
        vault.json(&["keybinds", "set", "list", "quit", "Ctrl+q"])["changed"],
        true
    );
    assert_eq!(
        vault.json(&["keybinds", "get", "list", "quit"])["bindings"],
        serde_json::json!(["Ctrl+q"])
    );
    assert_eq!(
        vault.json(&["keybinds", "set", "list", "quit", "Ctrl+q"])["changed"],
        false
    );
    let source = fs::read_to_string(&path).unwrap();
    assert!(source.contains("# retain keybindings"));
    assert!(source.contains("# preserve comment"));
    let preset = vault.json(&[
        "keybinds",
        "set",
        "list",
        "quit",
        "Ctrl+x Ctrl+q",
        "--preset",
        "vim",
    ]);
    let vim_path = PathBuf::from(preset["path"].as_str().unwrap());
    assert_eq!(
        vault.json(&["keybinds", "get", "list", "quit", "--preset", "vim"])["bindings"],
        serde_json::json!(["Ctrl+x Ctrl+q"])
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    assert_eq!(fs::read(&vault.config).unwrap(), original_config);
    vault.json(&["keybinds", "set", "list", "quit"]);
    assert_eq!(
        vault.json(&["keybinds", "get", "list", "quit"])["bindings"],
        serde_json::json!([])
    );
    let before = fs::read(&path).unwrap();
    for args in [
        vec!["keybinds", "set", "list", "not_real", "q"],
        vec!["keybinds", "set", "not_real", "quit", "q"],
        vec!["keybinds", "set", "list", "quit", "BogusKeyName"],
        vec!["keybinds", "reset"],
    ] {
        let mut arguments = vec!["--json"];
        arguments.extend(args);
        error(vault.run(&arguments), 2, "invalid_input");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    let vim = fs::read(&vim_path).unwrap();
    vault.json(&["keybinds", "reset", "--yes"]);
    assert_ne!(
        vault.json(&["keybinds", "get", "list", "quit"])["bindings"],
        serde_json::json!([])
    );
    assert_eq!(fs::read(vim_path).unwrap(), vim);
    assert!(!vault.root.exists());
}

#[test]
fn keybinding_queries_report_ignored_invalid_combinations_as_partial() {
    let vault = Vault::new();
    let status = vault.json(&["keybinds", "get"]);
    let path = PathBuf::from(status["path"].as_str().unwrap());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[list]\nquit = ['BogusKeyName']\n").unwrap();
    let before = snapshot(vault.directory.path());
    let output = vault.run(&["--json", "keybinds", "get"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot(vault.directory.path()), before);
    error(
        vault.run(&["--json", "keybinds", "set", "list", "move_up", "k"]),
        2,
        "invalid_input",
    );
    vault.json(&["keybinds", "reset", "--yes"]);
}

#[cfg(unix)]
#[test]
fn keybinding_writes_coordinate_and_preserve_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let vault = Vault::new();
    let status = vault.json(&["keybinds", "get"]);
    let path = PathBuf::from(status["path"].as_str().unwrap());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[list]\nquit = ['q']\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_file_name(".default.toml.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    vault.json(&["keybinds", "get"]);
    error(
        vault.run(&["--json", "keybinds", "set", "list", "quit", "Ctrl+q"]),
        5,
        "busy",
    );
    lock.unlock().unwrap();
    vault.json(&["keybinds", "set", "list", "quit", "Ctrl+q"]);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    error(
        vault.run(&["--json", "keybinds", "set", "list", "quit", "q"]),
        8,
        "permission_denied",
    );
}

#[cfg(unix)]
#[test]
fn configuration_writes_preserve_permissions_and_follow_explicit_config_symlinks() {
    use std::os::unix::fs::PermissionsExt;
    let vault = Vault::new();
    let actual = vault.directory.path().join("actual.toml");
    fs::rename(&vault.config, &actual).unwrap();
    std::os::unix::fs::symlink(&actual, &vault.config).unwrap();
    fs::set_permissions(&actual, fs::Permissions::from_mode(0o600)).unwrap();
    vault.json(&["config", "set", "goals.note_goal", "--value", "8"]);
    assert!(
        fs::symlink_metadata(&vault.config)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::metadata(&actual).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::set_permissions(&actual, fs::Permissions::from_mode(0o400)).unwrap();
    error(
        vault.run(&["--json", "config", "set", "goals.note_goal", "--value", "9"]),
        8,
        "permission_denied",
    );
    assert_eq!(
        vault.json(&["config", "get", "goals.note_goal"])["value"],
        8
    );
}

#[cfg(unix)]
#[test]
fn configuration_editor_retains_invalid_failed_and_stale_edits() {
    let vault = Vault::new();
    let script = vault.directory.path().join("config-editor.sh");
    fs::write(
        &script,
        "printf '[goals]\\nnote_goal = 9\\n' > \"$1\"\nprintf editor-output\n",
    )
    .unwrap();
    let run = || {
        vault
            .command()
            .env("VISUAL", format!("sh {}", script.display()))
            .env("CLIN_TEST_CONFIG", &vault.config)
            .args(["--json", "config", "edit"])
            .output()
            .unwrap()
    };
    let output = run();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stderr, b"editor-output");
    assert_eq!(
        vault.json(&["config", "get", "goals.note_goal"])["value"],
        9
    );
    for (script_source, exit, code) in [
        ("printf invalid > \"$1\"\nexit 17\n", 1, "internal"),
        ("printf '[' > \"$1\"\n", 2, "invalid_input"),
        (
            "printf '# external' > \"$CLIN_TEST_CONFIG\"\nprintf '# local' > \"$1\"\n",
            4,
            "stale_revision",
        ),
    ] {
        let before = fs::read(&vault.config).unwrap();
        fs::write(&script, script_source).unwrap();
        let failure = error(run(), exit, code);
        assert!(Path::new(failure["details"]["retained_path"].as_str().unwrap()).is_file());
        if code != "stale_revision" {
            assert_eq!(fs::read(&vault.config).unwrap(), before);
        }
    }
    assert_eq!(fs::read_to_string(&vault.config).unwrap(), "# external");
}

#[test]
fn vault_initialization_is_explicit_and_idempotent() {
    let vault = Vault::new();
    fs::remove_dir(&vault.root).unwrap();
    let original_config = fs::read(&vault.config).unwrap();
    assert_eq!(vault.json(&["vaults", "init"])["changed"], true);
    assert_eq!(fs::read_dir(&vault.root).unwrap().count(), 0);
    assert_eq!(vault.json(&["vaults", "init"])["changed"], false);
    assert_eq!(fs::read(&vault.config).unwrap(), original_config);
    vault.json(&["notes", "create", "a.md", "--body", "ready"]);
    assert_eq!(
        vault.run(&["notes", "get", "a.md", "--raw"]).stdout,
        b"ready"
    );
}

#[test]
fn vault_registry_commands_preserve_paths_files_and_literal_references() {
    let vault = Vault::new();
    let registered = vault.directory.path().join("tmp/registered");
    let path = registered.to_str().unwrap();
    assert_eq!(
        vault.json(&["vaults", "add", "$TMPDIR/registered"])["changed"],
        true
    );
    assert!(!registered.exists());
    assert_eq!(vault.json(&["vaults", "add", path])["changed"], false);
    assert_eq!(
        vault.json(&["vaults", "rename", path, "Team Notes"])["changed"],
        true
    );
    assert!(!registered.exists());
    assert_eq!(
        vault.json(&["vaults", "rename", path, "Team Notes"])["changed"],
        false
    );
    let before = snapshot(vault.directory.path());
    let rows = vault.json(&["vaults", "list"]);
    let row = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == path)
        .unwrap();
    assert_eq!(row["raw_path"], "$TMPDIR/registered");
    assert_eq!(row["name"], "Team Notes");
    assert_eq!(rows["items"][0]["current"], true);
    assert!(
        rows["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["configured_default"] == true)
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    fs::create_dir(&registered).unwrap();
    fs::write(registered.join("keep.md"), "retain vault contents").unwrap();
    assert_eq!(vault.json(&["vaults", "remove", path])["changed"], true);
    assert_eq!(
        fs::read(registered.join("keep.md")).unwrap(),
        b"retain vault contents"
    );
    assert_eq!(vault.json(&["vaults", "remove", path])["changed"], false);
    let config = vault.json(&["config", "get"]);
    assert_eq!(config["value"]["core"]["vaults"], serde_json::json!([]));
    assert!(
        config["value"]["core"]["vault_names"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    error(
        vault.run(&["--json", "vaults", "rename", path, "unregistered"]),
        3,
        "not_found",
    );
    error(
        vault.run(&["--json", "vaults", "add", "relative/path"]),
        2,
        "invalid_input",
    );
}

#[test]
fn configured_default_vault_cannot_be_removed_and_registry_reads_need_no_existing_vault() {
    let vault = Vault::new();
    let path = vault.root.to_str().unwrap();
    vault.json(&[
        "config",
        "set",
        "core.storage_path",
        "--value",
        &serde_json::to_string(path).unwrap(),
    ]);
    vault.json(&["vaults", "add", path]);
    let before = fs::read(&vault.config).unwrap();
    error(
        vault.run(&["--json", "vaults", "remove", path]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(&vault.config).unwrap(), before);
    fs::remove_dir(&vault.root).unwrap();
    let before = snapshot(vault.directory.path());
    let rows = vault.json(&["vaults", "list", "--limit", "1"]);
    assert_eq!(rows["items"][0]["configured_default"], true);
    assert_eq!(rows["items"][0]["current"], true);
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[cfg(unix)]
#[test]
fn vault_registry_deduplicates_symlink_aliases() {
    let vault = Vault::new();
    let directory = vault.directory.path().join("registered");
    let alias = vault.directory.path().join("alias");
    fs::create_dir(&directory).unwrap();
    std::os::unix::fs::symlink(&directory, &alias).unwrap();
    vault.json(&["vaults", "add", directory.to_str().unwrap()]);
    assert_eq!(
        vault.json(&["vaults", "add", alias.to_str().unwrap()])["changed"],
        false
    );
    vault.json(&["vaults", "rename", alias.to_str().unwrap(), "Named"]);
    let config = vault.json(&["config", "get", "core.vault_names"]);
    assert_eq!(config["value"][directory.to_str().unwrap()], "Named");
    vault.json(&["vaults", "remove", alias.to_str().unwrap()]);
    assert!(directory.is_dir());
    assert!(
        fs::symlink_metadata(&alias)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn invalid_templates_are_reported_instead_of_hidden() {
    let vault = Vault::new();
    fs::create_dir_all(vault.root.join(".clin/templates")).unwrap();
    fs::write(
        vault.root.join(".clin/templates/good.toml"),
        "name = 'Good'\n[content]\ntemplate = 'Body'\n",
    )
    .unwrap();
    fs::write(vault.root.join(".clin/templates/bad.toml"), "invalid [").unwrap();
    let before = snapshot(vault.directory.path());
    let output = vault.run(&["--json", "templates", "list"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(result["data"]["items"][0]["filename"], "good");
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    let output = vault.run(&["--json", "templates", "get", "bad.toml"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["valid"], false);
    assert_eq!(result["data"]["source"], "invalid [");
    assert!(
        result["data"]["revision"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    error(
        vault.run(&["--json", "templates", "validate", "bad.toml"]),
        2,
        "invalid_input",
    );
    assert_eq!(
        vault.run(&["templates", "get", "bad.toml", "--raw"]).stdout,
        b"invalid ["
    );
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn template_sources_are_headless_revision_guarded_and_keep_exact_filenames() {
    let vault = Vault::new();
    let initial = snapshot(vault.directory.path());
    error(
        vault.run(&[
            "--json",
            "templates",
            "create",
            "bad.toml",
            "--body",
            "invalid [",
        ]),
        2,
        "invalid_input",
    );
    assert_eq!(snapshot(vault.directory.path()), initial);
    let source = "# preserve comments\r\nname = 'Display name'\r\n[content]\r\ntemplate = 'Body {missing}'\r\n[extra]\r\nvalue = 42\r\n";
    let created = vault.json(&["templates", "create", "exact.toml", "--body", source]);
    assert_eq!(created["path"], ".clin/templates/exact.toml");
    let revision = created["revision"].as_str().unwrap();
    let before_queries = snapshot(vault.directory.path());
    let got = vault.json(&["templates", "get", "exact.toml"]);
    assert_eq!(got["source"], source);
    assert_eq!(got["revision"], revision);
    assert_eq!(got["template"]["name"], "Display name");
    assert_eq!(
        vault
            .run(&["templates", "get", "exact.toml", "--raw"])
            .stdout,
        source.as_bytes()
    );
    assert_eq!(
        vault.json(&["templates", "validate", "exact.toml"])["valid"],
        true
    );
    let listed = vault.json(&["templates", "list"]);
    assert_eq!(listed["items"][0]["revision"], revision);
    assert_eq!(snapshot(vault.directory.path()), before_queries);
    error(
        vault.run(&[
            "--json",
            "templates",
            "create",
            "exact.toml",
            "--body",
            source,
        ]),
        4,
        "destination_exists",
    );
    let no_op = vault.json(&[
        "templates",
        "replace",
        "exact.toml",
        "--if-match",
        revision,
        "--body",
        source,
    ]);
    assert_eq!(no_op["changed"], false);
    let replacement = "name = 'New display name'\n[content]\ntemplate = 'Replaced'\n";
    let saved = vault.json(&[
        "templates",
        "replace",
        "exact.toml",
        "--if-match",
        revision,
        "--body",
        replacement,
    ]);
    assert_eq!(saved["path"], created["path"]);
    assert!(
        !vault
            .root
            .join(".clin/templates/new_display_name.toml")
            .exists()
    );
    error(
        vault.run(&[
            "--json",
            "templates",
            "replace",
            "exact.toml",
            "--if-match",
            revision,
            "--body",
            source,
        ]),
        4,
        "stale_revision",
    );
    error(
        vault.run(&["--json", "templates", "delete", "exact.toml"]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&[
            "--json",
            "templates",
            "delete",
            "exact.toml",
            "--yes",
            "--if-match",
            revision,
        ]),
        4,
        "stale_revision",
    );
    vault.json(&[
        "templates",
        "delete",
        "exact.toml",
        "--yes",
        "--if-match",
        saved["revision"].as_str().unwrap(),
    ]);
    assert!(!vault.root.join(".clin/templates/exact.toml").exists());
    assert_eq!(fs::read_to_string(&vault.config).unwrap(), TEST_CONFIG);
    assert!(!vault.directory.path().join("config").exists());
}

#[test]
fn template_initialization_honors_the_selected_vault_feature_and_recovery_boundaries() {
    let vault = Vault::new();
    let missing = vault.root.clone();
    fs::remove_dir(&missing).unwrap();
    error(vault.run(&["--json", "templates", "init"]), 3, "not_found");
    assert!(!missing.exists());
    fs::create_dir(&missing).unwrap();
    fs::write(&vault.config, "[features]\ntemplates = false\n").unwrap();
    error(
        vault.run(&["--json", "templates", "init"]),
        6,
        "feature_disabled",
    );
    assert!(!vault.root.join(".clin").exists());
    fs::write(&vault.config, TEST_CONFIG).unwrap();
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/invalid.json"),
        "invalid",
    )
    .unwrap();
    error(
        vault.run(&["--json", "templates", "init"]),
        5,
        "recovery_required",
    );
    assert!(!vault.root.join(".clin/templates").exists());
    fs::remove_file(vault.root.join(".clin/document-recovery-v2/invalid.json")).unwrap();
    let created = vault.json(&["templates", "init"]);
    assert_eq!(created["created"].as_array().unwrap().len(), 3);
    assert_eq!(created["changed"], true);
    fs::write(
        vault.root.join(".clin/templates/meeting.toml"),
        "custom source",
    )
    .unwrap();
    assert_eq!(vault.json(&["templates", "init"])["changed"], false);
    assert_eq!(
        fs::read_to_string(vault.root.join(".clin/templates/meeting.toml")).unwrap(),
        "custom source"
    );
    assert!(!vault.directory.path().join("config").exists());
    assert!(!vault.directory.path().join("data").exists());
}

#[test]
fn template_rendering_shares_inheritance_and_preserves_explicit_note_arguments() {
    let vault = Vault::new();
    vault.json(&[
        "templates",
        "variables",
        "set",
        "",
        "--body",
        "[variables]\nbook = 'Root'\nchapter = 'root'\n",
    ]);
    vault.json(&[
        "templates",
        "variables",
        "set",
        "books",
        "--body",
        "[variables]\nbook = 'Rust 界'\n",
    ]);
    let source = "name = 'Book'\n[title]\ntemplate = '{book} {chapter}'\n[content]\ntemplate = '{book}: {chapter} {missing}'\n";
    vault.json(&["templates", "create", "book.toml", "--body", source]);
    let before = snapshot(vault.directory.path());
    let output = vault.run(&[
        "--json",
        "templates",
        "render",
        "book.toml",
        "--folder",
        "books/missing",
    ]);
    assert!(output.status.success());
    assert_eq!(output.stderr, [] as [u8; 0]);
    let rendered: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rendered["data"]["title"], "Rust 界 root");
    assert_eq!(rendered["data"]["content"], "Rust 界: root {missing}");
    assert_eq!(rendered["data"]["persisted"], false);
    assert_eq!(rendered["data"]["missing_variables"][0], "missing");
    assert_eq!(rendered["warnings"].as_array().unwrap().len(), 1);
    let raw = vault.run(&[
        "templates",
        "render",
        "book.toml",
        "--folder",
        "books/missing",
        "--raw",
    ]);
    assert_eq!(raw.stdout, "Rust 界: root {missing}".as_bytes());
    assert!(String::from_utf8_lossy(&raw.stderr).contains("Unknown template variables"));
    assert_eq!(snapshot(vault.directory.path()), before);
    assert!(!vault.root.join("books/missing").exists());
    vault.json(&[
        "notes",
        "create",
        "books/literal.md",
        "--template",
        "Book",
        "--title",
        "{book}",
        "--body",
        "{chapter}",
    ]);
    let persisted = fs::read_to_string(vault.root.join("books/literal.md")).unwrap();
    assert_eq!(
        clin::frontmatter::parse(&persisted).0.title.as_deref(),
        Some("{book}")
    );
    assert_eq!(
        vault
            .run(&["notes", "get", "books/literal.md", "--raw"])
            .stdout,
        b"{chapter}"
    );
}

#[test]
fn local_template_variables_require_revisions_and_expose_invalid_sources_for_repair() {
    let vault = Vault::new();
    let before = snapshot(vault.directory.path());
    assert_eq!(
        vault.json(&["templates", "variables", "get"])["exists"],
        false
    );
    assert_eq!(snapshot(vault.directory.path()), before);
    let root = vault.json(&[
        "templates",
        "variables",
        "set",
        "",
        "--body",
        "[variables]\nbook = 'Root'\n",
    ]);
    let local = vault.json(&[
        "templates",
        "variables",
        "set",
        "child",
        "--body",
        "inherit_parent = false\n[variables]\nchapter = '01'\n",
    ]);
    let effective = vault.json(&["templates", "variables", "get", "child/missing"]);
    assert_eq!(effective["path"], "child/missing/.clin-template.toml");
    assert_eq!(effective["effective"]["chapter"], "01");
    assert!(effective["effective"].get("book").is_none());
    error(
        vault.run(&[
            "--json",
            "templates",
            "variables",
            "set",
            "child",
            "--body",
            "",
        ]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&[
            "--json",
            "templates",
            "variables",
            "set",
            "child",
            "--if-match",
            root["revision"].as_str().unwrap(),
            "--body",
            "",
        ]),
        4,
        "stale_revision",
    );
    error(
        vault.run(&[
            "--json",
            "templates",
            "variables",
            "set",
            "child",
            "--if-match",
            local["revision"].as_str().unwrap(),
            "--body",
            "[variables]\ndate = 'reserved'",
        ]),
        2,
        "invalid_input",
    );
    let path = vault.root.join("child/.clin-template.toml");
    fs::write(&path, "invalid [").unwrap();
    let before = snapshot(vault.directory.path());
    let output = vault.run(&["--json", "templates", "variables", "get", "child"]);
    assert_eq!(output.status.code(), Some(7));
    let invalid: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(invalid["data"]["source"], "invalid [");
    assert_eq!(invalid["data"]["complete"], false);
    assert_eq!(snapshot(vault.directory.path()), before);
    let repaired = vault.json(&[
        "templates",
        "variables",
        "set",
        "child",
        "--if-match",
        invalid["data"]["revision"].as_str().unwrap(),
        "--body",
        "[variables]\nchapter = '02'\n",
    ]);
    assert_eq!(
        vault.json(&["templates", "variables", "get", "child"])["effective"]["book"],
        "Root"
    );
    error(
        vault.run(&["--json", "templates", "variables", "remove", "child"]),
        2,
        "invalid_input",
    );
    vault.json(&[
        "templates",
        "variables",
        "remove",
        "child",
        "--yes",
        "--if-match",
        repaired["revision"].as_str().unwrap(),
    ]);
    assert!(!path.exists());
    error(
        vault.run(&[
            "--json",
            "templates",
            "variables",
            "set",
            "child",
            "--if-match",
            repaired["revision"].as_str().unwrap(),
            "--body",
            "",
        ]),
        4,
        "stale_revision",
    );
    for folder in ["../outside", ".clin", "books/../outside"] {
        error(
            vault.run(&["--json", "templates", "variables", "get", folder]),
            2,
            "invalid_input",
        );
    }
}

#[test]
fn explicit_recovery_requires_confirmation_and_retains_unreadable_records() {
    let vault = Vault::new();
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    let record = vault.root.join(".clin/document-recovery-v2/corrupt.bin");
    fs::write(&record, "retain me").unwrap();
    let inspected = vault.json(&["maintenance", "inspect"]);
    assert_eq!(inspected["recovery_required"], true);
    assert_eq!(inspected["records"].as_array().unwrap().len(), 1);
    error(
        vault.run(&["--json", "maintenance", "recover"]),
        2,
        "invalid_input",
    );
    let output = vault.run(&["--json", "maintenance", "recover", "--yes"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(
        result["data"]["records_retained"].as_array().unwrap().len(),
        1
    );
    assert_eq!(fs::read_to_string(record).unwrap(), "retain me");
}

#[test]
fn explicit_migration_requires_confirmation_and_reports_complete_file_outcomes() {
    let vault = Vault::new();
    let source = vault.directory.path().join("source");
    fs::create_dir_all(source.join("attachments")).unwrap();
    fs::create_dir_all(source.join(".clin/templates")).unwrap();
    fs::write(source.join("a.md"), "exact\r\nsource").unwrap();
    fs::write(source.join("attachments/image.png"), [0, 255, 7]).unwrap();
    fs::write(
        source.join(".clin/templates/template.toml"),
        "opaque template",
    )
    .unwrap();
    let original_config = fs::read(&vault.config).unwrap();
    error(
        vault.run(&[
            "--json",
            "maintenance",
            "migrate",
            "--from",
            source.to_str().unwrap(),
        ]),
        2,
        "invalid_input",
    );
    assert!(!vault.root.join("a.md").exists());
    let report = vault.json(&[
        "maintenance",
        "migrate",
        "--from",
        source.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(report["complete"], true);
    assert_eq!(report["copy_complete"], true);
    assert_eq!(report["completed"].as_array().unwrap().len(), 3);
    assert_eq!(
        report["completed"][0]["destination"],
        ".clin/templates/template.toml"
    );
    assert_eq!(
        fs::read(vault.root.join("a.md")).unwrap(),
        b"exact\r\nsource"
    );
    assert_eq!(
        fs::read(vault.root.join("attachments/image.png")).unwrap(),
        [0, 255, 7]
    );
    assert_eq!(fs::read(source.join("a.md")).unwrap(), b"exact\r\nsource");
    assert_eq!(fs::read(&vault.config).unwrap(), original_config);
    let failure = error(
        vault.run(&[
            "--json",
            "maintenance",
            "migrate",
            "--from",
            source.to_str().unwrap(),
            "--yes",
        ]),
        4,
        "destination_exists",
    );
    assert_eq!(failure["details"]["paths"].as_array().unwrap().len(), 3);
    let skip = vault.json(&[
        "maintenance",
        "migrate",
        "--from",
        source.to_str().unwrap(),
        "--conflict",
        "skip",
        "--yes",
    ]);
    assert_eq!(skip["skipped"].as_array().unwrap().len(), 3);
    fs::write(vault.root.join("a.md"), "old destination").unwrap();
    let overwritten = vault.json(&[
        "maintenance",
        "migrate",
        "--from",
        source.to_str().unwrap(),
        "--conflict",
        "overwrite",
        "--yes",
    ]);
    assert!(
        overwritten["completed"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["overwritten"] == true)
    );
    assert_eq!(
        fs::read(vault.root.join("a.md")).unwrap(),
        b"exact\r\nsource"
    );
}

#[test]
fn legacy_migration_is_explicit_and_preserves_unmapped_root_files() {
    let vault = Vault::new();
    let source = vault.directory.path().join("legacy");
    let target = vault.directory.path().join("converted");
    fs::create_dir_all(source.join("notes/nested")).unwrap();
    fs::create_dir(source.join("templates")).unwrap();
    fs::write(source.join("notes/nested/note.md"), "legacy body").unwrap();
    fs::write(source.join("templates/meeting.toml"), "template").unwrap();
    fs::write(source.join("root.base"), "base").unwrap();
    let report = vault.json(&[
        "maintenance",
        "migrate",
        "--from",
        source.to_str().unwrap(),
        "--to",
        target.to_str().unwrap(),
        "--legacy-layout",
        "--yes",
    ]);
    assert_eq!(report["complete"], true);
    assert_eq!(
        fs::read(target.join("nested/note.md")).unwrap(),
        b"legacy body"
    );
    assert_eq!(
        fs::read(target.join(".clin/templates/meeting.toml")).unwrap(),
        b"template"
    );
    assert_eq!(fs::read(target.join("root.base")).unwrap(), b"base");
    assert_eq!(
        fs::read(source.join("notes/nested/note.md")).unwrap(),
        b"legacy body"
    );
    let nested = source.join("forbidden");
    error(
        vault.run(&[
            "--json",
            "maintenance",
            "migrate",
            "--from",
            source.to_str().unwrap(),
            "--to",
            nested.to_str().unwrap(),
            "--yes",
        ]),
        2,
        "invalid_input",
    );
    assert!(!nested.exists());
}

// Windows Known Folders ignore HOME and XDG. Never modify real user state or caches.
#[cfg(unix)]
#[test]
fn storage_selection_does_not_initialize_or_move_data_and_matching_migration_clears_only_its_record()
 {
    let vault = Vault::new();
    let original = vault.root.to_str().unwrap();
    let destination = vault.directory.path().join("new-vault");
    vault.json(&[
        "config",
        "set",
        "core.storage_path",
        "--value",
        &serde_json::to_string(original).unwrap(),
    ]);
    fs::write(vault.root.join("a.md"), "retained source").unwrap();
    let inspection = vault.json(&["maintenance", "inspect"]);
    assert!(
        Path::new(inspection["state_path"].as_str().unwrap()).starts_with(vault.directory.path())
    );
    let selected = vault.json(&["storage", "set", destination.to_str().unwrap()]);
    assert_eq!(selected["changed"], true);
    assert!(!destination.exists());
    assert_eq!(
        fs::read(vault.root.join("a.md")).unwrap(),
        b"retained source"
    );
    let inspection = vault.json(&["maintenance", "inspect"]);
    assert_eq!(inspection["migration"]["previous_path"], original);
    let state_path = PathBuf::from(inspection["state_path"].as_str().unwrap());
    let mut state: Value = serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    state["goals"]["words_written"] = serde_json::json!(42);
    fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();
    let migrated = vault.json(&[
        "maintenance",
        "migrate",
        "--from",
        original,
        "--to",
        destination.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(migrated["state_record_cleared"], true);
    let state: Value = serde_json::from_slice(&fs::read(state_path).unwrap()).unwrap();
    assert_eq!(state["goals"]["words_written"], 42);
    assert_eq!(
        vault.json(&["maintenance", "inspect"])["migration"],
        Value::Null
    );
    assert_eq!(vault.json(&["storage", "show"])["path"], original);
    vault.json(&["storage", "reset"]);
    assert_eq!(
        vault.json(&["config", "get", "core.storage_path"])["value"],
        Value::Null
    );
}

#[cfg(unix)]
#[test]
fn corrupt_local_state_is_retained_and_published_storage_selection_is_reported_as_partial() {
    let vault = Vault::new();
    let inspection = vault.json(&["maintenance", "inspect"]);
    let path = PathBuf::from(inspection["state_path"].as_str().unwrap());
    assert!(path.starts_with(vault.directory.path()));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "invalid state [").unwrap();
    let target = vault.directory.path().join("selected");
    let output = vault.run(&["--json", "storage", "set", target.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(7));
    let publication: Value = serde_json::from_slice(&output.stdout).unwrap();
    let failure: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(publication["data"]["published"], true);
    assert_eq!(failure["error"]["code"], "partial_completion");
    assert_eq!(fs::read_to_string(&path).unwrap(), "invalid state [");
    assert_eq!(
        vault.json(&["config", "get", "core.storage_path"])["value"],
        target.to_string_lossy().as_ref()
    );
    let before = fs::read(&path).unwrap();
    let output = vault.run(&["--json", "maintenance", "inspect"]);
    assert_eq!(output.status.code(), Some(7));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!path.parent().unwrap().read_dir().unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("corrupt")
    }));
}

#[cfg(unix)]
#[test]
fn cache_reset_removes_only_the_selected_vault_cache() {
    let vault = Vault::new();
    let status = vault.json(&["cache", "status"]);
    let path = PathBuf::from(status["path"].as_str().unwrap());
    let cache_root = path.parent().unwrap().parent().unwrap().parent().unwrap();
    assert!(cache_root.starts_with(vault.directory.path()));
    let legacy = cache_root.join(path.file_name().unwrap());
    let other = cache_root
        .join("vaults/other")
        .join(path.file_name().unwrap());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&path, "selected").unwrap();
    fs::write(&legacy, "legacy").unwrap();
    fs::write(&other, "other").unwrap();
    assert_eq!(vault.json(&["cache", "reset"])["changed"], true);
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(legacy).unwrap(), "legacy");
    assert_eq!(fs::read_to_string(other).unwrap(), "other");
    assert_eq!(vault.json(&["cache", "reset"])["changed"], false);
}

#[test]
fn search_reuses_tui_filters_and_explicit_matching_modes_without_writes() {
    let vault = Vault::new();
    fs::create_dir_all(vault.root.join("work/sub")).unwrap();
    fs::create_dir(vault.root.join(".private")).unwrap();
    let source =
        "---\ntitle: Žąsis Plan\ntags: [Rust]\npinned: true\n---\nFirst line\nŽalias ĄŽUOLAS\n";
    fs::write(vault.root.join("work/sub/a.md"), source).unwrap();
    fs::write(vault.root.join("z.md"), "---\ntitle: Other\n---\nbody\n").unwrap();
    fs::write(vault.root.join(".private/hidden.md"), source).unwrap();
    let before = snapshot(vault.directory.path());
    let result = vault.json(&["search", "ŽĄ f:work t:rust p: g:ĄŽUOLAS"]);
    assert_eq!(result["total"], 1);
    assert_eq!(result["items"][0]["path"], "work/sub/a.md");
    assert_eq!(result["items"][0]["lines"][0]["line_number"], 2);
    assert_eq!(result["items"][0]["lines"][0]["snippet"], "Žalias ĄŽUOLAS");
    let explicit = vault.json(&[
        "search",
        "ŽĄ",
        "--folder",
        "work",
        "--tag",
        "RUST",
        "--pinned",
        "--body",
        "ĄŽUOLAS",
    ]);
    assert_eq!(explicit, result);
    assert_eq!(vault.json(&["search", "ŽP"])["total"], 0);
    assert_eq!(
        vault.json(&["search", "ŽP", "--match", "fuzzy"])["total"],
        1
    );
    assert_eq!(vault.json(&["search", "--folder", "workshop"])["total"], 0);
    let page = vault.json(&["search", "--limit", "1", "--offset", "1"]);
    assert_eq!(page["items"][0]["path"], "z.md");
    assert_eq!(page["total"], 2);
    assert_eq!(snapshot(vault.directory.path()), before);
}

#[test]
fn search_skips_configured_excluded_notes_and_folders() {
    let vault = Vault::new();
    fs::create_dir_all(vault.root.join("archive/sub")).unwrap();
    fs::write(
        vault.root.join("keep.md"),
        "---\ntitle: Keep\n---\nneedle\n",
    )
    .unwrap();
    fs::write(
        vault.root.join("archive/old.md"),
        "---\ntitle: Old\n---\nneedle\n",
    )
    .unwrap();
    fs::write(
        vault.root.join("archive/sub/deep.md"),
        "---\ntitle: Deep\n---\nneedle\n",
    )
    .unwrap();
    fs::write(
        vault.root.join("archive-notes.md"),
        "---\ntitle: Archive Notes\n---\nneedle\n",
    )
    .unwrap();
    fs::write(
        &vault.config,
        "[features]\ngoals = false\n[search]\nexclude = [\"./archive/\"]\n",
    )
    .unwrap();

    let body = vault.json(&["search", "--body", "NEEDLE"]);
    assert_eq!(body["total"], 2);
    let paths: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, vec!["archive-notes.md", "keep.md"]);

    let titles = vault.json(&["search", "md"]);
    assert_eq!(titles["total"], 2);
    let paths: Vec<&str> = titles["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, vec!["archive-notes.md", "keep.md"]);
}

#[test]
fn search_reports_read_errors_and_truncation_as_partial_results() {
    let vault = Vault::new();
    fs::write(vault.root.join("bad.md"), [0xff]).unwrap();
    fs::write(vault.root.join("many.md"), "target\n".repeat(201)).unwrap();
    let output = vault.run(&["--json", "search", "--body", "TARGET"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(result["data"]["truncated"], true);
    assert_eq!(result["data"]["items"][0]["match_count"], 201);
    assert_eq!(
        result["data"]["items"][0]["lines"]
            .as_array()
            .unwrap()
            .len(),
        200
    );
    assert_eq!(result["warnings"].as_array().unwrap().len(), 2);
}

#[test]
fn file_link_and_outline_queries_share_public_metadata_without_writes() {
    let vault = Vault::new();
    fs::create_dir_all(vault.root.join("docs")).unwrap();
    fs::create_dir_all(vault.root.join(".private")).unwrap();
    fs::write(vault.root.join("a.md"), "---\ntitle: Document\n---\n# Heading\n\n[[docs/B]] ![[image.png]] [site](https://example.test)\n\n```\n[[fake]]\n```\n").unwrap();
    fs::write(vault.root.join("docs/B.md"), "# Target\n").unwrap();
    fs::write(vault.root.join("image.png"), [0, 1, 2]).unwrap();
    fs::write(vault.root.join("data.bin"), [0xff]).unwrap();
    fs::write(vault.root.join(".private/hidden.md"), "[[docs/B]]").unwrap();
    fs::write(vault.root.join("encrypted.clin"), [0xff]).unwrap();
    let before = snapshot(vault.directory.path());
    let files = vault.json(&["files", "list"]);
    let paths: Vec<_> = files["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["a.md", "data.bin", "docs/B.md", "image.png"]);
    let file = vault.json(&["files", "get", "data.bin"]);
    assert_eq!(file["size_bytes"], 1);
    assert_eq!(file["complete"], true);
    assert_eq!(
        vault.json(&["files", "get", "a.md"])["properties"]["title"],
        "Document"
    );
    let links = vault.json(&["links", "a.md"]);
    let targets = links["items"].as_array().unwrap();
    assert!(
        targets
            .iter()
            .any(|link| link["resolved_path"] == "docs/B.md")
    );
    assert!(
        targets
            .iter()
            .any(|link| link["kind"] == "embed" && link["resolved_path"] == "image.png")
    );
    assert!(!targets.iter().any(|link| link["target"] == "fake"));
    let backlinks = vault.json(&["backlinks", "docs/B.md"]);
    assert_eq!(backlinks["items"], serde_json::json!([{"path": "a.md"}]));
    let outline = vault.json(&["outline", "a.md"]);
    assert_eq!(outline["items"][0]["kind"]["title"], "Document");
    assert_eq!(outline["items"][1]["kind"]["type"], "header");
    assert_eq!(outline["items"][1]["line"], 1);
    assert!(outline["revision"].as_str().unwrap().starts_with("sha256:"));
    assert_eq!(snapshot(vault.directory.path()), before);
    error(
        vault.run(&["--json", "files", "get", ".private/hidden.md"]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "backlinks", "missing.md"]),
        3,
        "not_found",
    );
    error(
        vault.run(&["--json", "outline", "data.bin"]),
        6,
        "unsupported",
    );
}

#[test]
fn metadata_queries_report_unreadable_sources_instead_of_empty_success() {
    let vault = Vault::new();
    fs::write(vault.root.join("bad.md"), [0xff]).unwrap();
    fs::write(vault.root.join("good.md"), "[[bad]]").unwrap();
    for args in [
        vec!["files", "list"],
        vec!["files", "get", "bad.md"],
        vec!["links", "good.md"],
        vec!["backlinks", "bad.md"],
    ] {
        let output = vault.command().arg("--json").args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(7));
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["data"]["complete"], false);
        assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    }
}

#[cfg(unix)]
#[test]
fn public_file_queries_exclude_symlink_aliases() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "source").unwrap();
    std::os::unix::fs::symlink(vault.root.join("a.md"), vault.root.join("alias.md")).unwrap();
    let files = vault.json(&["files", "list"]);
    assert_eq!(files["total"], 1);
    error(
        vault.run(&["--json", "files", "get", "alias.md"]),
        3,
        "not_found",
    );
}

#[test]
fn folder_commands_use_exact_destinations_and_validate_before_publication() {
    let vault = Vault::new();
    assert_eq!(
        vault.json(&["folders", "create", "a/nested"])["changed"],
        true
    );
    assert_eq!(
        vault.json(&["folders", "create", "a/nested"])["changed"],
        false
    );
    fs::write(vault.root.join("a/nested/note.md"), "keep\r\n").unwrap();
    let before = snapshot(vault.directory.path());
    let list = vault.json(&["folders", "list", "--limit", "1"]);
    assert_eq!(list["items"], serde_json::json!(["a"]));
    assert_eq!(list["next_offset"], 1);
    assert_eq!(snapshot(vault.directory.path()), before);
    vault.json(&["folders", "copy", "a", "copy"]);
    assert_eq!(
        fs::read(vault.root.join("copy/nested/note.md")).unwrap(),
        b"keep\r\n"
    );
    error(
        vault.run(&["--json", "folders", "copy", "a", "copy"]),
        4,
        "destination_exists",
    );
    error(
        vault.run(&["--json", "folders", "move", "a", "a/subtree"]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "folders", "trash", "a"]),
        2,
        "invalid_input",
    );
    error(
        vault.run(&["--json", "folders", "create", ".private/nested"]),
        2,
        "invalid_input",
    );
    vault.json(&["folders", "rename", "copy", "renamed"]);
    vault.json(&["folders", "move", "renamed", "archive/saved"]);
    assert!(vault.root.join("archive/saved/nested/note.md").exists());
    assert!(!vault.root.join("copy").exists());
    assert!(!vault.root.join("renamed").exists());
}

#[test]
fn recovery_records_block_folder_mutations_but_allow_listing() {
    let vault = Vault::new();
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/pending.bin"),
        "keep",
    )
    .unwrap();
    vault.json(&["folders", "list"]);
    error(
        vault.run(&["--json", "folders", "create", "new"]),
        5,
        "recovery_required",
    );
    assert!(!vault.root.join("new").exists());
}

#[test]
fn trash_batches_preflight_every_target_and_reject_overlapping_folders() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "keep").unwrap();
    let failure = error(
        vault.run(&["--json", "notes", "trash", "missing.md", "a.md", "--yes"]),
        3,
        "not_found",
    );
    assert_eq!(failure["details"]["phase"], "preflight");
    assert_eq!(failure["details"]["failed"]["path"], "missing.md");
    assert_eq!(failure["details"]["completed"], serde_json::json!([]));
    assert_eq!(
        failure["details"]["unattempted"],
        serde_json::json!(["a.md"])
    );
    assert_eq!(fs::read(vault.root.join("a.md")).unwrap(), b"keep");
    fs::create_dir_all(vault.root.join("folder/child")).unwrap();
    error(
        vault.run(&[
            "--json",
            "folders",
            "trash",
            "folder",
            "folder/child",
            "--yes",
        ]),
        2,
        "invalid_input",
    );
    assert!(vault.root.join("folder/child").exists());
    error(
        vault.run(&["--json", "notes", "trash", "a.md", "a.md", "--yes"]),
        2,
        "invalid_input",
    );
}

#[cfg(unix)]
#[test]
fn trash_preflight_preserves_readonly_notes() {
    use std::os::unix::fs::PermissionsExt;
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "keep").unwrap();
    fs::set_permissions(vault.root.join("a.md"), fs::Permissions::from_mode(0o400)).unwrap();
    error(
        vault.run(&["--json", "notes", "trash", "a.md", "--yes"]),
        8,
        "permission_denied",
    );
    assert_eq!(fs::read(vault.root.join("a.md")).unwrap(), b"keep");
}

#[test]
fn strict_config_and_missing_vault_fail_before_mutation() {
    let vault = Vault::new();
    fs::write(&vault.config, "[core]\nmouse_enabled = 'invalid'").unwrap();
    error(
        vault.run(&["--json", "notes", "create", "a.md", "--body", "x"]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read_dir(&vault.root).unwrap().count(), 0);
    fs::remove_file(&vault.config).unwrap();
    error(vault.run(&["--json", "notes", "list"]), 3, "not_found");
    assert!(!vault.config.exists());
    fs::write(&vault.config, "").unwrap();
    fs::remove_dir(&vault.root).unwrap();
    error(
        vault.run(&["--json", "notes", "create", "a.md"]),
        3,
        "not_found",
    );
    assert!(!vault.root.exists());
}

#[test]
fn create_replace_and_append_use_paths_revisions_and_exact_input() {
    let vault = Vault::new();
    let source = "---\n# keep\ntitle: 'A'\ncustom: 'verbatim'\n---\nold\n";
    let mut child = vault
        .command()
        .args([
            "--json",
            "notes",
            "create",
            "folder/a.md",
            "--source",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let created: Value = serde_json::from_slice(&output.stdout).unwrap();
    let revision = created["data"]["revision"].as_str().unwrap();
    assert_eq!(
        fs::read_to_string(vault.root.join("folder/a.md")).unwrap(),
        source
    );
    let replaced = vault.json(&[
        "notes",
        "replace",
        "folder/a.md",
        "--if-match",
        revision,
        "--body",
        "世界\n",
    ]);
    assert_eq!(replaced["changed"], true);
    let after = fs::read_to_string(vault.root.join("folder/a.md")).unwrap();
    assert_eq!(after, source.replace("old\n", "世界\n"));
    error(
        vault.run(&[
            "--json",
            "notes",
            "replace",
            "folder/a.md",
            "--if-match",
            revision,
            "--body",
            "stale",
        ]),
        4,
        "stale_revision",
    );
    assert_eq!(
        fs::read_to_string(vault.root.join("folder/a.md")).unwrap(),
        after
    );
    let revision = replaced["revision"].as_str().unwrap();
    assert_eq!(
        vault.json(&[
            "notes",
            "replace",
            "folder/a.md",
            "--if-match",
            revision,
            "--body",
            "世界\n"
        ])["changed"],
        false
    );
    vault.json(&["notes", "append", "folder/a.md", "--body", "added"]);
    assert_eq!(
        vault.run(&["notes", "get", "folder/a.md", "--raw"]).stdout,
        "世界\nadded".as_bytes()
    );
    error(
        vault.run(&[
            "--json",
            "notes",
            "create",
            "folder/a.md",
            "--body",
            "collision",
        ]),
        4,
        "destination_exists",
    );
    assert_eq!(fs::read_dir(vault.root.join("folder")).unwrap().count(), 1);
}

#[test]
fn creation_never_consumes_unrequested_stdin_and_title_lookup_rejects_ambiguity() {
    let vault = Vault::new();
    let mut child = vault
        .command()
        .args(["notes", "create", "a.md", "--title", "Same"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child
        .stdin
        .take()
        .unwrap()
        .write_all(b"unrequested piped content");
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(vault.run(&["notes", "get", "a.md", "--raw"]).stdout, b"");
    vault.json(&["notes", "create", "b.md", "--title", "Same"]);
    let failure = error(
        vault.run(&["--json", "notes", "get", "--title", "same"]),
        4,
        "ambiguous_target",
    );
    assert_eq!(
        failure["details"]["paths"],
        serde_json::json!(["a.md", "b.md"])
    );
    assert_eq!(vault.json(&["notes", "get", "a.md"])["path"], "a.md");
}

#[test]
fn metadata_setters_preserve_source_and_report_noops() {
    let vault = Vault::new();
    let source = "---\n# keep\ncustom: 'verbatim'\n---\nbody\n";
    fs::write(vault.root.join("a.md"), source).unwrap();
    assert_eq!(
        vault.json(&["notes", "pin", "set", "a.md", "false"])["changed"],
        false
    );
    assert_eq!(
        vault.json(&["notes", "tags", "set", "a.md"])["changed"],
        false
    );
    vault.json(&["notes", "tags", "add", "a.md", "#one", "one", "two"]);
    assert_eq!(
        vault.json(&["notes", "tags", "list", "a.md"])["tags"],
        serde_json::json!(["one", "two"])
    );
    assert_eq!(
        vault.json(&["notes", "tags", "add", "a.md", "one"])["changed"],
        false
    );
    vault.json(&["notes", "pin", "set", "a.md", "true"]);
    assert_eq!(
        vault.json(&["notes", "pin", "set", "a.md", "true"])["changed"],
        false
    );
    vault.json(&[
        "notes",
        "properties",
        "set",
        "a.md",
        "done",
        "--value",
        "true",
    ]);
    let properties = vault.json(&["notes", "properties", "get", "a.md"]);
    assert_eq!(properties["properties"]["done"], true);
    assert!(
        fs::read_to_string(vault.root.join("a.md"))
            .unwrap()
            .contains("# keep\ncustom: 'verbatim'\n")
    );
    assert_eq!(
        vault.run(&["notes", "get", "a.md", "--raw"]).stdout,
        b"body\n"
    );
    fs::create_dir(vault.root.join(".obsidian")).unwrap();
    fs::write(
        vault.root.join(".obsidian/types.json"),
        r#"{"types":{"done":"checkbox"}}"#,
    )
    .unwrap();
    let before = fs::read(vault.root.join("a.md")).unwrap();
    error(
        vault.run(&[
            "--json",
            "notes",
            "properties",
            "set",
            "a.md",
            "done",
            "--value",
            "123",
        ]),
        2,
        "invalid_input",
    );
    assert_eq!(fs::read(vault.root.join("a.md")).unwrap(), before);
}

#[test]
fn malformed_sources_input_limits_and_private_targets_fail_without_publication() {
    let vault = Vault::new();
    for path in [
        "../outside.md",
        ".clin/private.md",
        "./a.md",
        "nested/../a.md",
        "a\\b.md",
    ] {
        error(
            vault.run(&["--json", "notes", "create", path, "--body", "x"]),
            2,
            "invalid_input",
        );
    }
    error(
        vault.run(&[
            "--json",
            "notes",
            "create",
            "a.md",
            "--source",
            "--body",
            "---\nbad: [\n---\nbody",
        ]),
        2,
        "invalid_input",
    );
    let input = vault.directory.path().join("input.txt");
    fs::write(&input, [0xff]).unwrap();
    let args = [
        "--json",
        "notes",
        "create",
        "a.md",
        "--input",
        input.to_str().unwrap(),
    ];
    error(vault.run(&args), 2, "invalid_input");
    fs::write(&input, vec![b'x'; 16 * 1024 * 1024 + 1]).unwrap();
    error(vault.run(&args), 2, "invalid_input");
    assert_eq!(fs::read_dir(&vault.root).unwrap().count(), 0);
    assert!(
        !vault
            .run(&["notes", "create", "a.md", "--body", "x", "--stdin"])
            .status
            .success()
    );
    assert!(
        !vault
            .run(&["--json", "notes", "get", "a.md", "--raw"])
            .status
            .success()
    );
}

#[test]
fn lists_paginate_in_path_order_and_report_partial_failures() {
    let vault = Vault::new();
    fs::write(vault.root.join("b.md"), "b").unwrap();
    fs::write(vault.root.join("a.md"), "a").unwrap();
    let first = vault.json(&["notes", "list", "--limit", "1"]);
    assert_eq!(first["items"][0]["path"], "a.md");
    assert_eq!(first["next_offset"], 1);
    assert_eq!(
        vault.json(&["notes", "list", "--limit", "1", "--offset", "1"])["items"][0]["path"],
        "b.md"
    );
    fs::write(vault.root.join("bad.md"), [0xff]).unwrap();
    let output = vault.run(&["--json", "notes", "list"]);
    assert_eq!(output.status.code(), Some(7));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["items"].as_array().unwrap().len(), 2);
    assert_eq!(result["data"]["complete"], false);
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    let failure: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(failure["error"]["code"], "partial_completion");
}

#[test]
fn unresolved_recovery_and_missing_confirmation_block_mutations() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "original").unwrap();
    error(
        vault.run(&["--json", "notes", "trash", "a.md"]),
        2,
        "invalid_input",
    );
    fs::create_dir_all(vault.root.join(".clin/document-recovery-v2")).unwrap();
    fs::write(
        vault.root.join(".clin/document-recovery-v2/retained.bin"),
        "retained",
    )
    .unwrap();
    error(
        vault.run(&["--json", "notes", "append", "a.md", "--body", "lost"]),
        5,
        "recovery_required",
    );
    assert_eq!(
        fs::read_to_string(vault.root.join("a.md")).unwrap(),
        "original"
    );
}

#[test]
fn concurrent_replacements_cannot_silently_overwrite_each_other() {
    let vault = Vault::new();
    fs::write(vault.root.join("a.md"), "original").unwrap();
    let original = vault.json(&["notes", "get", "a.md"]);
    let revision = original["revision"].as_str().unwrap();
    let one = vault
        .command()
        .args([
            "--json",
            "notes",
            "replace",
            "a.md",
            "--if-match",
            revision,
            "--body",
            "one",
        ])
        .spawn()
        .unwrap();
    let two = vault
        .command()
        .args([
            "--json",
            "notes",
            "replace",
            "a.md",
            "--if-match",
            revision,
            "--body",
            "two",
        ])
        .spawn()
        .unwrap();
    let outcomes = [
        one.wait_with_output().unwrap(),
        two.wait_with_output().unwrap(),
    ];
    assert_eq!(
        outcomes
            .iter()
            .filter(|output| output.status.success())
            .count(),
        1
    );
    let failure = outcomes
        .iter()
        .find(|output| !output.status.success())
        .unwrap();
    assert!(
        matches!(failure.status.code(), Some(4 | 5)),
        "{}",
        String::from_utf8_lossy(&failure.stderr)
    );
    assert!(matches!(
        fs::read_to_string(vault.root.join("a.md"))
            .unwrap()
            .as_str(),
        "one" | "two"
    ));
}

#[cfg(unix)]
#[test]
fn replacements_preserve_permissions_and_refuse_readonly_documents() {
    use std::os::unix::fs::PermissionsExt;
    let vault = Vault::new();
    let path = vault.root.join("a.md");
    fs::write(&path, "body").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let original = vault.json(&["notes", "get", "a.md"]);
    vault.json(&[
        "notes",
        "replace",
        "a.md",
        "--if-match",
        original["revision"].as_str().unwrap(),
        "--body",
        "new",
    ]);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o440)).unwrap();
    error(
        vault.run(&["--json", "notes", "append", "a.md", "--body", "lost"]),
        8,
        "permission_denied",
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
}

#[cfg(unix)]
#[test]
fn external_editor_keeps_stdout_clean_and_retains_stale_output() {
    let vault = Vault::new();
    let path = vault.root.join("a.md");
    let script = vault.directory.path().join("editor.sh");
    fs::write(&path, "original").unwrap();
    fs::write(&script, "printf edited > \"$1\"\nprintf editor-output\n").unwrap();
    let output = vault
        .command()
        .env("VISUAL", format!("sh {}", script.display()))
        .args(["--json", "notes", "edit", "a.md"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(serde_json::from_slice::<Value>(&output.stdout).is_ok());
    assert_eq!(output.stderr, b"editor-output");
    assert_eq!(fs::read_to_string(&path).unwrap(), "edited");
    fs::write(
        &script,
        "printf concurrent > \"$CLIN_TEST_NOTE\"\nprintf retained > \"$1\"\n",
    )
    .unwrap();
    let output = vault
        .command()
        .env("VISUAL", format!("sh {}", script.display()))
        .env("CLIN_TEST_NOTE", &path)
        .args(["--json", "notes", "edit", "a.md"])
        .output()
        .unwrap();
    let failure = error(output, 4, "stale_revision");
    let retained = failure["details"]["retained_path"].as_str().unwrap();
    assert_eq!(fs::read_to_string(retained).unwrap(), "retained");
    assert_eq!(fs::read_to_string(&path).unwrap(), "concurrent");
}
