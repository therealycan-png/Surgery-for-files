// One page, full width, with markup.
//
// Input rules (tablet first):
// - The stylus draws with the current tool. Fingers pan (one finger) and
//   zoom (two fingers). Touches that land while the pen is down, or just
//   after, are treated as a resting palm and ignored.
// - "Draw with finger" lets fingers draw too, for use without a stylus.
//
// Markup collects on the page until "Apply"; nothing changes in the
// document before that. Pending markup is kept in local storage, so it
// survives the app being closed. Redaction asks for confirmation.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DocInfo, Edit, Markup, Rgb, RectPt } from "./commands";
import { previewWidth, usePreview } from "./previews";
import { Toolbar, type Tool, type ToolSettings } from "./Toolbar";
import { Button, Dialog } from "./ui";

const PALM_GRACE_MS = 600;
const MIN_ZOOM = 0.5;
const MAX_ZOOM = 4;

interface Draft {
  kind: "ink" | "rect";
  points: [number, number][];
}

export function PageView(props: {
  doc: DocInfo;
  page: number;
  busy: boolean;
  onPage: (page: number) => void;
  onBack: () => void;
  onEdit: (edit: Edit, done?: string) => void;
}) {
  const { doc, page, busy } = props;
  const size = doc.sizes[page] ?? { width: 612, height: 792 };
  const scroller = useRef<HTMLDivElement>(null);
  const overlay = useRef<SVGSVGElement>(null);
  const [fitWidth, setFitWidth] = useState(800);
  const [zoom, setZoom] = useState(1);
  const [settings, setSettings] = useState<ToolSettings>(() => loadSettings());
  const storeKey = `ds-pending:${doc.id}:${doc.version}`;
  const [pending, setPending] = useState<Markup[]>(() => loadPending(storeKey));
  const [draft, setDraft] = useState<Draft | null>(null);
  const [noteAt, setNoteAt] = useState<[number, number] | null>(null);
  const [noteText, setNoteText] = useState("");
  const [confirmRedact, setConfirmRedact] = useState(false);

  const penUntil = useRef(0);
  const touches = useRef(new Map<number, { x: number; y: number }>());
  const pinch = useRef<{ dist: number; zoom: number } | null>(null);

  // Fit the page to the width available.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setFitWidth(Math.max(240, el.clientWidth - 32)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => setPending(loadPending(storeKey)), [storeKey]);
  useEffect(() => savePending(storeKey, pending), [storeKey, pending]);
  useEffect(() => saveSettings(settings), [settings]);

  const cssWidth = fitWidth * zoom;
  const { url, error } = usePreview(doc.id, doc.version, page, previewWidth(cssWidth));
  const onThisPage = useMemo(() => pending.filter((m) => m.page === page), [pending, page]);

  const toPage = useCallback(
    (e: { clientX: number; clientY: number }): [number, number] => {
      const r = overlay.current!.getBoundingClientRect();
      const x = ((e.clientX - r.left) / r.width) * size.width;
      const y = ((e.clientY - r.top) / r.height) * size.height;
      return [clamp(x, 0, size.width), clamp(y, 0, size.height)];
    },
    [size.width, size.height],
  );

  const drawsWith = (e: React.PointerEvent) =>
    settings.tool !== "hand" &&
    (e.pointerType === "pen" || e.pointerType === "mouse" || (e.pointerType === "touch" && settings.finger));

  const onDown = (e: React.PointerEvent<SVGSVGElement>) => {
    if (e.pointerType === "touch" && Date.now() < penUntil.current && !settings.finger) return; // palm
    if (drawsWith(e)) {
      e.currentTarget.setPointerCapture(e.pointerId);
      if (e.pointerType === "pen") penUntil.current = Date.now() + 1e9;
      const p = toPage(e);
      if (settings.tool === "note") return setNoteAt(p);
      setDraft({ kind: settings.tool === "pen" ? "ink" : "rect", points: [p] });
      return;
    }
    // Finger (or the hand tool): pan and pinch.
    e.currentTarget.setPointerCapture(e.pointerId);
    touches.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (touches.current.size === 2) {
      const [a, b] = [...touches.current.values()];
      pinch.current = { dist: Math.hypot(a.x - b.x, a.y - b.y), zoom };
    }
  };

  const onMove = (e: React.PointerEvent<SVGSVGElement>) => {
    if (draft && drawsWith(e)) {
      const p = toPage(e);
      setDraft((d) => (d ? { ...d, points: d.kind === "ink" ? [...d.points, p] : [d.points[0], p] } : d));
      return;
    }
    const prev = touches.current.get(e.pointerId);
    if (!prev) return;
    touches.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (touches.current.size === 2 && pinch.current) {
      const [a, b] = [...touches.current.values()];
      const d = Math.hypot(a.x - b.x, a.y - b.y);
      setZoom(clamp((pinch.current.zoom * d) / pinch.current.dist, MIN_ZOOM, MAX_ZOOM));
    } else if (touches.current.size === 1 && scroller.current) {
      scroller.current.scrollBy(prev.x - e.clientX, prev.y - e.clientY);
    }
  };

  const onUp = (e: React.PointerEvent<SVGSVGElement>) => {
    if (e.pointerType === "pen") penUntil.current = Date.now() + PALM_GRACE_MS;
    touches.current.delete(e.pointerId);
    if (touches.current.size < 2) pinch.current = null;
    if (!draft) return;
    const d = draft;
    setDraft(null);
    if (d.kind === "ink") {
      if (d.points.length < 2) d.points.push([d.points[0][0] + 0.5, d.points[0][1] + 0.5]);
      add({ kind: "ink", page, strokes: [d.points], color: settings.penColor, width: settings.penWidth });
    } else {
      const r = rectOf(d.points);
      if (r[2] - r[0] < 3 || r[3] - r[1] < 3) return; // a tap, not a box
      if (settings.tool === "redact") add({ kind: "redact", page, rects: [r] });
      else add({ kind: "highlight", page, rects: [r], color: settings.highlightColor });
    }
  };

  const add = (m: Markup) => setPending((p) => [...p, m]);
  const undoLast = () =>
    setPending((p) => {
      const i = p.map((m) => m.page).lastIndexOf(page);
      return i < 0 ? p : [...p.slice(0, i), ...p.slice(i + 1)];
    });

  const hasRedaction = pending.some((m) => m.kind === "redact");
  const apply = () => {
    if (hasRedaction) return setConfirmRedact(true);
    commit();
  };
  const commit = () => {
    setConfirmRedact(false);
    const ops = pending;
    setPending([]);
    props.onEdit({ op: "markup", ops }, `Applied ${ops.length} change${ops.length > 1 ? "s" : ""}.`);
  };

  // Keyboard: arrows change page when nothing is being drawn.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e)) return;
      if (e.key === "ArrowRight" || e.key === "PageDown") page + 1 < doc.pages && props.onPage(page + 1);
      if (e.key === "ArrowLeft" || e.key === "PageUp") page > 0 && props.onPage(page - 1);
      const tools: Record<string, Tool> = { v: "hand", p: "pen", h: "highlight", n: "note", r: "redact" };
      const t = tools[e.key.toLowerCase()];
      if (t && !e.ctrlKey && !e.metaKey) setSettings((s) => ({ ...s, tool: t }));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [page, doc.pages, props]);

  return (
    <div className="ds-pageview">
      <div className="ds-pagebar" role="toolbar" aria-label="Page">
        <Button icon="pages" label="All pages" onClick={props.onBack} />
        <Button icon="left" label="Previous page" showLabel={false} disabled={page === 0} onClick={() => props.onPage(page - 1)} />
        <span className="ds-pagenum" aria-live="polite">Page {page + 1} of {doc.pages}</span>
        <Button icon="right" label="Next page" showLabel={false} disabled={page + 1 >= doc.pages} onClick={() => props.onPage(page + 1)} />
        <Button icon="zoomout" label="Zoom out" showLabel={false} disabled={zoom <= MIN_ZOOM} onClick={() => setZoom((z) => clamp(z / 1.25, MIN_ZOOM, MAX_ZOOM))} />
        <Button icon="zoomin" label="Zoom in" showLabel={false} disabled={zoom >= MAX_ZOOM} onClick={() => setZoom((z) => clamp(z * 1.25, MIN_ZOOM, MAX_ZOOM))} />
        <span className="ds-spacer" />
        {pending.length > 0 && (
          <>
            <span className="ds-pending" aria-live="polite">{pending.length} unapplied</span>
            <Button label="Discard" onClick={() => setPending([])} disabled={busy} />
            <Button icon="check" label="Apply" tone="primary" onClick={apply} disabled={busy} />
          </>
        )}
      </div>

      <div className="ds-scroller" ref={scroller}>
        <div className="ds-page" style={{ width: cssWidth, aspectRatio: `${size.width} / ${size.height}` }}>
          {url ? <img src={url} alt={`Page ${page + 1}`} draggable={false} /> : <div className="ds-page-wait">{error ?? "Loading…"}</div>}
          <svg
            ref={overlay}
            className={`ds-overlay ds-tool-${settings.tool}`}
            viewBox={`0 0 ${size.width} ${size.height}`}
            onPointerDown={onDown}
            onPointerMove={onMove}
            onPointerUp={onUp}
            onPointerCancel={onUp}
            role="img"
            aria-label="Drawing area"
          >
            {onThisPage.map((m, i) => <PendingShape key={i} m={m} />)}
            {draft && <DraftShape d={draft} settings={settings} />}
          </svg>
        </div>
      </div>

      <Toolbar settings={settings} onChange={setSettings} canUndo={onThisPage.length > 0} onUndo={undoLast} />

      {noteAt && (
        <Dialog title="Add a note" onClose={() => { setNoteAt(null); setNoteText(""); }}
          actions={<>
            <Button label="Cancel" onClick={() => { setNoteAt(null); setNoteText(""); }} />
            <Button label="Add note" tone="primary" disabled={!noteText.trim()}
              onClick={() => { add({ kind: "note", page, at: noteAt, text: noteText.trim() }); setNoteAt(null); setNoteText(""); }} />
          </>}>
          <label className="ds-field">
            <span>Note text</span>
            <textarea rows={4} value={noteText} onChange={(e) => setNoteText(e.target.value)} />
          </label>
        </Dialog>
      )}

      {confirmRedact && (
        <Dialog title="Permanently remove the blacked-out areas?" onClose={() => setConfirmRedact(false)}
          actions={<>
            <Button label="Cancel" onClick={() => setConfirmRedact(false)} />
            <Button label="Remove permanently" tone="danger" onClick={commit} />
          </>}>
          <p>Text, pictures and drawings under the black boxes are deleted from the document, not just covered. Anyone you send the saved file to cannot recover them.</p>
          <p>Until you save, you can still use Undo in this app. Your original file is not changed.</p>
        </Dialog>
      )}
    </div>
  );
}

