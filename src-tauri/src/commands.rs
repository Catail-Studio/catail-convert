//! What the window can ask of Rust.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager};

use crate::converters::{self, archive_conv, data_conv, media_conv, Context, OutputPlan};
use crate::bridge::{self, Presence};
use crate::models::{BatchSummary, ConversionJob, FileMetadata, GlobalConversionOptions};
use crate::windows;

#[derive(Default)]
pub struct AppState {
    /// Paths the app was started with ("Open with", drag onto the .exe).
    pub startup_files: Mutex<Vec<String>>,
    /// One flag per running batch; "cancel" raises them all.
    cancels: Mutex<Vec<Arc<AtomicBool>>>,
    installing: AtomicBool,
    /// Files Catail handed to the cat box, waiting for it to take them.
    pub box_files: Mutex<Vec<String>>,
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

/// Results of Ctrl+V content go to Downloads\Catail Convert unless a folder is chosen.
fn fallback_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .download_dir()
        .or_else(|_| app.path().document_dir())
        .map(|d| d.join("Catail Convert"))
        .unwrap_or_else(|_| converters::staging_dir().join("out"))
}

#[tauri::command]
pub async fn analyze_files(paths: Vec<String>) -> Result<Vec<FileMetadata>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .iter()
            .map(|p| converters::analyze(Path::new(p)))
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn start_batch_conversion(
    app: AppHandle,
    jobs: Vec<ConversionJob>,
    options: GlobalConversionOptions,
) -> Result<BatchSummary, String> {
    let ffmpeg = media_conv::locate(&data_dir(&app)?);
    let cancel = Arc::new(AtomicBool::new(false));
    let state = app.state::<AppState>();
    state
        .cancels
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(Arc::clone(&cancel));
    let fallback = fallback_dir(&app);
    let emitter = app.clone();
    let flag = Arc::clone(&cancel);
    let summary = tauri::async_runtime::spawn_blocking(move || {
        let ctx = Context {
            opts: &options,
            ffmpeg,
            fallback_dir: fallback,
            cancel: flag,
        };
        converters::run_batch(jobs, &ctx, &|payload| {
            let _ = emitter.emit("conversion://progress", payload);
        })
    })
    .await
    .map_err(|e| e.to_string());
    state
        .cancels
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|c| !Arc::ptr_eq(c, &cancel));
    summary
}

#[tauri::command]
pub fn cancel_conversion(state: tauri::State<AppState>) {
    for flag in state.cancels.lock().unwrap_or_else(|p| p.into_inner()).iter() {
        flag.store(true, Ordering::Relaxed);
    }
}

#[derive(Serialize)]
pub struct FfmpegStatus {
    installed: bool,
    path: Option<String>,
    source: &'static str,
}

/// Whether FFmpeg is there. Offline: looks only at the disk.
#[tauri::command]
pub fn ffmpeg_status(app: AppHandle) -> Result<FfmpegStatus, String> {
    let path = media_conv::locate(&data_dir(&app)?);
    Ok(FfmpegStatus {
        installed: path.is_some(),
        path: path.map(|p| p.to_string_lossy().into_owned()),
        source: media_conv::DOWNLOAD_URL,
    })
}

/// True when FFmpeg is ready. Downloads it when missing: the window calls this only after the
/// user agreed to the download in its prompt.
#[tauri::command]
pub async fn check_or_install_ffmpeg(app: AppHandle) -> Result<bool, String> {
    let dir = data_dir(&app)?;
    if media_conv::locate(&dir).is_some() {
        return Ok(true);
    }
    let state = app.state::<AppState>();
    if state.installing.swap(true, Ordering::SeqCst) {
        return Err("BUSY".into());
    }
    let emitter = app.clone();
    let result = media_conv::install(&dir, move |p| {
        let _ = emitter.emit("ffmpeg://progress", p);
    })
    .await;
    state.installing.store(false, Ordering::SeqCst);
    result.map(|_| true)
}

