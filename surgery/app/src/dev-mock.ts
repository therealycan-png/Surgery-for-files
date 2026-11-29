// Development only: fakes the doc-surgery plugin and file picker so the UI
// can be tried in a desktop browser (`npm run dev`). Never included in the
// app build: main.tsx loads it only when import.meta.env.DEV is true and
// there is no Tauri runtime.
import { mockIPC } from "@tauri-apps/api/mocks";

interface Page { label: string; rot: number; marks: number }
interface Doc { id: string; name: string; versions: Page[][]; current: number; stamp: number }

const docs: Doc[] = [];
let nextId = 1;
let nextStamp = 1;

function info(d: Doc) {
  const pages = d.versions[d.current];
  return {
    id: d.id,
    name: d.name,
    pages: pages.length,
    sizes: pages.map((p) => (p.rot % 180 ? { width: 792, height: 612 } : { width: 612, height: 792 })),
    version: d.stamp,
    can_undo: d.current > 0,
    can_redo: d.current + 1 < d.versions.length,
  };
}

function newDoc(name: string, n: number): Doc {
  const d: Doc = {
    id: `m${nextId++}`,
    name,
    versions: [Array.from({ length: n }, (_, i) => ({ label: `${name.replace(/\.pdf$/, "")} · page ${i + 1}`, rot: 0, marks: 0 }))],
    current: 0,
    stamp: nextStamp++,
  };
  docs.push(d);
  return d;
}

function push(d: Doc, pages: Page[]) {
  d.versions = d.versions.slice(0, d.current + 1);
  d.versions.push(pages);
  d.current++;
  d.stamp = nextStamp++;
}

async function render(d: Doc, page: number, width: number): Promise<ArrayBuffer> {
  const p = d.versions[d.current][page];
  const landscape = p.rot % 180 !== 0;
  const w = width;
  const h = Math.round(width * (landscape ? 612 / 792 : 792 / 612));
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d")!;
  g.fillStyle = "#fff";
  g.fillRect(0, 0, w, h);
  g.fillStyle = "#14202a";
  g.font = `bold ${Math.round(w / 18)}px sans-serif`;
  g.fillText(p.label, w * 0.08, h * 0.1);
  g.fillStyle = "#9aa7ae";
  for (let i = 0; i < 18; i++) g.fillRect(w * 0.08, h * (0.16 + i * 0.04), w * (0.84 - (i % 4) * 0.1), Math.max(2, h * 0.008));
  if (p.marks) {
    g.fillStyle = "#0f6b75";
    g.font = `${Math.round(w / 30)}px sans-serif`;
    g.fillText(`${p.marks} markup change(s) applied`, w * 0.08, h * 0.95);
  }
  const blob: Blob = await new Promise((r) => c.toBlob((b) => r(b!), "image/png"));
  return blob.arrayBuffer();
}

export function installDevMock() {
  newDoc("Research paper draft.pdf", 7);
  mockIPC(async (cmd, args: any) => {
    await new Promise((r) => setTimeout(r, 120));
    const find = (id: string) => {
      const d = docs.find((x) => x.id === id);
      if (!d) throw "that document is not open";
      return d;
    };
    switch (cmd) {
      case "plugin:dialog|open":
        return ["content://mock/Scanned form.pdf"];
      case "plugin:dialog|save":
        return "content://mock/saved.pdf";
      case "plugin:doc-surgery|engine_info":
        return { engine: "MuPDF (browser preview)", features: [], milestone: "M1" };
      case "plugin:doc-surgery|list_documents":
        return docs.map(info);
      case "plugin:doc-surgery|open_documents":
        return (args.uris as string[]).map((u) => info(newDoc(decodeURIComponent(u.split("/").pop()!), 3)));
      case "plugin:doc-surgery|render_page":
        return render(find(args.id), args.page, args.width);
      case "plugin:doc-surgery|suggested_name":
        return `${find(args.id).name.replace(/\.pdf$/, "")} (edited).${args.ext}`;
      case "plugin:doc-surgery|export_document":
      case "plugin:doc-surgery|export_text":
        return null;
      case "plugin:doc-surgery|close_document":
        docs.splice(docs.findIndex((d) => d.id === args.id), 1);
        return null;
      case "plugin:doc-surgery|undo": {
        const d = find(args.id);
        if (d.current === 0) throw "there is nothing to undo";
        d.current--;
        d.stamp = nextStamp++;
        return info(d);
      }
      case "plugin:doc-surgery|redo": {
        const d = find(args.id);
        if (d.current + 1 >= d.versions.length) throw "there is nothing to redo";
        d.current++;
        d.stamp = nextStamp++;
        return info(d);
      }
      case "plugin:doc-surgery|split_document": {
        const d = find(args.id);
        const pages = d.versions[d.current];
        return (args.ranges as [number, number][]).map(([a, b], i) => {
          const nd = newDoc(d.name.replace(/\.pdf$/, ` (part ${i + 1}).pdf`), 0);
          nd.versions = [pages.slice(a, b)];
          return info(nd);
        });
      }
      case "plugin:doc-surgery|apply_edit": {
        const d = find(args.id);
        const e = args.edit;
        const pages = d.versions[d.current].map((p) => ({ ...p }));
        let message: string | null = null;
        switch (e.op) {
          case "reorder": push(d, e.order.map((i: number) => pages[i])); break;
          case "delete": push(d, pages.filter((_, i) => !e.pages.includes(i))); break;
          case "keep": push(d, e.pages.map((i: number) => pages[i])); break;
          case "rotate": e.pages.forEach((i: number) => (pages[i].rot = (pages[i].rot + e.degrees + 360) % 360)); push(d, pages); break;
          case "markup": e.ops.forEach((m: any) => pages[m.page].marks++); push(d, pages); break;
          case "append": e.others.forEach((o: string) => pages.push(...find(o).versions[find(o).current])); push(d, pages); break;
          case "optimize": message = "This file is already as small as it can be made without losing quality."; break;
          case "ocr": message = "Every page already has text, so there was nothing to read."; break;
        }
        return { doc: info(d), message };
      }
    }
    throw `mock: unknown command ${cmd}`;
  });
}
