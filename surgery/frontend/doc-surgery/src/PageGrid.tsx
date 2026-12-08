// The pages of one document as thumbnails. Tap the circle to select pages,
// tap the page to open it. The action bar works on the selected pages.
import { useEffect, useRef, useState } from "react";
import type { DocInfo, Edit } from "./commands";
import { previewWidth, usePreview } from "./previews";
import { Button } from "./ui";
import { PickPages } from "./PickPages";

const THUMB_CSS_WIDTH = 168;

export function PageGrid(props: {
  doc: DocInfo;
  busy: boolean;
  onOpenPage: (page: number) => void;
  onEdit: (edit: Edit, done?: string) => void;
  onSplitBefore: (page: number) => void;
}) {
  const { doc, busy } = props;
  const [selected, setSelected] = useState<number[]>([]);

  // An edit changes page numbers, so selections do not carry over.
  useEffect(() => setSelected([]), [doc.version]);

  const toggle = (p: number) =>
    setSelected((s) => (s.includes(p) ? s.filter((x) => x !== p) : [...s, p].sort((a, b) => a - b)));
  const all = Array.from({ length: doc.pages }, (_, i) => i);
  const n = selected.length;

  const move = (delta: -1 | 1) => {
    const order = [...all];
    const sel = new Set(selected);
    const idx = delta < 0 ? all : [...all].reverse();
    for (const p of idx) {
      if (!sel.has(p)) continue;
      const at = order.indexOf(p);
      const to = at + delta;
      if (to < 0 || to >= order.length || sel.has(order[to])) continue;
      [order[at], order[to]] = [order[to], order[at]];
    }
    props.onEdit({ op: "reorder", order }, delta < 0 ? "Moved earlier." : "Moved later.");
  };

  return (
    <div className="ds-grid-wrap">
      <div className="ds-selbar" role="toolbar" aria-label="Selected pages">
        <span className="ds-selcount" aria-live="polite">
          {n === 0 ? "Tap the circles to select pages" : `${n} page${n > 1 ? "s" : ""} selected`}
        </span>
        <Button label={n === doc.pages ? "Clear" : "Select all"} onClick={() => setSelected(n === doc.pages ? [] : all)} />
        <Button icon="rotl" label="Turn left" showLabel={false} disabled={busy || !n}
          onClick={() => props.onEdit({ op: "rotate", pages: selected, degrees: -90 }, "Turned.")} />
        <Button icon="rotr" label="Turn right" showLabel={false} disabled={busy || !n}
          onClick={() => props.onEdit({ op: "rotate", pages: selected, degrees: 90 }, "Turned.")} />
        <Button icon="left" label="Move earlier" showLabel={false} disabled={busy || !n || selected[0] === 0}
          onClick={() => move(-1)} />
        <Button icon="right" label="Move later" showLabel={false} disabled={busy || !n || selected[n - 1] === doc.pages - 1}
          onClick={() => move(1)} />
        <Button icon="keep" label="Keep only these" disabled={busy || !n || n === doc.pages}
          onClick={() => props.onEdit({ op: "keep", pages: selected }, "Kept the selected pages.")} />
        <Button icon="split" label="Split before" disabled={busy || n !== 1 || selected[0] === 0}
          title="Split into two documents, starting the second at this page"
          onClick={() => props.onSplitBefore(selected[0])} />
        <Button icon="trash" label="Delete" tone="danger" disabled={busy || !n || n === doc.pages}
          onClick={() => props.onEdit({ op: "delete", pages: selected }, `Deleted ${n} page${n > 1 ? "s" : ""}.`)} />
      </div>
      <PickPages count={doc.pages} onPick={setSelected} />
      <ol className="ds-grid" aria-label={`Pages of ${doc.name}`}>
        {all.map((p) => (
          <Thumb key={p} doc={doc} page={p} selected={selected.includes(p)}
            onToggle={() => toggle(p)} onOpen={() => props.onOpenPage(p)} />
        ))}
      </ol>
    </div>
  );
}

function Thumb(props: { doc: DocInfo; page: number; selected: boolean; onToggle: () => void; onOpen: () => void }) {
  const { doc, page } = props;
  const ref = useRef<HTMLLIElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => e.isIntersecting && setVisible(true), { rootMargin: "400px" });
    io.observe(el);
    return () => io.disconnect();
  }, []);
  const size = doc.sizes[page];
  const ratio = size ? size.height / size.width : 1.294;
  const { url, error } = usePreview(doc.id, doc.version, page, previewWidth(THUMB_CSS_WIDTH), visible);
  return (
    <li ref={ref} className={`ds-thumb${props.selected ? " ds-thumb-on" : ""}`}>
      <button type="button" className="ds-thumb-page" onClick={props.onOpen}
        aria-label={`Open page ${page + 1}`} style={{ aspectRatio: `1 / ${ratio}` }}>
        {url ? <img src={url} alt="" draggable={false} /> : <span className="ds-thumb-wait">{error ? "!" : ""}</span>}
      </button>
      <button type="button" className="ds-thumb-check" role="checkbox" aria-checked={props.selected}
        aria-label={`Select page ${page + 1}`} onClick={props.onToggle}>
        {props.selected ? "✓" : ""}
      </button>
      <span className="ds-thumb-num" aria-hidden="true">{page + 1}</span>
    </li>
  );
}