function PendingShape({ m }: { m: Markup }) {
  switch (m.kind) {
    case "ink":
      return <>{m.strokes.map((s, i) => <polyline key={i} points={pts(s)} fill="none" stroke={css(m.color)} strokeWidth={m.width} strokeLinecap="round" strokeLinejoin="round" />)}</>;
    case "highlight":
      return <>{m.rects.map((r, i) => <rect key={i} {...box(r)} fill={css(m.color)} opacity={0.35} />)}</>;
    case "redact":
      return <>{m.rects.map((r, i) => <rect key={i} {...box(r)} className="ds-redact-box" />)}</>;
    case "note":
      return <g transform={`translate(${m.at[0]} ${m.at[1]})`}><rect width={20} height={20} rx={3} className="ds-note-box" /><text x={10} y={15} textAnchor="middle" className="ds-note-text">✎</text></g>;
  }
}

function DraftShape({ d, settings }: { d: Draft; settings: ToolSettings }) {
  if (d.kind === "ink")
    return <polyline points={pts(d.points)} fill="none" stroke={css(settings.penColor)} strokeWidth={settings.penWidth} strokeLinecap="round" strokeLinejoin="round" />;
  const r = rectOf(d.points);
  return settings.tool === "redact"
    ? <rect {...box(r)} className="ds-redact-box" />
    : <rect {...box(r)} fill={css(settings.highlightColor)} opacity={0.35} />;
}

