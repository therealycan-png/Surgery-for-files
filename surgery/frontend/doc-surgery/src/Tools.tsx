// The tools grid ("I love PDF" style) and each tool's options.
//
// The grid follows the mind map in docs/TOOLS.md: categories, then tools.
// A tool that works on a document uses the open one when it fits, or asks
// for a file first. Every tool shows only the few choices that matter, with
// a safe default already picked.
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { copy, HelperCard, useHelper } from "./HelperCard";
import * as api from "./commands";
import type { DocInfo, Edit, Level, NumberStyle, Position, Ready, Rgb } from "./commands";
import { humanSize } from "./commands";
import { usePreview } from "./previews";
import { Button, Dialog, Icon } from "./ui";

export type ToolId =
  | "merge" | "split" | "organize" | "blank" | "duplicate" | "stitch" | "interleave" | "find"
  | "compress" | "size" | "compress-pictures" | "repair" | "ocr"
  | "office-to-pdf" | "any-to-pdf"
  | "pdf-to-word" | "pdf-to-pictures" | "extract-pictures" | "pdf-to-text" | "office-to-pictures"
  | "edit-text" | "sign" | "watermark" | "numbers" | "header-footer" | "crop"
  | "protect" | "unlock" | "redact" | "hidden"
  | "batch" | "claude" | "handouts";

/** What a tool works on: an open PDF, any open document, a Word or
 *  PowerPoint file, or nothing (it picks its own files). */
export type Needs = "pdf" | "doc" | "office" | "none";

export interface ToolDef {
  id: ToolId;
  label: string;
  desc: string;
  icon: string;
  needs: Needs;
}

export const CATEGORIES: { name: string; tools: ToolDef[] }[] = [
  {
    name: "Organize",
    tools: [
      { id: "merge", label: "Merge", desc: "Join PDFs and pictures into one PDF", icon: "merge", needs: "none" },
      { id: "split", label: "Split", desc: "Every few pages, or by page ranges", icon: "split", needs: "pdf" },
      { id: "organize", label: "Organize pages", desc: "Move, turn, remove or keep pages", icon: "pages", needs: "pdf" },
      { id: "blank", label: "Insert blank page", desc: "An empty page anywhere", icon: "plus", needs: "pdf" },
      { id: "duplicate", label: "Duplicate page", desc: "A copy right after the page", icon: "copy", needs: "pdf" },
      { id: "stitch", label: "Photos to PDF", desc: "JPG and PNG pictures as pages", icon: "image", needs: "none" },
      { id: "interleave", label: "Front & back scans", desc: "Two scans of the same sheets, in page order", icon: "interleave", needs: "pdf" },
    ],
  },
  {
    name: "Optimize",
    tools: [
      { id: "compress", label: "Compress", desc: "PDF, Word or PowerPoint: smaller file", icon: "shrink", needs: "doc" },
      { id: "size", label: "Why is it big", desc: "What takes the space, and on which page", icon: "bars", needs: "doc" },
      { id: "compress-pictures", label: "Compress pictures", desc: "JPG and PNG files, one or many", icon: "image", needs: "none" },
      { id: "repair", label: "Repair PDF", desc: "Rebuild a damaged PDF", icon: "wrench", needs: "pdf" },
      { id: "ocr", label: "Make searchable", desc: "Read scanned pages (OCR)", icon: "scan", needs: "pdf" },
    ],
  },
  {
    name: "Convert to PDF",
    tools: [
      { id: "office-to-pdf", label: "Word / PowerPoint to PDF", desc: "The open document as a PDF", icon: "pages", needs: "office" },
      { id: "any-to-pdf", label: "Excel, ODF and more to PDF", desc: "xlsx, ods, odt, rtf, txt, html, old Office", icon: "open", needs: "none" },
    ],
  },
  {
    name: "Convert from PDF",
    tools: [
      { id: "pdf-to-word", label: "PDF to Word", desc: "An editable Word copy", icon: "text", needs: "pdf" },
      { id: "pdf-to-pictures", label: "PDF to JPG / PNG", desc: "Each page as a picture", icon: "image", needs: "pdf" },
      { id: "extract-pictures", label: "Extract pictures", desc: "Every picture stored inside", icon: "image", needs: "pdf" },
      { id: "pdf-to-text", label: "PDF to text", desc: "All the text as a .txt file", icon: "text", needs: "doc" },
    ],
  },
  {
    name: "Convert from Word / PowerPoint",
    tools: [
      { id: "office-to-pictures", label: "PowerPoint / Word to JPG", desc: "Each slide or page as a picture, handwriting kept", icon: "image", needs: "office" },
    ],
  },
  {
    name: "Edit",
    tools: [
      { id: "find", label: "Find, highlight, redact", desc: "Every place a word appears, then mark or remove it", icon: "search", needs: "pdf" },
      { id: "edit-text", label: "Edit text", desc: "Change any line, like a text box", icon: "text", needs: "pdf" },
      { id: "sign", label: "Sign", desc: "Draw your signature once, place it", icon: "sign", needs: "pdf" },
      { id: "watermark", label: "Watermark", desc: "See-through text across pages", icon: "stamp", needs: "pdf" },
      { id: "numbers", label: "Page numbers", desc: "1, Page 1, 1 of 12…", icon: "hash", needs: "pdf" },
      { id: "header-footer", label: "Header & footer", desc: "Name, date and page at the top or bottom", icon: "headfoot", needs: "pdf" },
      { id: "crop", label: "Crop", desc: "Trim the page edges", icon: "crop", needs: "pdf" },
    ],
  },
  {
    name: "Security",
    tools: [
      { id: "protect", label: "Protect", desc: "Save a copy that needs a password", icon: "lock", needs: "pdf" },
      { id: "unlock", label: "Unlock", desc: "Open a locked PDF with its password", icon: "unlock", needs: "none" },
      { id: "redact", label: "Redact", desc: "Black out private details for good", icon: "redact", needs: "pdf" },
      { id: "hidden", label: "Remove hidden info", desc: "Author, company, attached files, scripts", icon: "eyeoff", needs: "doc" },
    ],
  },
  {
    name: "Study & share",
    tools: [
      { id: "claude", label: "Send to Claude or Gemini", desc: "Photos and text in batches, with a study ask", icon: "send", needs: "doc" },
      { id: "handouts", label: "Handouts", desc: "Slides 1 to 9 a sheet, with lines for notes", icon: "handout", needs: "doc" },
    ],
  },
  {
    name: "Batch",
    tools: [
      { id: "batch", label: "Batch", desc: "One change on many open documents", icon: "pages", needs: "none" },
    ],
  },
];

export const TOOL: Record<ToolId, ToolDef> = Object.fromEntries(
  CATEGORIES.flatMap((c) => c.tools).map((t) => [t.id, t]),
) as Record<ToolId, ToolDef>;

export function fits(needs: Needs, doc: DocInfo | null): boolean {
  if (!doc) return needs === "none";
  if (needs === "pdf") return doc.kind === "pdf";
  if (needs === "office") return doc.kind !== "pdf";
  return true;
}

export function ToolsGrid(props: { onPick: (t: ToolId) => void; disabled?: boolean }) {
  return (
    <div className="ds-tools">
      {CATEGORIES.map((c) => (
        <section key={c.name} className="ds-tools-cat" aria-labelledby={`ds-cat-${c.name}`}>
          <h2 id={`ds-cat-${c.name}`}>{c.name}</h2>
          <div className="ds-tools-row">
            {c.tools.map((t) => (
              <button key={t.id} type="button" className="ds-tool-card" disabled={props.disabled} onClick={() => props.onPick(t.id)}>
                <Icon name={t.icon} />
                <span className="ds-tool-label">{t.label}</span>
                <span className="ds-tool-desc">{t.desc}</span>
              </button>
            ))}
          </div>
        </section>
      ))}
    </div>
  );
}

// ---- page lists ----

/** "1-3, 5" → [0, 1, 2, 4]. Empty text → [] (every page). An error text
 *  when a part is not understood or out of range. */
export function parsePages(text: string, count: number): number[] | string {
  const out: number[] = [];
  for (const part of text.split(/[,;\s]+/).filter(Boolean)) {
    const m = part.match(/^(\d+)(?:-(\d+))?$/);
    if (!m) return `"${part}" is not a page or a range like 2-5`;
    const a = Number(m[1]);
    const b = m[2] ? Number(m[2]) : a;
    if (a < 1 || b < a || b > count) return `pages go from 1 to ${count}`;
    for (let p = a; p <= b; p++) if (!out.includes(p - 1)) out.push(p - 1);
  }
  return out;
}

function PagesField(props: { count: number; value: string; onChange: (v: string) => void; label?: string }) {
  const parsed = parsePages(props.value, props.count);
  return (
    <label className="ds-field">
      <span>{props.label ?? "Pages"} <span className="ds-muted">(empty = all {props.count})</span></span>
      <input inputMode="numeric" placeholder="for example 1-3, 5" value={props.value} onChange={(e) => props.onChange(e.target.value)} />
      {typeof parsed === "string" && <span className="ds-error-text">{parsed}</span>}
    </label>
  );
}

function Choice<T extends string | number>(props: {
  label: string;
  value: T;
  options: { value: T; label: string; hint?: string }[];
  onChange: (v: T) => void;
}) {
  return (
    <fieldset className="ds-choice">
      <legend>{props.label}</legend>
      {props.options.map((o) => (
        <label key={String(o.value)} className={`ds-choice-opt${o.value === props.value ? " ds-choice-on" : ""}`}>
          <input type="radio" checked={o.value === props.value} onChange={() => props.onChange(o.value)} />
          <span className="ds-choice-label">{o.label}</span>
          {o.hint && <span className="ds-choice-hint">{o.hint}</span>}
        </label>
      ))}
    </fieldset>
  );
}

function Num(props: { label: string; value: number; onChange: (v: number) => void; min: number; max: number; step?: number; unit?: string }) {
  return (
    <label className="ds-field ds-num">
      <span>{props.label}{props.unit ? ` (${props.unit})` : ""}</span>
      <input type="number" inputMode="decimal" min={props.min} max={props.max} step={props.step ?? 1} value={props.value}
        onChange={(e) => props.onChange(Math.min(props.max, Math.max(props.min, Number(e.target.value) || 0)))} />
    </label>
  );
}

// ---- the dialog for one tool ----

