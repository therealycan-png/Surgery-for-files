// Development only: fakes the doc-surgery plugin and file picker so the UI
// can be tried in a desktop browser (`npm run dev`). Never included in the
// app build: main.tsx loads it only when import.meta.env.DEV is true and
// there is no Tauri runtime.
import { mockIPC } from "@tauri-apps/api/mocks";

interface TL { rect: [number, number, number, number]; ascent: number; text: string; size: number; color: [number, number, number]; family: "sans" | "serif" | "mono"; bold: boolean; italic: boolean; font: string }
interface Page { label: string; rot: number; marks: number; texts?: TL[]; stamp?: string; number?: string }
const CSSF = { sans: "Helvetica, Arial, sans-serif", serif: "'Times New Roman', serif", mono: "'Courier New', monospace" };
const cssFont = (t: Omit<TL, "rect" | "text" | "font" | "ascent" | "color">, px: number) => `${t.italic ? "italic " : ""}${t.bold ? "bold " : ""}${px}px ${CSSF[t.family]}`;
function line(text: string, x: number, base: number, style: Omit<TL, "rect" | "text" | "font" | "ascent">, ascent?: number): TL {
  const g = document.createElement("canvas").getContext("2d")!;
  g.font = cssFont(style, style.size);
  const a = ascent ?? style.size * 0.9;
  return { ...style, text, ascent: a, font: style.family === "serif" ? "Times-Roman" : style.bold ? "Helvetica-Bold" : "Helvetica",
    rect: [x, base - a, x + g.measureText(text).width, base + style.size * 0.25] };
}
function sampleTexts(label: string): TL[] {
  return [
    line(label, 49, 79, { size: 26, color: [0.08, 0.13, 0.16], family: "sans", bold: true, italic: false }),
    line("Prepared by the finance team", 49, 112, { size: 12, color: [0.8, 0, 0], family: "serif", bold: false, italic: false }),
    line("Total: 1,234 units", 49, 132, { size: 12, color: [0, 0, 0], family: "sans", bold: true, italic: false }),
  ];
}
interface Doc { id: string; name: string; kind: "pdf" | "docx" | "pptx"; versions: Page[][]; current: number; stamp: number; hiddenGone?: boolean }
interface OItem { id: string; kind: string; text: string; slide: number | null; cell: [number, number, number] | null }
const office = new Map<string, { items: OItem[]; notes: string[] }>();

const docs: Doc[] = [];
let nextId = 1;
let nextStamp = 1;

function info(d: Doc) {
  const pages = d.versions[d.current];
  return {
    id: d.id,
    name: d.name,
    kind: d.kind,
    pages: d.kind === "docx" ? 0 : pages.length,
    sizes: d.kind !== "pdf" ? [] : pages.map((p) => (p.rot % 180 ? { width: 792, height: 612 } : { width: 612, height: 792 })),
    version: d.stamp,
    can_undo: d.current > 0,
    can_redo: d.current + 1 < d.versions.length,
    picture: false,
    bytes: Math.round(121.3 * (1 << 20) * (d.current > 0 ? 0.27 : 1)),
  };
}

