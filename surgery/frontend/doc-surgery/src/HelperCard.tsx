// The optional LibreOffice helper (in Termux): status, start, and setup.
import { useCallback, useEffect, useState } from "react";
import * as api from "./commands";
import type { HelperStatus } from "./commands";
import { Button } from "./ui";

export const INSTALL_COMMAND =
  "curl -fsSL https://raw.githubusercontent.com/therealycan-png/Surgery-for-files/HEAD/surgery/termux-helper/install.sh | bash";

export function useHelper() {
  const [status, setStatus] = useState<HelperStatus | null>(null);
  const [starting, setStarting] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const refresh = useCallback(() => api.helperStatus().then(setStatus).catch(() => setStatus(null)), []);
  useEffect(() => {
    refresh();
    const t = window.setInterval(refresh, 20000);
    return () => window.clearInterval(t);
  }, [refresh]);
  const start = useCallback(async () => {
    setStarting(true);
    setMessage(null);
    try {
      const r = await api.helperStart();
      if (r.asked_permission) setMessage("Allow Surgery for Files to run Termux commands, then tap Start helper again.");
      await refresh();
    } catch (e) {
      setMessage(String(e));
    } finally {
      setStarting(false);
    }
  }, [refresh]);
  /** Starts the helper if it is not running (waits up to 40 s). Throws a
   *  message the user can act on when it cannot. */
  const ensure = useCallback(async () => {
    const now = await api.helperStatus().catch(() => null);
    if (now?.running) return true;
    if (now && !now.termux_installed) {
      throw "This needs the page helper, and Termux is not installed. The steps are below.";
    }
    const r = await api.helperStart();
    await refresh();
    if (r.asked_permission) {
      throw "Android asked whether Surgery for Files may start the helper in Termux. Tap Allow, then try again.";
    }
    if (!r.running) throw "The helper did not start. Open Termux once, then try again.";
    return true;
  }, [refresh]);
  return { status, starting, message, start, refresh, ensure };
}

/** Copies text: the clipboard API, or the old way when the WebView refuses. */
export async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const t = document.createElement("textarea");
    t.value = text;
    t.style.position = "fixed";
    t.style.opacity = "0";
    document.body.appendChild(t);
    t.select();
    const ok = document.execCommand("copy");
    t.remove();
    return ok;
  }
}

export function HelperCard(props: { helper: ReturnType<typeof useHelper>; reason: string }) {
  const { status, starting, message, start } = props.helper;
  const [copied, setCopied] = useState<boolean | null>(null);
  const [termuxError, setTermuxError] = useState<string | null>(null);
  const noTermux = status && !status.termux_installed && !status.running;
  return (
    <div className="ds-helper" role="region" aria-label="Page helper">
      <h3>Page helper (optional)</h3>
      <p>{props.reason}</p>
      {status?.wrong_token && (
        <p role="alert" className="ds-error-text">A helper is running but did not accept this app. Stop it in Termux (Ctrl+C), then tap Start helper.</p>
      )}
      <p className="ds-small"><strong>Set it up once</strong> (about 1 GB, a few minutes):</p>
      <ol className="ds-steps">
        {noTermux && <li>Install <strong>Termux</strong> from F-Droid (or its GitHub page) and open it once.</li>}
        <li>Copy the install line:
          <div className="ds-code">
            <code>{INSTALL_COMMAND}</code>
            <Button label={copied ? "Copied" : "Copy"} onClick={async () => setCopied(await copy(INSTALL_COMMAND))} />
          </div>
          {copied === false && <span className="ds-small"> Could not copy: press and hold the line to copy it.</span>}
        </li>
        <li>Open Termux, paste the line and press Enter. Wait until it says <strong>Done</strong>.
          {!noTermux && <div className="ds-step-action"><Button label="Open Termux" icon="open" onClick={() => api.openTermux().then(() => setTermuxError(null), (e) => setTermuxError(String(e)))} /></div>}
          {termuxError && <span className="ds-error-text"> {termuxError}</span>}
        </li>
        <li>Come back here and tap <strong>Start helper</strong>. After that, the app starts it by itself.</li>
      </ol>
      <Button label={starting ? "Starting… (up to 40 s)" : "Start helper"} tone="primary" disabled={starting} onClick={start} />
      {message && <p role="status" className="ds-muted">{message}</p>}
      <p className="ds-small">Everything else on this screen works without the helper.</p>
    </div>
  );
}
