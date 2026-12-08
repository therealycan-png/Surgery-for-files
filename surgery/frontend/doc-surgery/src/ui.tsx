// Small shared UI pieces: icons, buttons, a dialog and status messages.
// Every control has a visible or spoken label and a 48px touch target.
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";

const PATHS: Record<string, string> = {
  open: "M4 6h6l2 2h8v10H4z M12 11v5 M9.5 13.5 12 11l2.5 2.5",
  save: "M5 4h11l3 3v13H5z M8 4v5h7V4 M8 20v-6h8v6",
  undo: "M9 7 4 12l5 5 M4 12h10a5 5 0 0 1 0 10h-2",
  redo: "M15 7l5 5-5 5 M20 12H10a5 5 0 0 0 0 10h2",
  rotl: "M7 4v5h5 M7 9a7 7 0 1 1 1 7",
  rotr: "M17 4v5h-5 M17 9a7 7 0 1 0-1 7",
  trash: "M5 7h14 M10 7V4h4v3 M7 7l1 13h8l1-13",
  pages: "M4 4h7v7H4z M13 4h7v7h-7z M4 13h7v7H4z M13 13h7v7h-7z",
  pen: "M4 20l4-1 11-11-3-3L5 16z M14 7l3 3",
  highlight: "M4 21h16 M7 16l9-9 3.5 3.5-9 9H7z M14 9l3.5 3.5",
  move: "M12 3v18 M3 12h18 M9 6l3-3 3 3 M9 18l3 3 3-3 M6 9l-3 3 3 3 M18 9l3 3-3 3",
  finger: "M10 12V5.5a1.5 1.5 0 0 1 3 0V11 M13 10.5a1.5 1.5 0 0 1 3 0V12 M16 11.5a1.5 1.5 0 0 1 3 0V15a6 6 0 0 1-6 6h-1a5 5 0 0 1-4.2-2.3L5.2 15a1.5 1.5 0 0 1 2.4-1.8L10 16",
  note: "M5 4h14v12l-4 4H5z M15 20v-4h4",
  redact: "M4 8h16v8H4z",
  hand: "M8 13V6a1.5 1.5 0 0 1 3 0v5 M11 11V4a1.5 1.5 0 0 1 3 0v7 M14 11V6a1.5 1.5 0 0 1 3 0v8a6 6 0 0 1-6 6h-1a5 5 0 0 1-4-2l-3-4a1.5 1.5 0 0 1 2.3-2L8 14",
  close: "M6 6l12 12 M18 6 6 18",
  left: "M15 5l-7 7 7 7",
  up: "M5 15l7-7 7 7",
  down: "M5 9l7 7 7-7",
  right: "M9 5l7 7-7 7",
  more: "M5 12h.01 M12 12h.01 M19 12h.01",
  check: "M5 12l5 5 9-10",
  search: "M10 4a6 6 0 1 0 0 12 6 6 0 0 0 0-12z M20 20l-5.5-5.5",
  interleave: "M4 7h12l-3-3 M20 17H8l3 3",
  text: "M5 6h14 M12 6v13 M8 19h8",
  shrink: "M4 9h5V4 M20 15h-5v5 M9 9 4 4 M15 15l5 5",
  scan: "M4 8V4h4 M16 4h4v4 M20 16v4h-4 M8 20H4v-4 M8 12h8",
  split: "M12 3v18 M5 8l-3 4 3 4 M19 8l3 4-3 4",
  plus: "M12 5v14 M5 12h14",
  grip: "M9 6h.01 M15 6h.01 M9 12h.01 M15 12h.01 M9 18h.01 M15 18h.01",
  zoomin: "M10 4a6 6 0 1 0 0 12 6 6 0 0 0 0-12z M20 20l-5.5-5.5 M10 7v6 M7 10h6",
  zoomout: "M10 4a6 6 0 1 0 0 12 6 6 0 0 0 0-12z M20 20l-5.5-5.5 M7 10h6",
  keep: "M6 4h12v16H6z M9 12l2 2 4-4",
  tools: "M4 4h6v6H4z M14 4h6v6h-6z M4 14h6v6H4z M17 14v6 M14 17h6",
  merge: "M6 4v5a3 3 0 0 0 3 3h6a3 3 0 0 1 3 3v5 M18 4v5a3 3 0 0 1-3 3 M15 17l3 3 3-3",
  copy: "M8 8h11v12H8z M5 16V4h11",
  image: "M4 5h16v14H4z M4 16l5-5 4 4 3-3 4 4 M15 9h.01",
  wrench: "M14.7 6.3a4 4 0 0 0-5.4 5.2L4 16.8 7.2 20l5.3-5.3a4 4 0 0 0 5.2-5.4l-2.5 2.5-2.5-.5-.5-2.5z",
  sign: "M3 17c3-1 4-9 6-9s-1 9 2 9 3-5 5-5 1 4 3 4 M3 21h18",
  stamp: "M5 19l14-14 M8 19h11 M5 9h6",
  hash: "M9 4 7 20 M17 4l-2 16 M4 9h16 M3 15h16",
  crop: "M6 2v16h16 M2 6h16v16",
  lock: "M6 11h12v10H6z M9 11V7a3 3 0 0 1 6 0v4",
  unlock: "M6 11h12v10H6z M9 11V7a3 3 0 0 1 5.8-1",
  send: "M4 12 20 4l-6 16-3-7z M11 13l9-9",
  handout: "M5 3h14v18H5z M8 6h4v3H8z M8 12h4v3H8z M14 7h3 M14 13h3",
  headfoot: "M5 3h14v18H5z M8 6.5h8 M8 17.5h8",
  eyeoff: "M3 3l18 18 M10.6 6.1A9.5 9.5 0 0 1 12 6c5 0 9 6 9 6a17 17 0 0 1-2.6 3.2 M6.6 6.6C4.3 8.2 3 12 3 12s4 6 9 6a8.6 8.6 0 0 0 4.4-1.2 M9.9 9.9a3 3 0 0 0 4.2 4.2",
  bars: "M4 20V10 M10 20V4 M16 20v-7 M22 20H2",
};

