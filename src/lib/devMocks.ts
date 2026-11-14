// Development only: lets the window open in a plain browser (`npm run dev`) for UI work. Every
// command answers with harmless sample data; nothing here ships in the app's build.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";

export function installBrowserMocks() {
  const label = new URLSearchParams(location.search).get("window") ?? "main";
  mockWindows(label);
  mockIPC(
    (cmd) => {
      switch (cmd) {
        case "catail_peer":
          return {
            installed: true,
            running: true,
            version: "0.9.8",
            cat: null,
            language: null,
            queue: { count: 3, text_mode: false, items: [] },
          };
        case "ffmpeg_status":
          return { installed: false, path: null, source: "" };
        case "take_startup_files":
        case "analyze_files":
          return [];
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}
