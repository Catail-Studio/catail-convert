//! Format detection, the router that sends each job to its engine, and the batch runner.
//! Image, document, data and archive jobs run in parallel on rayon's pool; media jobs run one
//! after another, since FFmpeg already uses every core.

pub mod archive_conv;
pub mod data_conv;
pub mod doc_conv;
pub mod image_conv;
pub mod media_conv;

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rayon::prelude::*;

use crate::models::{
    BatchSummary, Category, ConversionJob, FileMetadata, GlobalConversionOptions, JobStatus,
    ProgressPayload,
};

pub const IMAGE_INPUTS: &[&str] = &["png", "jpg", "webp", "avif", "svg", "ico", "bmp", "tiff", "gif"];
pub const DOC_INPUTS: &[&str] = &["md", "txt", "html", "pdf"];
pub const DATA_INPUTS: &[&str] = &["json", "csv", "yaml", "toml", "xml"];
pub const ARCHIVE_INPUTS: &[&str] = &["zip", "tar.gz", "tar"];
pub const VIDEO_INPUTS: &[&str] = &["mp4", "mkv", "mov", "webm", "avi"];
pub const AUDIO_INPUTS: &[&str] = &["mp3", "wav", "flac", "ogg", "m4a"];

/// Raster formats the image engine writes.
pub const IMAGE_TARGETS: &[&str] = &["webp", "png", "jpg", "avif", "ico", "bmp", "tiff"];

/// "photo.JPEG" → "jpg", "logs.tgz" → "tar.gz". Empty when there is no extension.
pub fn normalized_format(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return "tar.gz".into();
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpeg" | "jpe" | "jfif" => "jpg".into(),
        "tif" => "tiff".into(),
        "markdown" | "mdown" => "md".into(),
        "htm" | "xhtml" => "html".into(),
        "yml" => "yaml".into(),
        "text" | "log" => "txt".into(),
        _ => ext,
    }
}

pub fn category_of(format: &str) -> Category {
    if IMAGE_INPUTS.contains(&format) {
        Category::Image
    } else if DOC_INPUTS.contains(&format) {
        Category::Document
    } else if DATA_INPUTS.contains(&format) {
        Category::Data
    } else if ARCHIVE_INPUTS.contains(&format) {
        Category::Archive
    } else if VIDEO_INPUTS.contains(&format) || AUDIO_INPUTS.contains(&format) {
        Category::Media
    } else {
        Category::Unknown
    }
}

/// What a single file of this format can become, the suggested target first. Joint targets
/// (several images into one PDF, merging PDFs) are offered by the window on top of these.
pub fn targets_for(format: &str) -> Vec<String> {
    let list: Vec<&str> = match category_of(format) {
        Category::Image => {
            let mut t: Vec<&str> = IMAGE_TARGETS.to_vec();
            // Same-format stays: re-encoding a JPG/PNG/WebP/AVIF shrinks or resizes it.
            t.retain(|f| *f != format || matches!(*f, "jpg" | "png" | "webp" | "avif"));
            // Suggest something other than the file's own format.
            if let Some(pos) = t.iter().position(|f| *f == format) {
                let own = t.remove(pos);
                t.push(own);
            }
            t.push("pdf");
            t
        }
        Category::Document => match format {
            "md" => vec!["html", "pdf", "txt"],
            "txt" => vec!["pdf", "html"],
            "html" => vec!["txt", "pdf"],
            "pdf" => vec!["pdf-split", "txt"],
            _ => vec![],
        },
        Category::Data => {
            let mut t = vec!["json", "json-min", "csv", "yaml", "toml", "xml", "md-table"];
            if format != "json" {
                t.retain(|f| *f != format);
            } else {
                // A JSON file: minify first, pretty-print last.
                t.retain(|f| *f != "json");
                t.push("json");
            }
            t
        }
        Category::Archive => match format {
            "zip" => vec!["tar.gz"],
            _ => vec!["zip", "tar.gz"]
                .into_iter()
                .filter(|f| *f != format)
                .collect(),
        },
        Category::Media => {
            let audio = ["mp3", "wav", "flac", "ogg"];
            let mut t: Vec<&str> = if VIDEO_INPUTS.contains(&format) {
                let mut v = vec!["mp4", "webm", "gif"];
                v.extend(audio);
                v
            } else {
                audio.to_vec()
            };
            t.retain(|f| *f != format);
            t
        }
        Category::Folder => vec!["zip", "tar.gz"],
        Category::Unknown => vec!["zip", "tar.gz"],
    };
    list.into_iter().map(String::from).collect()
}

