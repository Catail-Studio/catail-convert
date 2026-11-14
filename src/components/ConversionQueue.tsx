// The list: files grouped by kind, a target picker per file and per group, sizes before and
// after, progress, and what to do with each result.
import {
  Archive,
  Braces,
  Check,
  CircleAlert,
  ClipboardCheck,
  Copy,
  File,
  FileText,
  Film,
  Folder,
  FolderOpen,
  ImageIcon,
  ListPlus,
  LoaderCircle,
  X,
  type LucideIcon,
} from "lucide-react";
import { useState } from "react";
import { translate } from "../i18n";
import { changePercent, formatBytes } from "../lib/format";
import { copyOutputToClipboard, revealInFolder, type Category } from "../lib/ipc";
import { addToQueue, useCatail } from "../lib/catail";
import { commonTargets, GROUP_ORDER, type QueueItem } from "../lib/jobs";
import { describeError, useConvertStore, useT } from "../store/useConvertStore";

const ICONS: Record<Category, LucideIcon> = {
  image: ImageIcon,
  document: FileText,
  data: Braces,
  archive: Archive,
  media: Film,
  folder: Folder,
  unknown: File,
};

export function targetLabel(lang: "tr" | "en", target: string): string {
  const key = `targets.${target}`;
  const label = translate(lang, key);
  return label === key ? target.toUpperCase() : label;
}

interface Props {
  ffmpegReady: boolean;
  onInstallFfmpeg: () => void;
}

export function ConversionQueue({ ffmpegReady, onInstallFfmpeg }: Props) {
  const items = useConvertStore((s) => s.items);
  const settings = useConvertStore((s) => s.settings);
  const updateSettings = useConvertStore((s) => s.updateSettings);
  const setGroupTarget = useConvertStore((s) => s.setGroupTarget);
  const running = useConvertStore((s) => s.running);
  const t = useT();
  const lang = settings.lang;

  const groups = GROUP_ORDER.map((category) => ({
    category,
    items: items.filter((i) => i.category === category),
  })).filter((g) => g.items.length > 0);

  return (
    <div className="queue">
      {groups.map(({ category, items: groupItems }) => {
        const Icon = ICONS[category];
        const usable = groupItems.filter((i) => !i.error);
        const shared = commonTargets(usable);
        const current = usable.every((i) => i.target === usable[0]?.target) ? (usable[0]?.target ?? "") : "";
        const pdfCount = groupItems.filter((i) => i.format === "pdf" && !i.error).length;
        const imagePdfCount = usable.filter((i) => i.target === "pdf").length;
        return (
          <section key={category} className="group">
            <header className="group__header">
              <h2>
                <Icon size={16} />
                {t(`groups.${category}`)}
                <span className="group__count">{groupItems.length}</span>
              </h2>
              <div className="group__tools">
                {category === "image" && imagePdfCount > 1 && (
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={settings.combineImages}
                      onChange={(e) => updateSettings({ combineImages: e.target.checked })}
                    />
                    {t("queue.combinePdf")}
                  </label>
                )}
                {category === "document" && pdfCount > 1 && (
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={settings.mergePdfs}
                      onChange={(e) => updateSettings({ mergePdfs: e.target.checked })}
                    />
                    {t("queue.mergePdf")}
                  </label>
                )}
                {shared.length > 0 && groupItems.length > 1 && (
                  <label className="group__all">
                    {t("queue.allTo")}
                    <select
                      value={current}
                      disabled={running}
                      onChange={(e) => e.target.value && setGroupTarget(category, e.target.value)}
                    >
                      {current === "" && <option value="">—</option>}
                      {shared.map((target) => (
                        <option key={target} value={target}>
                          {targetLabel(lang, target)}
                        </option>
                      ))}
                    </select>
                  </label>
                )}
              </div>
            </header>
            {category === "media" && !ffmpegReady && (
              <div className="group__notice">
                <CircleAlert size={15} />
                {t("queue.needsFfmpeg")}
                <button className="btn btn--small btn--accent" onClick={onInstallFfmpeg}>
                  {t("queue.installFfmpeg")}
                </button>
              </div>
            )}
            <ul className="rows">
              {groupItems.map((item) => (
                <Row
                  key={item.id}
                  item={item}
                  joined={
                    (category === "image" && settings.combineImages && imagePdfCount > 1 && item.target === "pdf") ||
                    (category === "document" && settings.mergePdfs && pdfCount > 1 && item.format === "pdf")
                  }
                />
              ))}
            </ul>
          </section>
        );
      })}
    </div>
  );
}

