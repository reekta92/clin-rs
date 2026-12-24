//! E2E: PinstarPlugin key dispatch drives the upstream pinstar lib
//! (keybind injection, eager canvas saves, connection-mode Quit fallback,
//! OCR-style file-node insertion + render).
use clin::keybinds::{CanvasAction, Keybinds};
use clin::overlay::OverlayView as _;
use clin::pinstar_adapter::PinstarPlugin;

fn temp_root() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("clin-pinstar-e2e-{n}"))
}

fn temp_canvas(content: &str) -> (std::path::PathBuf, clin::storage::Storage) {
    let dir = temp_root();
    let _ = std::fs::remove_dir_all(&dir);
    let notes_dir = dir.join("notes");
    let config_dir = dir.join(".clin");
    std::fs::create_dir_all(&notes_dir).expect("e2e fixture");
    std::fs::create_dir_all(&config_dir).expect("e2e fixture");
    let canvas_path = notes_dir.join("board.canvas");
    std::fs::write(&canvas_path, content).expect("e2e fixture");
    let storage = clin::storage::Storage {
        data_dir: dir.join("data"),
        config_dir,
        notes_dir,
        templates_dir: dir.join("templates"),
        skip_dir_patterns: Vec::new(),
        frontmatter_policy: clin::frontmatter::WritePolicy::default(),
    };
    std::fs::create_dir_all(&storage.data_dir).expect("e2e fixture");
    std::fs::create_dir_all(&storage.templates_dir).expect("e2e fixture");
    (canvas_path, storage)
}

fn make_plugin(canvas_content: &str) -> (PinstarPlugin, std::path::PathBuf) {
    let (path, storage) = temp_canvas(canvas_content);

    let config = clin::config::ClinConfig::default();
    let mut keybinds = Keybinds::default();
    keybinds.canvas.insert(
        CanvasAction::ZoomIn,
        vec![clin::keybinds::KeyCombo::simple(
            crossterm::event::KeyCode::Char('u'),
        )],
    );
    keybinds.canvas.remove(&CanvasAction::DuplicateNodes);
    keybinds.canvas.remove(&CanvasAction::ZoomOut);
    keybinds.canvas.insert(
        CanvasAction::AddTextNode,
        vec![clin::keybinds::KeyCombo::simple(
            crossterm::event::KeyCode::Char('t'),
        )],
    );
    keybinds.canvas.insert(
        CanvasAction::CreateConnection,
        vec![clin::keybinds::KeyCombo::simple(
            crossterm::event::KeyCode::Char('c'),
        )],
    );
    keybinds.canvas.insert(
        CanvasAction::Quit,
        vec![clin::keybinds::KeyCombo::simple(
            crossterm::event::KeyCode::Esc,
        )],
    );

    let plugin = PinstarPlugin::new(
        &path,
        &config,
        keybinds,
        clin::keybinds::KeyMatcher::new(),
        None,
        &storage.data_dir,
    )
    .expect("e2e fixture");
    (plugin, path)
}

#[test]
fn canvas_host_reference_guard_retains_failed_drafts_and_rejects_private_open() -> anyhow::Result<()>
{
    let (mut plugin, path) = make_plugin(r#"{"nodes":[],"edges":[]}"#);
    let before = std::fs::read(&path)?;
    let private = path.parent().expect("fixture parent").join(".private");
    std::fs::create_dir_all(&private)?;
    std::fs::write(private.join("image.png"), b"private")?;
    let node: pinstar::data::CanvasNode = serde_json::from_value(serde_json::json!({
        "id":"private","type":"file","x":1,"y":2,"width":10,"height":10,
        "file":".private/image.png"
    }))?;
    assert!(plugin.state.edit_data(|data| data.add_node(node)).is_err());
    assert!(plugin.state.has_unsaved_changes());
    assert!(plugin.state.data.node("private").is_some());
    assert_eq!(std::fs::read(&path)?, before);
    plugin.state.undo()?;
    assert_eq!(plugin.state.data.nodes, Vec::new());
    let invalid = serde_json::json!({"nodes":[{
        "id":"private","type":"file","x":1,"y":2,"width":10,"height":10,
        "file":".private/image.png"
    }],"edges":[]});
    std::fs::write(&path, invalid.to_string())?;
    let result = PinstarPlugin::new(
        &path,
        &clin::config::ClinConfig::default(),
        Keybinds::default(),
        clin::keybinds::KeyMatcher::new(),
        None,
        &path.parent().expect("fixture parent").join("data"),
    );
    assert!(result.is_err());
    assert_eq!(std::fs::read_to_string(path)?, invalid.to_string());
    Ok(())
}

fn key(c: char) -> crossterm::event::Event {
    crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char(c),
        crossterm::event::KeyModifiers::NONE,
    ))
}

