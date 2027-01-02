use tauri::Manager;
#[cfg(desktop)]
use tauri_plugin_window_state::StateFlags;

mod accounts;
mod environment;
mod fava;
mod import;
mod importers;
mod ledger;
mod lifecycle;
mod model;
mod openings;
mod pdf;
mod project;
mod scaffold;
mod suggest;
mod terminal;

/// What is remembered about each window. Not the plugin's `VISIBLE`: windows are created hidden,
/// and one saved as hidden would never show again.
#[cfg(desktop)]
const WINDOW_STATE: StateFlags = StateFlags::SIZE
    .union(StateFlags::POSITION)
    .union(StateFlags::MAXIMIZED);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Must be the first plugin. A second launch hands its project path to this window.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
        use tauri::Emitter;
        if let Some(path) = lifecycle::project_arg(&argv) {
            // A relative path is relative to the second launch's cwd, not ours.
            let _ = app.emit("open-project", std::path::Path::new(&cwd).join(path));
        }
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }));
    // Not in `setup`, which runs after the main window is created and so would miss it.
    #[cfg(desktop)]
    let builder = builder.plugin(
        tauri_plugin_window_state::Builder::new()
            .with_state_flags(WINDOW_STATE)
            .build(),
    );
    builder
        .manage(fava::Processes::default())
        .on_window_event(fava::on_window_event)
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            // The updater crate is desktop-only (see Cargo.toml)
            #[cfg(desktop)]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            // Created hidden, so that it doesn't jump to its remembered place.
            if let Some(window) = app.get_webview_window("main") {
                window.show()?;
                window.set_focus()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            scaffold::create_project,
            scaffold::project_folder,
            scaffold::importer_fields,
            project::load_rules,
            project::load_imports,
            project::remove_rule,
            lifecycle::open_project,
            lifecycle::startup_project,
            lifecycle::close_project,
            lifecycle::recent_projects,
            lifecycle::remove_recent_project,
            import::inspect_statements,
            import::prepare_import,
            import::picked_transfers,
            import::commit_import,
            accounts::load_ledger,
            accounts::valid_account,
            accounts::add_account,
            accounts::update_account,
            suggest::suggestion_status,
            suggest::download_model,
            suggest::suggest,
            suggest::suggest_category,
            terminal::open_terminal,
            fava::fava_installed,
            fava::install_fava,
            fava::open_fava,
            fava::close_fava,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                fava::stop_all(app);
            }
        });
}
