// Text boxes on a PDF page, edited in place like a design app.
//
// With the Text tool, every line of text on the page shows a faint outline.
// Tap one to edit it right where it is: type, change size, font, bold,
// italic and colour, drag the grip to move it, drag the right edge to make
// it wrap. Tap empty space to add new text there. "Done" (or tapping
// elsewhere) makes one change in the document, so Undo takes it back.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import * as api from "./commands";
import type { DocInfo, Family, RectPt, Rgb, TextEdit, TextLine } from "./commands";
import { Button, Icon } from "./ui";

export interface Box {
  from: RectPt | null;
  text: string;
  x: number;
  y: number;
  /** Wrap width in points; 0 = one line per line break. */
  width: number;
  size: number;
  color: Rgb;
  family: Family;
  bold: boolean;
  italic: boolean;
  ascent: number | null;
  /** The box as it was when opened, to tell whether anything changed. */
  start: Omit<Box, "start" | "minWidth">;
  /** Width of the original line, so the editor always covers it. */
  minWidth: number;
}

const CSS_FAMILY: Record<Family, string> = {
  sans: "Helvetica, Arial, 'Liberation Sans', sans-serif",
  serif: "'Times New Roman', Times, 'Liberation Serif', serif",
  mono: "'Courier New', Courier, 'Liberation Mono', monospace",
};
const FAMILY_LABEL: Record<Family, string> = { sans: "Sans", serif: "Serif", mono: "Mono" };
const COLORS: { c: Rgb; name: string }[] = [
  { c: [0, 0, 0], name: "Black" },
  { c: [0.35, 0.35, 0.35], name: "Grey" },
  { c: [0.05, 0.2, 0.7], name: "Blue" },
  { c: [0.8, 0.1, 0.1], name: "Red" },
  { c: [0.05, 0.5, 0.2], name: "Green" },
  { c: [1, 1, 1], name: "White" },
];
const LINE_GAP = 1.2;

/** The text lines of a page, reloaded when the document changes. */
export function useTextLines(doc: DocInfo, page: number, enabled: boolean) {
  const [lines, setLines] = useState<TextLine[]>([]);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    setLines([]);
    setError(null);
    api.pdfTextLines(doc.id, page).then(
      (l) => live && setLines(l),
      (e) => live && setError(String(e)),
    );
    return () => {
      live = false;
    };
  }, [doc.id, doc.version, page, enabled]);
  return { lines, error };
}

export function boxFromLine(l: TextLine): Box {
  const base = {
    from: l.rect,
    text: l.text,
    x: l.rect[0],
    y: l.rect[1],
    width: 0,
    size: l.size,
    color: l.color,
    family: l.family,
    bold: l.bold,
    italic: l.italic,
    ascent: l.ascent,
  };
  return { ...base, start: base, minWidth: l.rect[2] - l.rect[0] };
}

export function newBox(x: number, y: number, like?: Partial<Box>): Box {
  const base = {
    from: null,
    text: "",
    x,
    y,
    width: 0,
    size: like?.size ?? 12,
    color: like?.color ?? ([0, 0, 0] as Rgb),
    family: like?.family ?? ("sans" as Family),
    bold: like?.bold ?? false,
    italic: like?.italic ?? false,
    ascent: null,
  };
  return { ...base, start: base, minWidth: 40 };
}

export function changed(b: Box): boolean {
  const s = b.start;
  return (
    b.text !== s.text || b.x !== s.x || b.y !== s.y || b.width !== s.width || b.size !== s.size ||
    b.family !== s.family || b.bold !== s.bold || b.italic !== s.italic || b.color.some((v, i) => v !== s.color[i])
  );
}

export function toEdit(b: Box, page: number): TextEdit {
  // A new size moves the baseline in proportion.
  const ascent = b.ascent === null ? null : (b.ascent * b.size) / b.start.size;
  return {
    page,
    from: b.from,
    text: b.text.replace(/\s+$/, ""),
    at: [b.x, b.y],
    width: b.width,
    size: b.size,
    color: b.color,
    family: b.family,
    bold: b.bold,
    italic: b.italic,
    ascent,
  };
}

