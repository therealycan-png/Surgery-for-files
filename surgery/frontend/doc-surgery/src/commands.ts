// Typed wrappers for the doc-surgery Tauri plugin. Page numbers are 0-based.
// PDF page coordinates are points (1/72 inch) with the origin at the top
// left of the page as shown.
import { addPluginListener, invoke } from "@tauri-apps/api/core";
import { open as pickFiles, save as pickSaveTarget } from "@tauri-apps/plugin-dialog";

const cmd = (name: string) => `plugin:doc-surgery|${name}`;

export type DocKind = "pdf" | "docx" | "pptx";

export interface PageSize {
  width: number;
  height: number;
}

export interface DocInfo {
  id: string;
  name: string;
  kind: DocKind;
  /** PDF pages or PowerPoint slides; 0 for Word. */
  pages: number;
  /** PDF page sizes (empty for Word and PowerPoint). */
  sizes: PageSize[];
  /** Changes on every edit, undo and redo. */
  version: number;
  can_undo: boolean;
  can_redo: boolean;
  /** Made from a JPG or PNG picture when it was opened. */
  picture: boolean;
  /** Size of the current version, in bytes. */
  bytes: number;
}

/** "121.3 MB", "860 KB". */
export function humanSize(bytes: number): string {
  if (bytes >= 1 << 20) return `${(bytes / (1 << 20)).toFixed(1)} MB`;
  if (bytes >= 1 << 10) return `${Math.round(bytes / (1 << 10))} KB`;
  return `${bytes} bytes`;
}

export type Rgb = [number, number, number];
export type RectPt = [number, number, number, number];

export type Markup =
  | { kind: "ink"; page: number; strokes: [number, number][][]; color: Rgb; width: number }
  | { kind: "highlight"; page: number; rects: RectPt[]; color: Rgb }
  | { kind: "note"; page: number; at: [number, number]; text: string }
  | { kind: "redact"; page: number; rects: RectPt[] };

export type OfficeEdit =
  | { op: "replace"; find: string; with: string; match_case: boolean }
  | { op: "set_text"; item: string; text: string }
  | { op: "fill"; values: Record<string, string> }
  | { op: "slides"; order: number[] }
  | { op: "set_notes"; slide: number; text: string }
  | { op: "replace_image"; item: string; image: string }
  | { op: "add_row"; table: number; after: number }
  | { op: "delete_row"; table: number; row: number };

export type Family = "sans" | "serif" | "mono";

/** A line of text on a PDF page (page points, top-left origin). */
export interface TextLine {
  rect: RectPt;
  /** Top of the box to the baseline. */
  ascent: number;
  text: string;
  size: number;
  color: Rgb;
  family: Family;
  bold: boolean;
  italic: boolean;
  /** The PDF's own font name. */
  font: string;
}

/** Replace a line (`from`) or add new text (`from` null). Empty text deletes. */
export interface TextEdit {
  page: number;
  from: RectPt | null;
  text: string;
  at: [number, number];
  /** Wrap width in points; 0 = no wrapping. */
  width: number;
  size: number;
  color: Rgb;
  family: Family;
  bold: boolean;
  italic: boolean;
  ascent: number | null;
}

export type Edit =
  | { op: "text"; edits: TextEdit[] }
  | { op: "reorder"; order: number[] }
  | { op: "delete"; pages: number[] }
  | { op: "keep"; pages: number[] }
  | { op: "rotate"; pages: number[]; degrees: number }
  | { op: "markup"; ops: Markup[] }
  | { op: "append"; others: string[] }
  | { op: "optimize" }
  | { op: "compress"; level: Level; target_mb?: number }
  | { op: "watermark"; text: string; size: number; color: Rgb; opacity: number; diagonal: boolean; bold: boolean; pages: number[] }
  | { op: "page_numbers"; style: NumberStyle; position: Position; start: number; skip_first: boolean; size: number }
  | { op: "crop"; margins: { top: number; right: number; bottom: number; left: number }; pages: number[] }
  | { op: "auto_crop"; pages: number[] }
  | { op: "header_footer"; top: [string, string, string]; bottom: [string, string, string]; size: number; skip_first: boolean }
  | { op: "remove_hidden" }
  | { op: "interleave"; backs: string; backs_reversed: boolean }
  | { op: "insert_blank"; at: number }
  | { op: "repair" }
  | { op: "ocr" }
  | { op: "office"; edit: OfficeEdit };

export type Level = "light" | "recommended" | "strong" | "smallest";
export type NumberStyle = "plain" | "page" | "of-total" | "page-of-total";
export type Position = "top-left" | "top-center" | "top-right" | "bottom-left" | "bottom-center" | "bottom-right";

/** A checked file made by a tool, waiting for "Save as". */
export interface Ready {
  token: string;
  name: string;
  mime: string;
  count: number;
  message: string | null;
}

export type ExportJob =
  | { tool: "protect"; password: string }
  | { tool: "pictures"; pages: number[]; dpi: number; format: "jpg" | "png" }
  | { tool: "extract_pictures" };

/** The error text for a PDF that needs a password to open. */
export const LOCKED = "This PDF is locked with a password.";