/// Our own temp folder: Ctrl+V content and AVIF pixels decoded by the window.
pub fn staging_dir() -> PathBuf {
    std::env::temp_dir().join("catail-convert")
}

/// In a temp folder (Ctrl+V content, Catail's captures and queue): results never go there,
/// they go where the user can find them.
pub fn is_staged(path: &Path) -> bool {
    path.starts_with(staging_dir()) || path.starts_with(std::env::temp_dir())
}

/// Handed over by Catail: one of its queued captures, or a capture from its toolbar.
pub fn is_from_catail(path: &Path) -> bool {
    let temp = std::env::temp_dir();
    path.starts_with(temp.join("catail")) || path.starts_with(temp.join("catail-to-convert"))
}

pub fn analyze(path: &Path) -> FileMetadata {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let mut meta = FileMetadata {
        path: path.to_string_lossy().into_owned(),
        name,
        format: String::new(),
        mime: "application/octet-stream".into(),
        size: 0,
        category: Category::Unknown,
        targets: vec![],
        needs_ffmpeg: false,
        needs_webview_decode: false,
        staged: is_staged(path),
        from_catail: is_from_catail(path),
        pasted: path.starts_with(staging_dir()),
        error: None,
    };
    let info = match fs::metadata(path) {
        Ok(info) => info,
        Err(e) => {
            meta.error = Some(format!("{e}"));
            return meta;
        }
    };
    if info.is_dir() {
        meta.category = Category::Folder;
        meta.format = "folder".into();
        meta.mime = "inode/directory".into();
        meta.size = archive_conv::folder_size(path);
        meta.targets = targets_for("folder");
        return meta;
    }
    meta.size = info.len();
    let mut format = normalized_format(path);
    // The extension can lie (a PNG saved as .jpg); trust the content where it is clear.
    if let Ok(Some(kind)) = infer::get_from_path(path) {
        meta.mime = kind.mime_type().into();
        let sniffed = match kind.extension() {
            "jpg" => Some("jpg"),
            "png" => Some("png"),
            "webp" => Some("webp"),
            "avif" => Some("avif"),
            "bmp" => Some("bmp"),
            "tif" => Some("tiff"),
            "ico" => Some("ico"),
            "gif" => Some("gif"),
            "pdf" => Some("pdf"),
            "zip" if format != "zip" && category_of(&format) == Category::Unknown => Some("zip"),
            "gz" if format != "tar.gz" && category_of(&format) == Category::Unknown => Some("tar.gz"),
            _ => None,
        };
        if let Some(sniffed) = sniffed {
            if category_of(&format) == Category::Image || category_of(&format) == Category::Unknown || sniffed == "pdf" {
                format = sniffed.to_string();
            }
        }
    } else if let Some(mime) = mime_from_format(&format) {
        meta.mime = mime.into();
    }
    meta.category = category_of(&format);
    meta.targets = targets_for(&format);
    meta.needs_ffmpeg = meta.category == Category::Media;
    meta.needs_webview_decode = format == "avif";
    if meta.category == Category::Unknown {
        // Anything can still go into an archive.
        meta.targets = vec!["zip".into(), "tar.gz".into()];
    }
    meta.format = format;
    meta
}

fn mime_from_format(format: &str) -> Option<&'static str> {
    Some(match format {
        "svg" => "image/svg+xml",
        "md" => "text/markdown",
        "txt" => "text/plain",
        "html" => "text/html",
        "json" => "application/json",
        "csv" => "text/csv",
        "yaml" => "application/yaml",
        "toml" => "application/toml",
        "xml" => "application/xml",
        "tar" => "application/x-tar",
        _ => return None,
    })
}

/// The extension a target is written with.
pub fn target_extension(target: &str) -> &str {
    match target {
        "json-min" => "json",
        "md-table" => "md",
        "pdf-split" => "pdf",
        other => other,
    }
}

/// Claims a file name nobody uses yet in `dir`: "photo.webp", "photo (1).webp", … Creating the
/// file empty is the claim, so two jobs running at once never pick the same name, and the
/// original is never overwritten.
pub fn reserve_output(dir: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stem = if stem.trim().is_empty() { "catail" } else { stem };
    for n in 0..10_000 {
        let name = if n == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let candidate = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", candidate.display())),
        }
    }
    Err(format!("{}: no free file name", dir.display()))
}