function newDoc(name: string, n: number, kind: Doc["kind"] = "pdf"): Doc {
  const d: Doc = {
    id: `m${nextId++}`,
    name,
    kind,
    versions: [Array.from({ length: n }, (_, i) => {
      const label = `${name.replace(/\.pdf$/, "")} · page ${i + 1}`;
      return { label, rot: 0, marks: 0, texts: sampleTexts(label) };
    })],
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
  const k = w / (landscape ? 792 : 612);
  g.fillStyle = "#fff5c2";
  g.fillRect(40 * k, 98 * k, 300 * k, 42 * k);
  for (const t of p.texts ?? []) {
    g.fillStyle = `rgb(${t.color.map((v) => v * 255).join(",")})`;
    g.font = cssFont(t, t.size * k);
    g.fillText(t.text, t.rect[0] * k, (t.rect[1] + t.ascent) * k);
  }
  g.fillStyle = "#9aa7ae";
  for (let i = 0; i < 16; i++) g.fillRect(w * 0.08, h * (0.22 + i * 0.04), w * (0.84 - (i % 4) * 0.1), Math.max(2, h * 0.008));
  if (p.stamp) {
    g.save();
    g.globalAlpha = 0.3;
    g.fillStyle = "#8c8c8c";
    g.font = `bold ${Math.round(w / 9)}px Helvetica, sans-serif`;
    g.translate(w / 2, h / 2);
    g.rotate(-Math.atan(h / w));
    g.textAlign = "center";
    g.fillText(p.stamp, 0, 0);
    g.restore();
  }
  if (p.number) {
    g.fillStyle = "#1a1a1a";
    g.font = `${Math.round(w / 55)}px Helvetica, sans-serif`;
    g.textAlign = "center";
    g.fillText(p.number, w / 2, h - 28 * k);
    g.textAlign = "start";
  }
  if (p.marks) {
    g.fillStyle = "#0f6b75";
    g.font = `${Math.round(w / 30)}px sans-serif`;
    g.fillText(`${p.marks} markup change(s) applied`, w * 0.08, h * 0.95);
  }
  const blob: Blob = await new Promise((r) => c.toBlob((b) => r(b!), "image/png"));
  return blob.arrayBuffer();
}

function newOffice(name: string, kind: "docx" | "pptx") {
  const d = newDoc(name, kind === "pptx" ? 3 : 2, kind);
  const items: OItem[] = kind === "docx"
    ? [
        { id: "word/header1.xml#0", kind: "header", text: "{{school}} Science Fair 2026", slide: null, cell: null },
        { id: "word/document.xml#0", kind: "paragraph", text: "Dear {{teacher}},", slide: null, cell: null },
        { id: "word/document.xml#1", kind: "paragraph", text: "Here are my details for the Liquid Tree project. Please let me know if anything is missing.", slide: null, cell: null },
        { id: "word/document.xml#2", kind: "cell", text: "Sensor", slide: null, cell: [0, 0, 0] },
        { id: "word/document.xml#3", kind: "cell", text: "Reading", slide: null, cell: [0, 0, 1] },
        { id: "word/document.xml#4", kind: "cell", text: "PM2.5", slide: null, cell: [0, 1, 0] },
        { id: "word/document.xml#5", kind: "cell", text: "12 µg/m³", slide: null, cell: [0, 1, 1] },
        { id: "word/document.xml@rId9", kind: "image", text: "Project photo", slide: null, cell: null },
      ]
    : [0, 1, 2].flatMap((i) => [
        { id: `ppt/slides/slide${i + 1}.xml#0`, kind: "slide", text: ["Liquid Tree", "Results", "Thank you"][i], slide: i, cell: null },
        { id: `ppt/slides/slide${i + 1}.xml#1`, kind: "slide", text: ["A living air filter · {{name}}", "PM2.5 down 38% in 30 minutes", "Questions?"][i], slide: i, cell: null },
      ]);
  office.set(d.id, { items, notes: ["Introduce the team", "Point at the decay curve", ""] });
  return d;
}

let helperStarted = false;

export function installDevMock() {
  newDoc("Research paper draft.pdf", 7);
  newOffice("Letter to adviser.docx", "docx");
  newOffice("Defense slides.pptx", "pptx");
  mockIPC(async (cmd, args: any) => {
    await new Promise((r) => setTimeout(r, 120));
    const find = (id: string) => {
      const d = docs.find((x) => x.id === id);
      if (!d) throw "that document is not open";
      return d;
    };
    switch (cmd) {
      case "plugin:dialog|open":
        return (window as any).__pick ?? ["content://mock/Scanned form.pdf"];
      case "plugin:dialog|save":
        return "content://mock/saved.pdf";
      case "plugin:doc-surgery|engine_info":
        return { engine: "MuPDF (browser preview)", features: [], milestone: "M1" };
      case "plugin:doc-surgery|helper_status":
        return { available: true, termux_installed: true, permission: true, running: !location.search.includes("nohelper") && !(location.search.includes("starthelper") && !helperStarted), warm: true, wrong_token: false };
      case "plugin:doc-surgery|helper_start":
        await new Promise((r) => setTimeout(r, 600));
        helperStarted = !location.search.includes("nohelper");
        return { running: helperStarted, asked_permission: false };
      case "plugin:doc-surgery|take_incoming":
        return [];
      case "plugin:doc-surgery|persist_access":
        return true;
      case "plugin:doc-surgery|office_items":
        return office.get(args.id)?.items ?? [];
      case "plugin:doc-surgery|office_placeholders":
        return [...new Set((office.get(args.id)?.items ?? []).flatMap((i) => [...i.text.matchAll(/\{\{\s*([^}]+?)\s*\}\}/g)].map((m) => m[1])))];
      case "plugin:doc-surgery|office_slides": {
        const o = office.get(args.id)!;
        return [0, 1, 2].map((i) => ({ index: i, part: `ppt/slides/slide${i + 1}.xml`, title: o.items.find((x) => x.slide === i)?.text ?? "", notes: o.notes[i] }));
      }
      case "plugin:doc-surgery|office_preview": {
        const d = find(args.id);
        return { pages: d.versions[d.current].length, sizes: d.versions[d.current].map(() => (d.kind === "pptx" ? { width: 720, height: 405 } : { width: 612, height: 792 })) };
      }
      case "plugin:doc-surgery|preview_line_at":
        return office.get(args.id)?.items.find((i) => i.kind !== "image")?.text ?? null;
      case "plugin:doc-surgery|office_image": {
        const c = document.createElement("canvas");
        c.width = 120; c.height = 90;
        const g = c.getContext("2d")!;
        g.fillStyle = "#4caf50"; g.fillRect(0, 0, 120, 90);
        g.fillStyle = "#e8f5e9"; g.beginPath(); g.arc(60, 40, 22, 0, 7); g.fill();
        const b: Blob = await new Promise((r) => c.toBlob((x) => r(x!), "image/png"));
        return b.arrayBuffer();
      }
      case "plugin:doc-surgery|list_documents":
        return docs.map(info);
      case "plugin:doc-surgery|prepare_export": {
        const d = find(args.id);
        const stem = d.name.replace(/\.[^.]+$/, "");
        const j = args.job;
        if (j.tool === "protect") return { token: "t1.pdf", name: `${stem} (protected).pdf`, mime: "application/pdf", count: 1, message: null };
        if (j.tool === "pictures") {
          const n = j.pages.length || d.versions[d.current].length;
          return { token: "t2", name: n === 1 ? `${stem} page ${j.pages[0] + 1}.${j.format}` : `${stem} pages.zip`, mime: "", count: n, message: null };
        }
        return { token: "t3.zip", name: `${stem} pictures.zip`, mime: "application/zip", count: 4, message: "Found 4 picture(s)." };
      }
      case "plugin:doc-surgery|prepare_for_claude": {
        const stem = "Defense slides";
        const photos = Array.from({ length: 43 }, (_, i) => ({
          name: `${stem} - slide ${String(i + 1).padStart(2, "0")}.${args.options.png ? "png" : "jpg"}`, mime: args.options.png ? "image/png" : "image/jpeg", bytes: 180000 + ((i * 7919) % 90000), what: `Photo of slide ${i + 1}`, kind: "picture",
        }));
        const files = [
          { name: `${stem} - text.md`, mime: "text/markdown", bytes: 21480, what: "All the text", kind: "text" },
          { name: `${stem}.pdf`, mime: "application/pdf", bytes: 9.6 * (1 << 20), what: "How every slide looks", kind: "pdf" },
          ...photos,
        ].filter((f) => (f.kind === "text" ? args.options.text : f.kind === "pdf" ? args.options.pdf : args.options.pictures));
        const notes = files.length > 20 ? [`That is ${files.length} files. If a chat will not take them all at once, send them over a few messages, in order.`] : [];
        return { token: "0123456789abcdef", files, notes, total: files.reduce((n, f) => n + f.bytes, 0) };
      }
      case "plugin:doc-surgery|save_for_claude":
        return { folder: args.folder, parent: "Claude", count: 3 };
      case "plugin:doc-surgery|share_for_claude":
        (window as any).__lastShare = args;
        return true;
      case "plugin:doc-surgery|search_pdf": {
        const n = String(args.needle).toLowerCase();
        const d = find(args.id);
        return d.versions[d.current]
          .map((p: any, i: number) => ({ page: i, count: (String(p.label ?? "") + " " + (p.texts ?? []).map((t: any) => t.text).join(" ")).toLowerCase().split(n).length - 1 }))
          .filter((h: any) => h.count > 0)
          .map((h: any) => ({ page: h.page, rects: Array.from({ length: h.count }, (_, k) => [72, 90 + k * 20, 160, 106 + k * 20]) }));
      }
      case "plugin:doc-surgery|hidden_info":
        return find(args.id).hiddenGone ? [] : [
          { label: "Author", value: "Sam Example" },
          { label: "Made with", value: "Microsoft PowerPoint" },
          { label: "Last changed", value: "2024-01-31 12:05" },
          { label: "Company", value: "Example School" },
          { label: "Attached files", value: "2 files" },
        ];
      case "plugin:doc-surgery|size_report":
        return {
          contents: { total: 24.6 * (1 << 20), pictures: 17.2 * (1 << 20), media: 0, fonts: 1.9 * (1 << 20), attachments: 3.1 * (1 << 20), other: 2.4 * (1 << 20) },
          largest: [
            { kind: "picture", label: "4032 × 3024 picture", size: 6.1 * (1 << 20), pages: [3] },
            { kind: "attached file", label: "Attached file", size: 3.1 * (1 << 20), pages: [] },
            { kind: "picture", label: "3000 × 2000 picture", size: 2.8 * (1 << 20), pages: [5, 6] },
            { kind: "picture", label: "1920 × 1080 picture", size: 900 * 1024, pages: [1, 2, 3, 4, 5, 6] },
            { kind: "font", label: "Font", size: 640 * 1024, pages: [] },
          ],
        };
      case "plugin:doc-surgery|make_handouts": {
        const d = find(args.id);
        const n = Math.ceil(d.versions[d.current].length / args.options.per_sheet);
        (window as any).__lastHandouts = args.options;
        return info(newDoc(d.name.replace(/\.[^.]+$/, "") + " handouts.pdf", n));
      }
      case "plugin:doc-surgery|copy_for_claude":
        return 48211;
      case "plugin:doc-surgery|compress_pictures":
        return { token: "t4.zip", name: args.uris.length === 1 ? "photo (compressed).jpg" : "Pictures (compressed).zip", mime: "", count: args.uris.length, message: "8.4 MB → 1.1 MB (87% smaller)." };
      case "plugin:doc-surgery|save_prepared":
        return null;
      case "plugin:doc-surgery|open_locked":
        if (args.password !== "1234") throw "that password is not right";
        return info(newDoc("Locked statement.pdf", 2));
      case "plugin:doc-surgery|convert_to_pdf":
        return (args.uris as string[]).map((u) => info(newDoc(decodeURIComponent(u.split("/").pop()!).replace(/\.[^.]+$/, ".pdf"), 2)));
      case "plugin:doc-surgery|open_documents":
        if ((args.uris as string[]).some((u) => u.includes("Locked"))) throw "This PDF is locked with a password.";
        return (args.uris as string[]).map((u) => info(newDoc(decodeURIComponent(u.split("/").pop()!), 3)));
      case "plugin:doc-surgery|pdf_text_lines": {
        const d = find(args.id);
        return d.versions[d.current][args.page].texts ?? [];
      }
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
          case "text": {
            for (const t of e.edits) {
              const pg = pages[t.page];
              let texts = (pg.texts ?? []).filter((x) => !t.from || x.rect.some((v, i) => Math.abs(v - t.from[i]) > 0.01));
              if (/[^\x00-\xff€‘’“”–—…]/.test(t.text)) throw `"${t.text.match(/[^\x00-\xff€‘’“”–—…]/)[0]}" cannot be written with the standard PDF fonts yet`;
              t.text.split("\n").forEach((txt: string, i: number) => {
                if (!txt.trim()) return;
                const asc = t.ascent ?? t.size * 0.9;
                texts = [...texts, line(txt, t.at[0], t.at[1] + asc + i * t.size * 1.2, t, asc)];
              });
              pages[t.page] = { ...pg, texts };
            }
            push(d, pages);
            break;
          }
          case "append": e.others.forEach((o: string) => pages.push(...find(o).versions[find(o).current])); push(d, pages); break;
          case "compress": message = e.target_mb ? `121.3 MB → 32.6 MB (73% smaller, Strong level).` : { light: "12.4 MB → 11.8 MB (5% smaller).", recommended: "12.4 MB → 2.1 MB (83% smaller).", strong: "12.4 MB → 860 KB (93% smaller).", smallest: "12.4 MB → 610 KB (95% smaller)." }[e.level as string] ?? null; push(d, pages); break;
          case "watermark": (e.pages.length ? e.pages : pages.map((_, i) => i)).forEach((i: number) => (pages[i] = { ...pages[i], stamp: e.text })); push(d, pages); break;
          case "page_numbers": {
            const first = e.skip_first ? 1 : 0;
            const total = e.start + pages.length - first - 1;
            pages.forEach((p, i) => {
              if (i < first) return;
              const n = e.start + i - first;
              pages[i] = { ...p, number: { plain: `${n}`, page: `Page ${n}`, "of-total": `${n} of ${total}`, "page-of-total": `Page ${n} of ${total}` }[e.style as string] };
            });
            push(d, pages);
            break;
          }
          case "crop": push(d, pages); break;
          case "header_footer": push(d, pages); (window as any).__lastHeaderFooter = e; message = null; break;
          case "remove_hidden": push(d, pages); d.hiddenGone = true; message = "Took out 5 hidden details. The pages are unchanged."; break;
          case "auto_crop": push(d, pages); message = `Cropped the empty edges of ${e.pages.length || pages.length} pages.`; break;
          case "interleave": {
            const backs = [...find(e.backs).versions[find(e.backs).current]];
            if (e.backs_reversed) backs.reverse();
            const out: any[] = [];
            for (let i = 0; i < Math.max(pages.length, backs.length); i++) { if (pages[i]) out.push(pages[i]); if (backs[i]) out.push(backs[i]); }
            push(d, out);
            break;
          }
          case "insert_blank": pages.splice(e.at, 0, { label: "", rot: 0, marks: 0, texts: [] }); push(d, pages); break;
          case "repair": push(d, pages); message = "The file was rebuilt. Every page reads and draws."; break;
          case "optimize": message = "This file is already as small as it can be made without losing quality."; break;
          case "ocr": message = "Every page already has text, so there was nothing to read."; break;
          case "office": {
            const o = office.get(d.id)!;
            const oe = e.edit;
            if (oe.op === "set_text") o.items = o.items.map((i) => (i.id === oe.item ? { ...i, text: oe.text } : i));
            if (oe.op === "fill") o.items = o.items.map((i) => ({ ...i, text: i.text.replace(/\{\{\s*([^}]+?)\s*\}\}/g, (m: string, n: string) => oe.values[n] ?? m) }));
            if (oe.op === "replace") o.items = o.items.map((i) => ({ ...i, text: i.text.split(oe.find).join(oe.with) }));
            if (oe.op === "set_notes") o.notes[oe.slide] = oe.text;
            push(d, pages);
            message = "Done.";
            break;
          }
        }
        return { doc: info(d), message };
      }
    }
    throw `mock: unknown command ${cmd}`;
  });
}
