import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { DocsWorkspace } from "../../frontend/doc-surgery/src";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <DocsWorkspace />
  </StrictMode>,
);
