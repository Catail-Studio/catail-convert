//! Data that crosses the bridge between Rust and the window.

use serde::{Deserialize, Serialize};

/// The groups the window shows files in.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Image,
    Document,
    Data,
    Archive,
    Media,
    Folder,
    Unknown,
}

/// What `analyze_files` learned about one dropped or picked path.
#[derive(Serialize, Clone, Debug)]
pub struct FileMetadata {
    pub path: String,
    pub name: String,
    /// The format, lower case and normalized: "jpg" for .jpeg, "tar.gz" for .tgz.
    pub format: String,
    pub mime: String,
    pub size: u64,
    pub category: Category,
    /// Formats this file can be turned into, the suggested one first.
    pub targets: Vec<String>,
    pub needs_ffmpeg: bool,
    /// Pixels the window must decode for us (AVIF: WebView2 can, pure Rust can't).
    pub needs_webview_decode: bool,
    /// In a temp folder (Ctrl+V, Catail), not a file of the user's: results go elsewhere.
    pub staged: bool,
    /// Handed over by Catail-SS (a capture or a queue item).
    pub from_catail: bool,
    /// Came from the clipboard (Ctrl+V): saved in our own temp folder.
    pub pasted: bool,
    /// Why this file can't be converted, if it can't.
    pub error: Option<String>,
}

/// One unit of work. Most jobs have one input; "images into one PDF", "merge PDFs" and
/// "pack into a zip" have several.
#[derive(Deserialize, Clone, Debug)]
pub struct ConversionJob {
    pub job_id: String,
    pub inputs: Vec<String>,
    pub target: String,
    /// Where the result goes, instead of the global choice (e.g. next to the original AVIF
    /// when the input is its decoded copy).
    #[serde(default)]
    pub output_dir: Option<String>,
    /// The result's file name without extension, instead of the first input's.
    #[serde(default)]
    pub output_stem: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct GlobalConversionOptions {
    /// 1-100. JPG, WebP, AVIF, and video/audio quality.
    pub quality: u8,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    /// Drop EXIF (camera, GPS, date). Off keeps it where both formats can carry it.
    pub strip_metadata: bool,
    /// `None`: next to the original.
    pub output_dir: Option<String>,
    /// "auto", ",", ";" or "\t".
    pub csv_delimiter: String,
    /// "1-3, 5, 8-": one PDF per range. Empty: one PDF per page.
    pub pdf_ranges: String,
    pub ico_sizes: Vec<u32>,
    /// Shrinks video to at most this many lines (1080, 720); never enlarges.
    pub video_height: Option<u32>,
    pub gif_fps: u32,
    pub gif_width: u32,
}

impl Default for GlobalConversionOptions {
    fn default() -> Self {
        Self {
            quality: 85,
            max_width: None,
            max_height: None,
            strip_metadata: true,
            output_dir: None,
            csv_delimiter: "auto".into(),
            pdf_ranges: String::new(),
            ico_sizes: vec![16, 24, 32, 48, 64, 128, 256],
            video_height: None,
            gif_fps: 12,
            gif_width: 480,
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Processing,
    Completed,
    Error,
}

/// The `conversion://progress` event.
#[derive(Serialize, Clone, Debug)]
pub struct ProgressPayload {
    pub job_id: String,
    pub status: JobStatus,
    pub progress: u8,
    pub output_path: Option<String>,
    /// Input bytes minus output bytes; negative when the result is bigger.
    pub saved_bytes: i64,
    /// Every file the job wrote (a PDF split writes several).
    pub outputs: Vec<String>,
    pub output_bytes: u64,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct BatchSummary {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub saved_bytes: i64,
    pub outputs: Vec<String>,
}

/// The `ffmpeg://progress` event while FFmpeg downloads.
#[derive(Serialize, Clone, Debug)]
pub struct DownloadProgress {
    pub stage: &'static str,
    pub downloaded: u64,
    pub total: Option<u64>,
}