#[test]
fn canvas_host_saves_and_history_preserve_extension_fields() -> anyhow::Result<()> {
    let original = r#"{"extensions":{"retained":[1,2]},"nodes":[{"type":"text","id":"a","x":1,"y":2,"width":200,"height":100,"text":"Original","title":"Original title","custom":{"nested":true}}],"edges":[{"id":"e","fromNode":"a","toNode":"a","fromEnd":"none","toEnd":"arrow","custom":["keep"]}]}"#;
    let (mut plugin, path) = make_plugin(original);
    plugin.state.selection.select_only("a".into());
    plugin.state.rename_node_id("renamed".into());
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    assert_eq!(saved["nodes"][0]["id"], "renamed");
    assert_eq!(saved["nodes"][0]["custom"]["nested"], true);
    assert_eq!(saved["extensions"]["retained"], serde_json::json!([1, 2]));
    assert_eq!(saved["edges"][0]["fromNode"], "renamed");
    assert_eq!(saved["edges"][0]["toNode"], "renamed");
    assert_eq!(saved["edges"][0]["fromEnd"], "none");
    assert_eq!(saved["edges"][0]["toEnd"], "arrow");
    assert_eq!(saved["edges"][0]["custom"], serde_json::json!(["keep"]));
    assert_eq!(plugin.state.undo_stack.len(), 1);
    plugin.state.undo()?;
    let undone: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    assert_eq!(undone["nodes"][0]["id"], "a");
    assert_eq!(undone["nodes"][0]["text"], "Original");
    assert_eq!(undone["nodes"][0]["title"], "Original title");
    assert_eq!(undone["nodes"][0]["custom"], saved["nodes"][0]["custom"]);
    assert_eq!(undone["extensions"], saved["extensions"]);
    assert_eq!(undone["edges"][0]["fromNode"], "a");
    assert_eq!(undone["edges"][0]["toNode"], "a");
    assert_eq!(undone["edges"][0]["toEnd"], "arrow");
    assert_eq!(undone["edges"][0]["custom"], saved["edges"][0]["custom"]);
    plugin.state.redo()?;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path)?)?,
        saved
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn canvas_eager_saves_preserve_private_modes_and_leave_readonly_files_untouched()
-> anyhow::Result<()> {
    use ratatui::layout::Rect;
    use std::os::unix::fs::PermissionsExt;
    let (mut plugin, path) = make_plugin("{\"nodes\":[],\"edges\":[]}");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let mut app = test_app();
    plugin.overlay_handle_event(key('t'), &mut app, Rect::new(0, 0, 80, 24))?;
    assert_eq!(
        std::fs::metadata(&path)?.permissions().mode() & 0o777,
        0o600
    );
    let saved = std::fs::read(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400))?;
    plugin.overlay_handle_event(key('t'), &mut app, Rect::new(0, 0, 80, 24))?;
    assert_eq!(std::fs::read(&path)?, saved);
    assert!(app.status.contains("read-only"));
    assert_eq!(plugin.state.data.nodes.len(), 2);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

fn esc() -> crossterm::event::Event {
    crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Esc,
        crossterm::event::KeyModifiers::NONE,
    ))
}

fn test_app() -> clin::app::App {
    let dir = temp_root();
    let notes_dir = dir.join("notes");
    let config_dir = dir.join(".clin");
    std::fs::create_dir_all(&notes_dir).expect("e2e fixture");
    std::fs::create_dir_all(&config_dir).expect("e2e fixture");
    let storage = clin::storage::Storage {
        data_dir: dir.join("data"),
        config_dir,
        notes_dir,
        templates_dir: dir.join("templates"),
        skip_dir_patterns: Vec::new(),
        frontmatter_policy: clin::frontmatter::WritePolicy::default(),
    };
    clin::app::App::new(storage).expect("e2e fixture")
}

const AREA: ratatui::layout::Rect = ratatui::layout::Rect {
    x: 0,
    y: 0,
    width: 160,
    height: 40,
};

