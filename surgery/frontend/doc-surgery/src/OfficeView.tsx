// Word and PowerPoint: every piece of text and every picture is editable.
//
// Left (or top, in portrait): the real pages, drawn by the helper. Tap any
// line on a page to edit that text. Right: the panel with Text & pictures,
// Slides (PowerPoint) and Template ({{placeholders}}), plus Find & replace.
// Without the helper, the panel works on its own; only the page pictures
// need it.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "./commands";
import type { DocInfo, Item, OfficeEdit, Slide } from "./commands";
import { HelperCard, useHelper } from "./HelperCard";
import { previewWidth, usePreview } from "./previews";
import { Button } from "./ui";
import { PickPages } from "./PickPages";

type Tab = "text" | "slides" | "template";

export function OfficeView(props: {
  doc: DocInfo;
  busy: boolean;
  onEdit: (edit: OfficeEdit, done?: string) => Promise<unknown>;
  toast: (text: string, tone?: "info" | "error") => void;
  findSignal: number;
}) {
  const { doc, busy } = props;
  const [items, setItems] = useState<Item[]>([]);
  const [slides, setSlides] = useState<Slide[]>([]);
  const [placeholders, setPlaceholders] = useState<string[]>([]);
  const [tab, setTab] = useState<Tab>("text");
  const [editing, setEditing] = useState<string | null>(null);
  const helper = useHelper();
  const findRef = useRef<HTMLInputElement>(null!);

  // Reload the lists whenever the document changes (edit, undo, redo).
  useEffect(() => {
    let alive = true;
    Promise.all([
      api.officeItems(doc.id),
      doc.kind === "pptx" ? api.officeSlides(doc.id) : Promise.resolve([] as Slide[]),
      api.officePlaceholders(doc.id),
    ])
      .then(([i, s, p]) => {
        if (!alive) return;
        setItems(i);
        setSlides(s);
        setPlaceholders(p);
      })
      .catch((e) => props.toast(String(e), "error"));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [doc.id, doc.version]);

  useEffect(() => {
    if (props.findSignal) {
      setTab("text");
      findRef.current?.focus();
    }
  }, [props.findSignal]);

  const tabs: { id: Tab; label: string; show: boolean }[] = [
    { id: "text", label: "Text & pictures", show: true },
    { id: "slides", label: `Slides (${slides.length})`, show: doc.kind === "pptx" },
    { id: "template", label: `Template (${placeholders.length})`, show: placeholders.length > 0 },
  ];

  const openItemForLine = useCallback(
    (line: string) => {
      const norm = (s: string) => s.replace(/\s+/g, " ").trim().toLowerCase();
      const l = norm(line);
      const hit =
        items.find((i) => i.kind !== "image" && norm(i.text) === l) ??
        items.find((i) => i.kind !== "image" && (norm(i.text).includes(l) || l.includes(norm(i.text))) && norm(i.text).length > 2);
      if (!hit) return props.toast("That text could not be matched; pick it from the list.", "error");
      setTab("text");
      setEditing(hit.id);
      requestAnimationFrame(() => document.getElementById(`item-${cssId(hit.id)}`)?.scrollIntoView({ block: "center", behavior: "smooth" }));
    },
    [items, props],
  );

  return (
    <div className="ds-office">
      <section className="ds-office-preview" aria-label="Pages">
        {helper.status?.running ? (
          <Pages doc={doc} onTapLine={openItemForLine} toast={props.toast} />
        ) : (
          <HelperCard helper={helper} reason="See the real pages, tap any line to edit it, and save as PDF." />
        )}
      </section>

      <section className="ds-office-panel" aria-label="Edit">
        <FindReplace inputRef={findRef} busy={busy} onReplace={(find, w, mc) => props.onEdit({ op: "replace", find, with: w, match_case: mc })} />
        <div className="ds-tabs2" role="tablist">
          {tabs.filter((t) => t.show).map((t) => (
            <button key={t.id} role="tab" type="button" aria-selected={tab === t.id}
              className={`ds-tab2${tab === t.id ? " ds-tab2-on" : ""}`} onClick={() => setTab(t.id)}>
              {t.label}
            </button>
          ))}
        </div>
        <div className="ds-panel-body">
          {tab === "text" && (
            <ItemList doc={doc} items={items} editing={editing} setEditing={setEditing} busy={busy} onEdit={props.onEdit} toast={props.toast} />
          )}
          {tab === "slides" && <SlideList key={`${doc.id}:${doc.version}:${slides.length}`} slides={slides} busy={busy} onEdit={props.onEdit} />}
          {tab === "template" && <TemplateForm names={placeholders} busy={busy} onEdit={props.onEdit} />}
        </div>
      </section>
    </div>
  );
}

// ---- pages (preview canvas) ----

function Pages(props: { doc: DocInfo; onTapLine: (line: string) => void; toast: (t: string, tone?: "info" | "error") => void }) {
  const { doc } = props;
  const [pages, setPages] = useState<api.PageSize[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(600);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(Math.max(200, el.clientWidth - 32)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    let alive = true;
    setPages(null);
    setError(null);
    api.officePreview(doc.id)
      .then((p) => alive && setPages(p.sizes))
      .catch((e) => alive && setError(String(e)));
    return () => {
      alive = false;
    };
  }, [doc.id, doc.version]);

  return (
    <div className="ds-office-pages" ref={box}>
      {!pages && !error && <p className="ds-wait" aria-live="polite">Drawing the pages…</p>}
      {error && <p role="alert" className="ds-error-text">{error}</p>}
      {pages?.map((size, i) => (
        <PreviewPage key={i} doc={doc} page={i} size={size} width={width}
          onTap={async (x, y) => {
            const line = await api.previewLineAt(doc.id, i, x, y).catch(() => null);
            if (line) props.onTapLine(line);
          }} />
      ))}
    </div>
  );
}

function PreviewPage(props: { doc: DocInfo; page: number; size: api.PageSize; width: number; onTap: (x: number, y: number) => void }) {
  const { doc, page, size, width } = props;
  const { url } = usePreview(doc.id, doc.version, page, previewWidth(width));
  return (
    <button type="button" className="ds-preview-page" style={{ width, aspectRatio: `${size.width} / ${size.height}` }}
      aria-label={`Page ${page + 1}. Tap a line of text to edit it.`}
      onClick={(e) => {
        const r = e.currentTarget.getBoundingClientRect();
        props.onTap(((e.clientX - r.left) / r.width) * size.width, ((e.clientY - r.top) / r.height) * size.height);
      }}>
      {url ? <img src={url} alt="" draggable={false} /> : <span className="ds-wait">…</span>}
    </button>
  );
}

// ---- find & replace ----

function FindReplace(props: { inputRef: React.RefObject<HTMLInputElement>; busy: boolean; onReplace: (find: string, w: string, matchCase: boolean) => void }) {
  const [find, setFind] = useState("");
  const [w, setW] = useState("");
  const [mc, setMc] = useState(false);
  return (
    <form className="ds-findbar" onSubmit={(e) => { e.preventDefault(); if (find) props.onReplace(find, w, mc); }}>
      <label className="ds-inline-field"><span>Find</span><input ref={props.inputRef} value={find} onChange={(e) => setFind(e.target.value)} /></label>
      <label className="ds-inline-field"><span>Replace with</span><input value={w} onChange={(e) => setW(e.target.value)} /></label>
      <label className="ds-check"><input type="checkbox" checked={mc} onChange={(e) => setMc(e.target.checked)} /> Match case</label>
      <button type="submit" className="ds-btn ds-primary" disabled={props.busy || !find}>Replace all</button>
    </form>
  );
}

// ---- text & pictures ----

const KIND_LABEL: Record<Item["kind"], string> = {
  paragraph: "Text",
  cell: "Table",
  header: "Header",
  footer: "Footer",
  "note-text": "Footnotes",
  slide: "Slide",
  notes: "Notes",
  image: "Picture",
};

function ItemList(props: {
  doc: DocInfo; items: Item[]; editing: string | null; setEditing: (id: string | null) => void; busy: boolean;
  onEdit: (e: OfficeEdit, done?: string) => Promise<unknown>; toast: (t: string, tone?: "info" | "error") => void;
}) {
  const groups = useMemo(() => {
    const g: { title: string; items: Item[] }[] = [];
    for (const it of props.items) {
      const title =
        it.slide !== null ? `Slide ${it.slide + 1}${it.kind === "notes" ? " · notes" : ""}`
        : it.cell ? `Table ${it.cell[0] + 1}`
        : KIND_LABEL[it.kind] === "Picture" ? "Pictures" : KIND_LABEL[it.kind];
      const last = g[g.length - 1];
      if (last && last.title === title) last.items.push(it);
      else g.push({ title, items: [it] });
    }
    return g;
  }, [props.items]);

  if (!props.items.length) return <p className="ds-muted">No text found yet.</p>;
  return (
    <div className="ds-items">
      {groups.map((g, gi) => (
        <section key={gi} className="ds-group" aria-label={g.title}>
          <h3>{g.title}</h3>
          {g.items.map((it) =>
            it.kind === "image" ? (
              <PictureRow key={it.id} doc={props.doc} item={it} busy={props.busy} onEdit={props.onEdit} toast={props.toast} />
            ) : (
              <TextRow key={it.id} item={it} open={props.editing === it.id} busy={props.busy}
                onOpen={() => props.setEditing(it.id)} onClose={() => props.setEditing(null)} onEdit={props.onEdit} />
            ),
          )}
        </section>
      ))}
    </div>
  );
}

function TextRow(props: { item: Item; open: boolean; busy: boolean; onOpen: () => void; onClose: () => void; onEdit: (e: OfficeEdit, done?: string) => Promise<unknown> }) {
  const { item } = props;
  const [text, setText] = useState(item.text);
  useEffect(() => setText(item.text), [item.text, props.open]);
  const label = item.cell ? `Row ${item.cell[1] + 1}, column ${item.cell[2] + 1}` : null;
  if (!props.open) {
    return (
      <button type="button" id={`item-${cssId(item.id)}`} className="ds-item" onClick={props.onOpen}>
        {label && <span className="ds-item-label">{label}</span>}
        <span className="ds-item-text">{item.text}</span>
      </button>
    );
  }
  return (
    <div className="ds-item ds-item-open" id={`item-${cssId(item.id)}`}>
      {label && <span className="ds-item-label">{label}</span>}
      <label className="ds-field"><span className="ds-sr">Text</span>
        <textarea rows={Math.min(8, Math.max(2, Math.ceil(text.length / 60)))} value={text} onChange={(e) => setText(e.target.value)} autoFocus />
      </label>
      <div className="ds-item-actions">
        {item.cell && (
          <>
            <Button label="Add row below" disabled={props.busy} onClick={() => props.onEdit({ op: "add_row", table: item.cell![0], after: item.cell![1] })} />
            <Button label="Delete row" tone="danger" disabled={props.busy} onClick={() => props.onEdit({ op: "delete_row", table: item.cell![0], row: item.cell![1] })} />
          </>
        )}
        <span className="ds-spacer" />
        <Button label="Cancel" onClick={props.onClose} />
        <Button label="Save text" tone="primary" disabled={props.busy || text === item.text}
          onClick={async () => { await props.onEdit({ op: "set_text", item: item.id, text }); props.onClose(); }} />
      </div>
    </div>
  );
}

function PictureRow(props: { doc: DocInfo; item: Item; busy: boolean; onEdit: (e: OfficeEdit, done?: string) => Promise<unknown>; toast: (t: string, tone?: "info" | "error") => void }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let u: string | null = null;
    api.officeImage(props.doc.id, props.item.id)
      .then((b) => setUrl((u = URL.createObjectURL(new Blob([b])))))
      .catch(() => setUrl(null));
    return () => void (u && URL.revokeObjectURL(u));
  }, [props.doc.id, props.doc.version, props.item.id]);
  return (
    <div className="ds-item ds-picture">
      <div className="ds-picture-thumb">{url ? <img src={url} alt={props.item.text} /> : null}</div>
      <span className="ds-item-text">{props.item.text}</span>
      <Button label="Replace picture" disabled={props.busy} onClick={async () => {
        const uri = await api.pickPicture().catch((e) => (props.toast(String(e), "error"), null));
        if (uri) await props.onEdit({ op: "replace_image", item: props.item.id, image: uri });
      }} />
    </div>
  );
}