export interface EditOutcome {
  doc: DocInfo;
  message: string | null;
}

/** One editable thing in a Word or PowerPoint file. */
export interface Item {
  id: string;
  kind: "paragraph" | "cell" | "header" | "footer" | "note-text" | "slide" | "notes" | "image";
  text: string;
  slide: number | null;
  cell: [number, number, number] | null;
}

export interface Slide {
  index: number;
  part: string;
  title: string;
  notes: string;
}

export interface HelperStatus {
  available: boolean;
  termux_installed: boolean;
  permission: boolean;
  running: boolean;
  warm: boolean;
  wrong_token: boolean;
}

export const listDocuments = () => invoke<DocInfo[]>(cmd("list_documents"));
export const applyEdit = (id: string, edit: Edit) => invoke<EditOutcome>(cmd("apply_edit"), { id, edit });
export const office = (id: string, edit: OfficeEdit) => applyEdit(id, { op: "office", edit });
export const splitDocument = (id: string, ranges: [number, number][]) =>
  invoke<DocInfo[]>(cmd("split_document"), { id, ranges });
export const undo = (id: string) => invoke<DocInfo>(cmd("undo"), { id });
export const redo = (id: string) => invoke<DocInfo>(cmd("redo"), { id });
export const closeDocument = (id: string) => invoke<void>(cmd("close_document"), { id });
export const openUris = (uris: string[]) => invoke<DocInfo[]>(cmd("open_documents"), { uris });

/** A page preview as PNG bytes (PDF pages, or Word/PowerPoint preview pages). */
export const pdfTextLines = (id: string, page: number) => invoke<TextLine[]>(cmd("pdf_text_lines"), { id, page });
export const renderPage = (id: string, page: number, width: number) =>
  invoke<ArrayBuffer>(cmd("render_page"), { id, page, width: Math.round(width) });

export const officeItems = (id: string) => invoke<Item[]>(cmd("office_items"), { id });
export const officeSlides = (id: string) => invoke<Slide[]>(cmd("office_slides"), { id });
export const officePlaceholders = (id: string) => invoke<string[]>(cmd("office_placeholders"), { id });
export const officeImage = (id: string, item: string) => invoke<ArrayBuffer>(cmd("office_image"), { id, item });
export const officePreview = (id: string) => invoke<{ pages: number; sizes: PageSize[] }>(cmd("office_preview"), { id });
export const previewLineAt = (id: string, page: number, x: number, y: number) =>
  invoke<string | null>(cmd("preview_line_at"), { id, page, x, y });
export const officeToPdfDocument = (id: string) => invoke<DocInfo>(cmd("office_to_pdf_document"), { id });
export const pdfToWord = (id: string) => invoke<DocInfo>(cmd("pdf_to_word"), { id });

export const helperStatus = () => invoke<HelperStatus>(cmd("helper_status"));
export const openTermux = () => invoke<void>(cmd("open_termux"));
export const helperStart = () => invoke<{ running: boolean; asked_permission: boolean }>(cmd("helper_start"));
export const takeIncoming = () => invoke<string[]>(cmd("take_incoming"));
export const persistAccess = (uri: string) => invoke<boolean>(cmd("persist_access"), { uri });

/** Runs `cb` whenever files arrive by Share, Open with or drag-and-drop. */
export async function onIncoming(cb: () => void): Promise<() => void> {
  try {
    const l = await addPluginListener("doc-surgery", "incoming", cb);
    return () => l.unregister();
  } catch {
    return () => {}; // not on Android (desktop dev): nothing to listen to
  }
}

const PICTURES = ["jpg", "jpeg", "png"];
const OPENABLE = [{ name: "PDF, Word, PowerPoint, pictures", extensions: ["pdf", "docx", "pptx", ...PICTURES] }];

