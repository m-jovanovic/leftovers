//! The Leftovers window and tray icon. All scanning happens in the `leftovers`
//! command-line tool; this only runs it and shows what it says.

mod scanner;
mod settings;
mod tray;
mod window;

use std::sync::Arc;

use scanner::Scanner;
use serde_json::Value;
use settings::{Settings, Store};
use tauri::{Manager, RunEvent, State, async_runtime::spawn_blocking};

#[tauri::command]
async fn scan(store: State<'_, Arc<Store>>, scanner: State<'_, Arc<Scanner>>) -> Answer<Value> {
    let (store, scanner) = (Arc::clone(&store), Arc::clone(&scanner));
    off_the_main_thread(move || scanner.scan(&store.load()?)).await
}

#[tauri::command]
async fn get_settings(store: State<'_, Arc<Store>>) -> Answer<Settings> {
    let store = Arc::clone(&store);
    off_the_main_thread(move || store.load()).await
}

#[tauri::command]
async fn save_settings(store: State<'_, Arc<Store>>, settings: Value) -> Answer<()> {
    let store = Arc::clone(&store);
    off_the_main_thread(move || store.save(settings).map(drop)).await
}

/// Errors are plain sentences that the page shows as they are.
type Answer<T> = Result<T, String>;

async fn off_the_main_thread<T: Send + 'static>(
    work: impl FnOnce() -> Answer<T> + Send + 'static,
) -> Answer<T> {
    spawn_blocking(work).await.map_err(|error| format!("Something went wrong: {error}."))?
}

pub fn run() {
    let app = tauri::Builder::default()
        // First, so that a second launch stops before it does anything else.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| window::show(app)))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![scan, get_settings, save_settings])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            app.manage(Arc::new(Store::new(app.path().app_config_dir()?)));
            app.manage(Arc::new(Scanner::beside_app()?));
            tray::create(app.handle());
            window::create(app.handle())?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Leftovers could not start");

    app.run(|app, event| match event {
        RunEvent::Exit => app.state::<Arc<Scanner>>().stop(),
        // Opened again from Finder, Spotlight or Launchpad.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => window::show(app),
        _ => {}
    });
}