export interface ToolContext {
  doc: DocInfo;
  edit: (e: Edit, done?: string) => Promise<boolean>;
  run: <T>(label: string, job: () => Promise<T>) => Promise<T | undefined>;
  toast: (text: string, tone?: "info" | "error") => void;
  addDocs: (docs: DocInfo[]) => void;
  onClose: () => void;
  /** Switches to another tool for the same document. */
  openTool: (id: ToolId) => void;
  /** Shows a page of the document (closes the tool). */
  openPage?: (page: number) => void;
}

/** Saves a prepared file and says what happened. */
export async function offerSave(ctx: Pick<ToolContext, "run" | "toast">, ready: Ready | undefined) {
  if (!ready) return;
  const saved = await ctx.run("Saving…", () => api.savePrepared(ready));
  if (saved) ctx.toast([ready.message, `Saved ${ready.name.endsWith(".zip") ? `a ZIP of ${ready.count} files` : "as a new file"}.`].filter(Boolean).join(" "));
}

export function ToolDialog(props: ToolContext & { tool: ToolId }) {
  const t = TOOL[props.tool];
  const body = (() => {
    switch (props.tool) {
      case "compress": return <CompressTool {...props} />;
      case "split": return <SplitTool {...props} />;
      case "blank": return <BlankTool {...props} />;
      case "duplicate": return <DuplicateTool {...props} />;
      case "watermark": return <WatermarkTool {...props} />;
      case "numbers": return <NumbersTool {...props} />;
      case "crop": return <CropTool {...props} />;
      case "find": return <FindTool {...props} />;
      case "interleave": return <InterleaveTool {...props} />;
      case "protect": return <ProtectTool {...props} />;
      case "pdf-to-pictures": return <PicturesTool {...props} />;
      case "sign": return <SignTool {...props} />;
      case "claude": return <ClaudeTool {...props} />;
      case "office-to-pictures": return <OfficePicturesTool {...props} />;
      case "header-footer": return <HeaderFooterTool {...props} />;
      case "hidden": return <HiddenTool {...props} />;
      case "size": return <SizeTool {...props} />;
      case "handouts": return <HandoutsTool {...props} />;
      default: return null;
    }
  })();
  if (!body) return null;
  return <div className="ds-tool-dialog" data-tool={t.id}>{body}</div>;
}

/** The common frame: title, options, and Cancel / the main action. */
function Frame(props: { ctx: ToolContext; title: string; action: string; ok: boolean; onRun: () => Promise<unknown>; children: ReactNode; wide?: boolean }) {
  const [working, setWorking] = useState(false);
  const go = async () => {
    setWorking(true);
    try {
      const done = await props.onRun();
      if (done !== false) props.ctx.onClose();
    } finally {
      setWorking(false);
    }
  };
  return (
    <Dialog title={props.title} onClose={props.ctx.onClose}
      actions={<>
        <Button label="Cancel" onClick={props.ctx.onClose} disabled={working} />
        <Button label={props.action} tone="primary" onClick={go} disabled={!props.ok || working} />
      </>}>
      <div className={props.wide ? "ds-tool-body ds-tool-wide" : "ds-tool-body"}>{props.children}</div>
    </Dialog>
  );
}

function CompressTool(ctx: ToolContext) {
  const bytes = ctx.doc.bytes ?? 0;
  const mb = bytes / (1 << 20);
  const [mode, setMode] = useState<"size" | "level">(mb >= 10 ? "size" : "level");
  const [level, setLevel] = useState<Level>("recommended");
  const [target, setTarget] = useState(() => (mb >= 10 ? Math.max(1, Math.round(mb * 0.3)) : Math.max(0.5, Math.round(mb * 5) / 10)));
  const what = ctx.doc.kind === "pdf" ? "pages and text" : "text and layout";
  const tooBig = mode === "size" && bytes > 0 && target >= mb;
  const [missed, setMissed] = useState<number | null>(null);
  if (missed !== null) {
    return (
      <Dialog title="Still over the size" onClose={ctx.onClose}
        actions={<>
          <Button label="Close" onClick={ctx.onClose} />
          <Button label="Send to Claude instead" tone="primary" icon="send" onClick={() => ctx.openTool("claude")} />
        </>}>
        <div className="ds-tool-body">
          <p>It is <strong>{humanSize(missed)}</strong> now, over the {target} MB you asked for. What is left can't be made smaller without spoiling it.</p>
          <p>If this is for Claude, it does not need one small file: <strong>Send to Claude</strong> makes the text (tiny) and the pages in parts that each fit, for any chat, new or old.</p>
        </div>
      </Dialog>
    );
  }
  const runCompress = async () => {
    const ok = await ctx.edit(mode === "size" ? { op: "compress", level: "recommended", target_mb: target } : { op: "compress", level });
    if (!ok || mode !== "size") return ok;
    const now = (await api.listDocuments().catch(() => [] as DocInfo[])).find((d) => d.id === ctx.doc.id);
    if (now && now.bytes > target * (1 << 20)) {
      setMissed(now.bytes);
      return false;
    }
    return ok;
  };
  return (
    <Frame ctx={ctx} title={`Compress ${ctx.doc.name}`} action="Compress" ok={!tooBig && (mode === "level" || target > 0)}
      onRun={runCompress}>
      {bytes > 0 && <p className="ds-compress-now">Now <strong>{humanSize(bytes)}</strong></p>}
      <Choice label="How" value={mode} onChange={setMode} options={[
        { value: "size", label: "Aim for a size", hint: "Say how big it may be. The lightest level that fits is used." },
        { value: "level", label: "Pick a level", hint: "Choose how much the pictures may change." },
      ]} />
      {mode === "size" ? (
        <>
          <Num label="At most" unit="MB" value={target} min={0.1} max={10000} step={1} onChange={setTarget} />
          <p className={tooBig ? "ds-error-text" : "ds-small"}>
            {tooBig ? `It is already ${humanSize(bytes)}. Type a smaller size.`
              : "Tries Recommended, then Strong, then Smallest, and keeps the first that fits. If none fits, you get the smallest it can make and what is still taking the space."}
          </p>
        </>
      ) : (
        <Choice label="How much" value={level} onChange={setLevel} options={[
          { value: "light", label: "Light", hint: "No quality loss at all. Saves less." },
          { value: "recommended", label: "Recommended", hint: "Photos stay sharp on screen and in print. Usually much smaller." },
          { value: "strong", label: "Strong", hint: "Much smaller. Photos are good for reading on screen." },
          { value: "smallest", label: "Smallest", hint: "As small as it goes. Photos get soft; text stays sharp." },
        ]} />
      )}
      <p className="ds-small">The {what} stay exactly the same, and screenshots and drawings are never turned blurry. You see the new size when it is done, and Undo brings the old one back.</p>
    </Frame>
  );
}

function SplitTool(ctx: ToolContext) {
  const n = ctx.doc.pages;
  const [mode, setMode] = useState<"every" | "ranges">("every");
  const [every, setEvery] = useState(1);
  const [ranges, setRanges] = useState("");
  const parts = useMemo((): [number, number][] | string => {
    if (mode === "every") {
      const out: [number, number][] = [];
      for (let a = 0; a < n; a += every) out.push([a, Math.min(n, a + every)]);
      return out;
    }
    const out: [number, number][] = [];
    for (const part of ranges.split(/[,;\s]+/).filter(Boolean)) {
      const m = part.match(/^(\d+)(?:-(\d+))?$/);
      if (!m) return `"${part}" is not a page or a range like 2-5`;
      const a = Number(m[1]);
      const b = m[2] ? Number(m[2]) : a;
      if (a < 1 || b < a || b > n) return `pages go from 1 to ${n}`;
      out.push([a - 1, b]);
    }
    return out.length ? out : "type the ranges, for example 1-3, 4-8";
  }, [mode, every, ranges, n]);
  const ok = typeof parts !== "string" && parts.length > 0 && !(parts.length === 1 && parts[0][0] === 0 && parts[0][1] === n);
  return (
    <Frame ctx={ctx} title={`Split ${ctx.doc.name}`} action={typeof parts === "string" ? "Split" : `Make ${parts.length} PDFs`} ok={ok}
      onRun={async () => {
        if (typeof parts === "string") return false;
        const docs = await ctx.run("Splitting…", () => api.splitDocument(ctx.doc.id, parts));
        if (!docs) return false;
        ctx.addDocs(docs);
        ctx.toast(`Made ${docs.length} new PDFs. The original tab is unchanged.`);
      }}>
      <Choice label="Split" value={mode} onChange={setMode} options={[
        { value: "every", label: "Every few pages" },
        { value: "ranges", label: "By page ranges" },
      ]} />
      {mode === "every"
        ? <Num label="Pages in each part" value={every} min={1} max={Math.max(1, n - 1)} onChange={setEvery} />
        : (
          <label className="ds-field"><span>Ranges, one part each</span>
            <input inputMode="numeric" placeholder="1-3, 4-8, 9" value={ranges} onChange={(e) => setRanges(e.target.value)} />
          </label>
        )}
      <p className={typeof parts === "string" && mode === "ranges" && ranges ? "ds-error-text" : "ds-small"}>
        {typeof parts === "string" ? parts : `${parts.length} part${parts.length === 1 ? "" : "s"}: ${parts.slice(0, 6).map(([a, b]) => (b - a === 1 ? `${a + 1}` : `${a + 1}–${b}`)).join(", ")}${parts.length > 6 ? "…" : ""}`}
      </p>
    </Frame>
  );
}

function BlankTool(ctx: ToolContext) {
  const n = ctx.doc.pages;
  const [at, setAt] = useState(n);
  return (
    <Frame ctx={ctx} title="Insert a blank page" action="Insert" ok
      onRun={() => ctx.edit({ op: "insert_blank", at }, at === n ? "Added a blank page at the end." : `Added a blank page before page ${at + 1}.`)}>
      <label className="ds-field"><span>Where</span>
        <select value={at} onChange={(e) => setAt(Number(e.target.value))}>
          {Array.from({ length: n }, (_, i) => <option key={i} value={i}>Before page {i + 1}</option>)}
          <option value={n}>At the end</option>
        </select>
      </label>
      <p className="ds-small">The new page is the same size as the page next to it.</p>
    </Frame>
  );
}

