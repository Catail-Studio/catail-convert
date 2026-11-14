//! Audio and video through FFmpeg. FFmpeg is not bundled: the window asks the user first, and
//! only then does `install` download the official static build (the essentials build from
//! gyan.dev, linked from ffmpeg.org's download page), check its SHA-256 and keep ffmpeg.exe in
//! the app's data folder. An ffmpeg.exe already on PATH is used as it is, with no download.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use super::OutputPlan;
use crate::models::{DownloadProgress, GlobalConversionOptions};

pub const DOWNLOAD_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
pub const CHECKSUM_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip.sha256";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Where our own copy lives.
pub fn installed_path(data_dir: &Path) -> PathBuf {
    data_dir.join("ffmpeg").join("ffmpeg.exe")
}

fn on_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("ffmpeg.exe"))
        .find(|candidate| candidate.is_file())
}

/// The FFmpeg to use, if there is one. Never touches the network.
pub fn locate(data_dir: &Path) -> Option<PathBuf> {
    let own = installed_path(data_dir);
    if own.is_file() {
        return Some(own);
    }
    on_path()
}

fn http_client() -> Result<reqwest::Client, String> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::Client::builder()
        .user_agent("CatailConvert")
        .build()
        .map_err(|e| e.to_string())
}

/// Downloads, verifies and unpacks ffmpeg.exe. Call only after the user said yes.
pub async fn install(data_dir: &Path, progress: impl Fn(DownloadProgress)) -> Result<PathBuf, String> {
    let dir = data_dir.join("ffmpeg");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let client = http_client()?;

    progress(DownloadProgress { stage: "checksum", downloaded: 0, total: None });
    let expected = client
        .get(CHECKSUM_URL)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("NETWORK: {e}"))?
        .text()
        .await
        .map_err(|e| format!("NETWORK: {e}"))?;
    let expected = expected.split_whitespace().next().unwrap_or("").to_lowercase();
    if expected.len() != 64 {
        return Err("CHECKSUM: unexpected checksum file".into());
    }

    let mut response = client
        .get(DOWNLOAD_URL)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("NETWORK: {e}"))?;
    let total = response.content_length();
    let zip_path = dir.join("download.zip.part");
    let mut file = File::create(&zip_path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut last_report = 0u64;
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&zip_path);
                return Err(format!("NETWORK: {e}"));
            }
        };
        hasher.update(&chunk);
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = fs::remove_file(&zip_path);
            return Err(e.to_string());
        }
        downloaded += chunk.len() as u64;
        if downloaded - last_report > 512 * 1024 {
            last_report = downloaded;
            progress(DownloadProgress { stage: "download", downloaded, total });
        }
    }
    drop(file);
    let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if actual != expected {
        let _ = fs::remove_file(&zip_path);
        return Err("CHECKSUM: the download doesn't match its SHA-256".into());
    }

    progress(DownloadProgress { stage: "unpack", downloaded, total });
    let target = installed_path(data_dir);
    let unpacked = (|| -> Result<(), String> {
        let mut archive = zip::ZipArchive::new(File::open(&zip_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let index = (0..archive.len())
            .find(|i| {
                archive
                    .by_index(*i)
                    .map(|f| f.name().replace('\\', "/").ends_with("/bin/ffmpeg.exe"))
                    .unwrap_or(false)
            })
            .ok_or("ffmpeg.exe not found in the download")?;
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let part = target.with_extension("exe.part");
        let mut out = File::create(&part).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        drop(out);
        fs::rename(&part, &target).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_file(&zip_path);
    unpacked?;
    progress(DownloadProgress { stage: "done", downloaded, total });
    Ok(target)
}

/// "Duration: 00:01:02.50" in FFmpeg's banner → seconds.
pub fn parse_duration(banner: &str) -> Option<f64> {
    let at = banner.find("Duration: ")? + "Duration: ".len();
    let stamp = banner[at..].split(',').next()?.trim();
    let mut parts = stamp.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

fn probe_duration(ffmpeg: &Path, input: &Path) -> Option<f64> {
    let output = quiet(Command::new(ffmpeg).arg("-hide_banner").arg("-i").arg(input))
        .stdin(Stdio::null())
        .output()
        .ok()?;
    parse_duration(&String::from_utf8_lossy(&output.stderr))
}

/// FFmpeg's arguments between the input and the output, for a target.
pub fn arguments(target: &str, opts: &GlobalConversionOptions, is_video_input: bool) -> Result<Vec<String>, String> {
    let q = opts.quality.clamp(1, 100) as f32;
    let scale = opts
        .video_height
        .filter(|h| *h > 0)
        .map(|h| format!("scale=-2:'min(ih,{h})'"));
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|s| s.to_string()));
    match target {
        "mp4" => {
            let crf = (18.0 + (100.0 - q) * 0.25).round().to_string();
            push(&["-c:v", "libx264", "-preset", "medium", "-crf", &crf, "-pix_fmt", "yuv420p"]);
            push(&["-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"]);
            if let Some(scale) = &scale {
                push(&["-vf", scale]);
            }
        }
        "webm" => {
            let crf = (15.0 + (100.0 - q) * 0.35).round().to_string();
            push(&["-c:v", "libvpx-vp9", "-crf", &crf, "-b:v", "0", "-row-mt", "1"]);
            push(&["-c:a", "libopus", "-b:a", "128k"]);
            if let Some(scale) = &scale {
                push(&["-vf", scale]);
            }
        }
        "gif" => {
            if !is_video_input {
                return Err("GIF needs a video".into());
            }
            let fps = opts.gif_fps.clamp(1, 50);
            let width = opts.gif_width.clamp(16, 1920);
            // Two passes in one: a palette made for this clip, then dithering with it.
            let filter = format!(
                "fps={fps},scale={width}:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=5"
            );
            push(&["-vf", &filter, "-loop", "0", "-an"]);
        }
        "mp3" => {
            let vbr = ((100.0 - q) / 11.2).round().clamp(0.0, 9.0).to_string();
            push(&["-vn", "-c:a", "libmp3lame", "-q:a", &vbr]);
        }
        "wav" => push(&["-vn", "-c:a", "pcm_s16le"]),
        "flac" => push(&["-vn", "-c:a", "flac"]),
        "ogg" => {
            let vq = (q / 10.0).round().clamp(0.0, 10.0).to_string();
            push(&["-vn", "-c:a", "libvorbis", "-q:a", &vq]);
        }
        other => return Err(format!("{other}: not a media format")),
    }
    Ok(args)
}

#[allow(clippy::too_many_arguments)]
pub fn convert(
    ffmpeg: &Path,
    input: &Path,
    format: &str,
    target: &str,
    opts: &GlobalConversionOptions,
    plan: &OutputPlan,
    cancel: &Arc<AtomicBool>,
    report: &(dyn Fn(u8) + Sync),
) -> Result<PathBuf, String> {
    let is_video = super::VIDEO_INPUTS.contains(&format);
    let args = arguments(target, opts, is_video)?;
    let duration = probe_duration(ffmpeg, input);
    let out = plan.reserve(target)?;
    let mut child = quiet(
        Command::new(ffmpeg)
            .args(["-hide_banner", "-nostdin", "-y", "-i"])
            .arg(input)
            .args(&args)
            .args(["-progress", "pipe:1", "-nostats"])
            .arg(&out),
    )
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .map_err(|e| {
        super::discard(&out);
        format!("FFmpeg: {e}")
    })?;

    // The last lines of FFmpeg's log, for the error message.
    let log = Arc::new(Mutex::new(String::new()));
    let stderr = child.stderr.take().expect("piped");
    let log_writer = Arc::clone(&log);
    let log_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut buf);
        *log_writer.lock().unwrap_or_else(|p| p.into_inner()) = buf;
    });

    let stdout = child.stdout.take().expect("piped");
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break;
        }
        // out_time_us is in microseconds (out_time_ms too, despite its name).
        if let Some(us) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms=")) {
            if let (Ok(us), Some(total)) = (us.trim().parse::<f64>(), duration) {
                if total > 0.0 {
                    report(((us / 1_000_000.0 / total) * 100.0).clamp(1.0, 99.0) as u8);
                }
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let _ = log_thread.join();
    if cancel.load(Ordering::Relaxed) {
        super::discard(&out);
        return Err("cancelled".into());
    }
    if !status.success() {
        super::discard(&out);
        let log = log.lock().unwrap_or_else(|p| p.into_inner());
        let tail: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).rev().take(2).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!("FFmpeg: {}", tail.join(" · ")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_duration() {
        let banner = "Input #0, mov,mp4\n  Duration: 00:01:02.50, start: 0.000000, bitrate: 900 kb/s";
        assert_eq!(parse_duration(banner), Some(62.5));
        assert_eq!(parse_duration("no banner"), None);
    }

    #[test]
    fn builds_arguments() {
        let opts = GlobalConversionOptions {
            video_height: Some(720),
            ..Default::default()
        };
        let mp4 = arguments("mp4", &opts, true).unwrap();
        assert!(mp4.contains(&"libx264".to_string()));
        assert!(mp4.iter().any(|a| a.contains("min(ih,720)")));
        assert!(arguments("gif", &opts, false).is_err());
        assert!(arguments("mp3", &opts, true).unwrap().contains(&"-vn".to_string()));
        assert!(arguments("docx", &opts, true).is_err());
    }
}
