// Page preview cache. Keys include the document version, so an edit, undo
// or redo shows the new pages at once, and old images are freed.
import { useEffect, useState } from "react";
import { renderPage } from "./commands";

const cache = new Map<string, Promise<string>>();
const MAX_ENTRIES = 120;

function key(id: string, version: number, page: number, width: number) {
  return `${id}:${version}:${page}:${width}`;
}

/** Widths are rounded up to steps so small layout changes reuse previews. */
export function previewWidth(cssWidth: number): number {
  const px = cssWidth * (window.devicePixelRatio || 1);
  return Math.min(3000, Math.max(64, Math.ceil(px / 128) * 128));
}

export function loadPreview(id: string, version: number, page: number, width: number): Promise<string> {
  const k = key(id, version, page, width);
  let hit = cache.get(k);
  if (!hit) {
    hit = renderPage(id, page, width).then((buf) =>
      URL.createObjectURL(new Blob([buf], { type: "image/png" })),
    );
    hit.catch(() => cache.delete(k));
    cache.set(k, hit);
    trim();
  }
  return hit;
}

/** Frees every preview of a document except its current version. */
export function forgetOldVersions(id: string, version: number) {
  for (const [k, p] of cache) {
    const [kid, kver] = k.split(":");
    if (kid === id && Number(kver) !== version) {
      cache.delete(k);
      p.then((url) => URL.revokeObjectURL(url)).catch(() => {});
    }
  }
}

function trim() {
  while (cache.size > MAX_ENTRIES) {
    const [oldest, p] = cache.entries().next().value as [string, Promise<string>];
    cache.delete(oldest);
    p.then((url) => URL.revokeObjectURL(url)).catch(() => {});
  }
}

/** React hook: the preview URL once it is ready, or null while loading. */
export function usePreview(
  id: string,
  version: number,
  page: number,
  width: number,
  enabled = true,
): { url: string | null; error: string | null } {
  const [state, setState] = useState<{ url: string | null; error: string | null }>({
    url: null,
    error: null,
  });
  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    setState({ url: null, error: null });
    loadPreview(id, version, page, width)
      .then((url) => alive && setState({ url, error: null }))
      .catch((e) => alive && setState({ url: null, error: String(e) }));
    return () => {
      alive = false;
    };
  }, [id, version, page, width, enabled]);
  return state;
}
