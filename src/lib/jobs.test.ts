import { describe, expect, it } from "vitest";
import { commonTargets, planJobs, toOptions, type QueueItem, type Settings } from "./jobs";

const settings: Settings = {
  lang: "tr",
  cat: "orange",
  quality: 85,
  maxWidth: null,
  maxHeight: null,
  stripMetadata: true,
  outputMode: "beside",
  outputDir: null,
  csvDelimiter: "auto",
  pdfRanges: "",
  icoSizes: [16, 32],
  videoHeight: null,
  gifFps: 12,
  gifWidth: 480,
  combineImages: true,
  mergePdfs: false,
  followCatail: true,
  autoQueue: false,
};

let n = 0;
function item(path: string, format: string, category: QueueItem["category"], target: string, extra: Partial<QueueItem> = {}): QueueItem {
  return {
    id: `i${n++}`,
    path,
    name: path.split("\\").pop()!,
    format,
    mime: "",
    size: 100,
    category,
    targets: [target, "png", "pdf"],
    needs_ffmpeg: false,
    needs_webview_decode: false,
    staged: false,
    from_catail: false,
    pasted: false,
    error: null,
    target,
    status: "idle",
    progress: 0,
    outputs: [],
    outputBytes: null,
    savedBytes: null,
    failure: null,
    decodedPath: null,
    ...extra,
  };
}

describe("planJobs", () => {
  it("makes one job per file", () => {
    const plan = planJobs([item("C:\\a.png", "png", "image", "webp"), item("C:\\b.json", "json", "data", "yaml")], settings);
    expect(plan.jobs.map((j) => [j.inputs, j.target])).toEqual([
      [["C:\\a.png"], "webp"],
      [["C:\\b.json"], "yaml"],
    ]);
  });

  it("combines images into one PDF when asked", () => {
    const items = [item("C:\\a.png", "png", "image", "pdf"), item("C:\\b.jpg", "jpg", "image", "pdf"), item("C:\\c.png", "png", "image", "webp")];
    const plan = planJobs(items, settings);
    expect(plan.jobs).toHaveLength(2);
    expect(plan.jobs[0].inputs).toEqual(["C:\\a.png", "C:\\b.jpg"]);
    expect(plan.members[plan.jobs[0].job_id]).toEqual([items[0].id, items[1].id]);
    expect(planJobs(items, { ...settings, combineImages: false }).jobs).toHaveLength(3);
  });

  it("merges PDFs when asked", () => {
    const items = [item("C:\\a.pdf", "pdf", "document", "txt"), item("C:\\b.pdf", "pdf", "document", "pdf-split")];
    const plan = planJobs(items, { ...settings, mergePdfs: true });
    expect(plan.jobs).toEqual([expect.objectContaining({ inputs: ["C:\\a.pdf", "C:\\b.pdf"], target: "pdf", output_stem: "a-merged" })]);
  });

  it("converts an AVIF through its decoded copy, saving next to the original", () => {
    const avif = item("D:\\pics\\cat.avif", "avif", "image", "jpg", { decodedPath: "C:\\Temp\\x\\cat.png" });
    const [job] = planJobs([avif], settings).jobs;
    expect(job).toMatchObject({ inputs: ["C:\\Temp\\x\\cat.png"], output_dir: "D:\\pics", output_stem: "cat" });
    const [toFolder] = planJobs([avif], { ...settings, outputMode: "folder", outputDir: "E:\\out" }).jobs;
    expect(toFolder.output_dir).toBe("E:\\out");
  });

  it("skips finished and unusable files", () => {
    const plan = planJobs(
      [item("C:\\a.png", "png", "image", "webp", { status: "completed" }), item("C:\\b.x", "", "unknown", "zip", { error: "nope" })],
      settings,
    );
    expect(plan.jobs).toHaveLength(0);
  });
});

describe("toOptions", () => {
  it("maps the settings Rust needs", () => {
    expect(toOptions({ ...settings, quality: 140, maxWidth: 0, outputMode: "folder", outputDir: "D:\\x" })).toMatchObject({
      quality: 100,
      max_width: null,
      output_dir: "D:\\x",
    });
    expect(toOptions(settings).output_dir).toBeNull();
  });
});

describe("commonTargets", () => {
  it("keeps the first file's order", () => {
    expect(commonTargets([{ targets: ["webp", "png", "pdf"] }, { targets: ["pdf", "png"] }])).toEqual(["png", "pdf"]);
    expect(commonTargets([])).toEqual([]);
  });
});
