// The main window: the cat on the left, the list on the right, output and progress below.
import { open } from "@tauri-apps/plugin-dialog";
import { Box, FolderOpen, Link2, ListPlus, Package, Play, Settings2, Square, Trash2, WifiOff } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import studioLogoLight from "../assets/catail-studio-light.png";
import studioLogo from "../assets/catail-studio.png";
import { addToQueue, queueCount, queuePaths, useCatail } from "../lib/catail";
import { formatBytes } from "../lib/format";
import { usePasteShortcut, useFileDrop } from "../lib/hooks";
import { ffmpegStatus, onAddPaths, onProgress, packOutputs, pasteFromClipboard, revealInFolder, takeStartupFiles, toggleDropzone } from "../lib/ipc";
import { isPending } from "../lib/jobs";
import { describeError, useConvertStore, useT } from "../store/useConvertStore";
import type { MascotState } from "./CatMascot";
import { ConversionQueue } from "./ConversionQueue";
import { DropzoneArea } from "./DropzoneArea";
import { FfmpegPromptModal } from "./FfmpegPromptModal";
import { SettingsDrawer } from "./SettingsDrawer";

export function StudioWindow() {
  const t = useT();
  const items = useConvertStore((s) => s.items);
  const settings = useConvertStore((s) => s.settings);
  const running = useConvertStore((s) => s.running);
  const summary = useConvertStore((s) => s.summary);
  const notice = useConvertStore((s) => s.notice);
  const analyzing = useConvertStore((s) => s.analyzing);
  const { addPaths, convert, stop, clear, updateSettings, applyProgress, setNotice } = useConvertStore.getState();

  const [dragging, setDragging] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [ffmpegReady, setFfmpegReady] = useState(true);
  const [askFfmpeg, setAskFfmpeg] = useState<null | "install" | "convert">(null);
  const [celebrate, setCelebrate] = useState(false);
  const [zipPath, setZipPath] = useState<string | null>(null);
  const catail = useCatail((s) => s.peer);
  const waiting = queueCount(catail);

  useEffect(() => {
    void ffmpegStatus().then((s) => setFfmpegReady(s.installed)).catch(() => setFfmpegReady(false));
    void takeStartupFiles()
      .then((paths) => (paths.length > 0 ? addPaths(paths) : undefined))
      .catch(() => undefined);
    const unlistenProgress = onProgress(applyProgress);
    const unlistenAdd = onAddPaths((paths) => void addPaths(paths));
    return () => {
      void unlistenProgress.then((fn) => fn());
      void unlistenAdd.then((fn) => fn());
    };
  }, [addPaths, applyProgress]);

  useFileDrop({ onOver: setDragging, onDrop: (paths) => void addPaths(paths) });

  const paste = async () => {
    try {
      await addPaths(await pasteFromClipboard(t("paste.stem")));
    } catch (e) {
      setNotice(describeError(settings.lang, String(e)));
    }
  };
  usePasteShortcut(() => void paste());

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), 4200);
    return () => clearTimeout(timer);
  }, [notice, setNotice]);

  const pending = items.filter(isPending);
  const progress = useMemo(() => {
    const active = items.filter((i) => i.status !== "idle" || running);
    if (active.length === 0) return 0;
    return active.reduce((sum, i) => sum + (i.status === "completed" || i.status === "error" ? 100 : i.progress), 0) / active.length;
  }, [items, running]);

  const mascot: MascotState = dragging ? "dragover" : running || analyzing > 0 ? "converting" : celebrate ? "success" : "idle";

  const run = async () => {
    setZipPath(null);
    const needsFfmpeg = pending.some((i) => i.needs_ffmpeg);
    if (needsFfmpeg && !ffmpegReady) {
      setAskFfmpeg("convert");
      return;
    }
    await finishRun();
  };

  const finishRun = async () => {
    const result = await convert();
    if (result && result.succeeded > 0) {
      setCelebrate(true);
      setTimeout(() => setCelebrate(false), 5200);
      // Straight on into Catail's queue, ready for one Ctrl+V.
      const { settings: now } = useConvertStore.getState();
      if (now.autoQueue && useCatail.getState().peer.installed) await sendToQueue(result.outputs);
    }
  };

  const onFfmpegDone = (ready: boolean) => {
    const reason = askFfmpeg;
    setAskFfmpeg(null);
    if (ready) setFfmpegReady(true);
    // Declined: everything else still converts; audio/video report FFmpeg missing.
    if (reason === "convert") void finishRun();
  };

  const chooseFolder = async () => {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string") updateSettings({ outputMode: "folder", outputDir: picked });
  };

  const outputs = items.flatMap((i) => i.outputs);

  const sendToQueue = async (paths: string[]) => {
    try {
      await addToQueue(paths);
      setNotice(t("catail.queued"));
    } catch (e) {
      setNotice(describeError(settings.lang, String(e)));
    }
  };

  /** "Kuyruktakileri dönüştür": Catail's queue joins the list. */
  const takeQueue = async () => {
    const items = useCatail.getState().peer.queue?.items ?? [];
    try {
      await addPaths(await queuePaths(items, t("catail.text")));
    } catch (e) {
      setNotice(describeError(settings.lang, String(e)));
    }
  };
  const zip = async () => {
    try {
      const path = await packOutputs(outputs, "zip");
      setZipPath(path);
      await revealInFolder(path);
    } catch (e) {
      setNotice(String(e));
    }
  };

  return (
    <div className={`studio${dragging ? " studio--dragging" : ""}`}>
      <header className="studio__header">
        <div className="brand">
          <img className="brand__logo brand__logo--dark-ink" src={studioLogo} alt="Catail Studio" />
          <img className="brand__logo brand__logo--light-ink" src={studioLogoLight} alt="" />
          <span className="brand__app">Convert</span>
        </div>
        <span className="pill" title={t("app.offlineHint")}>
          <WifiOff size={13} />
          {t("app.offline")}
        </span>
        {catail.running && (
          <span className="pill pill--catail" title={t("catail.linkedHint")}>
            <Link2 size={13} />
            {t("catail.linked")}
          </span>
        )}
        <div className="studio__header-actions">
          <button className="btn btn--ghost" title={t("app.catBoxHint")} onClick={() => void toggleDropzone()}>
            <Box size={16} />
            {t("app.catBox")}
          </button>
          <button className="btn btn--ghost" onClick={() => setSettingsOpen(true)}>
            <Settings2 size={16} />
            {t("app.settings")}
          </button>
        </div>
      </header>

      <main className="studio__main">
        <DropzoneArea
          state={mascot}
          progress={progress}
          pasteHint={catail.installed ? t("catail.pasteHint") : undefined}
          onPaths={(p) => void addPaths(p)}
          onPaste={() => void paste()}
        />
        <div className="studio__list">
          {waiting > 0 && (
            <div className="catail-strip">
              <span className="catail-strip__cat" aria-hidden="true" />
              <span>{t("catail.queueWaiting", { n: waiting })}</span>
              <button className="btn btn--small btn--accent" disabled={running} onClick={() => void takeQueue()}>
                {t("catail.takeQueue")}
              </button>
            </div>
          )}
          {items.length === 0 ? (
            <div className="empty">
              <p className="empty__title">{t("app.offlineHint")}</p>
              <ul className="empty__formats">
                <li>PNG · JPG · WEBP · AVIF · SVG · ICO · BMP · TIFF</li>
                <li>MD · TXT · HTML · PDF</li>
                <li>JSON · CSV · YAML · TOML · XML</li>
                <li>ZIP · TAR.GZ</li>
                <li>MP4 · MKV · MOV · WEBM · MP3 · WAV · FLAC · OGG</li>
              </ul>
            </div>
          ) : (
            <ConversionQueue ffmpegReady={ffmpegReady} onInstallFfmpeg={() => setAskFfmpeg("install")} />
          )}
        </div>
      </main>

      <footer className="studio__footer">
        <div className="output">
          <label className="radio">
            <input
              type="radio"
              name="output"
              checked={settings.outputMode === "beside"}
              onChange={() => updateSettings({ outputMode: "beside" })}
            />
            {t("footer.beside")}
          </label>
          <label className="radio">
            <input
              type="radio"
              name="output"
              checked={settings.outputMode === "folder"}
              onChange={() => (settings.outputDir ? updateSettings({ outputMode: "folder" }) : void chooseFolder())}
            />
            {t("footer.folder")}
          </label>
          {settings.outputMode === "folder" && (
            <button className="folder-btn" title={settings.outputDir ?? ""} onClick={() => void chooseFolder()}>
              <FolderOpen size={14} />
              <span>{settings.outputDir ?? t("footer.choose")}</span>
            </button>
          )}
        </div>

        <div className="footer__progress">
          {running && (
            <div className="progress progress--big">
              <div className="progress__bar" style={{ width: `${Math.max(3, progress)}%` }} />
            </div>
          )}
          {!running && summary && (
            <p className="summary">
              {t("footer.summary", { ok: summary.succeeded, total: summary.total })}
              {summary.succeeded > 0 &&
                ` · ${
                  summary.saved_bytes >= 0
                    ? t("footer.saved", { size: formatBytes(summary.saved_bytes, settings.lang) })
                    : t("footer.grew", { size: formatBytes(-summary.saved_bytes, settings.lang) })
                }`}
              {summary.failed > 0 && <span className="summary__failed"> · {t("footer.failed", { n: summary.failed })}</span>}
            </p>
          )}
          {notice && <p className="notice">{notice}</p>}
        </div>

        <div className="footer__actions">
          {items.length > 0 && !running && (
            <button className="icon-btn" data-label={t("footer.clear")} onClick={clear}>
              <Trash2 size={17} />
            </button>
          )}
          {outputs.length > 0 && !running && (
            <>
              <button className="btn" onClick={() => void revealInFolder(zipPath ?? outputs[0])}>
                <FolderOpen size={16} />
                {t("footer.revealAll")}
              </button>
              {catail.installed && (
                <button className="btn" onClick={() => void sendToQueue(outputs)}>
                  <ListPlus size={16} />
                  {outputs.length > 1 ? t("catail.addAllToQueue") : waiting > 0 ? t("catail.addToQueue") : t("catail.createQueue")}
                </button>
              )}
              {outputs.length > 1 && (
                <button className="btn" onClick={() => void zip()}>
                  <Package size={16} />
                  {zipPath ? t("footer.zipDone") : t("footer.zip")}
                </button>
              )}
            </>
          )}
          {running ? (
            <button className="btn btn--danger" onClick={stop}>
              <Square size={15} />
              {t("footer.stop")}
            </button>
          ) : (
            <button className="btn btn--accent btn--big" disabled={pending.length === 0} onClick={() => void run()}>
              <Play size={16} />
              {t("footer.convert")}
            </button>
          )}
        </div>
      </footer>

      <SettingsDrawer open={settingsOpen} onClose={() => setSettingsOpen(false)} ffmpegReady={ffmpegReady} />
      <FfmpegPromptModal open={askFfmpeg !== null} onDone={onFfmpegDone} />
    </div>
  );
}