// ---- slides ----

function SlideList(props: { slides: Slide[]; busy: boolean; onEdit: (e: OfficeEdit, done?: string) => Promise<unknown> }) {
  const [order, setOrder] = useState<number[]>(() => props.slides.map((s) => s.index));
  const [picked, setPicked] = useState<Set<number>>(() => new Set());
  useEffect(() => {
    setOrder(props.slides.map((s) => s.index));
    setPicked(new Set());
  }, [props.slides]);
  const toggle = (idx: number) => setPicked((p) => {
    const n = new Set(p);
    if (n.has(idx)) n.delete(idx); else n.add(idx);
    return n;
  });
  const n = picked.size;
  const removePicked = (keep: boolean) => {
    setOrder((o) => o.filter((idx) => picked.has(idx) === keep));
    setPicked(new Set());
  };
  const changed = order.length !== props.slides.length || order.some((v, i) => v !== i);
  const move = (pos: number, d: -1 | 1) => setOrder((o) => {
    const n = [...o];
    [n[pos], n[pos + d]] = [n[pos + d], n[pos]];
    return n;
  });
  return (
    <div className="ds-slides">
      {changed && (
        <div className="ds-slides-apply" role="status">
          <span>{props.slides.length - order.length > 0
            ? `${props.slides.length - order.length} slide${props.slides.length - order.length > 1 ? "s" : ""} will be removed. Tap Apply.`
            : "New order. Tap Apply."}</span>
          <Button label="Reset" onClick={() => setOrder(props.slides.map((s) => s.index))} />
          <Button label="Apply" tone="primary" disabled={props.busy || order.length === 0} onClick={() => props.onEdit({ op: "slides", order })} />
        </div>
      )}
      <div className="ds-selbar ds-slide-selbar" role="toolbar" aria-label="Selected slides">
        <span className="ds-selcount">{n === 0 ? "Tap the circles to select slides" : `${n} slide${n > 1 ? "s" : ""} selected`}</span>
        <Button label={n === order.length ? "Clear" : "Select all"} onClick={() => setPicked(n === order.length ? new Set() : new Set(order))} />
        <Button icon="check" label="Keep only these" disabled={!n || n === order.length} onClick={() => removePicked(true)} />
        <Button icon="trash" label="Delete" tone="danger" disabled={!n || n === order.length} onClick={() => removePicked(false)} />
      </div>
      <PickPages count={order.length} word="slides" onPick={(pos) => setPicked(new Set(pos.map((i) => order[i])))} />
      <ol className="ds-slide-list">
        {order.map((idx, pos) => {
          const s = props.slides[idx];
          if (!s) return null;
          return (
            <li key={idx} className={`ds-slide${picked.has(idx) ? " ds-slide-on" : ""}`}>
              <div className="ds-slide-head">
                <button type="button" className="ds-pack-check" role="checkbox" aria-checked={picked.has(idx)}
                  aria-label={`Select slide ${pos + 1}`} onClick={() => toggle(idx)}>{picked.has(idx) ? "✓" : ""}</button>
                <span className="ds-slide-num">{pos + 1}</span>
                <span className="ds-slide-title">{s.title || "(no title)"}</span>
                <Button icon="up" label={`Move slide ${pos + 1} up`} showLabel={false} disabled={pos === 0} onClick={() => move(pos, -1)} />
                <Button icon="down" label={`Move slide ${pos + 1} down`} showLabel={false} disabled={pos === order.length - 1} onClick={() => move(pos, 1)} />
                <Button icon="trash" label={`Remove slide ${pos + 1}`} showLabel={false} tone="danger" disabled={order.length === 1}
                  onClick={() => setOrder((o) => o.filter((_, i) => i !== pos))} />
              </div>
              <NotesEditor slide={s} busy={props.busy || changed} onSave={(text) => props.onEdit({ op: "set_notes", slide: s.index, text })} />
            </li>
          );
        })}
      </ol>
    </div>
  );
}

