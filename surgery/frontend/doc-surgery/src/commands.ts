// Typed wrappers for the doc-surgery Tauri plugin. Page numbers are 0-based.
// Page coordinates are points (1/72 inch) with the origin at the top left of
// the page as shown.
import { invoke } from "@tauri-apps/api/core";
import { open as pickFiles, save as pickSaveTarget } from "@tauri-apps/plugin-dialog";

const cmd = (name: string) => `plugin:doc-surgery|${name}`;

export interface PageSize {
  width: number;
  height: number;
}

export interface DocInfo {
  id: string;
  name: string;
  pages: number;
  sizes: PageSize[];
  /** Changes on every edit, undo and redo. */
  version: number;
  can_undo: boolean;
  can_redo: boolean;
}

export type Rgb = [number, number, number];
export type RectPt = [number, number, number, number];

export type Markup =
  | { kind: "ink"; page: number; strokes: [number, number][][]; color: Rgb; width: number }
  | { kind: "highlight"; page: number; rects: RectPt[]; color: Rgb }
  | { kind: "note"; page: number; at: [number, number]; text: string }
  | { kind: "redact"; page: number; rects: RectPt[] };

export type Edit =
  | { op: "reorder"; order: number[] }
  | { op: "delete"; pages: number[] }
  | { op: "keep"; pages: number[] }
  | { op: "rotate"; pages: number[]; degrees: number }
  | { op: "markup"; ops: Markup[] }
  | { op: "append"; others: string[] }
  | { op: "optimize" }
  | { op: "ocr" };

export interface EditOutcome {
  doc: DocInfo;
  message: string | null;
}

export interface EngineInfo {
  engine: string;
  features: string[];
  milestone: string;
}

export const engineInfo = () => invoke<EngineInfo>(cmd("engine_info"));
export const listDocuments = () => invoke<DocInfo[]>(cmd("list_documents"));
export const applyEdit = (id: string, edit: Edit) =>
  invoke<EditOutcome>(cmd("apply_edit"), { id, edit });
export const splitDocument = (id: string, ranges: [number, number][]) =>
  invoke<DocInfo[]>(cmd("split_document"), { id, ranges });
export const undo = (id: string) => invoke<DocInfo>(cmd("undo"), { id });
export const redo = (id: string) => invoke<DocInfo>(cmd("redo"), { id });
export const closeDocument = (id: string) => invoke<void>(cmd("close_document"), { id });

/** A page preview as PNG bytes. */
export const renderPage = (id: string, page: number, width: number) =>
  invoke<ArrayBuffer>(cmd("render_page"), { id, page, width: Math.round(width) });

/** Opens the system file picker and copies the chosen PDFs into the app. */
export async function openPdfs(): Promise<DocInfo[]> {
  const picked = await pickFiles({
    multiple: true,
    filters: [{ name: "PDF", extensions: ["pdf"] }],
  });
  if (!picked) return [];
  const uris = Array.isArray(picked) ? picked : [picked];
  if (uris.length === 0) return [];
  return invoke<DocInfo[]>(cmd("open_documents"), { uris });
}

/**
 * Asks where to save (always a NEW file) and writes the document there.
 * Returns false when the user cancelled.
 */
export async function savePdf(id: string): Promise<boolean> {
  const defaultPath = await invoke<string>(cmd("suggested_name"), { id, ext: "pdf" });
  const uri = await pickSaveTarget({
    defaultPath,
    filters: [{ name: "PDF", extensions: ["pdf"] }],
  });
  if (!uri) return false;
  await invoke<void>(cmd("export_document"), { id, uri });
  return true;
}

/** Saves the document's text as a new .txt file. */
export async function saveText(id: string): Promise<boolean> {
  const defaultPath = await invoke<string>(cmd("suggested_name"), { id, ext: "txt" });
  const uri = await pickSaveTarget({
    defaultPath,
    filters: [{ name: "Text", extensions: ["txt"] }],
  });
  if (!uri) return false;
  await invoke<void>(cmd("export_text"), { id, uri });
  return true;
}
