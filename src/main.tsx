import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { isTauri } from "@tauri-apps/api/core";
import App from "./App";
import "./styles.css";

// `npm run dev` in a plain browser shows made-up projects, which is handy for working on the UI.
if (import.meta.env.DEV && !isTauri()) {
  const { useSampleData } = await import("./dev/sample");
  useSampleData();
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
