// The studio's drop target: the cat in its box, file/folder pickers and the Ctrl+V hint. The
// whole window takes drops (StudioWindow listens); this shows what the cat thinks of them.
import { open } from "@tauri-apps/plugin-dialog";
import { ClipboardPaste, FilePlus2, FolderPlus } from "lucide-react";
import { useT } from "../store/useConvertStore";
import { CatMascot, type MascotState } from "./CatMascot";

interface Props {
  state: MascotState;
  progress: number;
  /** Replaces the Ctrl+V hint (with Catail installed, Ctrl+V can bring its queue in). */
  pasteHint?: string;
  onPaths: (paths: string[]) => void;
  onPaste: () => void;
}

export function DropzoneArea({ state, progress, pasteHint, onPaths, onPaste }: Props) {
  const t = useT();

  const pickFiles = async () => {
    const picked = await open({ multiple: true, directory: false });
    if (picked) onPaths(Array.isArray(picked) ? picked : [picked]);
  };
  const pickFolder = async () => {
    const picked = await open({ multiple: false, directory: true });
    if (typeof picked === "string") onPaths([picked]);
  };

  const caption =
    state === "dragover"
      ? t("drop.release")
      : state === "converting"
        ? t("drop.working", { n: Math.round(progress) })
        : state === "success"
          ? t("drop.done")
          : t("drop.title");

  return (
    <section className={`dropzone dropzone--${state}`}>
      <CatMascot state={state} progress={progress} size={210} />
      <p className="dropzone__caption">{caption}</p>
      <p className="dropzone__hint">{t("drop.hint")}</p>
      <div className="dropzone__actions">
        <button className="btn btn--accent" onClick={pickFiles}>
          <FilePlus2 size={16} />
          {t("drop.pick")}
        </button>
        <button className="btn" onClick={pickFolder}>
          <FolderPlus size={16} />
          {t("drop.pickFolder")}
        </button>
      </div>
      <button className="dropzone__paste" onClick={onPaste}>
        <ClipboardPaste size={14} />
        {pasteHint ?? t("drop.paste")}
      </button>
    </section>
  );
}
