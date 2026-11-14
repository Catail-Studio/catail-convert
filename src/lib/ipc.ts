// Typed calls into Rust (src-tauri/src/commands.rs) and the events it sends.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Category = "image" | "document" | "data" | "archive" | "media" | "folder" | "unknown";

export interface FileMetadata {
  path: string;
  name: string;
  format: string;
  mime: string;
  size: number;
  category: Category;
  targets: string[];
  needs_ffmpeg: boolean;
  needs_webview_decode: boolean;
  staged: boolean;
  /** Handed over by Catail (a capture or a queue item). */
  from_catail: boolean;
  /** Came from the clipboard (Ctrl+V). */
  pasted: boolean;
  error: string | null;
}

export interface ConversionJob {
  job_id: string;
  inputs: string[];
  target: string;
  output_dir?: string | null;
  output_stem?: string | null;
}

export interface GlobalConversionOptions {
  quality: number;
  max_width: number | null;
  max_height: number | null;
  strip_metadata: boolean;
  output_dir: string | null;
  csv_delimiter: string;
  pdf_ranges: string;
  ico_sizes: number[];
  video_height: number | null;
  gif_fps: number;
  gif_width: number;
}

export interface ProgressPayload {
  job_id: string;
  status: "processing" | "completed" | "error";
  progress: number;
  output_path: string | null;
  saved_bytes: number;
  outputs: string[];
  output_bytes: number;
  error: string | null;
}

export interface BatchSummary {
  total: number;
  succeeded: number;
  failed: number;
  saved_bytes: number;
  outputs: string[];
}

export interface FfmpegStatus {
  installed: boolean;
  path: string | null;
  source: string;
}

export interface DownloadProgress {
  stage: "checksum" | "download" | "unpack" | "done";
  downloaded: number;
  total: number | null;
}

export const analyzeFiles = (paths: string[]) => invoke<FileMetadata[]>("analyze_files", { paths });
export const startBatchConversion = (jobs: ConversionJob[], options: GlobalConversionOptions) =>
  invoke<BatchSummary>("start_batch_conversion", { jobs, options });
export const cancelConversion = () => invoke<void>("cancel_conversion");
export const ffmpegStatus = () => invoke<FfmpegStatus>("ffmpeg_status");
/** Downloads FFmpeg when it's missing. Call only after the user agreed. */
export const checkOrInstallFfmpeg = () => invoke<boolean>("check_or_install_ffmpeg");
export const pasteFromClipboard = (stem: string) => invoke<string[]>("paste_from_clipboard", { stem });
export const copyOutputToClipboard = (path: string) => invoke<string>("copy_output_to_clipboard", { path });
export const revealInFolder = (path: string) => invoke<void>("reveal_in_folder", { path });
export const packOutputs = (paths: string[], format: "zip" | "tar.gz" = "zip") =>
  invoke<string>("pack_outputs", { paths, format });
export const takeStartupFiles = () => invoke<string[]>("take_startup_files");
/** Tells the tray the language, and Catail (bridge) the language and cat. */
export const studioSync = (language: string, cat: string) => invoke<void>("studio_sync", { language, cat });
export const showMain = (paths?: string[]) => invoke<void>("show_main", { paths: paths ?? null });
export const hideDropzone = () => invoke<void>("hide_dropzone");
export const toggleDropzone = () => invoke<void>("toggle_dropzone");
export const readAvif = (path: string) => invoke<ArrayBuffer>("read_avif", { path });
export const stageBytes = (bytes: Uint8Array, name: string) =>
  invoke<string>("stage_bytes", bytes, { headers: { "x-name": encodeURIComponent(name) } });

export const onProgress = (handler: (payload: ProgressPayload) => void): Promise<UnlistenFn> =>
  listen<ProgressPayload>("conversion://progress", (event) => handler(event.payload));
export const onFfmpegProgress = (handler: (payload: DownloadProgress) => void): Promise<UnlistenFn> =>
  listen<DownloadProgress>("ffmpeg://progress", (event) => handler(event.payload));
export const onAddPaths = (handler: (paths: string[]) => void): Promise<UnlistenFn> =>
  listen<string[]>("convert://add-paths", (event) => handler(event.payload));

// ---- Catail (the studio's queue app), through the local bridge ----

export interface CatailQueueEntry {
  kind: "image" | "text" | "file";
  path: string | null;
  text: string | null;
  name: string | null;
}

export interface CatailPeer {
  installed: boolean;
  running: boolean;
  version: string | null;
  cat: string | null;
  language: string | null;
  queue: { count: number; text_mode: boolean; items: CatailQueueEntry[] } | null;
}

/** Whether Catail is on this computer and running, and what is in its queue. Offline. */
export const catailPeer = () => invoke<CatailPeer>("catail_peer");
/** Adds these files to Catail's queue; Catail starts if it isn't running. */
export const sendToCatail = (paths: string[]) => invoke<void>("send_to_catail", { paths });
/** Files Catail handed to the cat box ("Dönüştür" on its capture toolbar). */
export const takeBoxFiles = () => invoke<string[]>("take_box_files");
export const onBoxFiles = (handler: () => void): Promise<UnlistenFn> =>
  listen("convert://box-files", () => handler());
