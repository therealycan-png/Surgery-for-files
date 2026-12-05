// Recent files, the batch queue and the shortcut editor.
import { useEffect, useState } from "react";
import * as api from "./commands";
import type { DocInfo, DocKind, Edit, Level } from "./commands";
import { ACTIONS, comboOf, DEFAULT_KEYS, loadKeymap, saveKeymap, type Action } from "./keymap";
import { Button, Dialog } from "./ui";

// ---- recent files ----

export interface Recent {
  uri: string;
  name: string;
  kind: DocKind;
  at: number;
  /** Android kept read access, so it can be reopened later. */
  kept: boolean;
}

const RECENTS_KEY = "ds-recents";
const MAX_RECENTS = 12;

export function loadRecents(): Recent[] {
  try {
    return JSON.parse(localStorage.getItem(RECENTS_KEY) ?? "[]") as Recent[];
  } catch {
    return [];
  }
}

export function rememberRecent(r: Recent) {
  try {
    const list = [r, ...loadRecents().filter((x) => x.uri !== r.uri)].slice(0, MAX_RECENTS);
    localStorage.setItem(RECENTS_KEY, JSON.stringify(list));
  } catch {
    /* recents are a convenience */
  }
}

export function forgetRecent(uri: string) {
  try {
    localStorage.setItem(RECENTS_KEY, JSON.stringify(loadRecents().filter((x) => x.uri !== uri)));
  } catch {
    /* fine */
  }
}

export function RecentList(props: { onOpen: (uri: string) => void }) {
  const [recents, setRecents] = useState(loadRecents);
  if (!recents.length) return null;
  return (
    <section className="ds-recents" aria-labelledby="ds-recents-title">
      <h2 id="ds-recents-title">Recent files</h2>
      <ul>
        {recents.map((r) => (
          <li key={r.uri}>
            <button type="button" className="ds-recent" disabled={!r.kept} onClick={() => props.onOpen(r.uri)}
              title={r.kept ? undefined : "Android did not allow reopening this one; use Open instead"}>
              <span className={`ds-kind ds-kind-${r.kind}`}>{r.kind.toUpperCase()}</span>
              <span className="ds-recent-name">{r.name}</span>
              <span className="ds-recent-when">{new Date(r.at).toLocaleDateString()}</span>
            </button>
            <button type="button" className="ds-recent-x" aria-label={`Remove ${r.name} from recent files`}
              onClick={() => { forgetRecent(r.uri); setRecents(loadRecents()); }}>×</button>
          </li>
        ))}
      </ul>
    </section>
  );
}

// ---- batch queue ----

type BatchAction = "compress" | "watermark" | "numbers" | "ocr" | "replace";