function DuplicateTool(ctx: ToolContext) {
  const n = ctx.doc.pages;
  const [page, setPage] = useState(0);
  const [copies, setCopies] = useState(1);
  return (
    <Frame ctx={ctx} title="Duplicate a page" action="Duplicate" ok
      onRun={() => {
        const order = Array.from({ length: n }, (_, i) => i).flatMap((i) => (i === page ? Array(copies + 1).fill(i) : [i]));
        return ctx.edit({ op: "keep", pages: order }, `Page ${page + 1} now appears ${copies + 1} times in a row.`);
      }}>
      <label className="ds-field"><span>Page</span>
        <select value={page} onChange={(e) => setPage(Number(e.target.value))}>
          {Array.from({ length: n }, (_, i) => <option key={i} value={i}>Page {i + 1}</option>)}
        </select>
      </label>
      <Num label="Copies" value={copies} min={1} max={20} onChange={setCopies} />
    </Frame>
  );
}

const MARK_COLORS: { name: string; rgb: Rgb; css: string }[] = [
  { name: "Grey", rgb: [0.55, 0.55, 0.55], css: "#8c8c8c" },
  { name: "Red", rgb: [0.8, 0.1, 0.1], css: "#cc1a1a" },
  { name: "Blue", rgb: [0.1, 0.25, 0.7], css: "#1a40b3" },
  { name: "Black", rgb: [0, 0, 0], css: "#000000" },
];

function WatermarkTool(ctx: ToolContext) {
  const [text, setText] = useState("CONFIDENTIAL");
  const [opacity, setOpacity] = useState(30);
  const [size, setSize] = useState(60);
  const [diagonal, setDiagonal] = useState(true);
  const [color, setColor] = useState(0);
  const [pages, setPages] = useState("");
  const parsed = parsePages(pages, ctx.doc.pages);
  const c = MARK_COLORS[color];
  return (
    <Frame ctx={ctx} title="Watermark" action="Add watermark" ok={!!text.trim() && typeof parsed !== "string"}
      onRun={() => typeof parsed === "string" ? Promise.resolve(false) : ctx.edit(
        { op: "watermark", text: text.trim(), size, color: c.rgb, opacity: opacity / 100, diagonal, bold: true, pages: parsed },
        "Watermark added. Undo takes it off again.")}>
      <label className="ds-field"><span>Text</span>
        <input value={text} maxLength={60} onChange={(e) => setText(e.target.value)} />
      </label>
      <div className="ds-mark-preview" aria-hidden="true">
        <span style={{ color: c.css, opacity: opacity / 100, transform: diagonal ? "rotate(-45deg)" : undefined, fontSize: `${Math.max(12, size / 2.2)}px` }}>{text}</span>
      </div>
      <div className="ds-row">
        <fieldset className="ds-choice ds-swatches">
          <legend>Colour</legend>
          {MARK_COLORS.map((m, i) => (
            <label key={m.name} className={`ds-swatch${i === color ? " ds-pressed" : ""}`} title={m.name}>
              <input type="radio" className="ds-sr" checked={i === color} onChange={() => setColor(i)} aria-label={m.name} />
              <span style={{ background: m.css }} />
            </label>
          ))}
        </fieldset>
        <label className="ds-check"><input type="checkbox" checked={diagonal} onChange={(e) => setDiagonal(e.target.checked)} />Corner to corner</label>
      </div>
      <label className="ds-field"><span>See-through: {100 - opacity}%</span>
        <input type="range" min={10} max={100} step={5} value={opacity} onChange={(e) => setOpacity(Number(e.target.value))} />
      </label>
      <label className="ds-field"><span>Size: {size} pt</span>
        <input type="range" min={20} max={140} step={4} value={size} onChange={(e) => setSize(Number(e.target.value))} />
      </label>
      <PagesField count={ctx.doc.pages} value={pages} onChange={setPages} />
      <p className="ds-small">It shrinks to fit when the text is long. Letters outside Western European ones are not possible yet.</p>
    </Frame>
  );
}

const POSITIONS: { value: Position; label: string }[] = [
  { value: "top-left", label: "Top left" }, { value: "top-center", label: "Top middle" }, { value: "top-right", label: "Top right" },
  { value: "bottom-left", label: "Bottom left" }, { value: "bottom-center", label: "Bottom middle" }, { value: "bottom-right", label: "Bottom right" },
];

function NumbersTool(ctx: ToolContext) {
  const [style, setStyle] = useState<NumberStyle>("plain");
  const [position, setPosition] = useState<Position>("bottom-center");
  const [start, setStart] = useState(1);
  const [skipFirst, setSkipFirst] = useState(false);
  const [size, setSize] = useState(11);
  const total = start + ctx.doc.pages - (skipFirst ? 1 : 0) - 1;
  const sample = (n: number) => ({ plain: `${n}`, page: `Page ${n}`, "of-total": `${n} of ${total}`, "page-of-total": `Page ${n} of ${total}` })[style];
  return (
    <Frame ctx={ctx} title="Page numbers" action="Add numbers" ok
      onRun={() => ctx.edit({ op: "page_numbers", style, position, start, skip_first: skipFirst, size }, "Page numbers added.")}>
      <Choice label="Look" value={style} onChange={setStyle} options={[
        { value: "plain", label: `${start}` },
        { value: "page", label: `Page ${start}` },
        { value: "of-total", label: `${start} of ${total}` },
        { value: "page-of-total", label: `Page ${start} of ${total}` },
      ]} />
      <fieldset className="ds-choice ds-positions">
        <legend>Where</legend>
        <div className="ds-pos-page">
          {POSITIONS.map((p) => (
            <label key={p.value} className={`ds-pos ds-pos-${p.value}${p.value === position ? " ds-choice-on" : ""}`} title={p.label}>
              <input type="radio" className="ds-sr" checked={p.value === position} onChange={() => setPosition(p.value)} aria-label={p.label} />
              <span className="ds-pos-mark">{p.value === position ? sample(start) : ""}</span>
            </label>
          ))}
        </div>
      </fieldset>
      <div className="ds-row">
        <Num label="First number" value={start} min={1} max={9999} onChange={setStart} />
        <label className="ds-field"><span>Size</span>
          <select value={size} onChange={(e) => setSize(Number(e.target.value))}>
            <option value={9}>Small</option><option value={11}>Normal</option><option value={14}>Large</option>
          </select>
        </label>
      </div>
      <label className="ds-check"><input type="checkbox" checked={skipFirst} onChange={(e) => setSkipFirst(e.target.checked)} />No number on the first page (a cover)</label>
    </Frame>
  );
}

type Three = [string, string, string];
const HF_KEY = "ds-header-footer";
const TOKENS = [
  { token: "{file}", label: "File name" },
  { token: "{date}", label: "Date" },
  { token: "{page}", label: "Page" },
  { token: "{pages}", label: "Pages" },
];

/** Fills the tokens the app knows ({file}, {date}); the engine fills the
 *  page ones. `page` and `pages` are only for the preview. */
function fillTokens(text: string, file: string, page?: number, pages?: number): string {
  let t = text.replaceAll("{file}", file).replaceAll("{date}", new Date().toLocaleDateString());
  if (page !== undefined) t = t.replaceAll("{pages}", String(pages)).replaceAll("{page}", String(page));
  return t;
}

function HeaderFooterTool(ctx: ToolContext) {
  const saved = (() => {
    try {
      const v = JSON.parse(localStorage.getItem(HF_KEY) ?? "null");
      if (v && Array.isArray(v.top) && Array.isArray(v.bottom)) return v as { top: Three; bottom: Three; size: number };
    } catch { /* first time */ }
    return null;
  })();
  const [top, setTop] = useState<Three>(saved?.top ?? ["", "", ""]);
  const [bottom, setBottom] = useState<Three>(saved?.bottom ?? ["{file}", "", "Page {page} of {pages}"]);
  const [size, setSize] = useState(saved?.size ?? 9);
  const [skipFirst, setSkipFirst] = useState(false);
  const [focus, setFocus] = useState<{ row: 0 | 1; col: number }>({ row: 1, col: 2 });
  const refs = useRef<(HTMLInputElement | null)[]>([]);
  const file = ctx.doc.name.replace(/\.[^.]+$/, "");
  const empty = [...top, ...bottom].every((t) => !t.trim());
  const set = (row: 0 | 1, col: number, v: string) => {
    const next = [...(row ? bottom : top)] as Three;
    next[col] = v;
    (row ? setBottom : setTop)(next);
  };
  const insert = (token: string) => {
    const { row, col } = focus;
    const el = refs.current[row * 3 + col];
    const cur = (row ? bottom : top)[col];
    const at = el?.selectionStart ?? cur.length;
    const spaced = (at > 0 && !/\s$/.test(cur.slice(0, at)) ? " " : "") + token;
    set(row, col, cur.slice(0, at) + spaced + cur.slice(at));
    requestAnimationFrame(() => {
      el?.focus();
      el?.setSelectionRange(at + spaced.length, at + spaced.length);
    });
  };
  const pages = ctx.doc.pages;
  const shown = skipFirst && pages > 1 ? 2 : 1;
  const row = (r: 0 | 1, name: string) => (
    <fieldset className="ds-hf-row">
      <legend>{name}</legend>
      {(["Left", "Middle", "Right"] as const).map((side, c) => (
        <input key={side} ref={(el) => { refs.current[r * 3 + c] = el; }} value={(r ? bottom : top)[c]} placeholder={side}
          aria-label={`${name} ${side.toLowerCase()}`} className={focus.row === r && focus.col === c ? "ds-hf-on" : ""}
          onFocus={() => setFocus({ row: r, col: c })} onChange={(e) => set(r, c, e.target.value)} />
      ))}
    </fieldset>
  );
  return (
    <Frame ctx={ctx} title="Header & footer" action="Add" ok={!empty}
      onRun={() => {
        try { localStorage.setItem(HF_KEY, JSON.stringify({ top, bottom, size })); } catch { /* not kept */ }
        const fill = (t: Three) => t.map((x) => fillTokens(x, file)) as Three;
        return ctx.edit({ op: "header_footer", top: fill(top), bottom: fill(bottom), size, skip_first: skipFirst }, "Header and footer added.");
      }}>
      {row(0, "Top")}
      {row(1, "Bottom")}
      <div className="ds-hf-tokens">
        <span className="ds-small">Add to the box you are in:</span>
        {TOKENS.map((t) => <button key={t.token} type="button" className="ds-chip" onClick={() => insert(t.token)}>{t.label}</button>)}
      </div>
      <div className="ds-hf-preview" aria-label={`Page ${shown} preview`}>
        {[top, bottom].map((texts, r) => (
          <div key={r} className={`ds-hf-line ds-hf-${r ? "bottom" : "top"}`}>
            {texts.map((t, c) => <span key={c}>{fillTokens(t, file, shown, pages)}</span>)}
          </div>
        ))}
        <span className="ds-hf-page">Page {shown}</span>
      </div>
      <div className="ds-row">
        <label className="ds-field"><span>Size</span>
          <select value={size} onChange={(e) => setSize(Number(e.target.value))}>
            <option value={8}>Small</option><option value={9}>Normal</option><option value={11}>Large</option>
          </select>
        </label>
      </div>
      <label className="ds-check"><input type="checkbox" checked={skipFirst} onChange={(e) => setSkipFirst(e.target.checked)} />Leave the first page plain (a cover)</label>
    </Frame>
  );
}

