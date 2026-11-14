// One page, two windows: the studio ("main") and the floating cat box ("dropzone").
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { MiniDropzone } from "./components/MiniDropzone";
import { StudioWindow } from "./components/StudioWindow";
import { wearCat } from "./lib/cats";
import { studioSync } from "./lib/ipc";
import { useCatailBridge } from "./lib/catail";
import { useConvertStore } from "./store/useConvertStore";

function windowLabel(): string {
  try {
    return getCurrentWindow().label;
  } catch {
    return "main";
  }
}

export function App() {
  const [label] = useState(windowLabel);
  const cat = useConvertStore((s) => s.settings.cat);
  const lang = useConvertStore((s) => s.settings.lang);

  useCatailBridge();

  useEffect(() => wearCat(cat), [cat]);
  useEffect(() => {
    document.documentElement.lang = lang;
    if (label === "main") void studioSync(lang, cat).catch(() => undefined);
  }, [lang, cat, label]);

  useEffect(() => {
    document.documentElement.dataset.window = label;
  }, [label]);

  return label === "dropzone" ? <MiniDropzone /> : <StudioWindow />;
}