// ---- helpers ----

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const pts = (s: [number, number][]) => s.map(([x, y]) => `${x},${y}`).join(" ");
const css = (c: Rgb) => `rgb(${c.map((v) => Math.round(v * 255)).join(",")})`;
const box = (r: RectPt) => ({ x: r[0], y: r[1], width: r[2] - r[0], height: r[3] - r[1] });
function rectOf(p: [number, number][]): RectPt {
  const [a, b] = [p[0], p[p.length - 1]];
  return [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[0], b[0]), Math.max(a[1], b[1])];
}
function isTyping(e: KeyboardEvent) {
  const t = e.target as HTMLElement | null;
  return !!t && (t.tagName === "TEXTAREA" || t.tagName === "INPUT" || t.isContentEditable);
}

function loadPending(key: string): Markup[] {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as Markup[]) : [];
  } catch {
    return [];
  }
}
function savePending(key: string, pending: Markup[]) {
  try {
    if (pending.length) localStorage.setItem(key, JSON.stringify(pending));
    else localStorage.removeItem(key);
  } catch {
    /* storage unavailable: markup still works, it just will not survive a restart */
  }
}

const SETTINGS_KEY = "ds-tool-settings";
function loadSettings(): ToolSettings {
  const base: ToolSettings = {
    tool: "pen",
    penColor: [0.05, 0.2, 0.7],
    penWidth: 2,
    highlightColor: [1, 0.85, 0],
    finger: false,
  };
  try {
    return { ...base, ...(JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? "{}") as Partial<ToolSettings>) };
  } catch {
    return base;
  }
}
function saveSettings(s: ToolSettings) {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(s));
  } catch {
    /* fine without */
  }
}