function HiddenTool(ctx: ToolContext) {
  const [found, setFound] = useState<api.HiddenDetail[] | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    api.hiddenInfo(ctx.doc.id).then(setFound, (e) => setFailed(String(e)));
  }, [ctx.doc.id]);
  if (failed || (found && !found.length)) {
    return (
      <Dialog title="Remove hidden info" onClose={ctx.onClose} actions={<Button label="Close" tone="primary" onClick={ctx.onClose} />}>
        <div className="ds-tool-body">
          <p>{failed ?? "Nothing hidden here: no author, company, attached files or scripts. It is ready to send."}</p>
        </div>
      </Dialog>
    );
  }
  return (
    <Frame ctx={ctx} title="Remove hidden info" action="Remove all" ok={!!found?.length}
      onRun={() => ctx.edit({ op: "remove_hidden" })}>
      {!found ? <p className="ds-small">Looking…</p> : (
        <>
          <p className="ds-small">This file carries details nobody sees on the {ctx.doc.kind === "pptx" ? "slides" : "pages"}. Anyone you send it to can read them.</p>
          <dl className="ds-hidden-list">
            {found.map((d, i) => (
              <div key={i}><dt>{d.label}</dt><dd>{d.value}</dd></div>
            ))}
          </dl>
          <p className="ds-small">Remove all takes them out. The {ctx.doc.kind === "pdf" ? "pages, text and pictures" : "text, pictures and layout"} stay exactly the same, and Undo brings them back.</p>
        </>
      )}
    </Frame>
  );
}

const SIZE_PARTS = [
  { key: "pictures", label: "Pictures" },
  { key: "media", label: "Video and sound" },
  { key: "fonts", label: "Fonts" },
  { key: "attachments", label: "Attached files" },
  { key: "other", label: "Text, pages and the rest" },
] as const;

