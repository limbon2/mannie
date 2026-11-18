//! The Mannie desktop app's library: the composition root of the master
//! (ADR-0008, ADR-0035).
//!
//! It starts logging, opens the store, starts the runtime, registers the IPC
//! commands with tauri-specta (ADR-0007) and one inlined Tauri plugin for each
//! plugin, whose calls go to the host's dispatch (ADR-0034, decision 8), and
//! creates the main window with the security baseline of ADR-0004. The logic
//! lives in the library crates; this crate wires them together and turns
//! their results into IPC responses.
//!
//! The binary in `apps/desktop/src-tauri` calls [`run`] with Tauri's context,
//! which its build script compiles, and with the plugins that `task gen`
//! found in `plugins/` (ADR-0035, decisions 3 and 4), so this crate names no
//! plugin.

mod browser;
mod commands;
mod credentials;
mod export;
mod file_dialog;
mod file_links;
mod folder_dialog;
mod graphics;
mod ipc;
mod links;
mod notifications;
mod plugin_ipc;
mod self_management;
mod state;
mod updates;
mod window;

use std::sync::{Arc, OnceLock};

use mannie_plugin_sdk::plugin::PluginEntry;
use tauri::{Context, Manager, Wry};

pub use ipc::{BindingsError, export_bindings};

use crate::state::Core;

/// Runs the app with Tauri's `context` and the bundled `plugins` until the
/// owner quits it, then shuts the core down: active replies become
/// interrupted, and the store closes. An update that the owner chose
/// installs afterwards, and the log closes last (ADR-0063, decisions 10 and
/// 11).
pub fn run(context: Context<Wry>, plugins: Vec<PluginEntry>) -> anyhow::Result<()> {
    // CI and native tests can rebuild the same executable. Refuse a validation
    // build with the normal bundle ID before startup opens any owner data.
    #[cfg(feature = "validation")]
    check_validation_identifier(&context.config().identifier)?;
    let commands = ipc::runtime_builder();
    // Debug builds keep the core's bindings in the source tree current
    // (ADR-0007); `task gen` writes the plugins' bindings and already writes
    // the validation bindings before `task e2e:build`, so validation builds do
    // not rewrite the source tree on every test launch.
    #[cfg(all(debug_assertions, not(feature = "validation")))]
    export_bindings(&ipc::source_bindings_directory())?;

    // The core outlives the event loop, so that quitting can shut it down
    // after the window is gone.
    let started: Arc<OnceLock<Core>> = Arc::default();
    let setup_core = Arc::clone(&started);
    let mut builder = tauri::Builder::default()
        .manage(export::Exports::default())
        // Registered first: a second start of Mannie hands over to the running
        // app before anything else happens.
        .plugin(tauri_plugin_single_instance::init(
            |app, _arguments, _working_directory| {
                window::show_main(app);
            },
        ))
        // Registered for its configuration and its state only. No capability
        // grants its commands, so the webview reaches updates through the
        // core's own commands (ADR-0063, decision 2).
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Registered without a capability so the webview cannot post desktop
        // notifications directly (ADR-0004; ADR-0074, decision 2).
        .plugin(tauri_plugin_notification::init());
    for plugin in plugin_ipc::tauri_plugins(&plugins) {
        builder = builder.plugin(plugin);
    }
    let app = builder
        .invoke_handler(commands.invoke_handler())
        .setup(move |app| {
            let core = state::start(app, plugins);
            if setup_core.set(core.clone()).is_err() {
                tracing::error!("the core started twice");
            }
            app.manage(core);
            notifications::register_action_handler(app);
            window::create_main(app)?;
            Ok(())
        })
        .build(context)?;
    // Taken before the event loop takes the app: Mannie starts again after an
    // install with the arguments that it was started with.
    let env = app.env();
    let exit_code = app.run_return(|app, event| {
        if let tauri::RunEvent::ExitRequested { code, .. } = event {
            // WGL must release its device context while the parent HWND and
            // its UI thread still exist. The remaining shutdown runs later.
            if let Some(core) = app.try_state::<Core>() {
                core.close_graphics();
            }
            tracing::info!(?code, "the event loop ends");
        }
    });
    if let Some(core) = started.get() {
        tauri::async_runtime::block_on(core.shutdown());
        updates::install_chosen(core, &env);
        core.close_log();
    }
    if exit_code != 0 {
        anyhow::bail!("the event loop ended with code {exit_code}");
    }
    Ok(())
}

#[cfg(feature = "validation")]
fn check_validation_identifier(identifier: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        identifier == "io.github.limbon2.mannie.validation",
        "a validation build requires the validation bundle identifier; rebuild it with tauri.validation.conf.json"
    );
    Ok(())
}

#[cfg(all(test, feature = "validation"))]
mod validation_tests {
    #[test]
    fn validation_builds_refuse_the_owners_bundle_before_startup() {
        assert!(super::check_validation_identifier("io.github.limbon2.mannie").is_err());
        super::check_validation_identifier("io.github.limbon2.mannie.validation").unwrap();
    }
}
