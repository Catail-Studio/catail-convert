// The one-time question before anything goes online: download FFmpeg for audio and video?
// Nothing is downloaded until the user presses the button.
import { Download, ShieldCheck, X } from "lucide-react";
import { useEffect, useState } from "react";
import { formatBytes } from "../lib/format";
import { checkOrInstallFfmpeg, onFfmpegProgress, type DownloadProgress } from "../lib/ipc";
import { describeError, useConvertStore, useT } from "../store/useConvertStore";

interface Props {
  open: boolean;
  /** `true` once FFmpeg is ready, `false` when the user declined or closed it. */
  onDone: (ready: boolean) => void;
}

export function FfmpegPromptModal({ open, onDone }: Props) {
  const t = useT();
  const lang = useConvertStore((s) => s.settings.lang);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<DownloadProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) {
      setBusy(false);
      setProgress(null);
      setError(null);
    }
  }, [open]);

  useEffect(() => {
    const unlisten = onFfmpegProgress(setProgress);
    return () => void unlisten.then((fn) => fn());
  }, []);

  if (!open) return null;

  const install = async () => {
    setBusy(true);
    setError(null);
    try {
      await checkOrInstallFfmpeg();
      setProgress({ stage: "done", downloaded: 0, total: null });
      setTimeout(() => onDone(true), 700);
    } catch (e) {
      setError(describeError(lang, String(e)));
      setBusy(false);
    }
  };

  const status = (() => {
    if (!progress) return null;
    switch (progress.stage) {
      case "checksum":
        return t("ffmpeg.checksum");
      case "download":
        return t("ffmpeg.download", {
          done: formatBytes(progress.downloaded, lang),
          total: progress.total ? formatBytes(progress.total, lang) : "?",
        });
      case "unpack":
        return t("ffmpeg.unpack");
      case "done":
        return t("ffmpeg.done");
    }
  })();
  const pct =
    progress?.stage === "download" && progress.total
      ? (progress.downloaded / progress.total) * 100
      : progress?.stage === "unpack" || progress?.stage === "done"
        ? 100
        : 2;

  return (
    <div className="modal" role="dialog" aria-modal="true" aria-labelledby="ffmpeg-title">
      <div className="modal__card">
        <button className="icon-btn modal__close" data-label={t("ffmpeg.cancel")} disabled={busy} onClick={() => onDone(false)}>
          <X size={18} />
        </button>
        <h1 id="ffmpeg-title">{t("ffmpeg.title")}</h1>
        <p>{t("ffmpeg.body")}</p>
        <ul className="modal__facts">
          <li>{t("ffmpeg.what")}</li>
          <li>{t("ffmpeg.where")}</li>
        </ul>
        <p className="modal__privacy">
          <ShieldCheck size={16} />
          {t("ffmpeg.privacy")}
        </p>
        {busy && (
          <div className="modal__progress">
            <div className="progress progress--big">
              <div className="progress__bar" style={{ width: `${pct}%` }} />
            </div>
            <small>{status}</small>
          </div>
        )}
        {error && <p className="modal__error">{t("ffmpeg.error", { msg: error })}</p>}
        <div className="modal__actions">
          <button className="btn" disabled={busy} onClick={() => onDone(false)}>
            {t("ffmpeg.cancel")}
          </button>
          <button className="btn btn--accent" disabled={busy} onClick={() => void install()}>
            <Download size={16} />
            {t("ffmpeg.confirm")}
          </button>
        </div>
      </div>
    </div>
  );
}
