// The list of files and the settings. Settings persist (localStorage, shared by both windows of
// the app); the list lives only as long as the window.
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { decodeAvifToPng } from "../lib/avif";
import { systemLanguage, translate } from "../i18n";
import {
  analyzeFiles,
  cancelConversion,
  startBatchConversion,
  type BatchSummary,
  type Category,
  type FileMetadata,
  type ProgressPayload,
} from "../lib/ipc";
import { isPending, planJobs, toOptions, type QueueItem, type Settings } from "../lib/jobs";

export const SETTINGS_KEY = "catail-convert.settings";

export const defaultSettings = (): Settings => ({
  lang: systemLanguage(),
  cat: "orange",
  quality: 85,
  maxWidth: null,
  maxHeight: null,
  stripMetadata: true,
  outputMode: "beside",
  outputDir: null,
  csvDelimiter: "auto",
  pdfRanges: "",
  icoSizes: [16, 24, 32, 48, 64, 128, 256],
  videoHeight: null,
  gifFps: 12,
  gifWidth: 480,
  combineImages: true,
  mergePdfs: false,
  followCatail: true,
  autoQueue: false,
});

interface State {
  items: QueueItem[];
  settings: Settings;
  running: boolean;
  /** The last finished run. */
  summary: BatchSummary | null;
  /** Job id → list item ids, for the run in progress. */
  members: Record<string, string[]>;
  /** Paths being read right now (the mascot looks busy meanwhile). */
  analyzing: number;
  notice: string | null;

  addPaths: (paths: string[]) => Promise<void>;
  remove: (id: string) => void;
  clear: () => void;
  setTarget: (id: string, target: string) => void;
  setGroupTarget: (category: Category, target: string) => void;
  updateSettings: (patch: Partial<Settings>) => void;
  applyProgress: (payload: ProgressPayload) => void;
  convert: () => Promise<BatchSummary | null>;
  stop: () => void;
  setNotice: (notice: string | null) => void;
}

let nextId = 0;

/** Turns what Rust reported about a file into a row of the list. */
export async function toItem(meta: FileMetadata, preferred?: string): Promise<QueueItem> {
  let decodedPath: string | null = null;
  let error = meta.error;
  if (meta.needs_webview_decode && !error) {
    try {
      decodedPath = await decodeAvifToPng(meta.path);
    } catch {
      error = "avif";
    }
  }
  const target = preferred && meta.targets.includes(preferred) ? preferred : (meta.targets[0] ?? "");
  return {
    ...meta,
    error,
    id: `item-${nextId++}`,
    target,
    status: "idle",
    progress: 0,
    outputs: [],
    outputBytes: null,
    savedBytes: null,
    failure: null,
    decodedPath,
  };
}