function SizeTool(ctx: ToolContext) {
  const [report, setReport] = useState<api.SizeReport | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    api.sizeReport(ctx.doc.id).then(setReport, (e) => setFailed(String(e)));
  }, [ctx.doc.id]);
  const unit = ctx.doc.kind === "pptx" ? "slide" : "page";
  const c = report?.contents;
  const total = Math.max(1, c?.total ?? 1);
  const parts = c ? SIZE_PARTS.map((p) => ({ ...p, bytes: c[p.key] })).filter((p) => p.bytes > 0).sort((a, b) => b.bytes - a.bytes) : [];
  const top = parts[0];
  const advice = !c || !top ? null
    : top.key === "pictures" ? "Most of it is pictures. Compress makes them smaller and keeps them sharp on screen."
    : top.key === "media" ? "Most of it is video or sound. That can't be made smaller here; take the videos out of the file or shorten them."
    : top.key === "fonts" ? "Most of it is fonts, which the text needs to look right. Compress (Light) can still trim them a little."
    : top.key === "attachments" ? `Most of it is files attached inside.${ctx.doc.kind === "pdf" ? " Remove hidden info takes them out." : ""}`
    : "Most of it is the pages themselves. Compress (Light) tidies it without changing anything you see.";
  const where = (pages: number[]) =>
    !pages.length ? "" : pages.length === 1 ? `${unit} ${pages[0]}` : pages.length <= 4 ? `${unit}s ${pages.join(", ")}` : `${pages.length} ${unit}s`;
  return (
    <Dialog title="Why is it big" onClose={ctx.onClose}
      actions={<>
        <Button label="Close" onClick={ctx.onClose} />
        {top?.key === "attachments" && ctx.doc.kind === "pdf"
          ? <Button label="Remove hidden info" tone="primary" onClick={() => ctx.openTool("hidden")} />
          : <Button label="Compress" tone="primary" icon="shrink" disabled={!c} onClick={() => ctx.openTool("compress")} />}
      </>}>
      <div className="ds-tool-body">
        {failed ? <p className="ds-error-text">{failed}</p> : !c ? <p className="ds-small">Measuring…</p> : (
          <>
            <p className="ds-compress-now"><strong>{humanSize(c.total)}</strong> in all</p>
            <div className="ds-size-bar" role="img" aria-label={parts.map((p) => `${p.label} ${humanSize(p.bytes)}`).join(", ")}>
              {parts.map((p) => <span key={p.key} className={`ds-size-${p.key}`} style={{ flexGrow: p.bytes }} />)}
            </div>
            <ul className="ds-size-legend">
              {parts.map((p) => (
                <li key={p.key}><i className={`ds-size-${p.key}`} />{p.label}<b>{humanSize(p.bytes)}</b><small>{Math.round((p.bytes * 100) / total)}%</small></li>
              ))}
            </ul>
            {advice && <p>{advice}</p>}
            {!!report?.largest.length && (
              <>
                <h3 className="ds-size-h">Biggest things inside</h3>
                <ul className="ds-size-items">
                  {report.largest.map((it, i) => {
                    const at = where(it.pages);
                    const open = ctx.doc.kind === "pdf" && it.pages.length && ctx.openPage ? () => ctx.openPage!(it.pages[0] - 1) : undefined;
                    return (
                      <li key={i}>
                        {open ? <button type="button" className="ds-link" onClick={open}>{it.label}{at && ` · ${at}`}</button>
                          : <span>{it.label}{at && ` · ${at}`}</span>}
                        <b>{humanSize(it.size)}</b>
                      </li>
                    );
                  })}
                </ul>
              </>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}

const HANDOUT_KEY = "ds-handouts";

function HandoutsTool(ctx: ToolContext) {
  const office = ctx.doc.kind !== "pdf";
  const saved = (() => {
    try { return JSON.parse(localStorage.getItem(HANDOUT_KEY) ?? "null") as api.HandoutOptions | null; } catch { return null; }
  })();
  const [per, setPer] = useState<api.HandoutOptions["per_sheet"]>(saved?.per_sheet ?? 3);
  const [lines, setLines] = useState(saved?.lines ?? true);
  const [paper, setPaper] = useState<api.HandoutOptions["paper"]>(saved?.paper ?? "a4");
  const [frame, setFrame] = useState(saved?.frame ?? true);
  const helper = useHelper();
  const canLine = per <= 3;
  const what = ctx.doc.kind === "pptx" ? "slides" : "pages";
  const count = ctx.doc.pages || 0;
  const sheets = count ? Math.ceil(count / per) : 0;
  return (
    <Frame ctx={ctx} title="Handouts" action="Make handouts" ok
      onRun={async () => {
        const options: api.HandoutOptions = { per_sheet: per, lines: lines && canLine, paper, frame };
        try { localStorage.setItem(HANDOUT_KEY, JSON.stringify(options)); } catch { /* not kept */ }
        if (office && !helper.status?.running && !(await ctx.run("Starting the helper (up to 40 s)…", helper.ensure))) return false;
        const made = await ctx.run("Making the handouts…", () => api.makeHandouts(ctx.doc.id, options));
        if (!made) return false;
        ctx.addDocs([made]);
        ctx.toast(`Opened ${made.name} (${made.pages} sheet${made.pages === 1 ? "" : "s"}). Save it to print or share.`);
        return true;
      }}>
      <Choice label={`${what[0].toUpperCase()}${what.slice(1)} on each sheet`} value={per} onChange={setPer} options={[
        { value: 1, label: "1", hint: "Big, with lines under it" },
        { value: 2, label: "2" },
        { value: 3, label: "3", hint: "Lines beside each one: the classic" },
        { value: 4, label: "4" },
        { value: 6, label: "6" },
        { value: 9, label: "9", hint: "For a quick look over everything" },
      ]} />
      <div className="ds-handout-preview" aria-hidden="true">
        <HandoutSketch per={per} lines={lines && canLine} />
      </div>
      <label className={`ds-check${canLine ? "" : " ds-disabled"}`}>
        <input type="checkbox" checked={lines && canLine} disabled={!canLine} onChange={(e) => setLines(e.target.checked)} />
        Lines for notes{canLine ? "" : " (with 1, 2 or 3 on a sheet)"}
      </label>
      <label className="ds-check"><input type="checkbox" checked={frame} onChange={(e) => setFrame(e.target.checked)} />Thin frame around each {what === "slides" ? "slide" : "page"}</label>
      <Choice label="Paper" value={paper} onChange={setPaper} options={[
        { value: "a4", label: "A4" },
        { value: "letter", label: "Letter" },
      ]} />
      {count > 0 && <p className="ds-small">{count} {what} make {sheets} sheet{sheets === 1 ? "" : "s"}. The text stays text, so you can still search it. It opens as a new PDF; this file is not changed.</p>}
      {office && helper.status !== null && !helper.status.running && (
        <HelperCard helper={helper} reason={`The ${what} are drawn by the helper (LibreOffice in Termux). Make handouts starts it for you; the first time takes up to 40 seconds.`} />
      )}
    </Frame>
  );
}

/** A small drawing of one sheet, to show the layout picked. */
function HandoutSketch(props: { per: number; lines: boolean }) {
  const { per, lines } = props;
  const W = 60, H = 84, M = 5;
  const boxes: { x: number; y: number; w: number; h: number; notes?: { x: number; y: number; w: number; h: number } }[] = [];
  if (lines && per === 1) {
    boxes.push({ x: M, y: M, w: W - 2 * M, h: (W - 2 * M) * 0.75, notes: { x: M, y: M + (W - 2 * M) * 0.75 + 4, w: W - 2 * M, h: H - 2 * M - (W - 2 * M) * 0.75 - 4 } });
  } else if (lines) {
    const rowH = (H - 2 * M - (per - 1) * 3) / per;
    const w = Math.min((W - 2 * M) * 0.56, rowH / 0.75);
    for (let i = 0; i < per; i++) {
      const y = M + i * (rowH + 3);
      const h = w * 0.75;
      boxes.push({ x: M, y: y + (rowH - h) / 2, w, h, notes: { x: M + w + 3, y: y + 2, w: W - 2 * M - w - 3, h: rowH - 4 } });
    }
  } else {
    const [cols, rows] = per === 1 ? [1, 1] : per === 2 ? [1, 2] : per === 3 ? [1, 3] : per === 4 ? [2, 2] : per === 6 ? [2, 3] : [3, 3];
    const cw = (W - 2 * M - (cols - 1) * 3) / cols, ch = (H - 2 * M - (rows - 1) * 3) / rows;
    const w = Math.min(cw, ch / 0.75), h = w * 0.75;
    for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) {
      boxes.push({ x: M + c * (cw + 3) + (cw - w) / 2, y: M + r * (ch + 3) + (ch - h) / 2, w, h });
    }
  }
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className="ds-handout-svg">
      <rect x="0.5" y="0.5" width={W - 1} height={H - 1} className="ds-hs-sheet" />
      {boxes.map((b, i) => (
        <g key={i}>
          <rect x={b.x} y={b.y} width={b.w} height={b.h} className="ds-hs-slide" />
          {b.notes && Array.from({ length: Math.max(1, Math.floor(b.notes.h / 4)) }, (_, k) => (
            <line key={k} x1={b.notes!.x} x2={b.notes!.x + b.notes!.w} y1={b.notes!.y + 3 + k * 4} y2={b.notes!.y + 3 + k * 4} className="ds-hs-line" />
          ))}
        </g>
      ))}
    </svg>
  );
}

const MM = 72 / 25.4;

function CropTool(ctx: ToolContext) {
  const [auto, setAuto] = useState(true);
  const [m, setM] = useState({ top: 10, right: 10, bottom: 10, left: 10 });
  const [pages, setPages] = useState("");
  const parsed = parsePages(pages, ctx.doc.pages);
  const first = typeof parsed === "string" || !parsed.length ? 0 : parsed[0];
  const size = ctx.doc.sizes[first] ?? { width: 612, height: 792 };
  const preview = usePreview(ctx.doc.id, ctx.doc.version, first, 640);
  const pct = (mm: number, of: number) => `${Math.min(45, (mm * MM * 100) / of)}%`;
  const left = size.width - (m.left + m.right) * MM;
  const tall = size.height - (m.top + m.bottom) * MM;
  const ok = typeof parsed !== "string" && (auto || (left >= 72 && tall >= 72 && m.top + m.right + m.bottom + m.left > 0));
  const set = (k: keyof typeof m) => (v: number) => setM((x) => ({ ...x, [k]: v }));
  return (
    <Frame ctx={ctx} title="Crop" action="Crop" ok={ok} wide
      onRun={() => typeof parsed === "string" ? Promise.resolve(false) : auto
        ? ctx.edit({ op: "auto_crop", pages: parsed })
        : ctx.edit(
          { op: "crop", margins: { top: m.top * MM, right: m.right * MM, bottom: m.bottom * MM, left: m.left * MM }, pages: parsed },
          "Cropped. Nothing was deleted: Undo shows the edges again.")}>
      <Choice label="How" value={auto ? "auto" : "manual"} onChange={(v) => setAuto(v === "auto")} options={[
        { value: "auto", label: "Find the empty edges for me", hint: "each page is cut to what is on it, with a small border; blank pages stay as they are" },
        { value: "manual", label: "Set the edges myself", hint: "the same margins on every chosen page" },
      ]} />
      {auto && preview.url && (
        <div className="ds-crop">
          <div className="ds-crop-page" style={{ aspectRatio: `${size.width} / ${size.height}`, width: `min(100%, calc(40vh * ${size.width / size.height}))` }}>
            <img src={preview.url} alt={`Page ${first + 1}`} />
          </div>
          <p className="ds-small">Nothing is deleted: the edges are only hidden, and Undo shows them again.</p>
        </div>
      )}
      {!auto && <div className="ds-crop">
        <div className="ds-crop-page" style={{ aspectRatio: `${size.width} / ${size.height}`, width: `min(100%, calc(58vh * ${size.width / size.height}))` }}>
          {preview.url && <img src={preview.url} alt={`Page ${first + 1}`} />}
          <div className="ds-crop-keep" style={{ top: pct(m.top, size.height), right: pct(m.right, size.width), bottom: pct(m.bottom, size.height), left: pct(m.left, size.width) }} />
        </div>
        <div className="ds-crop-fields">
          <Num label="Top" unit="mm" value={m.top} min={0} max={200} onChange={set("top")} />
          <Num label="Bottom" unit="mm" value={m.bottom} min={0} max={200} onChange={set("bottom")} />
          <Num label="Left" unit="mm" value={m.left} min={0} max={200} onChange={set("left")} />
          <Num label="Right" unit="mm" value={m.right} min={0} max={200} onChange={set("right")} />
        </div>
      </div>}
      <PagesField count={ctx.doc.pages} value={pages} onChange={setPages} />
      {!ok && !auto && typeof parsed !== "string" && <p className="ds-error-text">These margins leave almost nothing of the page.</p>}
    </Frame>
  );
}

/** Finds a word or phrase on every page, then highlights or redacts every hit. */
function FindTool(ctx: ToolContext) {
  const [needle, setNeedle] = useState("");
  const [hits, setHits] = useState<api.Hit[] | null>(null);
  const [searched, setSearched] = useState("");
  const [sure, setSure] = useState(false);
  const total = hits?.reduce((t, h) => t + h.rects.length, 0) ?? 0;
  const find = async () => {
    const n = needle.trim();
    if (!n) return;
    const found = await ctx.run("Searching…", () => api.searchPdf(ctx.doc.id, n));
    if (found) { setHits(found); setSearched(n); setSure(false); }
  };
  const apply = async (kind: "highlight" | "redact") => {
    if (!hits?.length) return;
    const ops: api.Markup[] = hits.map((h) => kind === "highlight"
      ? { kind, page: h.page, rects: h.rects, color: [1, 0.85, 0.1] as api.Rgb }
      : { kind, page: h.page, rects: h.rects });
    const n = `${total} place${total === 1 ? "" : "s"}`;
    if (await ctx.edit({ op: "markup", ops }, kind === "highlight" ? `Highlighted "${searched}" in ${n}.` : `Removed "${searched}" from ${n} for good. Undo brings it back while this file is open.`)) ctx.onClose();
  };
  return (
    <Dialog title="Find, highlight, redact" onClose={ctx.onClose}
      actions={<>
        <Button label="Close" onClick={ctx.onClose} />
        <Button label="Highlight all" icon="highlight" disabled={!total} onClick={() => apply("highlight")} />
        <Button label={sure ? `Yes, redact ${total}` : "Redact all"} icon="redact" tone="danger" disabled={!total}
          onClick={() => sure ? apply("redact") : setSure(true)} />
      </>}>
      <div className="ds-tool-body">
        <form className="ds-find" onSubmit={(e) => { e.preventDefault(); void find(); }}>
          <input type="search" enterKeyHint="search" placeholder="A word, name or number" value={needle}
            onChange={(e) => { setNeedle(e.target.value); setSure(false); }} aria-label="Find" autoFocus />
          <Button label="Find" icon="search" tone="primary" disabled={!needle.trim()} onClick={() => void find()} />
        </form>
        {hits && (total
          ? <p className="ds-small">“{searched}” is in {total} place{total === 1 ? "" : "s"} on {hits.length} page{hits.length === 1 ? "" : "s"} (any letter case).</p>
          : <p className="ds-small">“{searched}” is not in this PDF. {ctx.doc.pages > 0 ? "Scanned pages have no text until you use Make searchable." : ""}</p>)}
        {sure && <p className="ds-note">Redact removes the words under every box for good, not just covers them. Tap “Yes, redact {total}” to go ahead.</p>}
        {!!hits?.length && (
          <ul className="ds-hits">
            {hits.map((h) => (
              <li key={h.page}>
                <button type="button" className="ds-hit" onClick={() => ctx.openPage?.(h.page)} disabled={!ctx.openPage}>
                  <strong>Page {h.page + 1}</strong><span>{h.rects.length} time{h.rects.length === 1 ? "" : "s"}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Dialog>
  );
}

/** Two scans of the same sheets (fronts, then backs) put in page order. */
function InterleaveTool(ctx: ToolContext) {
  const [others, setOthers] = useState<DocInfo[]>([]);
  const [backs, setBacks] = useState<string>("");
  const [reversed, setReversed] = useState(true);
  useEffect(() => {
    api.listDocuments().then((all) => {
      const pdfs = all.filter((d) => d.kind === "pdf" && d.id !== ctx.doc.id);
      setOthers(pdfs);
      setBacks((b) => b || (pdfs.length === 1 ? pdfs[0].id : ""));
    }).catch(() => setOthers([]));
  }, [ctx.doc.id]);
  const pick = async () => {
    const uris = await api.pickFilesOf("PDF", ["pdf"], false).catch(() => [] as string[]);
    if (!uris.length) return;
    const opened = await ctx.run("Opening…", () => api.openUris(uris));
    const pdf = opened?.find((d) => d.kind === "pdf");
    if (!pdf) return;
    ctx.addDocs(opened!);
    setOthers((o) => [...o.filter((d) => d.id !== pdf.id), pdf]);
    setBacks(pdf.id);
  };
  const back = others.find((d) => d.id === backs);
  const order = (() => {
    if (!back) return "";
    const f = ctx.doc.pages, b = back.pages;
    const parts: string[] = [];
    for (let i = 0; i < Math.min(3, Math.max(f, b)); i++) {
      if (i < f) parts.push(`front ${i + 1}`);
      if (i < b) parts.push(`back ${i + 1}`);
    }
    return parts.join(", ") + (f + b > 6 ? "…" : "");
  })();
  return (
    <Frame ctx={ctx} title="Front & back scans" action="Put in order" ok={!!back}
      onRun={() => ctx.edit({ op: "interleave", backs, backs_reversed: reversed },
        `Put ${ctx.doc.pages + (back?.pages ?? 0)} pages in order. Undo brings back the fronts on their own.`)}>
      <p className="ds-small">For two-sided sheets scanned in two goes: this PDF ({ctx.doc.pages} page{ctx.doc.pages === 1 ? "" : "s"}) is the fronts. Pick the scan of the backs.</p>
      <fieldset className="ds-choice">
        <legend>The backs</legend>
        {others.map((d) => (
          <label key={d.id} className={`ds-choice-opt${backs === d.id ? " ds-choice-on" : ""}`}>
            <input type="radio" checked={backs === d.id} onChange={() => setBacks(d.id)} />
            <span className="ds-choice-label">{d.name}</span>
            <span className="ds-choice-hint">{d.pages} page{d.pages === 1 ? "" : "s"}{d.pages !== ctx.doc.pages ? " · not the same count as the fronts" : ""}</span>
          </label>
        ))}
        <Button label={others.length ? "Open another PDF…" : "Open the backs…"} icon="open" onClick={() => void pick()} />
      </fieldset>
      <label className="ds-check"><input type="checkbox" checked={reversed} onChange={(e) => setReversed(e.target.checked)} />
        <span><strong>The backs were scanned last page first</strong> · usual when you turn the whole stack over and scan it again.</span></label>
      {order && <p className="ds-small">New order: {order}</p>}
    </Frame>
  );
}

function ProtectTool(ctx: ToolContext) {
  const [a, setA] = useState("");
  const [b, setB] = useState("");
  const [show, setShow] = useState(false);
  const ok = a.length >= 4 && a === b;
  return (
    <Frame ctx={ctx} title="Protect with a password" action="Make protected copy" ok={ok}
      onRun={async () => offerSave(ctx, await ctx.run("Protecting…", () => api.prepareExport(ctx.doc.id, { tool: "protect", password: a })))}>
      <label className="ds-field"><span>Password</span>
        <input type={show ? "text" : "password"} autoComplete="new-password" value={a} onChange={(e) => setA(e.target.value)} />
      </label>
      <label className="ds-field"><span>Type it again</span>
        <input type={show ? "text" : "password"} autoComplete="new-password" value={b} onChange={(e) => setB(e.target.value)} />
      </label>
      <label className="ds-check"><input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} />Show password</label>
      {a.length > 0 && a.length < 4 && <p className="ds-error-text">Use at least 4 characters.</p>}
      {b.length > 0 && a !== b && <p className="ds-error-text">The two passwords are not the same.</p>}
      <p className="ds-small">Strong AES-256 encryption. The copy is saved as a new file; the document open here stays unlocked so you can keep working. A forgotten password cannot be recovered.</p>
    </Frame>
  );
}

function PicturesTool(ctx: ToolContext) {
  const [format, setFormat] = useState<"jpg" | "png">("jpg");
  const [dpi, setDpi] = useState(150);
  const [pages, setPages] = useState("");
  const parsed = parsePages(pages, ctx.doc.pages);
  const count = typeof parsed === "string" ? 0 : parsed.length || ctx.doc.pages;
  return (
    <Frame ctx={ctx} title="PDF to pictures" action={count > 1 ? `Make ${count} pictures (ZIP)` : "Make picture"} ok={typeof parsed !== "string"}
      onRun={async () => typeof parsed === "string" ? false : offerSave(ctx,
        await ctx.run(`Drawing ${count} page${count === 1 ? "" : "s"}…`, () => api.prepareExport(ctx.doc.id, { tool: "pictures", pages: parsed, dpi, format })))}>
      <Choice label="Type" value={format} onChange={setFormat} options={[
        { value: "jpg", label: "JPG", hint: "Smaller; best for photos and sharing" },
        { value: "png", label: "PNG", hint: "Sharp text and lines; larger" },
      ]} />
      <Choice label="Quality" value={dpi} onChange={setDpi} options={[
        { value: 72, label: "Screen", hint: "72 dpi" },
        { value: 150, label: "Normal", hint: "150 dpi" },
        { value: 300, label: "Print", hint: "300 dpi" },
      ]} />
      <PagesField count={ctx.doc.pages} value={pages} onChange={setPages} />
    </Frame>
  );
}

// ---- signature ----

/** A signature drawn once, kept on this device only: strokes in a box
 *  1 wide and `h` tall. */
interface Signature {
  h: number;
  strokes: [number, number][][];
}
const SIGNATURE_KEY = "ds-signature";

function loadSignature(): Signature | null {
  try {
    const s = JSON.parse(localStorage.getItem(SIGNATURE_KEY) ?? "null") as Signature | null;
    return s && Array.isArray(s.strokes) && s.strokes.length ? s : null;
  } catch {
    return null;
  }
}

function SignaturePad(props: { onDone: (s: Signature) => void; onCancel?: () => void }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [strokes, setStrokes] = useState<[number, number][][]>([]);
  const drawing = useRef<[number, number][] | null>(null);
  const redraw = (list: [number, number][][]) => {
    const c = ref.current;
    if (!c) return;
    const g = c.getContext("2d")!;
    g.clearRect(0, 0, c.width, c.height);
    g.lineWidth = 3 * (c.width / c.clientWidth || 1);
    g.lineCap = "round";
    g.lineJoin = "round";
    g.strokeStyle = "#13235b";
    for (const s of list) {
      g.beginPath();
      s.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y)));
      if (s.length === 1) g.lineTo(s[0][0] + 0.5, s[0][1] + 0.5);
      g.stroke();
    }
  };
  useEffect(() => redraw(strokes), [strokes]);
  const at = (e: React.PointerEvent): [number, number] => {
    const c = ref.current!;
    const r = c.getBoundingClientRect();
    return [((e.clientX - r.left) * c.width) / r.width, ((e.clientY - r.top) * c.height) / r.height];
  };
  const finish = () => {
    const pts = strokes.flat();
    const xs = pts.map((p) => p[0]);
    const ys = pts.map((p) => p[1]);
    const [x0, y0] = [Math.min(...xs), Math.min(...ys)];
    const w = Math.max(1, Math.max(...xs) - x0);
    props.onDone({ h: Math.max(1, Math.max(...ys) - y0) / w, strokes: strokes.map((s) => s.map(([x, y]) => [(x - x0) / w, (y - y0) / w])) });
  };
  return (
    <div className="ds-sign-pad">
      <canvas ref={ref} width={1200} height={440} aria-label="Signature pad: draw your signature with a finger or pen"
        onPointerDown={(e) => {
          (e.target as HTMLCanvasElement).setPointerCapture(e.pointerId);
          drawing.current = [at(e)];
          setStrokes((s) => [...s, drawing.current!]);
        }}
        onPointerMove={(e) => {
          if (!drawing.current) return;
          drawing.current.push(at(e));
          redraw([...strokes.slice(0, -1), drawing.current]);
        }}
        onPointerUp={() => {
          drawing.current = null;
          setStrokes((s) => [...s]);
        }} />
      <div className="ds-row">
        <span className="ds-small ds-grow">Sign above the line. It is kept on this tablet only.</span>
        <Button label="Clear" onClick={() => setStrokes([])} disabled={!strokes.length} />
        {props.onCancel && <Button label="Cancel" onClick={props.onCancel} />}
        <Button label="Use this signature" tone="primary" onClick={finish} disabled={!strokes.length} />
      </div>
    </div>
  );
}

function SignTool(ctx: ToolContext) {
  const [sig, setSig] = useState<Signature | null>(loadSignature);
  const [drawing, setDrawing] = useState(!sig);
  const [page, setPage] = useState(ctx.doc.pages - 1);
  const size = ctx.doc.sizes[page] ?? { width: 612, height: 792 };
  const [width, setWidth] = useState(150);
  const [at, setAt] = useState<[number, number] | null>(null);
  const preview = usePreview(ctx.doc.id, ctx.doc.version, page, 768);
  useEffect(() => setAt(null), [page]);
  // Default spot: lower right, where signatures usually go.
  const spot: [number, number] = at ?? [size.width - width - 54, size.height - (sig ? sig.h * width : 50) - 90];
  const place = (e: React.MouseEvent<HTMLDivElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const x = ((e.clientX - r.left) / r.width) * size.width;
    const y = ((e.clientY - r.top) / r.height) * size.height;
    setAt([Math.max(0, Math.min(size.width - width, x - width / 2)), Math.max(0, y - ((sig?.h ?? 0.3) * width) / 2)]);
  };
  if (drawing || !sig) {
    return (
      <Dialog title="Draw your signature" onClose={ctx.onClose} actions={null}>
        <SignaturePad onCancel={sig ? () => setDrawing(false) : ctx.onClose} onDone={(s) => {
          try { localStorage.setItem(SIGNATURE_KEY, JSON.stringify(s)); } catch { /* fine: used once */ }
          setSig(s);
          setDrawing(false);
        }} />
      </Dialog>
    );
  }
  const strokes = sig.strokes.map((s) => s.map(([x, y]) => [spot[0] + x * width, spot[1] + y * width] as [number, number]));
  const pen = Math.max(0.8, width / 110);
  return (
    <Frame ctx={ctx} title="Sign" action="Place signature" ok wide
      onRun={() => ctx.edit({ op: "markup", ops: [{ kind: "ink", page, strokes, color: [0.07, 0.14, 0.36], width: pen }] }, "Signed. Undo takes it off again.")}>
      <div className="ds-sign">
        <div className="ds-sign-page" style={{ aspectRatio: `${size.width} / ${size.height}`, width: `min(100%, calc(58vh * ${size.width / size.height}))` }} onClick={place}
          role="button" aria-label="Tap where the signature should go">
          {preview.url && <img src={preview.url} alt={`Page ${page + 1}`} />}
          <svg viewBox={`0 0 ${size.width} ${size.height}`} className="ds-sign-ink" aria-hidden="true">
            {strokes.map((s, i) => <polyline key={i} points={s.map((p) => p.join(",")).join(" ")} fill="none" stroke="#13235b" strokeWidth={pen} strokeLinecap="round" strokeLinejoin="round" />)}
          </svg>
        </div>
        <div className="ds-sign-side">
          <label className="ds-field"><span>Page</span>
            <select value={page} onChange={(e) => setPage(Number(e.target.value))}>
              {Array.from({ length: ctx.doc.pages }, (_, i) => <option key={i} value={i}>Page {i + 1}</option>)}
            </select>
          </label>
          <label className="ds-field"><span>Size</span>
            <input type="range" min={60} max={320} step={10} value={width} onChange={(e) => setWidth(Number(e.target.value))} />
          </label>
          <p className="ds-small">Tap the page where it should go.</p>
          <Button label="Draw a new signature" onClick={() => setDrawing(true)} />
        </div>
      </div>
    </Frame>
  );
}

/** Asks for a password; resolves with it, or null when cancelled. */
export function PasswordPrompt(props: { name: string; wrong: boolean; onDone: (pw: string | null) => void }) {
  const [pw, setPw] = useState("");
  return (
    <Dialog title={`${props.name} is locked`} onClose={() => props.onDone(null)}
      actions={<>
        <Button label="Cancel" onClick={() => props.onDone(null)} />
        <Button label="Open" tone="primary" disabled={!pw} onClick={() => props.onDone(pw)} />
      </>}>
      <label className="ds-field"><span>Password</span>
        <input type="password" autoComplete="current-password" value={pw} onChange={(e) => setPw(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && pw && props.onDone(pw)} />
      </label>
      {props.wrong && <p className="ds-error-text">That password is not right. Try again.</p>}
      <p className="ds-small">An unlocked copy opens here. The locked file itself is not changed.</p>
    </Dialog>
  );
}

// ---- tools that do not need an open document ----

export function CompressPicturesDialog(props: Pick<ToolContext, "run" | "toast" | "onClose">) {
  const [level, setLevel] = useState<Level>("recommended");
  return (
    <Frame ctx={props as ToolContext} title="Compress pictures" action="Pick pictures" ok
      onRun={async () => {
        const uris = await api.pickPictures().catch(() => [] as string[]);
        if (!uris.length) return false;
        await offerSave(props, await props.run(`Compressing ${uris.length} picture${uris.length === 1 ? "" : "s"}…`, () => api.compressPictures(uris, level)));
      }}>
      <Choice label="How much" value={level} onChange={setLevel} options={[
        { value: "recommended", label: "Recommended", hint: "Long side up to 1800 px. Looks the same on screen." },
        { value: "strong", label: "Strong", hint: "Long side up to 1100 px. Much smaller." },
        { value: "smallest", label: "Smallest", hint: "Long side up to 900 px. Smallest files; photos get soft." },
      ]} />
      <p className="ds-small">JPG stays JPG and PNG stays PNG (see-through parts are kept). Phone photos stay the right way up. Several pictures are saved together as one ZIP; your originals are not changed.</p>
    </Frame>
  );
}

// ---- Send to Claude ----

const FOLDER_KEY = "ds-claude-folder";
const BATCH_KEY = "ds-claude-batch";

// ---- Word / PowerPoint to pictures ----

function OfficePicturesTool(ctx: ToolContext) {
  const slides = ctx.doc.kind === "pptx";
  const unit = slides ? "slide" : "page";
  const [png, setPng] = useState(false);
  const [edge, setEdge] = useState(1920);
  const [pack, setPack] = useState<api.ClaudePack | null>(null);
  const helper = useHelper();
  const stem = ctx.doc.name.replace(/\.[^.]+$/, "");
  if (pack) return <PackReady ctx={ctx} pack={pack} stem={stem} />;
  return (
    <Frame ctx={ctx} title={slides ? "PowerPoint to pictures" : "Word to pictures"} action="Make the pictures" ok
      onRun={async () => {
        if (!helper.status?.running && !(await ctx.run("Starting the helper (up to 40 s)…", helper.ensure))) return false;
        const made = await ctx.run(`Drawing every ${unit}…`, () =>
          api.prepareForClaude(ctx.doc.id, { text: false, pdf: false, pictures: true, max_mb: 500, picture_edge: edge, png }));
        if (made) setPack(made);
        return false;
      }}>
      <p className="ds-small">Every {unit} as a picture, exactly as it looks: handwriting, equations and drawings included. Then share them to any app or save them for your gallery.</p>
      <Choice label="Type" value={png ? "png" : "jpg"} onChange={(v) => setPng(v === "png")} options={[
        { value: "jpg", label: "JPG", hint: "Smaller; for sharing and chats" },
        { value: "png", label: "PNG", hint: "Sharpest text and lines; larger" },
      ]} />
      <Choice label="Size" value={edge} onChange={setEdge} options={[
        { value: 1568, label: "For chats", hint: "1568 px long side, what Claude reads" },
        { value: 1920, label: "Full HD", hint: "1920 px long side" },
        { value: 3840, label: "Print", hint: "3840 px long side (4K)" },
      ]} />
      {helper.status !== null && !helper.status.running && (
        <HelperCard helper={helper} reason={`Pictures of ${slides ? "slides" : "Word pages"} are drawn by the helper (LibreOffice in Termux). Make the pictures starts it for you; the first time takes up to 40 seconds.`} />
      )}
    </Frame>
  );
}


function ClaudeTool(ctx: ToolContext) {
  const office = ctx.doc.kind !== "pdf";
  const slides = ctx.doc.kind === "pptx";
  const unit = slides ? "slide" : "page";
  // Slides are best sent as photos: handwriting, equations and drawings are
  // pictures, not text.
  const [pictures, setPictures] = useState(slides);
  const [text, setText] = useState(true);
  const [pdf, setPdf] = useState(!slides);
  const [maxMb, setMaxMb] = useState(25);
  const [pack, setPack] = useState<api.ClaudePack | null>(null);
  const [target, setTargetState] = useState<api.AiTarget>(() => {
    try { return localStorage.getItem(TARGET_KEY) === "gemini" ? "gemini" : "claude"; } catch { return "claude"; }
  });
  const setTarget = (t: api.AiTarget) => {
    setTargetState(t);
    try { localStorage.setItem(TARGET_KEY, t); } catch { /* fine */ }
  };
  const [ask, setAsk] = useState<AskId>("none");
  const helper = useHelper();
  const stem = ctx.doc.name.replace(/\.[^.]+$/, "");
  const app = AI_NAME[target];
  const needsHelper = office && (pictures || pdf) && helper.status !== null && !helper.status.running;

  if (!pack) {
    return (
      <Frame ctx={ctx} title={`Send to ${app}`} action="Make the files" ok={text || pdf || pictures}
        onRun={async () => {
          if (needsHelper && !(await ctx.run("Starting the helper (up to 40 s)…", helper.ensure))) return false;
          const made = await ctx.run(`Making files for ${app}…`, () => api.prepareForClaude(ctx.doc.id, { text, pdf, pictures, max_mb: maxMb }));
          if (made) setPack(made);
          return false;
        }}>
        <div className="ds-batches-head">
          <strong>Send to</strong>
          <span className="ds-seg" role="radiogroup" aria-label="Send to">
            {(["claude", "gemini"] as const).map((t) => (
              <button key={t} type="button" role="radio" aria-checked={target === t} className={target === t ? "ds-seg-on" : ""}
                onClick={() => setTarget(t)}>{AI_NAME[t]}</button>
            ))}
          </span>
        </div>
        <p className="ds-small">Makes files {app} reads easily, sent in batches it accepts ({AI_LIMIT[target]} files per message). Nothing is sent until you share, save or paste them.</p>
        <label className="ds-field"><span>Ask {app} to</span>
          <select value={ask} onChange={(e) => setAsk(e.target.value as AskId)}>
            {ASKS.map((a) => <option key={a.id} value={a.id}>{a.label}</option>)}
          </select>
          {ask !== "none" && <span className="ds-small ds-muted">“{askText(ask, slides ? "slides" : "pages")}”</span>}
        </label>
        <fieldset className="ds-choice ds-claude-kinds">
          <legend>What to make</legend>
          <label className="ds-check"><input type="checkbox" checked={pictures} onChange={(e) => setPictures(e.target.checked)} />
            <span><strong>Photos of every {unit}</strong> (JPG) · {office
              ? `everything exactly as it looks: handwriting, equations, drawings. Needs the helper.`
              : "everything exactly as it looks, for chats and apps that take pictures."}</span></label>
          <label className="ds-check"><input type="checkbox" checked={text} onChange={(e) => setText(e.target.checked)} />
            <span><strong>The text</strong> · small, and {app} can search and quote it. {slides
              ? "Every slide with its speaker notes, tables as tables; it says which photo shows the handwriting and equations."
              : "Every page in order, tables as tables."}</span></label>
          <label className="ds-check"><input type="checkbox" checked={pdf} onChange={(e) => setPdf(e.target.checked)} />
            <span><strong>One PDF</strong> · how the {unit}s look, in parts of at most 90 {unit}s, each under the size below.{office ? " Needs the helper." : ""}</span></label>
        </fieldset>
        <Num label="Largest file" unit="MB" value={maxMb} min={1} max={500} onChange={setMaxMb} />
        {needsHelper && <HelperCard helper={helper} reason={`Photos and PDFs of ${slides ? "slides" : "Word pages"} are made by the helper (LibreOffice in Termux). Make the files starts it for you. The text works without it.`} />}
      </Frame>
    );
  }

  return <PackReady ctx={ctx} pack={pack} stem={stem} target={target} ask={ask === "none" ? "" : askText(ask, slides ? "slides" : "pages")} />;
}

const TARGET_KEY = "ds-ai-target";
const AI_NAME: Record<api.AiTarget, string> = { claude: "Claude", gemini: "Gemini" };
/** Files one message takes. */
const AI_LIMIT: Record<api.AiTarget, number> = { claude: 20, gemini: 10 };
/** Batch sizes offered, the largest first chosen. */
const AI_SIZES: Record<api.AiTarget, number[]> = { claude: [10, 20], gemini: [5, 10] };

type AskId = "none" | "summary" | "guide" | "flashcards" | "quiz" | "mindmap";
const ASKS: { id: AskId; label: string }[] = [
  { id: "none", label: "Nothing yet (I'll ask myself)" },
  { id: "summary", label: "Summarize" },
  { id: "guide", label: "Make a study guide" },
  { id: "flashcards", label: "Make flashcards" },
  { id: "quiz", label: "Quiz me" },
  { id: "mindmap", label: "Make a mind map" },
];

/** What to ask, for slides or pages. */
function askText(id: AskId, what: "slides" | "pages"): string {
  switch (id) {
    case "summary": return `Summarize these ${what} in plain points, section by section. Include what is written by hand.`;
    case "guide": return `Make a study guide from these ${what}: the main topics in order, key terms with short definitions, and what is likely to be asked. Include the handwritten notes.`;
    case "flashcards": return `Make flashcards from these ${what}: one fact or term per card, a question on the front and a short answer on the back. Cover everything, including the handwritten notes.`;
    case "quiz": return `Quiz me on these ${what}: 10 multiple-choice questions, one at a time. Wait for my answer, then tell me if I am right and why.`;
    case "mindmap": return `Make a mind map of these ${what}: the main topic in the middle, a branch for each section, short labels. Show it as an indented outline.`;
    default: return "";
  }
}

/** The message that goes with one batch: which batch it is and, with the
 *  last one, what to do with all of them. */
function batchMessage(n: number, total: number, stem: string, ask: string): string {
  if (total <= 1) return ask;
  if (n < total) return `Batch ${n} of ${total} of "${stem}". More are coming: just reply "OK" until I send batch ${total}.`;
  return `Batch ${total} of ${total} of "${stem}". That is everything. ${ask ? `Now, using all ${total} batches: ${ask}` : "Now read all of them together."}`;
}

/** The files made, in order, with Share (all, or in groups), Save to a
 *  folder (remembered) and Copy for text. */
function PackReady(props: { ctx: ToolContext; pack: api.ClaudePack; stem: string; target?: api.AiTarget; ask?: string }) {
  const { ctx, pack, stem, target, ask = "" } = props;
  const forClaude = !!target;
  const app = target ? AI_NAME[target] : "";
  const sizes = target ? AI_SIZES[target] : [10, 20];
  const batchKey = `${BATCH_KEY}-${target ?? "pictures"}`;
  const [savedTo, setSavedTo] = useState<string | null>(() => {
    try { return localStorage.getItem(FOLDER_KEY); } catch { return null; }
  });
  const [size, setSize] = useState<number>(() => {
    try {
      const n = Number(localStorage.getItem(batchKey));
      return sizes.includes(n) ? n : sizes[sizes.length - 1];
    } catch { return sizes[sizes.length - 1]; }
  });
  // Files the user took out of the set, and ticks on the list.
  const [out, setOut] = useState<Set<string>>(() => new Set());
  const [picked, setPicked] = useState<Set<string>>(() => new Set());
  // Batches already shared or saved (by their first file), so the next one is clear.
  const [done, setDone] = useState<Set<string>>(() => new Set());

  const kept = pack.files.filter((f) => !out.has(f.name));
  const texts = kept.filter((f) => f.kind === "text");
  const batches: { n: number; from: number; to: number; names: string[] }[] = [];
  for (let i = 0; i < kept.length; i += size) {
    const part = kept.slice(i, i + size);
    batches.push({ n: batches.length + 1, from: i + 1, to: i + part.length, names: part.map((f) => f.name) });
  }
  const many = batches.length > 1;
  const next = batches.find((b) => !done.has(b.names[0]));
  const baseFolder = forClaude ? `${stem} for ${app}` : `${stem} pictures`;
  const message = (b?: { n: number }) => forClaude ? batchMessage(b?.n ?? 1, b ? batches.length : 1, stem, ask) : "";

  const setBatchSize = (n: number) => {
    setSize(n);
    setDone(new Set());
    try { localStorage.setItem(batchKey, String(n)); } catch { /* fine */ }
  };
  const share = async (names?: string[], msg = "") => {
    const r = await ctx.run("Opening…", () => api.shareForClaude(pack.token, names ?? kept.map((f) => f.name), target ?? null, msg).then(() => true));
    if (r === true && msg) ctx.toast(`The message is on the clipboard too: if ${app}'s message box is empty, paste it.`);
    return r === true;
  };
  const save = async (choose: boolean, names?: string[], folder = baseFolder, msg = "") => {
    const saved = await ctx.run("Saving…", () => api.saveForClaude(pack.token, folder, choose, names ?? kept.map((f) => f.name)));
    if (!saved) return false;
    const where = saved.parent ? `${saved.parent} › ${saved.folder}` : saved.folder;
    try { localStorage.setItem(FOLDER_KEY, saved.parent || saved.folder); } catch { /* fine */ }
    setSavedTo(saved.parent || saved.folder);
    const copied = msg ? await copy(msg) : false;
    ctx.toast(`Saved ${saved.count} file${saved.count === 1 ? "" : "s"} in ${where}.${forClaude ? ` In ${app}, tap + and pick them from there.` : ""}${copied ? " The message to send with them is on the clipboard." : ""}`);
    return true;
  };
  const batchDone = (b: { names: string[] }) => setDone((d) => new Set(d).add(b.names[0]));
  const shareBatch = async (b: (typeof batches)[number]) => { if (await share(b.names, message(b))) batchDone(b); };
  const saveBatch = async (b: (typeof batches)[number]) => {
    if (await save(false, b.names, `${baseFolder} (${b.n} of ${batches.length})`, message(b))) batchDone(b);
  };
  const toggle = (name: string) => setPicked((p) => {
    const n = new Set(p);
    if (n.has(name)) n.delete(name); else n.add(name);
    return n;
  });
  const leaveOut = () => {
    if (picked.size >= kept.length) return ctx.toast("Keep at least one file.", "error");
    setOut((o) => new Set([...o, ...picked]));
    setPicked(new Set());
    setDone(new Set());
  };

  return (
    <Dialog title={forClaude ? `Ready for ${app}` : "Pictures ready"} onClose={ctx.onClose}
      actions={<>
        <Button label="Close" onClick={ctx.onClose} />
        {many && next
          ? <Button label={`Share batch ${next.n} of ${batches.length}`} tone="primary" icon="send" onClick={() => shareBatch(next)} />
          : <Button label={forClaude ? `Send to ${app}` : "Share…"} icon="send" onClick={() => share(undefined, message())} />}
        <Button label={savedTo ? `Save to ${savedTo}` : "Save to a folder"} tone={many && next ? "default" : "primary"} icon="save" onClick={() => save(false, undefined, baseFolder, many ? "" : message())} />
      </>}>
      <div className="ds-tool-body">
        <p className="ds-small">
          {kept.length} file{kept.length === 1 ? "" : "s"}, {humanSize(kept.reduce((t, f) => t + f.bytes, 0))} in all.
          {out.size > 0 && <> {out.size} left out. <button className="ds-linklike ds-inline" onClick={() => { setOut(new Set()); setDone(new Set()); }}>Put them back</button></>}
        </p>

        {(many || kept.length > 10) && (
          <div className="ds-batches" role="group" aria-label="Batches">
            <div className="ds-batches-head">
              <strong>{many ? `Send in ${batches.length} batches` : "Batch size"}</strong>
              <span className="ds-seg" role="radiogroup" aria-label="Files per batch">
                {sizes.map((n) => (
                  <button key={n} type="button" role="radio" aria-checked={size === n} className={size === n ? "ds-seg-on" : ""}
                    onClick={() => setBatchSize(n)}>{n} per batch</button>
                ))}
              </span>
            </div>
            {many && <p className="ds-small">{forClaude
              ? `${app} takes up to ${AI_LIMIT[target!]} files per message. Send batch 1, wait for the reply, then send the next in the same chat. Each batch comes with a short message saying which batch it is${ask ? "; the last one carries your ask" : ""}.`
              : `Most apps take about 20 files at a time.`}</p>}
            {many && (
              <ol className="ds-batch-list">
                {batches.map((b) => {
                  const sent = done.has(b.names[0]);
                  return (
                    <li key={b.names[0]} className={sent ? "ds-batch-sent" : ""}>
                      <span className="ds-batch-name">{sent ? "✓ " : ""}Batch {b.n}<small>{b.from === b.to ? `file ${b.from}` : `files ${b.from}–${b.to}`}</small></span>
                      <Button label="Share" icon="send" tone={b === next ? "primary" : "default"} onClick={() => shareBatch(b)} />
                      <Button label="Save" icon="save" onClick={() => saveBatch(b)} />
                    </li>
                  );
                })}
              </ol>
            )}
          </div>
        )}

        <div className="ds-selbar ds-pack-bar" role="toolbar" aria-label="Selected files">
          <span>{picked.size ? `${picked.size} selected` : "Tick files to leave them out"}</span>
          {picked.size > 0 && <Button label="Clear" onClick={() => setPicked(new Set())} />}
          <Button icon="trash" label="Leave out" tone="danger" disabled={!picked.size} onClick={leaveOut} />
        </div>
        <ul className="ds-pack">
          {kept.map((f, i) => {
            const on = picked.has(f.name);
            const startsBatch = many && i % size === 0;
            return (
              <li key={f.name} className={`${on ? "ds-pack-on" : ""}${startsBatch && i > 0 ? " ds-pack-split" : ""}`}>
                <button type="button" className="ds-pack-check" role="checkbox" aria-checked={on}
                  aria-label={`Select ${f.name}`} onClick={() => toggle(f.name)}>{on ? "✓" : ""}</button>
                <Icon name={f.kind === "text" ? "text" : f.kind === "pdf" ? "pages" : "image"} />
                <span className="ds-pack-name">{f.name}<small>{many ? `Batch ${Math.floor(i / size) + 1} · ` : ""}{f.what} · {humanSize(f.bytes)}</small></span>
                {f.kind === "text" && (
                  <Button label="Copy" onClick={async () => {
                    const n = await ctx.run("Copying…", () => api.copyForClaude(pack.token, f.name));
                    if (n !== undefined) ctx.toast(`Copied ${n.toLocaleString()} characters. Paste them into any chat.`);
                  }} />
                )}
              </li>
            );
          })}
        </ul>
        {pack.notes.filter((n) => !(many && n.startsWith("That is "))).map((n) => <p key={n} className="ds-note">{n}</p>)}
        <div className="ds-howto">
          {forClaude ? <>
            <p><strong>A chat you already have:</strong> {many ? `tap Save on each batch (each gets its own folder, and its message goes on the clipboard), then in that ${app} chat tap + › Files, pick one folder's files and paste the message.` : `save to a folder, then in that ${app} chat tap + › Files and pick them.`}{texts.length ? " Or tap Copy and paste the text." : ""}</p>
            <p><strong>A new chat:</strong> Share opens {app} with the files{ask || many ? " and the message" : ""}. If {app} is not installed, pick any app.{many ? ` If ${app} starts a new chat each time, use Save instead so every batch goes into the same chat.` : ""}</p>
          </> : <>
            <p><strong>Gallery:</strong> save to a folder inside Pictures and they show in your gallery.</p>
            <p><strong>Any app or chat:</strong> Share and pick it.</p>
          </>}
          {savedTo && <button className="ds-linklike" onClick={() => save(true)}>Save to a different folder</button>}
        </div>
      </div>
    </Dialog>
  );
}
