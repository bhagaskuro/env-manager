import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { isTauri } from "@tauri-apps/api/core";
import App from "./App";
import { isWindows } from "./platform";
import "./styles.css";

// `npm run dev` in a plain browser shows made-up projects, which is handy for working on the UI.
if (import.meta.env.DEV && !isTauri()) {
  const { useSampleData } = await import("./dev/sample");
  useSampleData();
}

document.documentElement.dataset.system = isWindows ? "windows" : "mac";

// The browser's own menu can load the page again, and that would lose what wasn't saved yet.
document.addEventListener("contextmenu", (event) => {
  const isField = event.target instanceof Element && event.target.closest("input, textarea");
  if (import.meta.env.PROD && !isField && !getSelection()?.toString()) event.preventDefault();
});

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
