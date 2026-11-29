// The Document Surgery workspace: open PDFs as tabs, a page grid, a page
// view with markup, and document-wide tools. Documents and their undo
// history are restored when the app opens again.
import { useCallback, useEffect, useState } from "react";
import * as api from "./commands";
import type { DocInfo, Edit } from "./commands";
import { PageGrid } from "./PageGrid";
import { PageView } from "./PageView";
import { forgetOldVersions } from "./previews";
import { Button, Dialog, Icon, useToasts } from "./ui";
import "./styles.css";

type View = { kind: "grid" } | { kind: "page"; page: number };

export function DocsWorkspace() {
  const [docs, setDocs] = useState<DocInfo[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [view, setView] = useState<View>({ kind: "grid" });
  const [busy, setBusy] = useState<string | null>(null);
  const [closing, setClosing] = useState<DocInfo | null>(null);
  const [menu, setMenu] = useState(false);
  const toasts = useToasts();
  const active = docs.find((d) => d.id === activeId) ?? null;

  const replace = useCallback((doc: DocInfo) => {
    forgetOldVersions(doc.id, doc.version);
    setDocs((all) => all.map((d) => (d.id === doc.id ? doc : d)));
  }, []);

  const run = useCallback(
    async <T,>(label: string, job: () => Promise<T>): Promise<T | undefined> => {
      setBusy(label);
      try {
        return await job();
      } catch (e) {
        toasts.push(String(e), "error");
        return undefined;
      } finally {
        setBusy(null);
      }
    },
    [toasts],
  );

  // Restore documents from last time.
  useEffect(() => {
    api.listDocuments().then((d) => {
      setDocs(d);
      if (d.length) setActiveId(d[d.length - 1].id);
    }).catch((e) => toasts.push(String(e), "error"));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const open = async () => {
    const opened = await run("Opening…", api.openPdfs);
    if (opened?.length) {
      setDocs((d) => [...d, ...opened]);
      setActiveId(opened[opened.length - 1].id);
      setView({ kind: "grid" });
    }
  };

  const edit = async (e: Edit, done?: string) => {
    if (!active) return;
    const out = await run(EDIT_LABEL[e.op] ?? "Working…", () => api.applyEdit(active.id, e));
    if (!out) return;
    replace(out.doc);
    if (view.kind === "page" && view.page >= out.doc.pages) setView({ kind: "page", page: out.doc.pages - 1 });
    toasts.push(out.message ?? done ?? "Done.");
  };

  const appendPdfs = async () => {
    if (!active) return;
    const extra = await run("Opening…", api.openPdfs);
    if (!extra?.length) return;
    const out = await run("Adding pages…", () => api.applyEdit(active.id, { op: "append", others: extra.map((d) => d.id) }));
    // The added files were only needed for their pages.
    await Promise.all(extra.map((d) => api.closeDocument(d.id).catch(() => {})));
    if (out) {
      replace(out.doc);
      toasts.push(`Added ${extra.reduce((n, d) => n + d.pages, 0)} pages at the end.`);
    }
  };

  const splitBefore = async (page: number) => {
    if (!active) return;
    const parts = await run("Splitting…", () => api.splitDocument(active.id, [[0, page], [page, active.pages]]));
    if (parts?.length) {
      setDocs((d) => [...d, ...parts]);
      setActiveId(parts[0].id);
      toasts.push(`Split into ${parts.length} new documents. The original tab is unchanged.`);
    }
  };

  const undoRedo = async (which: "undo" | "redo") => {
    if (!active) return;
    const doc = await run(which === "undo" ? "Undoing…" : "Redoing…", () => api[which](active.id));
    if (doc) replace(doc);
  };

  const save = async () => {
    if (!active) return;
    const ok = await run("Saving…", () => api.savePdf(active.id));
    if (ok) toasts.push("Saved as a new file. Your original is unchanged.");
  };

  const saveText = async () => {
    if (!active) return;
    const ok = await run("Saving text…", () => api.saveText(active.id));
    if (ok) toasts.push("Text saved as a new .txt file.");
  };

  const close = async (doc: DocInfo) => {
    setClosing(null);
    const ok = await run("Closing…", async () => (await api.closeDocument(doc.id), true));
    if (!ok) return;
    setDocs((all) => {
      const rest = all.filter((d) => d.id !== doc.id);
      if (activeId === doc.id) setActiveId(rest.length ? rest[rest.length - 1].id : null);
      return rest;
    });
    setView({ kind: "grid" });
  };

  // Shortcuts with the keyboard case attached.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "TEXTAREA" || t.tagName === "INPUT")) return;
      if (!(e.ctrlKey || e.metaKey)) return;
      const k = e.key.toLowerCase();
      if (k === "o") (e.preventDefault(), open());
      else if (k === "s" && active) (e.preventDefault(), save());
      else if (k === "z" && !e.shiftKey && active?.can_undo) (e.preventDefault(), undoRedo("undo"));
      else if ((k === "y" || (k === "z" && e.shiftKey)) && active?.can_redo) (e.preventDefault(), undoRedo("redo"));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <div className="docs-root">
      <header className="ds-header">
        <nav className="ds-tabs" aria-label="Open documents">
          {docs.map((d) => (
            <div key={d.id} className={`ds-tab${d.id === activeId ? " ds-tab-on" : ""}`}>
              <button type="button" className="ds-tab-name" aria-current={d.id === activeId ? "page" : undefined}
                onClick={() => { setActiveId(d.id); setView({ kind: "grid" }); }}>
                {d.name}
              </button>
              <button type="button" className="ds-tab-close" aria-label={`Close ${d.name}`} onClick={() => setClosing(d)}>×</button>
            </div>
          ))}
        </nav>
        <Button icon="open" label="Open" onClick={open} disabled={!!busy} />
        {active && (
          <>
            <Button icon="undo" label="Undo" showLabel={false} disabled={!!busy || !active.can_undo} onClick={() => undoRedo("undo")} />
            <Button icon="redo" label="Redo" showLabel={false} disabled={!!busy || !active.can_redo} onClick={() => undoRedo("redo")} />
            <div className="ds-menu-wrap">
              <Button icon="more" label="More tools" showLabel={false} onClick={() => setMenu((m) => !m)} pressed={menu} />
              {menu && (
                <div className="ds-menu" role="menu" onClick={() => setMenu(false)}>
                  <MenuItem icon="plus" label="Add PDF pages at the end" onClick={appendPdfs} />
                  <MenuItem icon="scan" label="Make searchable (read scanned pages)" onClick={() => edit({ op: "ocr" })} />
                  <MenuItem icon="shrink" label="Make the file smaller (no quality loss)" onClick={() => edit({ op: "optimize" }, "The file is now smaller.")} />
                  <MenuItem icon="text" label="Save the text as .txt" onClick={saveText} />
                </div>
              )}
            </div>
            <Button icon="save" label="Save as new" tone="primary" onClick={save} disabled={!!busy} />
          </>
        )}
      </header>

      <main className="ds-main">
        {!active && <Home onOpen={open} busy={!!busy} />}
        {active && view.kind === "grid" && (
          <PageGrid doc={active} busy={!!busy} onOpenPage={(p) => setView({ kind: "page", page: p })}
            onEdit={edit} onSplitBefore={splitBefore} />
        )}
        {active && view.kind === "page" && (
          <PageView doc={active} page={Math.min(view.page, active.pages - 1)} busy={!!busy}
            onPage={(p) => setView({ kind: "page", page: p })} onBack={() => setView({ kind: "grid" })} onEdit={edit} />
        )}
      </main>

      {busy && <div className="ds-busy" role="status" aria-live="polite"><span className="ds-spinner" aria-hidden="true" />{busy}</div>}
      {toasts.view}

      {closing && (
        <Dialog title={`Close ${closing.name}?`} onClose={() => setClosing(null)}
          actions={<>
            <Button label="Keep open" onClick={() => setClosing(null)} />
            <Button label="Close" tone="danger" onClick={() => close(closing)} />
          </>}>
          <p>Changes you have not saved as a new file will be lost. Your original file is not affected.</p>
        </Dialog>
      )}
    </div>
  );
}

const EDIT_LABEL: Record<string, string> = {
  ocr: "Reading scanned pages… this can take a while",
  optimize: "Making the file smaller…",
  markup: "Applying…",
  rotate: "Turning…",
  delete: "Deleting…",
  keep: "Keeping pages…",
  reorder: "Moving…",
  append: "Adding pages…",
};

function MenuItem(props: { icon: string; label: string; onClick: () => void }) {
  return (
    <button type="button" role="menuitem" className="ds-menuitem" onClick={props.onClick}>
      <Icon name={props.icon} />
      <span>{props.label}</span>
    </button>
  );
}

function Home(props: { onOpen: () => void; busy: boolean }) {
  return (
    <section className="ds-home" aria-labelledby="ds-home-title">
      <h1 id="ds-home-title">Document Surgery</h1>
      <p>Open one or more PDFs to rearrange pages, mark them up with the pen, black out private details for good, or make scans searchable.</p>
      <Button icon="open" label="Open PDFs" tone="primary" onClick={props.onOpen} disabled={props.busy} />
      <p className="ds-small">Everything happens on this tablet. Your original files are never changed: results are saved as new files.</p>
    </section>
  );
}