function NotesEditor(props: { slide: Slide; busy: boolean; onSave: (text: string) => void }) {
  const [text, setText] = useState(props.slide.notes);
  useEffect(() => setText(props.slide.notes), [props.slide.notes]);
  return (
    <div className="ds-notes">
      <label className="ds-field"><span>Speaker notes</span>
        <textarea rows={3} value={text} onChange={(e) => setText(e.target.value)} placeholder="No notes yet" />
      </label>
      {text !== props.slide.notes && (
        <Button label="Save notes" tone="primary" disabled={props.busy} onClick={() => props.onSave(text)} />
      )}
    </div>
  );
}

// ---- template ----

function TemplateForm(props: { names: string[]; busy: boolean; onEdit: (e: OfficeEdit, done?: string) => Promise<unknown> }) {
  const [values, setValues] = useState<Record<string, string>>({});
  const filled = Object.fromEntries(Object.entries(values).filter(([, v]) => v !== ""));
  return (
    <form className="ds-template" onSubmit={(e) => { e.preventDefault(); props.onEdit({ op: "fill", values: filled }); }}>
      <p className="ds-muted">Each {"{{name}}"} in the document becomes what you type here. Leave a field empty to keep its placeholder.</p>
      {props.names.map((n) => (
        <label key={n} className="ds-field"><span>{n}</span>
          <input value={values[n] ?? ""} onChange={(e) => setValues((v) => ({ ...v, [n]: e.target.value }))} />
        </label>
      ))}
      <button type="submit" className="ds-btn ds-primary" disabled={props.busy || Object.keys(filled).length === 0}>Fill in</button>
    </form>
  );
}

const cssId = (id: string) => id.replace(/[^a-zA-Z0-9_-]/g, "_");