#[test]
fn rename_hints_follow_host_bindings_and_ignore_main_footer_style() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};
    let (mut plugin, _) = make_plugin(r#"{"nodes":[],"edges":[]}"#);
    let mut app = test_app();
    plugin.keybinds.canvas.insert(
        CanvasAction::RenameConfirm,
        vec![clin::keybinds::KeyCombo::simple(KeyCode::F(7))],
    );
    plugin.keybinds.canvas.insert(
        CanvasAction::RenameCancel,
        vec![clin::keybinds::KeyCombo::simple(KeyCode::F(8))],
    );
    for background in [
        clin::config::Background::Solid,
        clin::config::Background::Transparent,
    ] {
        app.config.ui.background = background;
        for hint_style in clin::config::HintBarStyle::ALL {
            app.config.ui.hint_bar_style = hint_style;
            app.app_theme =
                clin::app_theme::AppThemeColors::from_config(&app.config.ui, &mut Vec::new());
            plugin.state.rename_popup = Some(ratatui_textarea::TextArea::default());
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            terminal
                .draw(|frame| plugin.overlay_render(frame, frame.area(), &mut app))
                .expect("render the rename popup with the remapped hints");
            let text = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(
                text.contains("RENAME NODE")
                    && text.contains("F7 confirm")
                    && text.contains("F8 cancel"),
                "{text}"
            );
            assert_eq!(text.matches("confirm").count(), 1);
            assert!(!text.contains("Enter"));
            plugin
                .overlay_handle_event(
                    Event::Key(KeyEvent::new(KeyCode::F(8), KeyModifiers::NONE)),
                    &mut app,
                    ratatui::layout::Rect::new(0, 0, 80, 24),
                )
                .expect("cancel the rename popup with the remapped binding");
            assert!(plugin.state.rename_popup.is_none());
        }
    }
}

#[test]
fn zoom_key_dispatches_to_lib_apply_action() {
    let (mut plugin, _) = make_plugin(r#"{"nodes":[],"edges":[]}"#);
    let mut app = test_app();
    let z0 = plugin.state.zoom;

    let _ = plugin
        .overlay_handle_event(key('u'), &mut app, AREA)
        .expect("e2e fixture");
    let z1 = plugin.state.zoom;
    assert!(z1 > z0, "u must zoom in: {z0} -> {z1}");

    // Unbound '-' must not zoom.
    let _ = plugin
        .overlay_handle_event(key('-'), &mut app, AREA)
        .expect("e2e fixture");
    assert_eq!(plugin.state.zoom, z1, "unbound '-' must not zoom");
}

#[test]
fn quit_cancels_connection_then_exits() {
    let (mut plugin, _) = make_plugin(
        r#"{"nodes":[{"type":"text","id":"a","x":0,"y":0,"width":10,"height":10,"text":"A"},
                    {"type":"text","id":"b","x":50,"y":0,"width":10,"height":10,"text":"B"}],
           "edges":[]}"#,
    );
    let mut app = test_app();

    plugin.state.selection.select_only("a".into());
    plugin.state.start_connection();
    assert!(plugin.state.connection_source_id.is_some());

    // First Quit: connection-mode fallback cancels the pending connection.
    let res = plugin
        .overlay_handle_event(esc(), &mut app, AREA)
        .expect("e2e fixture");
    assert!(matches!(res, clin::overlay::OverlayResult::Continue));
    assert!(
        plugin.state.connection_source_id.is_none(),
        "first Esc must cancel the pending connection"
    );

    // Second Quit: actually exits (and never saves-on-exit; eager saves only).
    let res = plugin
        .overlay_handle_event(esc(), &mut app, AREA)
        .expect("e2e fixture");
    assert!(matches!(res, clin::overlay::OverlayResult::Exit));
}

