//! Session lifecycle: signal registration, background worker spawn,
//! and orderly recovery flush on exit. Separated from the terminal event
//! loop so GUI hosts can reuse startup/shutdown without a terminal.

use crate::app::App;
use anyhow::Result;
use std::sync::atomic::Ordering;

pub struct SessionGuard {
    pub watcher: Option<notify::RecommendedWatcher>,
}

pub(crate) fn init_storage() -> (Result<crate::storage::Storage>, Vec<String>) {
    let (config_res, mut warnings) = crate::config::load();
    let config = match config_res {
        Ok(config) => config,
        Err(error) => {
            warnings.push(format!(
                "Config error: {error}. Falling back to default configuration."
            ));
            crate::config::ClinConfig::default()
        }
    };
    let (result, init_warnings) = crate::storage::Storage::init_with_config(&config, is_drawing);
    warnings.extend(init_warnings);
    (result, warnings)
}

pub(crate) fn is_drawing(value: serde_json::Value) -> bool {
    serde_json::from_value::<::draw::state::DrawData>(value).is_ok()
}

/// = launch_tui body minus run_tui_session: first_run check, Storage::init,
/// App::new_deferred, init/startup warning messages, setup view, open_note_by_title.
pub fn bootstrap_app(open_title: Option<String>, force_setup: bool) -> Result<App> {
    let first_run = crate::config::ClinConfig::config_path()
        .map(|p| !p.exists())
        .unwrap_or(false);
    let (storage_res, init_warnings) = crate::session::init_storage();
    let (storage, startup_err) = match storage_res {
        Ok(s) => (s, None),
        Err(e) => (crate::storage::Storage::new_fallback(), Some(e.to_string())),
    };
    // Explicit title lookup needs a complete catalog before entering the event loop.
    let mut app = if open_title.is_some() {
        App::new(storage)?
    } else {
        App::new_deferred(storage)?
    };
    for w in init_warnings {
        app.messages
            .push(w, crate::app::messages::MessageSeverity::Warning);
    }
    if let Some(err) = startup_err {
        let msg =
            format!("Storage initialization failed: {err}. The app may not function correctly.");
        app.messages
            .push(msg, crate::app::messages::MessageSeverity::Fatal);
    }
    if first_run || force_setup {
        app.open_setup_view();
    }
    if let Some(title) = open_title
        && !app.open_note_by_title(&title)
    {
        anyhow::bail!("No note found with title: {title}");
    }
    Ok(app)
}

/// = cleanup_orphaned_temp_files, signal registration (SIGINT/SIGTERM/SIGHUP/SIGQUIT
/// → SHOULD_EXIT/FORCE_QUIT atomics), recovery flushing, image decode worker spawn,
/// fs watcher init. Sets app.image_decode_tx/rx, app.fs_event_rx, app.fs_overflow.
pub fn start_session(app: &mut App) -> SessionGuard {
    crate::fsutil::cleanup_orphaned_temp_files();
    app.list.image_cache.set_limit(app.config.image.cache_size);
    app.editor
        .image_cache
        .set_limit(app.config.image.cache_size);

    ensure_signal_handlers();

    // Recovery writes are started lazily when an editor first queues a draft.

    // Spawn the background image decode worker (only when the feature is enabled).
    if app.config.features.images.is_enabled() {
        let (decode_tx, decode_rx) = crate::image_render::worker::spawn();
        app.image_decode_tx = Some(decode_tx);
        app.image_decode_rx = Some(decode_rx);
    }

    start_watcher(app)
}

fn ensure_signal_handlers() {
    static SIGNALS: std::sync::Once = std::sync::Once::new();
    SIGNALS.call_once(register_signals);
}

fn register_signals() {
    let register_signal = |sig: std::os::raw::c_int| {
        let _ = unsafe {
            signal_hook::low_level::register(sig, || {
                crate::SHOULD_EXIT.store(true, Ordering::Release);
                if crate::SIGNAL_COUNT.fetch_add(1, Ordering::SeqCst) >= 1 {
                    crate::FORCE_QUIT.store(true, Ordering::Release);
                }
            })
        };
    };
    register_signal(signal_hook::consts::SIGINT);
    register_signal(signal_hook::consts::SIGTERM);
    #[cfg(unix)]
    {
        register_signal(signal_hook::consts::SIGHUP);
        register_signal(signal_hook::consts::SIGQUIT);
    }
}

fn start_watcher(app: &mut App) -> SessionGuard {
    let watcher = if app.config.core.auto_refresh {
        match clin_core::watcher::watch(&app.storage.notes_dir) {
            Ok(watch) => {
                app.fs_event_rx = Some(watch.events);
                app.fs_overflow = watch.overflow;
                Some(watch.watcher)
            }
            Err(error) => {
                app.messages.push(
                    format!("Auto-refresh disabled: {error:#}"),
                    crate::app::messages::MessageSeverity::Warning,
                );
                None
            }
        }
    } else {
        None
    };
    SessionGuard { watcher }
}

/// Stop session resources; editor persistence is flushed before returning.
pub fn finish_session(app: &mut App, guard: SessionGuard) -> Result<()> {
    drop(guard);
    app.search_query_generation.fetch_add(1, Ordering::SeqCst);
    let flushed = app.flush_drafts();
    clin_core::catalog::shutdown(
        &app.catalog_generation,
        &app.catalog_event_rx,
        &app.catalog_cmd_tx,
    );
    flushed?;
    app.list.image_cache.clear();
    app.editor.image_cache.clear();
    app.editor.image_decode_tx = None;
    app.image_decode_tx = None;
    app.image_decode_rx = None;
    Ok(())
}

pub fn finish_session_for_rebootstrap(app: &mut App, guard: SessionGuard) -> Result<()> {
    finish_session(app, guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_sessions_keep_first_signal_graceful() {
        const CHILD: &str = "CLIN_SIGNAL_LIFETIME_TEST";
        if std::env::var_os(CHILD).is_none() {
            assert!(
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "session::tests::repeated_sessions_keep_first_signal_graceful"
                    ])
                    .env(CHILD, "1")
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        for _ in 0..100 {
            ensure_signal_handlers();
        }
        signal_hook::low_level::raise(signal_hook::consts::SIGTERM).unwrap();
        assert_eq!(crate::SIGNAL_COUNT.load(Ordering::SeqCst), 1);
        assert!(crate::SHOULD_EXIT.load(Ordering::Acquire));
        assert!(!crate::FORCE_QUIT.load(Ordering::Acquire));
        signal_hook::low_level::raise(signal_hook::consts::SIGTERM).unwrap();
        assert!(crate::FORCE_QUIT.load(Ordering::Acquire));
    }
}
