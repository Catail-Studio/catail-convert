//! Catail Convert: converts files on this computer, never on a server.

mod commands;
pub mod converters;
pub mod models;
mod windows;

use std::sync::Mutex;

use tauri::WindowEvent;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use commands::AppState;

/// The default shortcut for the floating cat box.
const BOX_SHORTCUT: &str = "alt+c";

/// File paths among the command-line arguments (files dropped onto the .exe, "Open with").
fn file_args(args: &[String]) -> Vec<String> {
    args.iter()
        .skip(1)
        .filter(|a| !a.starts_with('-') && std::path::Path::new(a).exists())
        .cloned()
        .collect()
}

pub fn run() {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    let state = AppState::default();
    *state.startup_files.lock().unwrap_or_else(|p| p.into_inner()) = file_args(&args);

    tauri::Builder::default()
        // First, so a second launch hands its files over and exits before anything else.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            windows::send_to_main(app, file_args(&args));
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .manage(windows::Language(Mutex::new("tr".into())))
        .setup(|app| {
            windows::build_tray(app.handle())?;
            // Alt+C may belong to another app already; the tray still opens the box then.
            let _ = app.global_shortcut().on_shortcut(BOX_SHORTCUT, |app, _shortcut, event| {
                if event.state == ShortcutState::Pressed {
                    windows::toggle_dropzone(app);
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the studio keeps the app in the tray, with the cat box at hand.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if matches!(window.label(), windows::MAIN | windows::DROPZONE) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::analyze_files,
            commands::start_batch_conversion,
            commands::cancel_conversion,
            commands::check_or_install_ffmpeg,
            commands::ffmpeg_status,
            commands::paste_from_clipboard,
            commands::copy_output_to_clipboard,
            commands::reveal_in_folder,
            commands::pack_outputs,
            commands::read_avif,
            commands::stage_bytes,
            commands::take_startup_files,
            commands::set_language,
            commands::show_main,
            commands::hide_dropzone,
            commands::toggle_dropzone,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Catail Convert")
        .run(|_app, event| {
            // Clear what Ctrl+V and AVIF decoding left in the temp folder.
            if let tauri::RunEvent::Exit = event {
                let _ = std::fs::remove_dir_all(converters::staging_dir());
            }
        });
}