export function BatchDialog(props: { docs: DocInfo[]; onClose: () => void; onDone: (doc: DocInfo) => void }) {
  const [action, setAction] = useState<BatchAction>("compress");
  const [find, setFind] = useState("");
  const [w, setW] = useState("");
  const [level, setLevel] = useState<Level>("recommended");
  const [mark, setMark] = useState("CONFIDENTIAL");
  const fits = (d: DocInfo) => (action === "replace" ? d.kind !== "pdf" : action === "compress" ? true : d.kind === "pdf");
  const [picked, setPicked] = useState<string[]>([]);
  const [results, setResults] = useState<Record<string, string>>({});
  const [running, setRunning] = useState(false);
  useEffect(() => setPicked(props.docs.filter(fits).map((d) => d.id)), [action]); // eslint-disable-line react-hooks/exhaustive-deps

  const run = async () => {
    setRunning(true);
    for (const id of picked) {
      setResults((r) => ({ ...r, [id]: "Working…" }));
      const edit: Edit =
        action === "replace" ? { op: "office", edit: { op: "replace", find, with: w, match_case: false } }
        : action === "compress" ? { op: "compress", level }
        : action === "watermark" ? { op: "watermark", text: mark.trim(), size: 60, color: [0.55, 0.55, 0.55], opacity: 0.3, diagonal: true, bold: true, pages: [] }
        : action === "numbers" ? { op: "page_numbers", style: "page-of-total", position: "bottom-center", start: 1, skip_first: false, size: 11 }
        : { op: "ocr" };
      try {
        const out = await api.applyEdit(id, edit);
        props.onDone(out.doc);
        setResults((r) => ({ ...r, [id]: out.message ?? "Done." }));
      } catch (e) {
        setResults((r) => ({ ...r, [id]: `Not done: ${e}` }));
      }
    }
    setRunning(false);
  };

  return (
    <Dialog title="Batch: one change, many documents" onClose={running ? () => {} : props.onClose}
      actions={<>
        <Button label="Close" onClick={props.onClose} disabled={running} />
        <Button label={running ? "Working…" : `Run on ${picked.length}`} tone="primary"
          disabled={running || !picked.length || (action === "replace" && !find) || (action === "watermark" && !mark.trim())} onClick={run} />
      </>}>
      <label className="ds-field"><span>Change</span>
        <select value={action} onChange={(e) => setAction(e.target.value as BatchAction)} disabled={running}>
          <option value="compress">Compress (PDF, Word, PowerPoint)</option>
          <option value="watermark">Watermark PDFs</option>
          <option value="numbers">Number the pages of PDFs ("Page 1 of 12")</option>
          <option value="ocr">Make scanned PDFs searchable</option>
          <option value="replace">Find and replace in Word / PowerPoint</option>
        </select>
      </label>
      {action === "compress" && (
        <label className="ds-field"><span>How much</span>
          <select value={level} onChange={(e) => setLevel(e.target.value as Level)} disabled={running}>
            <option value="light">Light (no quality loss)</option>
            <option value="recommended">Recommended</option>
            <option value="strong">Strong</option>
            <option value="smallest">Smallest (photos get soft)</option>
          </select>
        </label>
      )}
      {action === "watermark" && (
        <label className="ds-field"><span>Watermark text</span><input value={mark} maxLength={60} onChange={(e) => setMark(e.target.value)} disabled={running} /></label>
      )}
      {action === "replace" && (
        <>
          <label className="ds-field"><span>Find</span><input value={find} onChange={(e) => setFind(e.target.value)} /></label>
          <label className="ds-field"><span>Replace with</span><input value={w} onChange={(e) => setW(e.target.value)} /></label>
        </>
      )}
      <fieldset className="ds-batch-docs" disabled={running}>
        <legend>Documents</legend>
        {props.docs.filter(fits).map((d) => (
          <label key={d.id} className="ds-check">
            <input type="checkbox" checked={picked.includes(d.id)}
              onChange={(e) => setPicked((p) => (e.target.checked ? [...p, d.id] : p.filter((x) => x !== d.id)))} />
            <span>{d.name}</span>
            {results[d.id] && <span className="ds-muted"> — {results[d.id]}</span>}
          </label>
        ))}
        {!props.docs.some(fits) && <p className="ds-muted">No open documents fit this change.</p>}
      </fieldset>
      <p className="ds-small">Each document gets its own checked new version; Undo works per document.</p>
    </Dialog>
  );
}

// ---- shortcut editor ----

export function ShortcutDialog(props: { onClose: () => void }) {
  const [map, setMap] = useState(loadKeymap);
  const [recording, setRecording] = useState<Action | null>(null);
  useEffect(() => {
    if (!recording) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return setRecording(null);
      const combo = comboOf(e);
      if (!combo || ["Ctrl", "Alt", "Shift"].includes(combo)) return;
      setMap((m) => {
        const next = { ...m };
        // A key does one thing: take it away from any other action.
        (Object.keys(next) as Action[]).forEach((a) => next[a] === combo && (next[a] = ""));
        next[recording] = combo;
        return next;
      });
      setRecording(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [recording]);
  return (
    <Dialog title="Keyboard shortcuts" onClose={props.onClose}
      actions={<>
        <Button label="Reset all" onClick={() => setMap({ ...DEFAULT_KEYS })} />
        <Button label="Cancel" onClick={props.onClose} />
        <Button label="Save" tone="primary" onClick={() => { saveKeymap(map); props.onClose(); }} />
      </>}>
      <p className="ds-small">Tap a shortcut, then press the new key (with Ctrl or Alt if you like). Escape cancels.</p>
      <table className="ds-keys">
        <tbody>
          {ACTIONS.map(({ action, label }) => (
            <tr key={action}>
              <td>{label}</td>
              <td>
                <button type="button" className={`ds-key${recording === action ? " ds-pressed" : ""}`}
                  aria-label={`${label}: ${map[action] || "none"}. Tap to change.`} onClick={() => setRecording(action)}>
                  {recording === action ? "Press a key…" : map[action] || "—"}
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Dialog>
  );
}
