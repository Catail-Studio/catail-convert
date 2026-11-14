// Working with Catail, the studio's queue app, when it is on this computer: seeing its queue,
// taking it in for converting, sending results to it, wearing its cat. Everything goes through
// the local bridge (src-tauri/src/bridge.rs); nothing goes online.
import { useEffect } from "react";
import { create } from "zustand";
import { isCatTheme } from "./cats";
import { catailPeer, sendToCatail, stageBytes, type CatailPeer, type CatailQueueEntry } from "./ipc";
import { useConvertStore } from "../store/useConvertStore";

const NONE: CatailPeer = { installed: false, running: false, version: null, cat: null, language: null, queue: null };
const POLL_MS = 2000;

export const useCatail = create<{ peer: CatailPeer }>(() => ({ peer: NONE }));

/** How many things wait in Catail's queue (0 when Catail isn't running). */
export const queueCount = (peer: CatailPeer) => peer.queue?.count ?? 0;

/** Catail's cats that Convert has pictures for; the rest wear the orange cat. */
export function catFromCatail(cat: string | null): string | null {
  if (!cat) return null;
  if (isCatTheme(cat)) return cat;
  return "orange";
}

/** Keeps the peer fresh, and Convert in Catail's cat and language when asked to. */
export function useCatailBridge() {
  useEffect(() => {
    let alive = true;
    const refresh = async () => {
      try {
        const peer = await catailPeer();
        if (!alive) return;
        useCatail.setState({ peer });
        const { settings, updateSettings } = useConvertStore.getState();
        if (settings.followCatail && peer.installed) {
          const cat = catFromCatail(peer.cat);
          const lang = peer.language ? (peer.language === "tr" ? "tr" : "en") : null;
          const patch: Partial<typeof settings> = {};
          if (cat && cat !== settings.cat) patch.cat = cat;
          if (lang && lang !== settings.lang) patch.lang = lang;
          if (Object.keys(patch).length > 0) updateSettings(patch);
        }
      } catch {
        // Outside the app (tests, browser preview): no Catail.
      }
    };
    void refresh();
    const timer = setInterval(() => void refresh(), POLL_MS);
    window.addEventListener("focus", refresh);
    return () => {
      alive = false;
      clearInterval(timer);
      window.removeEventListener("focus", refresh);
    };
  }, []);
}

/** A queued text as a file Convert can read: JSON stays JSON, the rest is text. */
function textName(text: string, n: number, stem: string) {
  const t = text.trim();
  let json = false;
  if (t.startsWith("{") || t.startsWith("[")) {
    try {
      JSON.parse(t);
      json = true;
    } catch {
      json = false;
    }
  }
  return `${stem} ${n}.${json ? "json" : "txt"}`;
}

/** The queue's items as paths: pictures and files as they are, texts saved as files first. */
export async function queuePaths(items: CatailQueueEntry[], textStem: string): Promise<string[]> {
  const paths: string[] = [];
  let n = 0;
  for (const item of items) {
    if (item.path) {
      paths.push(item.path);
    } else if (item.text) {
      n++;
      paths.push(await stageBytes(new TextEncoder().encode(item.text), textName(item.text, n, textStem)));
    }
  }
  return paths;
}

/** "Kuyruğa ekle": results into Catail's queue. */
export async function addToQueue(paths: string[]) {
  if (paths.length === 0) return;
  await sendToCatail(paths);
}
