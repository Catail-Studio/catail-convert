// Turns the list on screen into jobs for Rust. Pure, so it can be tested without the app.
import { dirOf, stemOf } from "./format";
import type { Category, ConversionJob, FileMetadata, GlobalConversionOptions } from "./ipc";

export type ItemStatus = "idle" | "processing" | "completed" | "error";

export interface QueueItem extends FileMetadata {
  id: string;
  target: string;
  status: ItemStatus;
  progress: number;
  outputs: string[];
  outputBytes: number | null;
  savedBytes: number | null;
  failure: string | null;
  /** For an AVIF: the PNG the window decoded it to, which Rust converts. */
  decodedPath: string | null;
}

export interface Settings {
  lang: "tr" | "en";
  cat: string;
  quality: number;
  maxWidth: number | null;
  maxHeight: number | null;
  stripMetadata: boolean;
  outputMode: "beside" | "folder";
  outputDir: string | null;
  csvDelimiter: string;
  pdfRanges: string;
  icoSizes: number[];
  videoHeight: number | null;
  gifFps: number;
  gifWidth: number;
  /** Images whose target is PDF go into one PDF together. */
  combineImages: boolean;
  /** Every PDF in the list is merged into one. */
  mergePdfs: boolean;
  /** Wear Catail's cat and speak its language, when Catail is installed. */
  followCatail: boolean;
  /** Finished files go into Catail's queue on their own. */
  autoQueue: boolean;
}

export const GROUP_ORDER: Category[] = ["image", "document", "data", "archive", "media", "folder", "unknown"];

export function toOptions(s: Settings): GlobalConversionOptions {
  return {
    quality: Math.round(Math.min(100, Math.max(1, s.quality))),
    max_width: s.maxWidth && s.maxWidth > 0 ? Math.round(s.maxWidth) : null,
    max_height: s.maxHeight && s.maxHeight > 0 ? Math.round(s.maxHeight) : null,
    strip_metadata: s.stripMetadata,
    output_dir: s.outputMode === "folder" ? s.outputDir : null,
    csv_delimiter: s.csvDelimiter,
    pdf_ranges: s.pdfRanges,
    ico_sizes: s.icoSizes,
    video_height: s.videoHeight,
    gif_fps: s.gifFps,
    gif_width: s.gifWidth,
  };
}

/** Whether an item takes part in the next run. */
export const isPending = (item: QueueItem) => item.status !== "completed" && !item.error && item.target !== "";

/** The input Rust reads, and where the result goes when that isn't next to the input. */
function source(item: QueueItem, s: Settings): Pick<ConversionJob, "inputs" | "output_dir" | "output_stem"> {
  if (item.decodedPath) {
    return {
      inputs: [item.decodedPath],
      output_dir: s.outputMode === "folder" && s.outputDir ? s.outputDir : dirOf(item.path),
      output_stem: stemOf(item.path),
    };
  }
  return { inputs: [item.path] };
}

export interface Plan {
  jobs: ConversionJob[];
  /** Which list items each job stands for. */
  members: Record<string, string[]>;
}

let counter = 0;
const newJobId = () => `job-${Date.now().toString(36)}-${(counter++).toString(36)}`;

export function planJobs(items: QueueItem[], s: Settings): Plan {
  const pending = items.filter(isPending);
  const jobs: ConversionJob[] = [];
  const members: Record<string, string[]> = {};
  const add = (job: Omit<ConversionJob, "job_id">, ids: string[]) => {
    const job_id = newJobId();
    jobs.push({ job_id, ...job });
    members[job_id] = ids;
  };
  const taken = new Set<string>();

  const imagesToPdf = pending.filter((i) => i.category === "image" && i.target === "pdf");
  if (s.combineImages && imagesToPdf.length > 1) {
    const inputs = imagesToPdf.map((i) => i.decodedPath ?? i.path);
    const { output_dir } = source(imagesToPdf[0], s);
    add({ inputs, target: "pdf", output_stem: stemOf(imagesToPdf[0].path), output_dir }, imagesToPdf.map((i) => i.id));
    imagesToPdf.forEach((i) => taken.add(i.id));
  }

  const pdfs = pending.filter((i) => i.format === "pdf");
  if (s.mergePdfs && pdfs.length > 1) {
    add({ inputs: pdfs.map((i) => i.path), target: "pdf", output_stem: `${stemOf(pdfs[0].path)}-merged` }, pdfs.map((i) => i.id));
    pdfs.forEach((i) => taken.add(i.id));
  }

  for (const item of pending) {
    if (taken.has(item.id)) continue;
    add({ ...source(item, s), target: item.target }, [item.id]);
  }
  return { jobs, members };
}

/** The targets every one of these items offers, in the first item's order. */
export function commonTargets(items: Pick<FileMetadata, "targets">[]): string[] {
  if (items.length === 0) return [];
  return items[0].targets.filter((t) => items.every((i) => i.targets.includes(t)));
}
