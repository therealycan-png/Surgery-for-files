// The Document Surgery workspace: PDFs, Word and PowerPoint files as tabs.
// PDFs get the page grid and the markup view; Word and PowerPoint get the
// editable text panel with live pages from the helper. Documents and their
// undo history are restored when the app opens again.
import { useCallback, useEffect, useState } from "react";
import * as api from "./commands";
import type { DocInfo, Edit, OfficeEdit } from "./commands";
import { BatchDialog, RecentList, rememberRecent, ShortcutDialog } from "./extras";
import { HelperCard, useHelper } from "./HelperCard";
import { actionOf, useKeymap } from "./keymap";
import { OfficeView } from "./OfficeView";
import { PageGrid } from "./PageGrid";
import { PageView } from "./PageView";
import { forgetOldVersions } from "./previews";
import { CompressPicturesDialog, fits, offerSave, PasswordPrompt, TOOL, ToolDialog, ToolsGrid, type ToolId } from "./Tools";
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
  const [dialog, setDialog] = useState<"batch" | "keys" | "tools" | "compress-pictures" | "any-to-pdf" | null>(null);
  const [tool, setTool] = useState<{ id: ToolId; doc: DocInfo } | null>(null);
  const [password, setPassword] = useState<{ name: string; wrong: boolean; done: (pw: string | null) => void } | null>(null);
  const [findSignal, setFindSignal] = useState(0);
  const toasts = useToasts();
  const keymap = useKeymap();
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

  const addDocs = useCallback((opened: DocInfo[]) => {
    if (!opened.length) return;
    setDocs((d) => [...d, ...opened]);
    setActiveId(opened[opened.length - 1].id);
    setView({ kind: "grid" });
  }, []);

  /** Puts the pages of `docs` after the first one's, in order, and keeps only
   *  the result open. Used for pictures, which were just opened for this. */
  const stitch = useCallback(
    async (docs: DocInfo[]): Promise<DocInfo | undefined> => {
      const [first, ...rest] = docs;
      if (!first) return undefined;
      if (!rest.length) return first;
      const out = await run(`Stitching ${docs.length} pictures…`, () =>
        api.applyEdit(first.id, { op: "append", others: rest.map((d) => d.id) }),
      );
      await Promise.all(rest.map((d) => api.closeDocument(d.id).catch(() => {})));
      if (!out) {
        await api.closeDocument(first.id).catch(() => {});
        return undefined;
      }
      toasts.push(`Stitched ${docs.length} pictures into one PDF. To change the order, select a page and tap Move earlier or Move later. Then Save.`);
      return out.doc;
    },
    [run, toasts],
  );

  /** Asks for a PDF's password; null when cancelled. */
  const askPassword = (name: string, wrong: boolean) =>
    new Promise<string | null>((done) => setPassword({ name, wrong, done: (pw) => (setPassword(null), done(pw)) }));

  /** Opens one file; a locked PDF asks for its password until it opens or
   *  the user cancels. */
  const openOne = useCallback(async (uri: string): Promise<DocInfo[]> => {
    try {
      return await api.openUris([uri]);
    } catch (e) {
      if (!String(e).includes(api.LOCKED)) throw e;
    }
    // content://…/primary%3ADownload%2Fstatement.pdf → statement.pdf
    const last = (() => { try { return decodeURIComponent(uri.split("/").pop() ?? ""); } catch { return ""; } })().split(/[/:]/).pop() ?? "";
    const name = /\.pdf$/i.test(last) ? last : "This PDF";
    let wrong = false;
    for (;;) {
      const pw = await askPassword(name, wrong);
      if (pw === null) return [];
      try {
        return [await api.openLocked(uri, pw)];
      } catch (e) {
        if (!String(e).includes("password is not right")) throw e;
        wrong = true;
      }
    }
  }, []);

  const openFrom = useCallback(
    async (uris: string[]): Promise<DocInfo[]> => {
      if (!uris.length) return [];
      const opened = await run(uris.length > 1 ? `Opening ${uris.length} files…` : "Opening…", async () => {
        try {
          return await api.openUris(uris);
        } catch (e) {
          if (!String(e).includes(api.LOCKED)) throw e;
          // One at a time, so each locked PDF can ask for its password.
          const all: DocInfo[] = [];
          for (const u of uris) all.push(...(await openOne(u)));
          return all;
        }
      });
      if (!opened?.length) return [];
      // Several pictures shared or dropped in together become one PDF.
      if (opened.length > 1 && opened.every((d) => d.picture)) {
        const one = await stitch(opened);
        if (one) addDocs([one]);
        return one ? [one] : [];
      }
      addDocs(opened);
      // Remember them for Recent files (if Android lets us reopen them later).
      opened.forEach(async (d, i) => {
        const uri = uris[i];
        if (!uri) return;
        const kept = await api.persistAccess(uri).catch(() => false);
        rememberRecent({ uri, name: d.name, kind: d.kind, at: Date.now(), kept });
      });
      return opened;
    },
    [run, addDocs, stitch, openOne],
  );

  // Keep the active tab in sight when there are more tabs than fit.
  useEffect(() => {
    document.querySelector(".ds-tab-on")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [activeId, docs.length]);

  // Restore documents from last time; pick up files shared to the app.
  useEffect(() => {
    api.listDocuments().then((d) => {
      setDocs(d);
      if (d.length) setActiveId(d[d.length - 1].id);
    }).catch((e) => toasts.push(String(e), "error"));
    const pull = () => api.takeIncoming().then(openFrom).catch(() => {});
    pull();
    let stop = () => {};
    api.onIncoming(pull).then((s) => (stop = s));
    return () => stop();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const open = async () => openFrom(await api.pickDocuments().catch((e) => (toasts.push(String(e), "error"), [] as string[])));

  const stitchPictures = async () => {
    const uris = await api.pickPictures().catch((e) => (toasts.push(String(e), "error"), [] as string[]));
    if (!uris.length) return;
    const opened = await run(uris.length > 1 ? `Opening ${uris.length} pictures…` : "Opening…", () => api.openUris(uris));
    if (!opened?.length) return;
    const one = await stitch(opened);
    if (one) addDocs([one]);
    if (uris.length === 1) toasts.push("Opened as a one-page PDF. Use More tools > Add pages to add more.");
  };

  /** Makes one change to `doc`; true when it worked. */
  const editDoc = async (doc: DocInfo, e: Edit, done?: string): Promise<boolean> => {
    const out = await run(EDIT_LABEL[e.op] ?? "Working…", () => api.applyEdit(doc.id, e));
    if (!out) return false;
    replace(out.doc);
    if (view.kind === "page" && view.page >= out.doc.pages) setView({ kind: "page", page: Math.max(0, out.doc.pages - 1) });
    toasts.push(out.message ?? done ?? "Done.");
    return true;
  };
  const edit = async (e: Edit, done?: string): Promise<boolean> => (active ? editDoc(active, e, done) : false);
  const officeEdit = (e: OfficeEdit, done?: string) => edit({ op: "office", edit: e }, done);

  const appendPdfs = async () => {
    if (!active) return;
    const uris = await api.pickDocuments().catch(() => []);
    if (!uris.length) return;
    const extra = await run("Opening…", () => api.openUris(uris));
    if (!extra?.length) return;
    const pdfs = extra.filter((d) => d.kind === "pdf");
    const out = pdfs.length ? await run("Adding pages…", () => api.applyEdit(active.id, { op: "append", others: pdfs.map((d) => d.id) })) : undefined;
    await Promise.all(extra.map((d) => api.closeDocument(d.id).catch(() => {})));
    if (pdfs.length < extra.length) toasts.push("Only PDFs and pictures can be added as pages. Open Word or PowerPoint files as PDF first.", "error");
    if (out) {
      replace(out.doc);
      toasts.push(`Added ${pdfs.reduce((n, d) => n + d.pages, 0)} pages at the end.`);
    }
  };

  /** Merge: pick PDFs and pictures, join them in the order picked. */
  const merge = async () => {
    const uris = await api.pickDocuments().catch(() => [] as string[]);
    if (!uris.length) return;
    const opened = await run(`Opening ${uris.length} files…`, () => api.openUris(uris));
    if (!opened?.length) return;
    const pdfs = opened.filter((d) => d.kind === "pdf");
    const others = opened.filter((d) => d.kind !== "pdf");
    await Promise.all(others.map((d) => api.closeDocument(d.id).catch(() => {})));
    if (others.length) toasts.push("Word and PowerPoint files were left out. Use Word / PowerPoint to PDF first.", "error");
    if (pdfs.length < 2) {
      addDocs(pdfs);
      if (pdfs.length) toasts.push("Pick two or more files to merge.");
      return;
    }
    const [first, ...rest] = pdfs;
    const out = await run(`Merging ${pdfs.length} files…`, () => api.applyEdit(first.id, { op: "append", others: rest.map((d) => d.id) }));
    await Promise.all(rest.map((d) => api.closeDocument(d.id).catch(() => {})));
    if (!out) return void addDocs([first]);
    addDocs([out.doc]);
    toasts.push(`Merged ${pdfs.length} files into one PDF (${out.doc.pages} pages). Save it when you are ready.`);
  };

  /** Starts a tool: on the open document when it fits, otherwise on a file
   *  picked now. */
  const startTool = async (id: ToolId) => {
    setDialog(null);
    const def = TOOL[id];
    let doc = active && fits(def.needs, active) ? active : null;
    if (def.needs !== "none" && !doc) {
      const exts = def.needs === "pdf" ? ["pdf", "jpg", "jpeg", "png"] : def.needs === "office" ? ["docx", "pptx"] : ["pdf", "docx", "pptx", "jpg", "jpeg", "png"];
      const uris = await api.pickFilesOf(def.needs === "office" ? "Word or PowerPoint" : "Documents", exts, false).catch(() => [] as string[]);
      const opened = await openFrom(uris);
      doc = opened.find((d) => fits(def.needs, d)) ?? null;
      if (!doc) return;
    }
    switch (id) {
      case "merge": return merge();
      case "stitch": return stitchPictures();
      case "batch": return setDialog("batch");
      case "compress-pictures": return setDialog("compress-pictures");
      case "any-to-pdf": return setDialog("any-to-pdf");
      case "unlock": {
        const uris = await api.pickFilesOf("PDF", ["pdf"], false).catch(() => [] as string[]);
        const opened = await openFrom(uris);
        if (opened.length && !password) toasts.push("Opened. Save it as a new file to keep an unlocked copy.");
        return;
      }
    }
    if (!doc) return;
    setActiveId(doc.id);
    const d = doc;
    switch (id) {
      case "organize":
        setView({ kind: "grid" });
        return toasts.push("Tap pages to select them, then move, turn, keep or delete them with the buttons above.");
      case "edit-text":
        setView({ kind: "page", page: 0 });
        return toasts.push("Pick Text (T) in the toolbar, then tap any line to edit it.");
      case "redact":
        setView({ kind: "page", page: 0 });
        return toasts.push("Pick the black box in the toolbar and drag over what should go. It is removed for good when applied.");
      case "ocr": return void editDoc(d, { op: "ocr" });
      case "repair": return void editDoc(d, { op: "repair" });
      case "pdf-to-word":
        return convert("Making a Word copy…", () => api.pdfToWord(d.id), "Opened an editable Word copy. Layout may differ a little from the PDF.");
      case "office-to-pdf":
        return convert("Making the PDF…", () => api.officeToPdfDocument(d.id), "Opened the PDF version as a new document.");
      case "pdf-to-text": {
        const ok = await run("Saving text…", () => api.saveText(d.id));
        if (ok) toasts.push("Text saved as a new .txt file.");
        return;
      }
      case "extract-pictures":
        return offerSave({ run, toast: toasts.push }, await run("Finding pictures…", () => api.prepareExport(d.id, { tool: "extract_pictures" })));
      default:
        setView({ kind: "grid" });
        setTool({ id, doc: d });
    }
  };

  const splitBefore = async (page: number) => {
    if (!active) return;
    const parts = await run("Splitting…", () => api.splitDocument(active.id, [[0, page], [page, active.pages]]));
    if (parts?.length) {
      addDocs(parts);
      toasts.push(`Split into ${parts.length} new documents. The original tab is unchanged.`);
    }
  };

  const convert = async (label: string, job: () => Promise<DocInfo>, done: string) => {
    const doc = await run(label, job);
    if (doc) {
      addDocs([doc]);
      toasts.push(done);
    }
  };

  const undoRedo = async (which: "undo" | "redo") => {
    if (!active) return;
    const doc = await run(which === "undo" ? "Undoing…" : "Redoing…", () => api[which](active.id));
    if (doc) replace(doc);
  };

  const save = async () => {
    if (!active) return;
    const ok = await run("Saving…", () => api.saveDocument(active));
    if (ok) toasts.push("Saved as a new file. Your original is unchanged.");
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

  // Shortcuts (customisable in Settings).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const a = actionOf(e, keymap);
      if (!a || dialog) return;
      if (a === "open") (e.preventDefault(), open());
      else if (a === "save" && active) (e.preventDefault(), save());
      else if (a === "undo" && active?.can_undo) (e.preventDefault(), undoRedo("undo"));
      else if (a === "redo" && active?.can_redo) (e.preventDefault(), undoRedo("redo"));
      else if (a === "find" && active && active.kind !== "pdf") (e.preventDefault(), setFindSignal((n) => n + 1));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const isPdf = active?.kind === "pdf";

  return (
    <div className="docs-root">
      <header className="ds-header">
        <nav className="ds-tabs" aria-label="Open documents">
          {docs.map((d) => (
            <div key={d.id} className={`ds-tab${d.id === activeId ? " ds-tab-on" : ""}`}>
              <button type="button" className="ds-tab-name" aria-current={d.id === activeId ? "page" : undefined}
                onClick={() => { setActiveId(d.id); setView({ kind: "grid" }); }}>
                <span className={`ds-kind ds-kind-${d.kind}`}>{d.kind.toUpperCase()}</span>{d.name}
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
          </>
        )}
        <Button icon="tools" label="Tools" onClick={() => setDialog("tools")} disabled={!!busy} pressed={dialog === "tools"} />
        <div className="ds-menu-wrap">
          <Button icon="more" label="More tools" showLabel={false} onClick={() => setMenu((m) => !m)} pressed={menu} />
          {menu && (
            <div className="ds-menu" role="menu" onClick={() => setMenu(false)}>
              {active && isPdf && (
                <>
                  <MenuItem icon="plus" label="Add pages at the end (PDFs or pictures)" onClick={appendPdfs} />
                  <MenuItem icon="scan" label="Make searchable (read scanned pages)" onClick={() => edit({ op: "ocr" })} />
                  <MenuItem icon="shrink" label="Compress…" onClick={() => startTool("compress")} />
                  <MenuItem icon="text" label="Make an editable Word copy" onClick={() => convert("Making a Word copy…", () => api.pdfToWord(active.id), "Opened an editable Word copy. Layout may differ a little from the PDF.")} />
                </>
              )}
              {active && !isPdf && (
                <>
                  <MenuItem icon="save" label="Save as PDF (needs the helper)" onClick={async () => {
                    const ok = await run("Making the PDF…", () => api.saveAsPdf(active));
                    if (ok) toasts.push("Saved as a new PDF.");
                  }} />
                  <MenuItem icon="pages" label="Open as PDF (to combine, mark up or redact)" onClick={() => convert("Making the PDF…", () => api.officeToPdfDocument(active.id), "Opened the PDF version as a new document.")} />
                </>
              )}
              {active && <MenuItem icon="text" label="Save the text as .txt" onClick={async () => {
                const ok = await run("Saving text…", () => api.saveText(active.id));
                if (ok) toasts.push("Text saved as a new .txt file.");
              }} />}
              <MenuItem icon="plus" label="Stitch pictures into one PDF" onClick={stitchPictures} />
              <MenuItem icon="pages" label="Batch: one change, many documents" onClick={() => setDialog("batch")} />
              <MenuItem icon="grip" label="Keyboard shortcuts" onClick={() => setDialog("keys")} />
            </div>
          )}
        </div>
        {active && <Button icon="save" label="Save as new" tone="primary" onClick={save} disabled={!!busy} />}
      </header>

      <main className="ds-main">
        {!active && <Home onOpen={open} onStitch={stitchPictures} onOpenUri={(u) => void openFrom([u])} onTool={startTool} busy={!!busy} />}
        {active && isPdf && view.kind === "grid" && (
          <PageGrid doc={active} busy={!!busy} onOpenPage={(p) => setView({ kind: "page", page: p })}
            onEdit={edit} onSplitBefore={splitBefore} />
        )}
        {active && isPdf && view.kind === "page" && (
          <PageView doc={active} page={Math.min(view.page, active.pages - 1)} busy={!!busy}
            onPage={(p) => setView({ kind: "page", page: p })} onBack={() => setView({ kind: "grid" })} onEdit={edit}
            onUndo={() => undoRedo("undo")} onRedo={() => undoRedo("redo")} />
        )}
        {active && !isPdf && (
          <OfficeView key={active.id} doc={active} busy={!!busy} onEdit={officeEdit} toast={toasts.push} findSignal={findSignal} />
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
      {dialog === "tools" && (
        <div className="ds-scrim" onClick={() => setDialog(null)}>
          <div className="ds-sheet" role="dialog" aria-modal="true" aria-label="Tools" onClick={(e) => e.stopPropagation()}>
            <div className="ds-sheet-head">
              <h2>Tools{active ? ` · ${active.name}` : ""}</h2>
              <Button icon="close" label="Close" showLabel={false} onClick={() => setDialog(null)} />
            </div>
            <ToolsGrid onPick={startTool} disabled={!!busy} />
          </div>
        </div>
      )}
      {tool && (
        <ToolDialog tool={tool.id} doc={docs.find((d) => d.id === tool.doc.id) ?? tool.doc} run={run} toast={toasts.push} addDocs={addDocs}
          edit={(e, done) => editDoc(docs.find((d) => d.id === tool.doc.id) ?? tool.doc, e, done)} onClose={() => setTool(null)}
          openTool={(id) => setTool({ id, doc: docs.find((d) => d.id === tool.doc.id) ?? tool.doc })}
          openPage={(page) => { setActiveId(tool.doc.id); setView({ kind: "page", page }); setTool(null); }} />
      )}
      {dialog === "compress-pictures" && <CompressPicturesDialog run={run} toast={toasts.push} onClose={() => setDialog(null)} />}
      {dialog === "any-to-pdf" && <AnyToPdfDialog onClose={() => setDialog(null)} onPick={async () => {
        setDialog(null);
        const uris = await api.pickFilesOf("Documents", api.CONVERTIBLE).catch(() => [] as string[]);
        if (!uris.length) return;
        const made = await run(`Making ${uris.length} PDF${uris.length === 1 ? "" : "s"}…`, () => api.convertToPdf(uris));
        if (made?.length) {
          addDocs(made);
          toasts.push(`Opened ${made.length} new PDF${made.length === 1 ? "" : "s"}. Save to keep ${made.length === 1 ? "it" : "them"}.`);
        }
      }} />}
      {password && <PasswordPrompt name={password.name} wrong={password.wrong} onDone={password.done} />}
      {dialog === "batch" && <BatchDialog docs={docs} onClose={() => setDialog(null)} onDone={replace} />}
      {dialog === "keys" && <ShortcutDialog onClose={() => setDialog(null)} />}
    </div>
  );
}

const EDIT_LABEL: Record<string, string> = {
  ocr: "Reading scanned pages… this can take a while",
  compress: "Compressing… big files take a moment",
  watermark: "Adding the watermark…",
  page_numbers: "Numbering pages…",
  header_footer: "Adding the header and footer…",
  remove_hidden: "Taking out hidden details…",
  crop: "Cropping…",
  insert_blank: "Adding a blank page…",
  repair: "Rebuilding the file…",
  optimize: "Making the file smaller…",
  markup: "Applying…",
  rotate: "Turning…",
  delete: "Deleting…",
  keep: "Keeping pages…",
  reorder: "Moving…",
  append: "Adding pages…",
  text: "Changing the text…",
  office: "Changing the document…",
};

function MenuItem(props: { icon: string; label: string; onClick: () => void }) {
  return (
    <button type="button" role="menuitem" className="ds-menuitem" onClick={props.onClick}>
      <Icon name={props.icon} />
      <span>{props.label}</span>
    </button>
  );
}

function Home(props: { onOpen: () => void; onStitch: () => void; onOpenUri: (uri: string) => void; onTool: (t: ToolId) => void; busy: boolean }) {
  const helper = useHelper();
  return (
    <div className="ds-home-wrap">
      <section className="ds-home" aria-labelledby="ds-home-title">
        <h1 id="ds-home-title">Document Surgery</h1>
        <p>Open PDFs, Word or PowerPoint files to rearrange pages, mark them up with the pen, black out private details for good, fill in templates, or edit any text and picture. Photos and screenshots (JPG, PNG) open as PDF pages.</p>
        <div className="ds-home-actions">
          <Button icon="open" label="Open files" tone="primary" onClick={props.onOpen} disabled={props.busy} />
          <Button icon="plus" label="Stitch pictures into one PDF" onClick={props.onStitch} disabled={props.busy} />
        </div>
        <p className="ds-small">You can also Share files or several photos to this app, or drag them in from split screen. Your original files are never changed: results are saved as new files.</p>
      </section>
      <RecentList onOpen={props.onOpenUri} />
      <section className="ds-home-tools" aria-label="Tools">
        <ToolsGrid onPick={props.onTool} disabled={props.busy} />
      </section>
      {!helper.status?.running && (
        <HelperCard helper={helper} reason="For Word and PowerPoint: see the real pages, tap any line to edit it, and save as PDF." />
      )}
    </div>
  );
}

function AnyToPdfDialog(props: { onClose: () => void; onPick: () => void }) {
  const helper = useHelper();
  const ready = !!helper.status?.running;
  return (
    <Dialog title="Excel, ODF and more to PDF" onClose={props.onClose}
      actions={<>
        <Button label="Cancel" onClick={props.onClose} />
        <Button label="Pick files" tone="primary" disabled={!ready} onClick={props.onPick} />
      </>}>
      <p>Excel (xlsx, xls), OpenDocument (odt, ods, odp, odg), RTF, text, CSV, web pages and old Word and PowerPoint files become PDFs you can edit here.</p>
      {ready
        ? <p className="ds-small">The helper is ready. Each file opens as a new PDF tab; your files are not changed.</p>
        : <HelperCard helper={helper} reason="Turning these files into PDFs needs the helper (LibreOffice on this tablet)." />}
    </Dialog>
  );
}
