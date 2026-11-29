import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { DocsWorkspace } from "../../frontend/doc-surgery/src";
import "./styles.css";

async function start() {
  // Browser preview for development only; the app build never includes it.
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
    (await import("./dev-mock")).installDevMock();
  }
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <DocsWorkspace />
    </StrictMode>,
  );
}

start();
