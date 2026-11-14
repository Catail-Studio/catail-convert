// Quality, size limits, privacy, CSV and PDF options, media settings, language and theme.
import { CircleCheck, CircleDashed, Link2, X } from "lucide-react";
import { useCatail } from "../lib/catail";
import { LANGUAGES } from "../i18n";
import { CAT_THEMES } from "../lib/cats";
import { useConvertStore, useT } from "../store/useConvertStore";

const ICO_SIZES = [16, 24, 32, 48, 64, 128, 256];

interface Props {
  open: boolean;
  onClose: () => void;
  ffmpegReady: boolean;
}

/** An empty field means "no limit". */
const toLimit = (value: string) => {
  const n = parseInt(value, 10);
  return Number.isFinite(n) && n > 0 ? n : null;
};

export function SettingsDrawer({ open, onClose, ffmpegReady }: Props) {
  const s = useConvertStore((st) => st.settings);
  const update = useConvertStore((st) => st.updateSettings);
  const t = useT();
  const catail = useCatail((st) => st.peer);

  return (
    <>
      <div className={`scrim${open ? " scrim--open" : ""}`} onClick={onClose} />
      <aside className={`drawer${open ? " drawer--open" : ""}`} aria-hidden={!open}>
        <header className="drawer__header">
          <h1>{t("settings.title")}</h1>
          <button className="icon-btn" data-label={t("mini.hide")} onClick={onClose}>
            <X size={18} />
          </button>
        </header>
        <div className="drawer__body">
          <section>
            <h2>{t("settings.image")}</h2>
            <label className="field">
              <span className="field__label">
                {t("settings.quality")} <strong>{s.quality}</strong>
              </span>
              <input
                type="range"
                min={1}
                max={100}
                value={s.quality}
                onChange={(e) => update({ quality: Number(e.target.value) })}
              />
              <small>{t("settings.qualityHint")}</small>
            </label>
            <div className="field">
              <span className="field__label">{t("settings.resize")}</span>
              <div className="field__pair">
                <label>
                  <small>{t("settings.width")}</small>
                  <input
                    type="number"
                    min={1}
                    placeholder="—"
                    value={s.maxWidth ?? ""}
                    onChange={(e) => update({ maxWidth: toLimit(e.target.value) })}
                  />
                </label>
                <label>
                  <small>{t("settings.height")}</small>
                  <input
                    type="number"
                    min={1}
                    placeholder="—"
                    value={s.maxHeight ?? ""}
                    onChange={(e) => update({ maxHeight: toLimit(e.target.value) })}
                  />
                </label>
                <span className="field__unit">{t("settings.px")}</span>
              </div>
            </div>
            <label className="check check--block">
              <input type="checkbox" checked={s.stripMetadata} onChange={(e) => update({ stripMetadata: e.target.checked })} />
              <span>
                {t("settings.strip")}
                <small>{t("settings.stripHint")}</small>
              </span>
            </label>
            <div className="field">
              <span className="field__label">{t("settings.ico")}</span>
              <div className="chips">
                {ICO_SIZES.map((size) => {
                  const on = s.icoSizes.includes(size);
                  return (
                    <button
                      key={size}
                      className={`chip${on ? " chip--on" : ""}`}
                      onClick={() =>
                        update({
                          icoSizes: on
                            ? s.icoSizes.filter((x) => x !== size).length > 0
                              ? s.icoSizes.filter((x) => x !== size)
                              : s.icoSizes
                            : [...s.icoSizes, size].sort((a, b) => a - b),
                        })
                      }
                    >
                      {size}
                    </button>
                  );
                })}
              </div>
            </div>
          </section>

          <section>
            <h2>{t("settings.document")}</h2>
            <label className="field">
              <span className="field__label">{t("settings.pdfRanges")}</span>
              <input
                type="text"
                placeholder="1-3, 5, 8-"
                value={s.pdfRanges}
                onChange={(e) => update({ pdfRanges: e.target.value })}
              />
              <small>{t("settings.pdfRangesHint")}</small>
            </label>
          </section>

          <section>
            <h2>{t("settings.data")}</h2>
            <label className="field">
              <span className="field__label">{t("settings.csv")}</span>
              <select value={s.csvDelimiter} onChange={(e) => update({ csvDelimiter: e.target.value })}>
                <option value="auto">{t("settings.csvAuto")}</option>
                <option value=",">{t("settings.comma")}</option>
                <option value=";">{t("settings.semicolon")}</option>
                <option value="\t">{t("settings.tab")}</option>
              </select>
            </label>
          </section>

          <section>
            <h2>{t("settings.media")}</h2>
            <p className={`ffmpeg-state${ffmpegReady ? " ffmpeg-state--ok" : ""}`}>
              {ffmpegReady ? <CircleCheck size={15} /> : <CircleDashed size={15} />}
              {ffmpegReady ? t("settings.ffmpegReady") : t("settings.ffmpegMissing")}
            </p>
            <label className="field">
              <span className="field__label">{t("settings.video")}</span>
              <select
                value={s.videoHeight ?? ""}
                onChange={(e) => update({ videoHeight: e.target.value ? Number(e.target.value) : null })}
              >
                <option value="">{t("settings.videoKeep")}</option>
                <option value="1080">1080p</option>
                <option value="720">720p</option>
                <option value="480">480p</option>
              </select>
            </label>
            <div className="field__pair">
              <label className="field">
                <span className="field__label">
                  {t("settings.gifFps")} <strong>{s.gifFps}</strong>
                </span>
                <input type="range" min={5} max={30} value={s.gifFps} onChange={(e) => update({ gifFps: Number(e.target.value) })} />
              </label>
              <label className="field">
                <span className="field__label">{t("settings.gifWidth")}</span>
                <select value={s.gifWidth} onChange={(e) => update({ gifWidth: Number(e.target.value) })}>
                  {[320, 480, 640, 800].map((w) => (
                    <option key={w} value={w}>
                      {w}px
                    </option>
                  ))}
                </select>
              </label>
            </div>
          </section>

          <section>
            <h2>{t("catail.settingsTitle")}</h2>
            <p className={`ffmpeg-state${catail.running ? " ffmpeg-state--ok" : ""}`}>
              {catail.running ? <Link2 size={15} /> : <CircleDashed size={15} />}
              {catail.running
                ? t("catail.stateRunning", { v: catail.version ?? "?" })
                : catail.installed
                  ? t("catail.stateInstalled")
                  : t("catail.stateMissing")}
            </p>
            {catail.installed && (
              <>
                <label className="check check--block">
                  <input type="checkbox" checked={s.followCatail} onChange={(e) => update({ followCatail: e.target.checked })} />
                  <span>
                    {t("catail.follow")}
                    <small>{t("catail.followHint")}</small>
                  </span>
                </label>
                <label className="check check--block">
                  <input type="checkbox" checked={s.autoQueue} onChange={(e) => update({ autoQueue: e.target.checked })} />
                  <span>
                    {t("catail.autoQueue")}
                    <small>{t("catail.autoQueueHint")}</small>
                  </span>
                </label>
              </>
            )}
          </section>

          <section>
            <h2>{t("settings.look")}</h2>
            <div className="field">
              <span className="field__label">{t("settings.language")}</span>
              <div className="segmented">
                {LANGUAGES.map(([code, name]) => (
                  <button key={code} className={s.lang === code ? "active" : ""} onClick={() => update({ lang: code, followCatail: false })}>
                    {name}
                  </button>
                ))}
              </div>
            </div>
            <div className="field">
              <span className="field__label">{t("settings.theme")}</span>
              <div className="themes">
                {CAT_THEMES.map((cat) => (
                  <button
                    key={cat}
                    data-cat={cat}
                    className={`theme-card${s.cat === cat ? " theme-card--on" : ""}`}
                    onClick={() => update({ cat, followCatail: false })}
                  >
                    <span className="theme-card__art" />
                    <span>{t(`themes.${cat}`)}</span>
                  </button>
                ))}
              </div>
            </div>
            <p className="muted">{t("settings.shortcut")}</p>
          </section>

          <section>
            <h2>{t("settings.limits")}</h2>
            <ul className="limits">
              <li>{t("settings.limitPdfPng")}</li>
              <li>{t("settings.limitHtmlPdf")}</li>
            </ul>
          </section>

          <p className="muted about">{t("settings.about")}</p>
        </div>
      </aside>
    </>
  );
}