fn unique_stage_dir() -> Result<PathBuf, String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = converters::staging_dir().join(format!("{stamp}-{n}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Only the last part of a name the window sends, and nothing Windows rejects.
fn clean_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() { "file".into() } else { cleaned }
}

/// What a piece of copied text most likely is, as a file extension.
fn text_kind(text: &str) -> &'static str {
    let t = text.trim();
    if (t.starts_with('{') || t.starts_with('[')) && serde_json::from_str::<serde_json::Value>(t).is_ok() {
        return "json";
    }
    if t.starts_with('<') {
        let lower = t.to_ascii_lowercase();
        if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
            return "html";
        }
        if data_conv::parse(t, "xml", &GlobalConversionOptions::default()).is_ok() {
            return "xml";
        }
    }
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() >= 2 {
        for delim in [',', ';', '\t'] {
            let count = lines[0].matches(delim).count();
            if count > 0 && lines.iter().take(20).all(|l| l.matches(delim).count() == count) {
                return "csv";
            }
        }
    }
    if t.starts_with("# ") || t.contains("\n## ") || t.contains("\n- ") || t.contains("```") {
        return "md";
    }
    "txt"
}

/// Ctrl+V: copied files as they are; a copied picture or text saved to our temp folder.
/// `stem` names saved content ("pano" in Turkish).
#[tauri::command]
pub async fn paste_from_clipboard(stem: String) -> Result<Vec<String>, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    if let Ok(files) = clipboard.get().file_list() {
        if !files.is_empty() {
            return Ok(files.into_iter().map(|p| p.to_string_lossy().into_owned()).collect());
        }
    }
    let stem = clean_file_name(&stem);
    if let Ok(img) = clipboard.get_image() {
        let rgba = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
            .ok_or("clipboard image")?;
        let path = unique_stage_dir()?.join(format!("{stem}.png"));
        rgba.save(&path).map_err(|e| e.to_string())?;
        return Ok(vec![path.to_string_lossy().into_owned()]);
    }
    if let Ok(text) = clipboard.get_text() {
        if !text.trim().is_empty() {
            let path = unique_stage_dir()?.join(format!("{stem}.{}", text_kind(&text)));
            fs::write(&path, text).map_err(|e| e.to_string())?;
            return Ok(vec![path.to_string_lossy().into_owned()]);
        }
    }
    Err("CLIPBOARD_EMPTY".into())
}

