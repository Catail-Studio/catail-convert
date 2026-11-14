// The floating cat box (tray or Alt+C): drop files on the cat, pick a format from the bubbles,
// one click converts. Results go next to the originals with the studio's settings.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { FolderOpen, LayoutGrid, ListPlus, Package, RotateCcw, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { addToQueue, queueCount, queuePaths, useCatail } from "../lib/catail";
import { usePasteShortcut, useFileDrop } from "../lib/hooks";
import {
  analyzeFiles,
  ffmpegStatus,
  hideDropzone,
  onBoxFiles,
  onProgress,
  packOutputs,
  pasteFromClipboard,
  revealInFolder,
  showMain,
  startBatchConversion,
  takeBoxFiles,
} from "../lib/ipc";
import { commonTargets, planJobs, toOptions, type QueueItem } from "../lib/jobs";
import { describeError, toItem, useConvertStore, useT } from "../store/useConvertStore";
import { CatMascot, type MascotState } from "./CatMascot";
import { targetLabel } from "./ConversionQueue";

type Phase = "idle" | "choose" | "converting" | "success";

export function MiniDropzone() {
  const t = useT();
  const settings = useConvertStore((s) => s.settings);
  const [over, setOver] = useState(false);
  const [phase, setPhase] = useState<Phase>("idle");
  const [items, setItems] = useState<QueueItem[]>([]);
  const [progress, setProgress] = useState<Record<string, number>>({});
  const [outputs, setOutputs] = useState<string[]>([]);
  const [message, setMessage] = useState<string | null>(null);
  const members = useRef<Record<string, string[]>>({});
  const catail = useCatail((s) => s.peer);
  const waiting = queueCount(catail);
  const [queued, setQueued] = useState(false);
  const resetTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const reset = () => {
    setPhase("idle");
    setItems([]);
    setOutputs([]);
    setProgress({});
    setMessage(null);
    setQueued(false);
  };

  useEffect(() => {
    const unlisten = onProgress((p) => {
      if (!members.current[p.job_id]) return;
      setProgress((prev) => ({ ...prev, [p.job_id]: p.progress }));
    });
    return () => void unlisten.then((fn) => fn());
  }, []);

  // Esc hides the box.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && void hideDropzone();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const take = async (paths: string[]) => {
    if (phase === "converting") return;
    if (resetTimer.current) clearTimeout(resetTimer.current);
    setMessage(null);
    setOutputs([]);
    const metas = await analyzeFiles(paths);
    // Audio and video may need FFmpeg's one-time download: the studio asks about that.
    if (metas.some((m) => m.needs_ffmpeg)) {
      const status = await ffmpegStatus().catch(() => ({ installed: false }));
      if (!status.installed) {
        await showMain(paths);
        reset();
        return;
      }
    }
    const fresh = await Promise.all(metas.map((m) => toItem(m)));
    setItems(fresh.filter((i) => !i.error));
    if (fresh.every((i) => i.error)) {
      setMessage(t("errors.unsupported"));
      setPhase("idle");
      return;
    }
    setPhase("choose");
  };

  useFileDrop({ onOver: setOver, onDrop: (paths) => void take(paths) });

  // Catail's "Dönüştür" hands its capture to the box: now, and whenever the box is open.
  const takeRef = useRef(take);
  takeRef.current = take;
  useEffect(() => {
    const pick = () =>
      void takeBoxFiles()
        .then((paths) => (paths.length > 0 ? takeRef.current(paths) : undefined))
        .catch(() => undefined);
    pick();
    const unlisten = onBoxFiles(pick);
    return () => void unlisten.then((fn) => fn());
  }, []);

  const enqueue = async () => {
    try {
      await addToQueue(outputs);
      setQueued(true);
      setMessage(null);
    } catch (e) {
      setMessage(describeError(settings.lang, String(e)));
    }
  };
  usePasteShortcut(async () => {
    try {
      await take(await pasteFromClipboard(t("paste.stem")));
    } catch (e) {
      setMessage(describeError(settings.lang, String(e)));
    }
  });

  const choices = (() => {
    const shared = commonTargets(items);
    const allImages = items.length > 1 && items.every((i) => i.category === "image");
    // Several images: "one PDF" is the joint choice.
    return allImages ? shared.map((t) => (t === "pdf" ? "pdf-all" : t)) : shared;
  })();

  const convert = async (choice: string) => {
    const target = choice === "pdf-all" ? "pdf" : choice;
    const list = items.map((i) => ({ ...i, target }));
    const plan = planJobs(list, { ...settings, combineImages: choice === "pdf-all", mergePdfs: false });
    members.current = plan.members;
    setProgress(Object.fromEntries(plan.jobs.map((j) => [j.job_id, 0])));
    setPhase("converting");
    try {
      const summary = await startBatchConversion(plan.jobs, toOptions(settings));
      setOutputs(summary.outputs);
      if (summary.succeeded === 0) {
        setMessage(t("footer.failed", { n: summary.failed }));
        setPhase("choose");
        return;
      }
      if (summary.failed > 0) setMessage(t("footer.failed", { n: summary.failed }));
      setPhase("success");
      resetTimer.current = setTimeout(reset, 15000);
      if (settings.autoQueue && useCatail.getState().peer.installed) {
        await addToQueue(summary.outputs).then(() => setQueued(true)).catch(() => undefined);
      }
    } catch (e) {
      setMessage(describeError(settings.lang, String(e)));
      setPhase("choose");
    }
  };

  const values = Object.values(progress);
  const pct = values.length ? values.reduce((a, b) => a + b, 0) / values.length : 0;
  const mascot: MascotState = over ? "dragover" : phase === "converting" ? "converting" : phase === "success" ? "success" : "idle";

  return (
    <div className={`mini mini--${phase}${over ? " mini--over" : ""}`}>
      <div className="mini__bar" data-tauri-drag-region>
        <button className="icon-btn icon-btn--small" data-label={t("mini.openStudio")} onClick={() => void showMain(items.map((i) => i.path))}>
          <LayoutGrid size={14} />
        </button>
        <button className="icon-btn icon-btn--small" data-label={t("mini.hide")} onClick={() => void getCurrentWindow().hide()}>
          <X size={14} />
        </button>
      </div>

      <div className="mini__cat" data-tauri-drag-region>
        <CatMascot state={mascot} progress={pct} size={170} />
      </div>

      <div className="mini__panel">
        {phase === "idle" && <p className="mini__caption">{over ? t("drop.release") : (message ?? t("mini.idle"))}</p>}
        {phase === "idle" && !over && waiting > 0 && (
          <div className="bubbles">
            <button
              className="bubble bubble--action"
              onClick={() => void queuePaths(catail.queue?.items ?? [], t("catail.text")).then((paths) => take(paths))}
            >
              <ListPlus size={14} />
              {t("catail.takeQueueShort", { n: waiting })}
            </button>
          </div>
        )}

        {phase === "choose" && (
          <>
            <p className="mini__caption">
              {items.length > 1 ? t("mini.files", { n: items.length }) : items[0]?.name} · {t("mini.choose")}
            </p>
            {choices.length > 0 ? (
              <div className="bubbles">
                {choices.slice(0, 8).map((choice) => (
                  <button key={choice} className="bubble" onClick={() => void convert(choice)}>
                    {choice === "pdf-all" ? t("mini.allPdf") : targetLabel(settings.lang, choice)}
                  </button>
                ))}
              </div>
            ) : (
              <p className="mini__caption mini__caption--muted">{t("mini.noCommon")}</p>
            )}
            {message && <p className="mini__error">{message}</p>}
            <div className="mini__links">
              <button className="link" onClick={() => void showMain(items.map((i) => i.path)).then(reset)}>
                {t("mini.openStudio")}
              </button>
              <button className="link" onClick={reset}>
                {t("ffmpeg.cancel")}
              </button>
            </div>
          </>
        )}

        {phase === "converting" && <p className="mini__caption">{t("drop.working", { n: Math.round(pct) })}</p>}

        {phase === "success" && (
          <>
            <p className="mini__caption">{t("drop.done")}</p>
            {message && <p className="mini__error">{message}</p>}
            <div className="bubbles">
              {outputs[0] && (
                <button className="bubble bubble--action" onClick={() => void revealInFolder(outputs[0])}>
                  <FolderOpen size={14} />
                  {t("queue.reveal")}
                </button>
              )}
              {outputs.length > 1 && (
                <button
                  className="bubble bubble--action"
                  onClick={() => void packOutputs(outputs, "zip").then((zip) => revealInFolder(zip))}
                >
                  <Package size={14} />
                  {t("footer.zip")}
                </button>
              )}
              {catail.installed && (
                <button className="bubble bubble--action" disabled={queued} onClick={() => void enqueue()}>
                  <ListPlus size={14} />
                  {queued ? t("queue.completed") : waiting > 0 ? t("catail.addToQueue") : t("catail.createQueue")}
                </button>
              )}
              <button className="bubble bubble--ghost" onClick={reset}>
                <RotateCcw size={14} />
                {t("mini.again")}
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
