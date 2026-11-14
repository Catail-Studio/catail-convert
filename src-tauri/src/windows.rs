//! The studio window, the floating cat box, and the tray icon.

use std::sync::Mutex;

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const MAIN: &str = "main";
pub const DROPZONE: &str = "dropzone";
const TRAY_ID: &str = "tray";
const MENU_BOX: &str = "box";
const MENU_STUDIO: &str = "studio";
const MENU_QUIT: &str = "quit";

/// The cat box's size in logical pixels; the page lays itself out inside.
const BOX_SIZE: (f64, f64) = (260.0, 320.0);
const BOX_MARGIN: f64 = 12.0;

/// The interface language the tray speaks ("tr" or "en"); the window tells us.
pub struct Language(pub Mutex<String>);

fn t(app: &AppHandle<impl Runtime>, key: &str) -> &'static str {
    let lang = app
        .try_state::<Language>()
        .map(|l| l.0.lock().unwrap_or_else(|p| p.into_inner()).clone())
        .unwrap_or_else(|| "tr".into());
    let en = lang == "en";
    match (key, en) {
        ("box", false) => "Kedi kutusu",
        ("box", true) => "Cat box",
        ("studio", false) => "Catail Convert'i aç",
        ("studio", true) => "Open Catail Convert",
        ("quit", false) => "Çıkış",
        ("quit", true) => "Quit",
        ("tooltip", false) => "Catail Convert · Alt+C: kedi kutusu",
        ("tooltip", true) => "Catail Convert · Alt+C: cat box",
        _ => "",
    }
}

fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let cat_box = MenuItem::with_id(app, MENU_BOX, t(app, "box"), true, Some("Alt+C"))?;
    let studio = MenuItem::with_id(app, MENU_STUDIO, t(app, "studio"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, t(app, "quit"), true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    Menu::with_items(app, &[&cat_box, &studio, &separator, &quit])
}

pub fn build_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let menu = menu(app)?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(t(app, "tooltip"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_dropzone(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Puts the tray menu into the current language.
pub fn retitle_tray<R: Runtime>(app: &AppHandle<R>) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(menu) = menu(app) {
            let _ = tray.set_menu(Some(menu));
        }
        let _ = tray.set_tooltip(Some(t(app, "tooltip")));
    }
}

fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match event.id().as_ref() {
        MENU_BOX => toggle_dropzone(app),
        MENU_STUDIO => show_main(app),
        MENU_QUIT => app.exit(0),
        _ => {}
    }
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The studio window with these files added to its list.
pub fn send_to_main<R: Runtime>(app: &AppHandle<R>, paths: Vec<String>) {
    show_main(app);
    if !paths.is_empty() {
        let _ = app.emit_to(MAIN, "convert://add-paths", paths);
    }
}

/// The cat box sits in the bottom-right corner of the main screen's work area.
fn create_dropzone<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<WebviewWindow<R>> {
    let mut builder = WebviewWindowBuilder::new(app, DROPZONE, WebviewUrl::App("index.html".into()))
        .title("Catail Convert")
        .inner_size(BOX_SIZE.0, BOX_SIZE.1)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .decorations(false)
        .transparent(true)
        .background_color(Color(0, 0, 0, 0))
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        // Created visible: a webview that starts hidden doesn't take file drops.
        .visible(true)
        .focused(true);
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        let x = area.position.x as f64 + area.size.width as f64 - (BOX_SIZE.0 + BOX_MARGIN) * scale;
        let y = area.position.y as f64 + area.size.height as f64 - (BOX_SIZE.1 + BOX_MARGIN) * scale;
        builder = builder.position(x / scale, y / scale);
    }
    builder.build()
}

/// Catail's "Dönüştür": the cat box opens with these files and its format bubbles.
pub fn open_box<R: Runtime>(app: &AppHandle<R>, paths: Vec<String>) {
    if let Some(state) = app.try_state::<crate::commands::AppState>() {
        state.box_files.lock().unwrap_or_else(|p| p.into_inner()).extend(paths);
    }
    match app.get_webview_window(DROPZONE) {
        Some(window) => {
            let _ = window.show();
            let _ = window.set_focus();
            let _ = app.emit_to(DROPZONE, "convert://box-files", ());
        }
        // A new box asks for its files once its page has loaded.
        None => {
            let _ = create_dropzone(app);
        }
    }
}

pub fn toggle_dropzone<R: Runtime>(app: &AppHandle<R>) {
    match app.get_webview_window(DROPZONE) {
        Some(window) => {
            if window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false) {
                let _ = window.hide();
            } else {
                let _ = window.show();
                let _ = window.set_focus();
                let _ = app.emit_to(DROPZONE, "convert://box-shown", ());
            }
        }
        None => {
            let _ = create_dropzone(app);
        }
    }
}

pub fn hide_dropzone<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(DROPZONE) {
        let _ = window.hide();
    }
}
