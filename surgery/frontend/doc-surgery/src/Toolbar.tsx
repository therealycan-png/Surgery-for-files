// The floating markup toolbar. Drag it by its grip to anywhere on screen;
// it starts at the left edge so a right hand on the stylus does not cover
// it, and it remembers where you left it.
import { useEffect, useRef, useState } from "react";
import type { Rgb } from "./commands";
import { Button, Icon } from "./ui";

export type Tool = "hand" | "text" | "pen" | "highlight" | "note" | "redact";

export interface ToolSettings {
  tool: Tool;
  penColor: Rgb;
  penWidth: number;
  highlightColor: Rgb;
  /** Let fingers draw (for use without a stylus). */
  finger: boolean;
}

const TOOLS: { tool: Tool; icon: string; label: string; key: string }[] = [
  { tool: "hand", icon: "move", label: "Move", key: "V" },
  { tool: "text", icon: "text", label: "Edit text", key: "T" },
  { tool: "pen", icon: "pen", label: "Pen", key: "P" },
  { tool: "highlight", icon: "highlight", label: "Highlight", key: "H" },
  { tool: "note", icon: "note", label: "Note", key: "N" },
  { tool: "redact", icon: "redact", label: "Redact", key: "R" },
];

const PEN_COLORS: { c: Rgb; name: string }[] = [
  { c: [0.05, 0.2, 0.7], name: "Blue" },
  { c: [0.1, 0.1, 0.1], name: "Black" },
  { c: [0.8, 0.1, 0.1], name: "Red" },
  { c: [0.05, 0.5, 0.2], name: "Green" },
];
const HIGHLIGHT_COLORS: { c: Rgb; name: string }[] = [
  { c: [1, 0.85, 0], name: "Yellow" },
  { c: [0.4, 0.9, 0.4], name: "Green" },
  { c: [1, 0.5, 0.75], name: "Pink" },
];
const WIDTHS = [
  { w: 1.2, name: "Fine" },
  { w: 2, name: "Medium" },
  { w: 4, name: "Bold" },
];

const POS_KEY = "ds-toolbar-pos";

export function Toolbar(props: {
  settings: ToolSettings;
  onChange: (s: ToolSettings) => void;
  canUndo: boolean;
  onUndo: () => void;
}) {
  const { settings, onChange } = props;
  const set = (patch: Partial<ToolSettings>) => onChange({ ...settings, ...patch });
  const [pos, setPos] = useState<{ x: number; y: number }>(() => loadPos());
  const drag = useRef<{ dx: number; dy: number } | null>(null);
  const bar = useRef<HTMLDivElement>(null);

  // Keep the toolbar on screen when the window changes size or turns.
  useEffect(() => {
    const keepIn = () => setPos((p) => clampPos(p, bar.current));
    window.addEventListener("resize", keepIn);
    keepIn();
    return () => window.removeEventListener("resize", keepIn);
  }, []);
  useEffect(() => {
    try {
      localStorage.setItem(POS_KEY, JSON.stringify(pos));
    } catch {
      /* fine without */
    }
  }, [pos]);

  const onGripDown = (e: React.PointerEvent) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { dx: e.clientX - pos.x, dy: e.clientY - pos.y };
  };
  const onGripMove = (e: React.PointerEvent) => {
    if (!drag.current) return;
    setPos(clampPos({ x: e.clientX - drag.current.dx, y: e.clientY - drag.current.dy }, bar.current));
  };
  const onGripUp = () => (drag.current = null);

  return (
    <div ref={bar} className="ds-toolbar" role="toolbar" aria-label="Markup tools" style={{ left: pos.x, top: pos.y }}>
      <div className="ds-grip" onPointerDown={onGripDown} onPointerMove={onGripMove} onPointerUp={onGripUp}
        aria-hidden="true" title="Drag to move the toolbar">
        <Icon name="grip" />
      </div>
      {TOOLS.map((t) => (
        <Button key={t.tool} icon={t.icon} label={`${t.label} (${t.key})`} showLabel={false}
          pressed={settings.tool === t.tool} onClick={() => set({ tool: t.tool })} />
      ))}
      <div className="ds-tool-sep" />
      {settings.tool === "pen" && (
        <>
          {PEN_COLORS.map((p) => (
            <Swatch key={p.name} color={p.c} name={`Pen ${p.name}`} on={same(settings.penColor, p.c)}
              onPick={() => set({ penColor: p.c })} />
          ))}
          {WIDTHS.map((w) => (
            <button key={w.name} type="button" className={`ds-width${settings.penWidth === w.w ? " ds-pressed" : ""}`}
              aria-pressed={settings.penWidth === w.w} aria-label={`${w.name} line`} onClick={() => set({ penWidth: w.w })}>
              <span style={{ height: Math.max(2, w.w * 2) }} />
            </button>
          ))}
        </>
      )}
      {settings.tool === "highlight" &&
        HIGHLIGHT_COLORS.map((p) => (
          <Swatch key={p.name} color={p.c} name={`Highlight ${p.name}`} on={same(settings.highlightColor, p.c)}
            onPick={() => set({ highlightColor: p.c })} />
        ))}
      <div className="ds-tool-sep" />
      <Button icon="undo" label="Remove last mark on this page" showLabel={false} disabled={!props.canUndo} onClick={props.onUndo} />
      <Button icon="finger" label={settings.finger ? "Fingers draw (tap to make fingers scroll)" : "Fingers scroll (tap to let fingers draw)"}
        showLabel={false} pressed={settings.finger} onClick={() => set({ finger: !settings.finger })} />
    </div>
  );
}

function Swatch(props: { color: Rgb; name: string; on: boolean; onPick: () => void }) {
  return (
    <button type="button" className={`ds-swatch${props.on ? " ds-pressed" : ""}`} aria-pressed={props.on}
      aria-label={props.name} onClick={props.onPick}>
      <span style={{ background: `rgb(${props.color.map((v) => Math.round(v * 255)).join(",")})` }} />
    </button>
  );
}

const same = (a: Rgb, b: Rgb) => a.every((v, i) => Math.abs(v - b[i]) < 0.01);

function loadPos(): { x: number; y: number } {
  try {
    const p = JSON.parse(localStorage.getItem(POS_KEY) ?? "null");
    if (p && typeof p.x === "number" && typeof p.y === "number") return p;
  } catch {
    /* default below */
  }
  return { x: 12, y: Math.round(window.innerHeight * 0.25) };
}

function clampPos(p: { x: number; y: number }, el: HTMLElement | null) {
  const w = el?.offsetWidth ?? 64;
  const h = el?.offsetHeight ?? 300;
  return {
    x: Math.min(Math.max(4, p.x), Math.max(4, window.innerWidth - w - 4)),
    y: Math.min(Math.max(4, p.y), Math.max(4, window.innerHeight - h - 4)),
  };
}