export function Icon({ name }: { name: keyof typeof PATHS | string }) {
  return (
    <svg className="ds-icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <path d={PATHS[name] ?? ""} />
    </svg>
  );
}

export function Button(props: {
  icon?: string;
  label: string;
  onClick: () => void;
  disabled?: boolean;
  pressed?: boolean;
  tone?: "default" | "primary" | "danger";
  showLabel?: boolean;
  title?: string;
}) {
  const { icon, label, onClick, disabled, pressed, tone = "default", showLabel = true } = props;
  return (
    <button
      type="button"
      className={`ds-btn ds-${tone}${pressed ? " ds-pressed" : ""}${showLabel ? "" : " ds-icon-only"}`}
      onClick={onClick}
      disabled={disabled}
      aria-pressed={pressed === undefined ? undefined : pressed}
      aria-label={showLabel ? undefined : label}
      title={props.title ?? (showLabel ? undefined : label)}
    >
      {icon && <Icon name={icon} />}
      {showLabel && <span>{label}</span>}
    </button>
  );
}

/** A modal dialog. Focus moves into it and Escape closes it. */
export function Dialog(props: {
  title: string;
  children: ReactNode;
  onClose: () => void;
  actions: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const prev = document.activeElement as HTMLElement | null;
    const first = ref.current?.querySelector<HTMLElement>("textarea, input, button");
    first?.focus();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && props.onClose();
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      prev?.focus();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return (
    <div className="ds-scrim" onClick={props.onClose}>
      <div
        ref={ref}
        className="ds-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="ds-dialog-title"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="ds-dialog-title">{props.title}</h2>
        <div className="ds-dialog-body">{props.children}</div>
        <div className="ds-dialog-actions">{props.actions}</div>
      </div>
    </div>
  );
}

export interface Toast {
  id: number;
  text: string;
  tone: "info" | "error";
}

/** Status messages, announced to screen readers. */
export function useToasts() {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const push = useCallback((text: string, tone: Toast["tone"] = "info") => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-2), { id, text, tone }]);
    // Long messages (a size and what is still inside) stay up long enough to read.
    const ms = Math.min(14000, Math.max(tone === "error" ? 9000 : 5000, text.length * 70));
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), ms);
  }, []);
  const view = (
    <div className="ds-toasts" aria-live="polite">
      {toasts.map((t) => (
        <div key={t.id} className={`ds-toast ds-toast-${t.tone}`} role={t.tone === "error" ? "alert" : "status"}>
          {t.text}
        </div>
      ))}
    </div>
  );
  return { push, view };
}
