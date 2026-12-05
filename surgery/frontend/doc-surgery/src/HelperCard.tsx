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

export function HelperCard(props: { helper: ReturnType<typeof useHelper>; reason: string }) {
  const { status, starting, message, start } = props.helper;
  const [copied, setCopied] = useState(false);
  const notInstalled = status && !status.termux_installed && !status.running;
  return (
    <div className="ds-helper" role="region" aria-label="Page helper">
      <h3>Page helper (optional)</h3>
      <p>{props.reason}</p>
      {status?.wrong_token && (
        <p role="alert" className="ds-error-text">A helper is running but did not accept this app. Stop it in Termux (Ctrl+C), then tap Start helper.</p>
      )}
      {notInstalled ? (
        <ol className="ds-steps">
          <li>Install <strong>Termux</strong> (from F-Droid or its GitHub page).</li>
          <li>Open Termux and run this one line (about 1 GB, a few minutes):
            <div className="ds-code">
              <code>{INSTALL_COMMAND}</code>
              <Button label={copied ? "Copied" : "Copy"} onClick={() => navigator.clipboard?.writeText(INSTALL_COMMAND).then(() => setCopied(true))} />
            </div>
          </li>
          <li>Come back here and tap <strong>Start helper</strong>.</li>
        </ol>
      ) : (
        <p className="ds-muted">If you have not installed it yet, run in Termux: <code>{INSTALL_COMMAND}</code></p>
      )}
      <Button label={starting ? "Starting… (up to 40 s)" : "Start helper"} tone="primary" disabled={starting} onClick={start} />
      {message && <p role="status" className="ds-muted">{message}</p>}
      <p className="ds-small">Everything else on this screen works without the helper.</p>
    </div>
  );
}
