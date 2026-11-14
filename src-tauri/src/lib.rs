//! Catail Convert: converts files on this computer, never on a server.

mod bridge;
mod commands;
pub mod converters;
pub mod models;
mod windows;

use std::sync::Mutex;

use tauri::{Manager, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use commands::AppState;

/// The default shortcut for the floating cat box.
const BOX_SHORTCUT: &str = "alt+c";

/// File paths among the command-line arguments (files dropped onto the .exe, "Open with",
/// Catail's hand-overs).
fn file_args(args: &[String]) -> Vec<String> {
    args.iter()
        .skip(1)
        .filter(|a| !a.starts_with('-') && std::path::Path::new(a).exists())
        .cloned()
        .collect()
}

/// Where a launch wants its files: the cat box (`--box`, Catail's capture toolbar) or the
/// studio window (`--studio`, Catail's queue panel, and plain "Open with").
#[derive(Debug, PartialEq)]
enum Launch {
    Box(Vec<String>),
    Studio(Vec<String>),
}

fn parse_launch(args: &[String]) -> Launch {
    if args.iter().any(|a| a == bridge::ARG_BOX) {
        Launch::Box(file_args(args))
    } else {
        Launch::Studio(file_args(args))
    }
}

fn hand_over(app: &tauri::AppHandle, launch: Launch) {
    let app = app.clone();
    // Off the main thread: building a webview window there can deadlock WebView2.
    tauri::async_runtime::spawn(async move {
        match launch {
            Launch::Box(paths) => windows::open_box(&app, paths),
            Launch::Studio(paths) => windows::send_to_main(&app, paths),
        }
    });
}

pub fn run() {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    let state = AppState::default();
    let launch = parse_launch(&args);
    // Held while the app runs: Catail reads it as "Convert is up" (bridge.rs).
    let _studio_lock = bridge::hold_lock(bridge::CONVERT);

    tauri::Builder::default()
        // First, so a second launch hands its files over and exits before anything else.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            hand_over(app, parse_launch(&args));
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .manage(windows::Language(Mutex::new("tr".into())))
        .setup(move |app| {
            windows::build_tray(app.handle())?;
            commands::announce(app.handle(), None, None);
            match launch {
                // Started by Catail's "Dönüştür": only the cat box shows.
                Launch::Box(paths) => hand_over(app.handle(), Launch::Box(paths)),
                Launch::Studio(paths) => {
                    *app.state::<AppState>().startup_files.lock().unwrap_or_else(|p| p.into_inner()) = paths;
                    windows::show_main(app.handle());
                }
            }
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
            commands::studio_sync,
            commands::catail_peer,
            commands::send_to_catail,
            commands::take_box_files,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hand_over_arguments() {
        let exe = "convert.exe".to_string();
        let file = std::env::current_exe().unwrap().display().to_string();
        assert_eq!(parse_launch(&[exe.clone(), "--box".into(), file.clone()]), Launch::Box(vec![file.clone()]));
        assert_eq!(parse_launch(&[exe.clone(), "--studio".into(), file.clone()]), Launch::Studio(vec![file.clone()]));
        assert_eq!(parse_launch(&[exe.clone(), file.clone()]), Launch::Studio(vec![file]));
        assert_eq!(parse_launch(&[exe, "--box".into(), "C:/missing.png".into()]), Launch::Box(vec![]));
    }
}