function Row({ item, joined }: { item: QueueItem; joined: boolean }) {
  const setTarget = useConvertStore((s) => s.setTarget);
  const remove = useConvertStore((s) => s.remove);
  const running = useConvertStore((s) => s.running);
  const lang = useConvertStore((s) => s.settings.lang);
  const t = useT();
  const [copied, setCopied] = useState(false);
  const [queued, setQueued] = useState(false);
  const catail = useCatail((s) => s.peer);
  const setNotice = useConvertStore((s) => s.setNotice);
  const output = item.outputs[0];

  const enqueue = async () => {
    try {
      await addToQueue(item.outputs);
      setQueued(true);
      setNotice(t("catail.queued"));
    } catch (e) {
      setNotice(describeError(lang, String(e)));
    }
  };

  const copy = async () => {
    if (!output) return;
    await copyOutputToClipboard(output);
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
  };

  const pct = item.outputBytes != null ? changePercent(item.size, item.outputBytes) : null;
  const smaller = item.outputBytes != null && item.outputBytes < item.size;

  return (
    <li className={`row row--${item.status}${item.error ? " row--unusable" : ""}`}>
      <div className="row__name" title={item.path}>
        <span className="row__file">{item.name}</span>
        <span className="row__meta">
          <span className="badge">{item.format.toUpperCase() || "?"}</span>
          {item.from_catail ? (
            <span className="badge badge--catail">{t("catail.fromCatail")}</span>
          ) : (
            item.staged && <span className="badge badge--soft">{t("queue.pasted")}</span>
          )}
          {joined && <span className="badge badge--soft">{t("queue.joined")}</span>}
        </span>
      </div>

      <div className="row__target">
        {item.error ? (
          <span className="row__error">{describeError(lang, item.error) || t("errors.unsupported")}</span>
        ) : (
          <>
            <span className="row__arrow">→</span>
            <select
              value={item.target}
              disabled={running || item.status === "processing"}
              onChange={(e) => setTarget(item.id, e.target.value)}
              aria-label={item.name}
            >
              {item.targets.map((target) => (
                <option key={target} value={target}>
                  {targetLabel(lang, target)}
                </option>
              ))}
            </select>
          </>
        )}
      </div>

      <div className="row__result">
      <div className="row__size">
        <span>{formatBytes(item.size, lang)}</span>
        {item.outputBytes != null && (
          <>
            <span className="row__arrow">→</span>
            <span>{formatBytes(item.outputBytes, lang)}</span>
            {pct && <span className={`delta ${smaller ? "delta--down" : "delta--up"}`}>({pct})</span>}
          </>
        )}
        {item.outputs.length > 1 && <span className="badge badge--soft">{t("queue.outputs", { n: item.outputs.length })}</span>}
      </div>

      <div className="row__status">
        {item.status === "processing" && (
          <div className="progress" title={t("queue.processing")}>
            <div className="progress__bar" style={{ width: `${Math.max(4, item.progress)}%` }} />
          </div>
        )}
        {item.status === "completed" && (
          <span className="status status--ok">
            <Check size={15} />
            {t("queue.completed")}
          </span>
        )}
        {item.status === "error" && (
          <span className="status status--error" title={item.failure ?? ""}>
            <CircleAlert size={15} />
            <span>{describeError(lang, item.failure) || t("queue.error")}</span>
          </span>
        )}
        {item.status === "idle" && !item.error && (
          <span className="status">
            {running ? <LoaderCircle size={14} className="spin" /> : null}
            {t("queue.waiting")}
          </span>
        )}
      </div>
      </div>

      <div className="row__actions">
        {output && (
          <>
            <button className="icon-btn" data-label={t("queue.reveal")} onClick={() => void revealInFolder(output)}>
              <FolderOpen size={16} />
            </button>
            <button className="icon-btn" data-label={copied ? t("queue.copied") : t("queue.copy")} onClick={() => void copy()}>
              {copied ? <ClipboardCheck size={16} /> : <Copy size={16} />}
            </button>
            {catail.installed && (
              <button
                className={`icon-btn${queued ? " icon-btn--done" : ""}`}
                data-label={(catail.queue?.count ?? 0) > 0 ? t("catail.addToQueue") : t("catail.createQueue")}
                onClick={() => void enqueue()}
              >
                <ListPlus size={16} />
              </button>
            )}
          </>
        )}
        <button
          className="icon-btn icon-btn--danger"
          data-label={t("queue.remove")}
          disabled={item.status === "processing"}
          onClick={() => remove(item.id)}
        >
          <X size={16} />
        </button>
      </div>
    </li>
  );
}
