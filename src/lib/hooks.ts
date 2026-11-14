// Window-wide listeners shared by the studio and the cat box.
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useRef } from "react";

/** Files dragged over / dropped on this window (Tauri reports real paths). */
export function useFileDrop(handlers: { onOver: (over: boolean) => void; onDrop: (paths: string[]) => void }) {
  const ref = useRef(handlers);
  ref.current = handlers;
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let gone = false;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type === "enter" || p.type === "over") ref.current.onOver(true);
        else if (p.type === "leave") ref.current.onOver(false);
        else if (p.type === "drop") {
          ref.current.onOver(false);
          if (p.paths.length > 0) ref.current.onDrop(p.paths);
        }
      })
      .then((fn) => (gone ? fn() : (unlisten = fn)))
      .catch(() => undefined);
    return () => {
      gone = true;
      unlisten?.();
    };
  }, []);
}

/** Ctrl+V anywhere except while typing in a field. */
export function usePasteShortcut(onPaste: () => void) {
  const ref = useRef(onPaste);
  ref.current = onPaste;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "v")) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest("input, textarea, select, [contenteditable]")) return;
      e.preventDefault();
      ref.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