/// The input's name without extension; "logs.tar.gz" → "logs".
pub fn stem_of(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    for suffix in [".tar.gz", ".tgz"] {
        if lower.ends_with(suffix) {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "catail".into())
}

/// Where a job's results go and what they are called.
pub struct OutputPlan {
    pub dir: PathBuf,
    pub stem: String,
}

impl OutputPlan {
    pub fn reserve(&self, ext: &str) -> Result<PathBuf, String> {
        reserve_output(&self.dir, &self.stem, ext)
    }

    pub fn reserve_suffixed(&self, suffix: &str, ext: &str) -> Result<PathBuf, String> {
        reserve_output(&self.dir, &format!("{}{suffix}", self.stem), ext)
    }
}

fn plan_for(job: &ConversionJob, opts: &GlobalConversionOptions, fallback_dir: &Path) -> OutputPlan {
    let first = Path::new(&job.inputs[0]);
    let dir = job
        .output_dir
        .as_deref()
        .or(opts.output_dir.as_deref())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // Ctrl+V content lives in our temp folder; its results go somewhere the user sees.
            if is_staged(first) {
                fallback_dir.to_path_buf()
            } else {
                first.parent().map(Path::to_path_buf).unwrap_or_else(|| fallback_dir.to_path_buf())
            }
        });
    let stem = job.output_stem.clone().unwrap_or_else(|| {
        if job.inputs.len() > 1 && matches!(job.target.as_str(), "zip" | "tar.gz") {
            "catail-convert".into()
        } else {
            stem_of(first)
        }
    });
    OutputPlan { dir, stem }
}

/// Everything a job needs besides itself.
pub struct Context<'a> {
    pub opts: &'a GlobalConversionOptions,
    pub ffmpeg: Option<PathBuf>,
    pub fallback_dir: PathBuf,
    pub cancel: Arc<AtomicBool>,
}

/// Runs one job and returns the files it wrote. Never panics on bad input; a panic inside a
/// codec is caught too and becomes an error for that job only.
pub fn run_job(job: &ConversionJob, ctx: &Context, report: &(dyn Fn(u8) + Sync)) -> Result<Vec<PathBuf>, String> {
    if job.inputs.is_empty() {
        return Err("no input".into());
    }
    let plan = plan_for(job, ctx.opts, &ctx.fallback_dir);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| route(job, ctx, &plan, report)));
    match result {
        Ok(result) => result,
        Err(panic) => {
            let msg = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unexpected failure".into());
            Err(msg)
        }
    }
}

fn route(job: &ConversionJob, ctx: &Context, plan: &OutputPlan, report: &(dyn Fn(u8) + Sync)) -> Result<Vec<PathBuf>, String> {
    let inputs: Vec<PathBuf> = job.inputs.iter().map(PathBuf::from).collect();
    let target = job.target.as_str();
    let formats: Vec<String> = inputs
        .iter()
        .map(|p| if p.is_dir() { "folder".into() } else { normalized_format(p) })
        .collect();
    let first = formats[0].as_str();
    let all = |pred: &dyn Fn(&str) -> bool| formats.iter().all(|f| pred(f));

    // Packing: several files of any kind, a folder, or a single non-archive file.
    if matches!(target, "zip" | "tar.gz") && !(inputs.len() == 1 && category_of(first) == Category::Archive) {
        return archive_conv::pack(&inputs, target, plan, report).map(|p| vec![p]);
    }
    if target == "pdf" && all(&|f| category_of(f) == Category::Image) {
        return doc_conv::images_to_pdf(&inputs, ctx.opts, plan, report).map(|p| vec![p]);
    }
    if target == "pdf" && all(&|f| f == "pdf") {
        if inputs.len() < 2 {
            return Err("merging needs at least two PDFs".into());
        }
        return doc_conv::merge_pdfs(&inputs, plan, report).map(|p| vec![p]);
    }
    if inputs.len() != 1 {
        return Err(format!("{target}: one file at a time"));
    }
    let input = &inputs[0];
    match category_of(first) {
        Category::Image => image_conv::convert_file(input, first, target, ctx.opts, plan, report).map(|p| vec![p]),
        Category::Document => doc_conv::convert(input, first, target, ctx.opts, plan, report),
        Category::Data => data_conv::convert_file(input, first, target, ctx.opts, plan).map(|p| vec![p]),
        Category::Archive => archive_conv::convert(input, first, target, plan, report).map(|p| vec![p]),
        Category::Media => {
            let ffmpeg = ctx.ffmpeg.as_deref().ok_or_else(|| "FFMPEG_MISSING".to_string())?;
            media_conv::convert(ffmpeg, input, first, target, ctx.opts, plan, &ctx.cancel, report).map(|p| vec![p])
        }
        Category::Folder | Category::Unknown => Err(format!("{first}: unsupported format")),
    }
}