/** Opens the system file picker; returns the picked locations (may be empty). */
export async function pickDocuments(): Promise<string[]> {
  const picked = await pickFiles({ multiple: true, filters: OPENABLE });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

/** Picks one or more JPG or PNG pictures, in the order picked. */
export async function pickPictures(): Promise<string[]> {
  const picked = await pickFiles({ multiple: true, filters: [{ name: "Pictures", extensions: PICTURES }] });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

/** Picks one PNG or JPEG picture. */
export async function pickPicture(): Promise<string | null> {
  const picked = await pickFiles({ multiple: false, filters: [{ name: "Picture", extensions: PICTURES }] });
  return typeof picked === "string" ? picked : null;
}

async function saveTarget(id: string, ext: "doc" | "pdf" | "txt", filter: { name: string; extensions: string[] }) {
  const defaultPath = await invoke<string>(cmd("suggested_name"), { id, ext });
  return pickSaveTarget({ defaultPath, filters: [filter] });
}

const FILTERS: Record<DocKind, { name: string; extensions: string[] }> = {
  pdf: { name: "PDF", extensions: ["pdf"] },
  docx: { name: "Word document", extensions: ["docx"] },
  pptx: { name: "PowerPoint presentation", extensions: ["pptx"] },
};

/** Saves the document as a NEW file in its own format. False if cancelled. */
export async function saveDocument(doc: DocInfo): Promise<boolean> {
  const uri = await saveTarget(doc.id, "doc", FILTERS[doc.kind]);
  if (!uri) return false;
  await invoke<void>(cmd("export_document"), { id: doc.id, uri });
  return true;
}

/** Saves a Word/PowerPoint document as a NEW PDF (needs the helper). */
export async function saveAsPdf(doc: DocInfo): Promise<boolean> {
  const uri = await saveTarget(doc.id, "pdf", FILTERS.pdf);
  if (!uri) return false;
  await invoke<void>(cmd("export_office_pdf"), { id: doc.id, uri });
  return true;
}

/** Saves the document's text as a new .txt file. */
export async function saveText(id: string): Promise<boolean> {
  const uri = await saveTarget(id, "txt", { name: "Text", extensions: ["txt"] });
  if (!uri) return false;
  await invoke<void>(cmd("export_text"), { id, uri });
  return true;
}

// ---- tools that make new files ----

export const prepareExport = (id: string, job: ExportJob) => invoke<Ready>(cmd("prepare_export"), { id, job });
export const compressPictures = (uris: string[], level: Level) => invoke<Ready>(cmd("compress_pictures"), { uris, level });
export const openLocked = (uri: string, password: string) => invoke<DocInfo>(cmd("open_locked"), { uri, password });
export const convertToPdf = (uris: string[]) => invoke<DocInfo[]>(cmd("convert_to_pdf"), { uris });

const READY_TYPES: Record<string, string> = { pdf: "PDF", zip: "ZIP archive", jpg: "JPG picture", png: "PNG picture" };

/** Asks where to save a prepared file, then writes it. False if cancelled. */
export async function savePrepared(r: Ready): Promise<boolean> {
  const ext = r.name.split(".").pop() ?? "";
  const uri = await pickSaveTarget({ defaultPath: r.name, filters: [{ name: READY_TYPES[ext] ?? ext, extensions: [ext] }] });
  if (!uri) return false;
  await invoke<void>(cmd("save_prepared"), { token: r.token, uri });
  return true;
}

/** Files the helper can turn into PDFs. */
export const CONVERTIBLE = ["doc", "docx", "odt", "rtf", "txt", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "odg", "html", "htm"];

/** Picks files of the given extensions. */
export async function pickFilesOf(name: string, extensions: string[], multiple = true): Promise<string[]> {
  const picked = await pickFiles({ multiple, filters: [{ name, extensions }] });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

// ---- Send to Claude ----

export interface ClaudeOptions { text: boolean; pdf: boolean; pictures: boolean; max_mb: number; picture_edge?: number; png?: boolean }
export interface PackFile { name: string; mime: string; bytes: number; what: string; kind: "text" | "pdf" | "picture" }
export interface ClaudePack { token: string; files: PackFile[]; notes: string[]; total: number }
export interface SavedFolder { folder: string; parent: string; count: number }

export const prepareForClaude = (id: string, options: ClaudeOptions) => invoke<ClaudePack>(cmd("prepare_for_claude"), { id, options });
/** Where the files go: straight into that app, or the share sheet (null). */
export type AiTarget = "claude" | "gemini";
/** Shares the files (`only`: just these). With a target, that app opens
 *  straight away (the share sheet when it is not installed); `ask` goes in
 *  the message and on the clipboard. True when the app opened directly. */
export const shareForClaude = (token: string, only?: string[], target?: AiTarget | null, ask?: string) =>
  invoke<boolean>(cmd("share_for_claude"), { token, only: only ?? null, target: target ?? null, ask: ask || null });
/** A place a word was found: the page and a box per hit (page points). */
export interface Hit { page: number; rects: [number, number, number, number][] }
/** A detail a file carries that nobody sees on the page. */
export interface HiddenDetail { label: string; value: string }
export const hiddenInfo = (id: string) => invoke<HiddenDetail[]>(cmd("hidden_info"), { id });
/** Where a file's size is (bytes as stored). */
export interface SizeReport {
  contents: { total: number; pictures: number; media: number; fonts: number; attachments: number; other: number };
  largest: { kind: "picture" | "video and sound" | "font" | "attached file"; label: string; size: number; pages: number[] }[];
}
export const sizeReport = (id: string) => invoke<SizeReport>(cmd("size_report"), { id });
export interface HandoutOptions { per_sheet: 1 | 2 | 3 | 4 | 6 | 9; lines: boolean; paper: "a4" | "letter"; frame: boolean }
/** Slides or pages several to a sheet, as a new PDF document. */
export const makeHandouts = (id: string, options: HandoutOptions) => invoke<DocInfo>(cmd("make_handouts"), { id, options });
export const searchPdf = (id: string, needle: string) => invoke<Hit[]>(cmd("search_pdf"), { id, needle });
export const saveForClaude = (token: string, folder: string, choose: boolean, only?: string[]) =>
  invoke<SavedFolder>(cmd("save_for_claude"), { token, folder, choose, only: only ?? null });
export const copyForClaude = (token: string, name: string) => invoke<number>(cmd("copy_for_claude"), { token, name });