#[test]
fn add_text_node_saves_eagerly() {
    let (mut plugin, path) = make_plugin(r#"{"nodes":[],"edges":[]}"#);
    let mut app = test_app();

    let res = plugin
        .overlay_handle_event(key('t'), &mut app, AREA)
        .expect("e2e fixture");
    assert!(matches!(res, clin::overlay::OverlayResult::Continue));

    let on_disk = std::fs::read_to_string(&path).expect("e2e fixture");
    let parsed: serde_json::Value = serde_json::from_str(&on_disk).expect("e2e fixture");
    let nodes = parsed["nodes"].as_array().expect("nodes array");
    assert_eq!(nodes.len(), 1, "AddTextNode must save eagerly: {on_disk}");
}

#[test]
fn ocr_insert_file_node_renders() {
    let (mut plugin, _) = make_plugin(r#"{"nodes":[],"edges":[]}"#);
    let mut app = test_app();

    plugin
        .state
        .data
        .nodes
        .push(pinstar::data::CanvasNode::File(pinstar::data::FileNode {
            id: "img1".into(),
            x: -20.0,
            y: -10.0,
            width: 200.0,
            height: 100.0,
            file: "pics/shot.png".into(),
            subpath: None,
            title: Some("shot".into()),
            color: None,
        }));
    plugin.state.fit_to_view(AREA);

    let backend = ratatui::backend::TestBackend::new(80, 24);
    let mut terminal = ratatui::Terminal::new(backend).expect("e2e fixture");
    terminal
        .draw(|frame| {
            plugin.overlay_render(frame, frame.area(), &mut app);
        })
        .expect("render with image FileNode must not panic");
}

#[test]
fn canvas_copy_paste_and_duplicate_keybinds_and_context_menu_save_eagerly() -> anyhow::Result<()> {
    let (path, storage) = temp_canvas(
        r#"{"nodes":[{"type":"text","id":"a","x":10,"y":20,"width":200,"height":100,"text":"A"},
                     {"type":"text","id":"b","x":260,"y":20,"width":200,"height":100,"text":"B"}],
            "edges":[{"id":"e1","fromNode":"a","toNode":"b"}]}"#,
    );
    let mut plugin = PinstarPlugin::new(
        &path,
        &clin::config::ClinConfig::default(),
        Keybinds::default(),
        clin::keybinds::KeyMatcher::new(),
        None,
        &storage.data_dir,
    )?;
    let mut app = test_app();

    // Empty selection/clipboard report helpful statuses without mutating canvas.
    plugin.overlay_handle_event(key('y'), &mut app, AREA)?;
    assert_eq!(app.status, "Select a node first to copy");
    plugin.overlay_handle_event(key('v'), &mut app, AREA)?;
    assert_eq!(app.status, "Nothing to paste");
    plugin.overlay_handle_event(key('u'), &mut app, AREA)?;
    assert_eq!(app.status, "Select a node first to duplicate");

    // Multi-select both connected nodes, copy ('y'), and paste ('v') via keybinds.
    let mut extra = std::collections::HashSet::new();
    extra.insert("b".into());
    plugin.state.selection.replace_set(extra, Some("a".into()));

    plugin.overlay_handle_event(key('y'), &mut app, AREA)?;
    assert_eq!(app.status, "Copied selection");
    assert!(plugin.state.has_clipboard());

    plugin.overlay_handle_event(key('v'), &mut app, AREA)?;
    assert_eq!(app.status, "Pasted selection");
    assert_eq!(plugin.state.data.nodes.len(), 4);
    assert_eq!(plugin.state.data.edges.len(), 2);

    // Duplicate ('u') clones current selection eagerly onto disk.
    plugin.overlay_handle_event(key('u'), &mut app, AREA)?;
    assert_eq!(plugin.state.data.nodes.len(), 6);
    assert_eq!(plugin.state.data.edges.len(), 3);

    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    assert_eq!(saved["nodes"].as_array().expect("nodes").len(), 6);
    assert_eq!(saved["edges"].as_array().expect("edges").len(), 3);

    // Empty-space context menu exposes Paste ('v') and places clipboard at menu cursor.
    plugin.state.selection.clear();
    plugin.state.open_context_menu(10, 10, 500.0, 600.0);
    assert!(
        plugin
            .state
            .context_menu
            .as_ref()
            .expect("canvas menu")
            .items
            .iter()
            .any(|item| item.label == "Paste")
    );
    plugin.overlay_handle_event(key('v'), &mut app, AREA)?;
    assert_eq!(plugin.state.data.nodes.len(), 8);
    assert_eq!(plugin.state.data.edges.len(), 4);

    // Single-step undo removes the context-menu paste cleanly.
    plugin.state.undo()?;
    assert_eq!(plugin.state.data.nodes.len(), 6);
    assert_eq!(plugin.state.data.edges.len(), 3);
    Ok(())
}
