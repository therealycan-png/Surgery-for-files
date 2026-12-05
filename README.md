# Surgery for Files

An Android app for the OnePlus Pad 3 that adds offline PDF, Word (DOCX) and
PowerPoint (PPTX) surgery to [ArtCraft](https://github.com/storytold/artcraft).

- **Offline.** Documents never leave the tablet. Analytics and session
  recording from upstream are removed.
- **Non-destructive.** Every save is a new copy, checked before it is kept.
  The original file is never written.
- **Upstream-friendly.** ArtCraft is a pinned submodule. Our changes to it are
  a few small patches, so updates are a pin bump plus a patch check.

See [docs/PLAN.md](docs/PLAN.md) for every design decision and
[docs/SETUP.md](docs/SETUP.md) for the one-time setup.

## Status

Everything in the plan is built. It has been tested here (engine tests,
real LibreOffice round trips, the UI in a browser at tablet size, APK
checks) but not yet on a tablet. See docs/PLAN.md for the list.

| Part                               | What it does                                                         |
|------------------------------------|----------------------------------------------------------------------|
| PDF pages                          | merge, split, reorder, turn, delete, keep, add pages                 |
| PDF text boxes                     | tap any line to edit it in place: text, size, font, bold, italic, colour; drag to move, drag the edge to wrap; tap empty space to add text; one Undo per change |
| PDF markup                         | stylus pen, highlighter, notes, true redaction, palm ignored         |
| PDF tools                          | OCR (make searchable), text out, editable Word copy, repair          |
| Tools grid                         | every tool by category on the home screen and under Tools, iLovePDF style (map: docs/TOOLS.md) |
| Compress                           | PDF, Word, PowerPoint, JPG and PNG: aim for a size ("at most 30 MB") or pick Light (lossless), Recommended, Strong, Smallest; every kind of picture, screenshots kept sharp; shows "121 MB → 29 MB" and what is still inside |
| Send to Claude                     | photos of every slide or page exactly as they look (handwriting and equations kept), the text as Markdown (slides with notes, tables as tables), the pages as PDF parts under a size; share to Claude or any app (in groups of 20), save to a folder for an existing chat, or copy the text |
| PowerPoint / Word to JPG          | every slide or page as a JPG or PNG (1568, 1920 or 3840 px), handwriting kept; share to any app or save for the gallery (needs the helper) |
| Stamp and sign                     | watermark, page numbers, crop, blank and duplicate pages, drawn signature |
| Security                           | protect with a password (AES-256 copy), unlock a locked PDF          |
| Convert                            | PDF to JPG/PNG, extract pictures; Excel, ODF, RTF, text, HTML, old Office to PDF (helper) |
| Pictures                           | JPG/PNG open as PDF pages; stitch photos and screenshots into one PDF, with other PDFs too |
| Word                               | edit any paragraph/cell/header/footer, find & replace, templates, table rows, pictures |
| PowerPoint                         | reorder/delete slides, speaker notes, find & replace, templates, pictures |
| Page helper (Termux, optional)     | real pages of Word/PowerPoint, tap a line to edit, save as PDF, open as PDF |
| Android                            | file picker, Share, Open with, drag from split screen, recent files  |
| Safety                             | originals never written; every result checked; crash-safe undo       |
| Upstream sync                      | quarterly workflow + script; ArtCraft phase-2 build checked in CI    |

## Layout

```
upstream/            ArtCraft, pinned to a release tag (never edited)
surgery/app/         the Android app (React UI + src-tauri)
surgery/termux-helper/  optional LibreOffice helper for Termux
surgery/crates/      doc_core engine and the Tauri plugin
surgery/frontend/    shared Document Surgery React workspace
surgery/artcraft-android/  phase 2: ArtCraft's Android project and identity
surgery/patches/     the only changes made to ArtCraft files
surgery/scripts/     assemble, sync, Android toolchain env
```

## Build locally

```bash
(cd surgery && cargo test -p doc_core)  # engine tests, Linux, about a minute

# The Android app (needs the Android SDK/NDK, see surgery/scripts/android-env.sh)
source surgery/scripts/android-env.sh
(cd surgery/app && npm ci && npm run tauri -- android build --apk --target aarch64)

# Phase 2: ArtCraft with our patches
git submodule update --init
surgery/scripts/assemble.sh             # build/artcraft = upstream + patches + ours
```

The full APK build is in `.github/workflows/android.yml`.

## Licence

AGPL-3.0-or-later, because the app links MuPDF. ArtCraft keeps its own MIT
or Apache-2.0 licence. See [NOTICE](NOTICE).
