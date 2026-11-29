// The Document Surgery workspace. M0 shows only the engine status: the PDF
// tools arrive in M1, and this screen says so instead of offering buttons that
// do nothing.
import { useEffect, useState } from "react";
import { engineInfo, type EngineInfo } from "./commands";

export function DocsWorkspace() {
  const [info, setInfo] = useState<EngineInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    engineInfo().then(setInfo).catch((e: unknown) => setError(String(e)));
  }, []);

  return (
    <main
      aria-labelledby="docs-title"
      className="docs"
    >
      <h1 id="docs-title">
        Document Surgery
      </h1>
      {error && (
        <p role="alert">
          The document engine did not start: {error}
        </p>
      )}
      {!error && !info && <p aria-live="polite">Starting the document engine…</p>}
      {info && (
        <section aria-live="polite">
          <p className="ready">
            Engine ready: {info.engine} ({info.features.join(", ")}).
          </p>
          <p>
            This is build {info.milestone}. PDF merge, split, reorder, markup and
            redaction arrive in M1. Nothing on this screen can change your files yet.
          </p>
        </section>
      )}
    </main>
  );
}