fn input_bytes(job: &ConversionJob) -> u64 {
    job.inputs
        .iter()
        .map(|p| {
            let path = Path::new(p);
            if path.is_dir() {
                archive_conv::folder_size(path)
            } else {
                fs::metadata(path).map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

/// Runs every job, telling `emit` about each step, and sums up. Blocking: call it off the
/// async runtime.
pub fn run_batch(
    jobs: Vec<ConversionJob>,
    ctx: &Context,
    emit: &(dyn Fn(ProgressPayload) + Sync),
) -> BatchSummary {
    let (media, rest): (Vec<_>, Vec<_>) = jobs.into_iter().partition(|job| {
        job.inputs.len() == 1
            && category_of(&normalized_format(Path::new(&job.inputs[0]))) == Category::Media
    });

    let one = |job: &ConversionJob| -> (i64, Result<Vec<PathBuf>, String>) {
        let started = |progress: u8| {
            emit(ProgressPayload {
                job_id: job.job_id.clone(),
                status: JobStatus::Processing,
                progress,
                output_path: None,
                saved_bytes: 0,
                outputs: vec![],
                output_bytes: 0,
                error: None,
            })
        };
        started(1);
        let before = input_bytes(job);
        let result = if ctx.cancel.load(Ordering::Relaxed) {
            Err("cancelled".into())
        } else {
            run_job(job, ctx, &|p| started(p.clamp(1, 99)))
        };
        match &result {
            Ok(outputs) => {
                let after: u64 = outputs.iter().map(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
                let saved = before as i64 - after as i64;
                emit(ProgressPayload {
                    job_id: job.job_id.clone(),
                    status: JobStatus::Completed,
                    progress: 100,
                    output_path: outputs.first().map(|p| p.to_string_lossy().into_owned()),
                    saved_bytes: saved,
                    outputs: outputs.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
                    output_bytes: after,
                    error: None,
                });
                (saved, result)
            }
            Err(error) => {
                emit(ProgressPayload {
                    job_id: job.job_id.clone(),
                    status: JobStatus::Error,
                    progress: 100,
                    output_path: None,
                    saved_bytes: 0,
                    outputs: vec![],
                    output_bytes: 0,
                    error: Some(error.clone()),
                });
                (0, result)
            }
        }
    };

    let mut results: Vec<(i64, Result<Vec<PathBuf>, String>)> = rest.par_iter().map(one).collect();
    results.extend(media.iter().map(one));

    let mut summary = BatchSummary {
        total: results.len(),
        ..Default::default()
    };
    for (saved, result) in results {
        match result {
            Ok(outputs) => {
                summary.succeeded += 1;
                summary.saved_bytes += saved;
                summary
                    .outputs
                    .extend(outputs.into_iter().map(|p| p.to_string_lossy().into_owned()));
            }
            Err(_) => summary.failed += 1,
        }
    }
    summary
}

/// Deletes a half-written output after a failure.
pub fn discard(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Writes `bytes` to the reserved `path`, or removes the reservation if that fails.
pub fn write_output(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| {
        discard(path);
        format!("{}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_extensions() {
        assert_eq!(normalized_format(Path::new("a/Photo.JPEG")), "jpg");
        assert_eq!(normalized_format(Path::new("logs.TGZ")), "tar.gz");
        assert_eq!(normalized_format(Path::new("x.tar.gz")), "tar.gz");
        assert_eq!(normalized_format(Path::new("conf.yml")), "yaml");
        assert_eq!(stem_of(Path::new("c:/x/logs.tar.gz")), "logs");
    }

    #[test]
    fn suggests_another_format_first() {
        assert_eq!(targets_for("png")[0], "webp");
        assert_eq!(targets_for("webp")[0], "png");
        assert!(targets_for("jpg").contains(&"jpg".to_string()));
        assert!(!targets_for("ico").contains(&"ico".to_string()));
        assert_eq!(targets_for("json")[0], "json-min");
        assert!(!targets_for("yaml").contains(&"yaml".to_string()));
        assert_eq!(targets_for("mp3"), vec!["wav", "flac", "ogg"]);
        assert!(targets_for("mkv").contains(&"gif".to_string()));
    }

    #[test]
    fn reservations_never_clash() {
        let dir = tempfile::tempdir().unwrap();
        let a = reserve_output(dir.path(), "x", "png").unwrap();
        let b = reserve_output(dir.path(), "x", "png").unwrap();
        assert_ne!(a, b);
        assert!(b.ends_with("x (1).png"));
    }
}