/// A finished file onto the clipboard: pictures as pictures, text files as text, anything
/// else as a file (pastes into Explorer, chats, mail).
#[tauri::command]
pub async fn copy_output_to_clipboard(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = PathBuf::from(path);
        let format = converters::normalized_format(&path);
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        if matches!(format.as_str(), "png" | "jpg" | "webp" | "bmp" | "tiff" | "ico" | "gif") {
            if let Ok(img) = image::open(&path) {
                let rgba = img.to_rgba8();
                clipboard
                    .set_image(arboard::ImageData {
                        width: rgba.width() as usize,
                        height: rgba.height() as usize,
                        bytes: rgba.into_raw().into(),
                    })
                    .map_err(|e| e.to_string())?;
                return Ok("image".into());
            }
        }
        if matches!(format.as_str(), "json" | "csv" | "yaml" | "toml" | "xml" | "md" | "txt" | "html") {
            let text = data_conv::read_text(&path)?;
            clipboard.set_text(text).map_err(|e| e.to_string())?;
            return Ok("text".into());
        }
        clipboard.set().file_list(&[&path]).map_err(|e| e.to_string())?;
        Ok("file".into())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The file selected in an Explorer window.
#[tauri::command]
pub async fn reveal_in_folder(path: String) -> Result<(), String> {
    let path = PathBuf::from(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let target = if path.exists() { path } else { path.parent().map(Path::to_path_buf).ok_or("no folder")? };
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", target.display()))
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

/// "Download as ZIP": every result packed into one archive next to the first.
#[tauri::command]
pub async fn pack_outputs(paths: Vec<String>, format: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let inputs: Vec<PathBuf> = paths.iter().map(PathBuf::from).filter(|p| p.exists()).collect();
        let first = inputs.first().ok_or("nothing to pack")?;
        let plan = OutputPlan {
            dir: first.parent().map(Path::to_path_buf).ok_or("no folder")?,
            stem: "catail-convert".into(),
        };
        let format = if format == "tar.gz" { "tar.gz" } else { "zip" };
        archive_conv::pack(&inputs, format, &plan, &|_| {}).map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// An AVIF's bytes, for the window to decode (WebView2 reads AVIF; pure Rust can't yet).
#[tauri::command]
pub fn read_avif(path: String) -> Result<Response, String> {
    let path = PathBuf::from(path);
    if converters::normalized_format(&path) != "avif" {
        return Err("only AVIF files are read this way".into());
    }
    fs::read(&path).map(Response::new).map_err(|e| e.to_string())
}

/// Saves bytes from the window (an AVIF decoded to PNG) to our temp folder; the body is the
/// file, the `x-name` header its name.
#[tauri::command]
pub fn stage_bytes(request: Request<'_>) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected raw bytes".into());
    };
    let name = request
        .headers()
        .get("x-name")
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            // Percent-encoded by the window, so any name survives the header.
            let mut out = Vec::new();
            let mut bytes = v.bytes();
            while let Some(b) = bytes.next() {
                if b == b'%' {
                    let hex: String = bytes.by_ref().take(2).map(char::from).collect();
                    out.push(u8::from_str_radix(&hex, 16).unwrap_or(b'_'));
                } else {
                    out.push(b);
                }
            }
            String::from_utf8_lossy(&out).into_owned()
        })
        .unwrap_or_else(|| "file.png".into());
    let path = unique_stage_dir()?.join(clean_file_name(&name));
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn take_startup_files(state: tauri::State<AppState>) -> Vec<String> {
    std::mem::take(&mut *state.startup_files.lock().unwrap_or_else(|p| p.into_inner()))
}

/// Tells Catail (bridge.rs) this app's version, exe, cat and language. `None` keeps the last.
pub fn announce(app: &AppHandle, cat: Option<String>, language: Option<String>) {
    let last = bridge::read(bridge::CONVERT).unwrap_or_default();
    bridge::announce(&Presence {
        app: bridge::CONVERT.into(),
        version: app.package_info().version.to_string(),
        exe: std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
        cat: cat.unwrap_or(last.cat),
        language: language.unwrap_or(last.language),
        queue: None,
    });
}

/// The window's language and cat: the tray speaks the language, Catail hears about both.
#[tauri::command]
pub async fn studio_sync(app: AppHandle, language: String, cat: String) {
    let language = if language == "en" { "en".to_string() } else { "tr".to_string() };
    if let Some(state) = app.try_state::<windows::Language>() {
        *state.0.lock().unwrap_or_else(|p| p.into_inner()) = language.clone();
    }
    windows::retitle_tray(&app);
    announce(&app, Some(cat), Some(language));
}

/// Catail on this computer: installed, running, its cat, language and queue.
#[tauri::command]
pub fn catail_peer() -> bridge::Peer {
    bridge::peer(bridge::CATAIL)
}

/// "Kuyruğa ekle": these files join Catail's queue (Catail starts if it isn't running).
#[tauri::command]
pub async fn send_to_catail(paths: Vec<String>) -> Result<(), String> {
    let exe = bridge::find_exe(bridge::CATAIL).ok_or("CATAIL_MISSING")?;
    let paths: Vec<String> = paths.into_iter().filter(|p| Path::new(p).exists()).collect();
    if paths.is_empty() {
        return Ok(());
    }
    let mut args = vec![bridge::ARG_ENQUEUE.to_string()];
    args.extend(paths);
    bridge::launch(&exe, &args).map_err(|e| e.to_string())
}

/// The files Catail handed to the cat box since it last asked.
#[tauri::command]
pub fn take_box_files(state: tauri::State<AppState>) -> Vec<String> {
    std::mem::take(&mut *state.box_files.lock().unwrap_or_else(|p| p.into_inner()))
}

#[tauri::command]
pub async fn show_main(app: AppHandle, paths: Option<Vec<String>>) {
    windows::send_to_main(&app, paths.unwrap_or_default());
}

// The window commands are async on purpose: a synchronous command runs on the main thread, and
// on Windows building a webview window from there deadlocks WebView2. The new window then stays
// blank (about:blank) and invisible, and the app's other calls (file dialog, drops) hang.

#[tauri::command]
pub async fn hide_dropzone(app: AppHandle) {
    windows::hide_dropzone(&app);
}

#[tauri::command]
pub async fn toggle_dropzone(app: AppHandle) {
    windows::toggle_dropzone(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_text_kinds() {
        assert_eq!(text_kind("{\"a\": 1}"), "json");
        assert_eq!(text_kind("<cats><cat/></cats>"), "xml");
        assert_eq!(text_kind("<!DOCTYPE html><p>x</p>"), "html");
        assert_eq!(text_kind("a;b\n1;2\n3;4"), "csv");
        assert_eq!(text_kind("# Başlık\n\nmetin"), "md");
        assert_eq!(text_kind("sadece bir cümle."), "txt");
    }

    #[test]
    fn cleans_names() {
        assert_eq!(clean_file_name("..\\..\\evil.png"), "evil.png");
        assert_eq!(clean_file_name("a:b?.png"), "a_b_.png");
        assert_eq!(clean_file_name(""), "file");
    }
}