export const useConvertStore = create<State>()(
  persist(
    (set, get) => ({
      items: [],
      settings: defaultSettings(),
      running: false,
      summary: null,
      members: {},
      analyzing: 0,
      notice: null,

      addPaths: async (paths) => {
        const known = new Set(get().items.map((i) => i.path));
        const fresh = [...new Set(paths)].filter((p) => !known.has(p));
        if (fresh.length === 0) return;
        set((s) => ({ analyzing: s.analyzing + 1 }));
        try {
          const metas = await analyzeFiles(fresh);
          // A new file of a group follows the target the group is already set to.
          const groupTarget = (c: Category) => get().items.find((i) => i.category === c)?.target;
          const items = await Promise.all(metas.map((m) => toItem(m, groupTarget(m.category))));
          set((s) => ({ items: [...s.items, ...items], summary: null }));
        } finally {
          set((s) => ({ analyzing: s.analyzing - 1 }));
        }
      },

      remove: (id) => set((s) => ({ items: s.items.filter((i) => i.id !== id) })),
      clear: () => set({ items: [], summary: null }),

      setTarget: (id, target) =>
        set((s) => ({
          items: s.items.map((i) =>
            i.id === id ? { ...i, target, status: i.status === "processing" ? i.status : "idle", failure: null } : i,
          ),
        })),

      setGroupTarget: (category, target) =>
        set((s) => ({
          items: s.items.map((i) =>
            i.category === category && i.targets.includes(target) && i.status !== "processing"
              ? { ...i, target, status: "idle", failure: null }
              : i,
          ),
        })),

      updateSettings: (patch) => set((s) => ({ settings: { ...s.settings, ...patch } })),

      applyProgress: (p) => {
        const ids = get().members[p.job_id];
        if (!ids) return;
        // A joint job (one PDF from many) reports its result on its first member.
        set((s) => ({
          items: s.items.map((item) => {
            const at = ids.indexOf(item.id);
            if (at < 0) return item;
            if (p.status === "processing") return { ...item, status: "processing", progress: p.progress };
            if (p.status === "error") return { ...item, status: "error", progress: 100, failure: p.error };
            return {
              ...item,
              status: "completed",
              progress: 100,
              outputs: at === 0 ? p.outputs : [],
              outputBytes: at === 0 ? p.output_bytes : null,
              savedBytes: at === 0 ? p.saved_bytes : null,
              failure: null,
            };
          }),
        }));
      },

      convert: async () => {
        const { items, settings, running } = get();
        if (running) return null;
        const plan = planJobs(items, settings);
        if (plan.jobs.length === 0) return null;
        const pendingIds = new Set(items.filter(isPending).map((i) => i.id));
        set((s) => ({
          running: true,
          summary: null,
          members: plan.members,
          items: s.items.map((i) => (pendingIds.has(i.id) ? { ...i, status: "processing", progress: 0, failure: null } : i)),
        }));
        try {
          const summary = await startBatchConversion(plan.jobs, toOptions(settings));
          set({ summary });
          return summary;
        } catch (e) {
          set({ notice: String(e) });
          return null;
        } finally {
          set((s) => ({
            running: false,
            // Anything the run never reported on goes back to waiting.
            items: s.items.map((i) => (i.status === "processing" ? { ...i, status: "idle", progress: 0 } : i)),
          }));
        }
      },

      stop: () => {
        void cancelConversion();
      },

      setNotice: (notice) => set({ notice }),
    }),
    {
      name: SETTINGS_KEY,
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({ settings: s.settings }),
      merge: (persisted, current) => ({
        ...current,
        settings: { ...current.settings, ...((persisted as { settings?: Partial<Settings> })?.settings ?? {}) },
      }),
    },
  ),
);

// Development only: lets the browser preview fill the list without the app.
if (import.meta.env.DEV) (window as unknown as { __convertStore: typeof useConvertStore }).__convertStore = useConvertStore;

// The other window changed a setting: take it over.
window.addEventListener("storage", (e) => {
  if (e.key === SETTINGS_KEY) void useConvertStore.persist.rehydrate();
});

/** Translation bound to the current language. */
export function useT() {
  const lang = useConvertStore((s) => s.settings.lang);
  return (key: string, vars?: Record<string, string | number>) => translate(lang, key, vars);
}

/** An error code from Rust ("PDF_PASSWORD", "x.pdf: PDF_RANGE:9") in the user's language. */
export function describeError(lang: "tr" | "en", raw: string | null): string {
  if (!raw) return "";
  const text = raw.replace(/^Error:\s*/, "");
  const match = text.match(/\b(FFMPEG_MISSING|CATAIL_MISSING|PDF_PASSWORD|PDF_NO_TEXT|PDF_RANGE|NO_SYSTEM_FONT|CLIPBOARD_EMPTY|NETWORK|CHECKSUM|BUSY|cancelled|avif)\b(?::(.*))?/);
  if (!match) return text;
  const [, code, rest] = match;
  return translate(lang, `errors.${code}`, { x: (rest ?? "").trim() });
}
