// Typed wrappers for the doc-surgery Tauri plugin. Page numbers are 0-based.
import { invoke } from "@tauri-apps/api/core";

const cmd = (name: string) => `plugin:doc-surgery|${name}`;

export interface EngineInfo {
  engine: string;
  features: string[];
  milestone: string;
}

export const engineInfo = () => invoke<EngineInfo>(cmd("engine_info"));
export const pdfPageCount = (path: string) => invoke<number>(cmd("pdf_page_count"), { path });
export const pdfMerge = (inputs: string[], outDir: string) =>
  invoke<string>(cmd("pdf_merge"), { inputs, outDir });
export const pdfSelect = (input: string, pages: number[]) =>
  invoke<string>(cmd("pdf_select"), { input, pages });
export const pdfReorder = (input: string, order: number[]) =>
  invoke<string>(cmd("pdf_reorder"), { input, order });
export const pdfDelete = (input: string, pages: number[]) =>
  invoke<string>(cmd("pdf_delete"), { input, pages });
export const pdfSplit = (input: string, ranges: [number, number][]) =>
  invoke<string[]>(cmd("pdf_split"), { input, ranges });
