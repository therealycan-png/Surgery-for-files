// Keyboard shortcuts, customisable in Settings and remembered on this device.
import { useEffect, useState } from "react";

export type Action =
  | "open" | "save" | "undo" | "redo"
  | "tool-move" | "tool-text" | "tool-pen" | "tool-highlight" | "tool-note" | "tool-redact"
  | "next-page" | "prev-page" | "find";

export const ACTIONS: { action: Action; label: string }[] = [
  { action: "open", label: "Open files" },
  { action: "save", label: "Save as new" },
  { action: "undo", label: "Undo" },
  { action: "redo", label: "Redo" },
  { action: "find", label: "Find and replace (Word, PowerPoint)" },
  { action: "tool-move", label: "Move tool" },
  { action: "tool-text", label: "Edit text" },
  { action: "tool-pen", label: "Pen" },
  { action: "tool-highlight", label: "Highlighter" },
  { action: "tool-note", label: "Note" },
  { action: "tool-redact", label: "Redact" },
  { action: "next-page", label: "Next page" },
  { action: "prev-page", label: "Previous page" },
];

export const DEFAULT_KEYS: Record<Action, string> = {
  open: "Ctrl+O",
  save: "Ctrl+S",
  undo: "Ctrl+Z",
  redo: "Ctrl+Y",
  find: "Ctrl+F",
  "tool-move": "V",
  "tool-text": "T",
  "tool-pen": "P",
  "tool-highlight": "H",
  "tool-note": "N",
  "tool-redact": "R",
  "next-page": "ArrowRight",
  "prev-page": "ArrowLeft",
};

const KEY = "ds-keymap";
const listeners = new Set<() => void>();

export function loadKeymap(): Record<Action, string> {
  try {
    return { ...DEFAULT_KEYS, ...(JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Record<Action, string>>) };
  } catch {
    return { ...DEFAULT_KEYS };
  }
}

export function saveKeymap(map: Record<Action, string>) {
  try {
    localStorage.setItem(KEY, JSON.stringify(map));
  } catch {
    /* fine without: the defaults apply */
  }
  listeners.forEach((l) => l());
}

/** "Ctrl+Shift+Z" style name of a key press. */
export function comboOf(e: KeyboardEvent): string {
  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey && e.key.length > 1) parts.push("Shift");
  const k = e.key.length === 1 ? e.key.toUpperCase() : e.key;
  if (!["Control", "Meta", "Alt", "Shift"].includes(k)) parts.push(k);
  return parts.join("+");
}

/** Which action (if any) this key press means. Ignores typing in fields. */
export function actionOf(e: KeyboardEvent, map: Record<Action, string>): Action | null {
  const t = e.target as HTMLElement | null;
  if (t && (t.tagName === "TEXTAREA" || t.tagName === "INPUT" || t.isContentEditable)) return null;
  const combo = comboOf(e);
  const hit = (Object.keys(map) as Action[]).find((a) => map[a] === combo);
  // Shift+Ctrl+Z also redoes, as in most apps.
  if (!hit && combo === "Ctrl+Shift+Z") return "redo";
  return hit ?? null;
}

/** React hook: the current keymap, updated when Settings changes it. */
export function useKeymap(): Record<Action, string> {
  const [map, setMap] = useState(loadKeymap);
  useEffect(() => {
    const l = () => setMap(loadKeymap());
    listeners.add(l);
    return () => void listeners.delete(l);
  }, []);
  return map;
}