/** Outlines of the editable lines, drawn inside the page's SVG overlay. */
export function LineOutlines(props: { lines: TextLine[]; editing: RectPt | null; bg: string }) {
  return (
    <g className="ds-lines">
      {props.lines.map((l, i) => (
        <rect key={i} x={l.rect[0] - 1} y={l.rect[1] - 1} width={l.rect[2] - l.rect[0] + 2} height={l.rect[3] - l.rect[1] + 2}
          className="ds-line-outline" />
      ))}
      {/* Hide the original line while it is being edited or moved. */}
      {props.editing && (
        <rect x={props.editing[0] - 1} y={props.editing[1] - 1} width={props.editing[2] - props.editing[0] + 2}
          height={props.editing[3] - props.editing[1] + 2} fill={props.bg} />
      )}
    </g>
  );
}

/** The editor itself, laid over the page at the box's place. */
export function BoxEditor(props: {
  box: Box;
  scale: number;
  pageWidth: number;
  bg: string;
  busy: boolean;
  onChange: (b: Box) => void;
  onDone: () => void;
  onCancel: () => void;
}) {
  const { box, scale: k } = props;
  const area = useRef<HTMLTextAreaElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const [shift, setShift] = useState(0);
  const drag = useRef<{ kind: "move" | "width"; px: number; py: number; x: number; y: number; w: number } | null>(null);
  const set = (patch: Partial<Box>) => props.onChange({ ...box, ...patch });

  const font = `${box.italic ? "italic " : ""}${box.bold ? "bold " : ""}${box.size * k}px ${CSS_FAMILY[box.family]}`;
  // Size the field to its text: as wide as the longest line (no wrapping) or
  // the chosen wrap width, and as tall as its lines.
  const natural = measure(box.text || " ", font) + 6;
  const cssWidth = box.width > 0 ? box.width * k : Math.max(natural, box.minWidth * k, 24);
  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${el.scrollHeight}px`;
  });
  useEffect(() => {
    const el = area.current;
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, []);

  const startDrag = (kind: "move" | "width") => (e: React.PointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { kind, px: e.clientX, py: e.clientY, x: box.x, y: box.y, w: box.width > 0 ? box.width : cssWidth / k };
  };
  const onDrag = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const dx = (e.clientX - d.px) / k;
    const dy = (e.clientY - d.py) / k;
    if (d.kind === "move") set({ x: round(d.x + dx), y: round(d.y + dy) });
    else set({ width: round(Math.max(box.size * 2, d.w + dx)) });
  };
  const endDrag = () => (drag.current = null);

  const left = box.x * k;
  const top = box.y * k;
  // Slide the style bar left when it would run off the page.
  useLayoutEffect(() => {
    const w = bar.current?.offsetWidth ?? 0;
    setShift(Math.min(left - 4, Math.max(0, left + w - (props.pageWidth - 4))));
  }, [left, props.pageWidth, box.from]);
  // The style bar sits above the box, or below it near the top of the page.
  const barBelow = top < 120;
  const cssColor = rgb(box.color);

  return (
    <div className="ds-textedit" style={{ left, top }} onPointerDown={(e) => e.stopPropagation()}>
      <div ref={bar} className={`ds-textbar${barBelow ? " ds-below" : ""}`} role="toolbar" aria-label="Text style"
        style={{ left: -Math.max(0, shift), maxWidth: props.pageWidth - 8 }}>
        <select aria-label="Font" value={box.family} onChange={(e) => set({ family: e.target.value as Family })}>
          {(Object.keys(FAMILY_LABEL) as Family[]).map((f) => <option key={f} value={f}>{FAMILY_LABEL[f]}</option>)}
        </select>
        <Button label="Smaller text" showLabel={false} icon="zoomout" onClick={() => set({ size: Math.max(4, round(box.size - (box.size > 24 ? 2 : 1))) })} />
        <span className="ds-textsize" aria-live="polite">{round(box.size)}</span>
        <Button label="Bigger text" showLabel={false} icon="zoomin" onClick={() => set({ size: Math.min(200, round(box.size + (box.size >= 24 ? 2 : 1))) })} />
        <button type="button" className={`ds-btn ds-icon-only ds-fmt${box.bold ? " ds-pressed" : ""}`} aria-pressed={box.bold}
          aria-label="Bold" onClick={() => set({ bold: !box.bold })}><b>B</b></button>
        <button type="button" className={`ds-btn ds-icon-only ds-fmt${box.italic ? " ds-pressed" : ""}`} aria-pressed={box.italic}
          aria-label="Italic" onClick={() => set({ italic: !box.italic })}><i>I</i></button>
        {[{ c: box.start.color, name: "Original colour" }, ...COLORS].map((p, i) => (
          <button key={i} type="button" className={`ds-swatch${same(box.color, p.c) ? " ds-pressed" : ""}`}
            aria-pressed={same(box.color, p.c)} aria-label={p.name} onClick={() => set({ color: p.c })}>
            <span style={{ background: rgb(p.c) }} />
          </button>
        ))}
        {box.from && <Button icon="trash" label="Delete this text" showLabel={false} tone="danger"
          onClick={() => props.onChange({ ...box, text: "" })} />}
        <Button icon="close" label="Cancel" showLabel={false} onClick={props.onCancel} />
        <Button icon="check" label="Done" tone="primary" disabled={props.busy} onClick={props.onDone} />
      </div>

      <div className="ds-textframe">
        <div className="ds-textgrip" role="button" aria-label="Drag to move the text" title="Drag to move"
          onPointerDown={startDrag("move")} onPointerMove={onDrag} onPointerUp={endDrag} onPointerCancel={endDrag}>
          <Icon name="move" />
        </div>
        <textarea
          ref={area}
          value={box.text}
          aria-label="Text"
          spellCheck
          wrap={box.width > 0 ? "soft" : "off"}
          onChange={(e) => set({ text: e.target.value })}
          onKeyDown={(e) => {
            if (e.key === "Escape") props.onCancel();
            else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) props.onDone();
          }}
          style={{
            width: cssWidth,
            fontFamily: CSS_FAMILY[box.family],
            fontSize: box.size * k,
            fontWeight: box.bold ? 700 : 400,
            fontStyle: box.italic ? "italic" : "normal",
            lineHeight: LINE_GAP,
            color: cssColor,
            background: props.bg,
            whiteSpace: box.width > 0 ? "pre-wrap" : "pre",
          }}
        />
        <div className="ds-textwidth" role="button" aria-label="Drag to change the width (text wraps)" title="Drag to set the width"
          onPointerDown={startDrag("width")} onPointerMove={onDrag} onPointerUp={endDrag} onPointerCancel={endDrag} />
      </div>
    </div>
  );
}

/** The page's colour behind a line, from the rendered preview, so the editor
 *  covers the old text without a white patch on coloured backgrounds. */
export function backgroundAt(img: HTMLImageElement | null, rect: RectPt, page: { width: number; height: number }): string {
  if (!img || !img.complete || !img.naturalWidth) return "#fff";
  try {
    const c = document.createElement("canvas");
    c.width = img.naturalWidth;
    c.height = img.naturalHeight;
    const g = c.getContext("2d", { willReadFrequently: true });
    if (!g) return "#fff";
    g.drawImage(img, 0, 0);
    const sx = img.naturalWidth / page.width;
    const sy = img.naturalHeight / page.height;
    const midY = (rect[1] + rect[3]) / 2;
    const midX = (rect[0] + rect[2]) / 2;
    const spots: [number, number][] = [
      [rect[0] - 3, midY], [rect[2] + 3, midY], [midX, rect[1] - 2], [midX, rect[3] + 2],
    ];
    const px = spots.map(([x, y]) => {
      const d = g.getImageData(clampInt(x * sx, img.naturalWidth), clampInt(y * sy, img.naturalHeight), 1, 1).data;
      return [d[0], d[1], d[2]];
    });
    // The lightest sample: neighbours can be dark text, the page rarely is.
    px.sort((a, b) => b[0] + b[1] + b[2] - (a[0] + a[1] + a[2]));
    return `rgb(${px[0].join(",")})`;
  } catch {
    return "#fff";
  }
}

let measurer: CanvasRenderingContext2D | null = null;
function measure(text: string, font: string): number {
  measurer ??= document.createElement("canvas").getContext("2d");
  if (!measurer) return text.length * 8;
  measurer.font = font;
  return Math.max(...text.split("\n").map((l) => measurer!.measureText(l).width));
}

const round = (v: number) => Math.round(v * 10) / 10;
const clampInt = (v: number, max: number) => Math.min(max - 1, Math.max(0, Math.round(v)));
const rgb = (c: Rgb) => `rgb(${c.map((v) => Math.round(v * 255)).join(",")})`;
const same = (a: Rgb, b: Rgb) => a.every((v, i) => Math.abs(v - b[i]) < 0.01);
