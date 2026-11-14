import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./assets/theme.css";
import "./lib/pressCursor";
import "./styles/app.css";
import "./styles/mascot.css";

async function start() {
  // A plain browser (UI work with `npm run dev`): stand in for Tauri. Never in the app.
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
    const { installBrowserMocks } = await import("./lib/devMocks");
    installBrowserMocks();
  }
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

void start();
