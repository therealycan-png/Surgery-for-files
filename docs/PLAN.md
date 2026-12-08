# Surgery for Files: Plan

One Android app for the OnePlus Pad 3. It is ArtCraft (storytold/artcraft) with
offline PDF, DOCX and PPTX surgery added. This file records every decision made
during the planning interview and the optimizations added afterwards.

## Decisions

| Area | Decision |
|---|---|
| Upstream | `storytold/artcraft`. Sync to release tags only (`artcraft-v*`). Pinned at `artcraft-v0.41.1`. |
| Runtime | Native Android APK, built from ArtCraft's Tauri 2 + React app. arm64-v8a only. Built in GitHub Actions, never on the tablet. |
| Phase 1 | A slim app (`surgery/app`): the document engine and its UI only. ArtCraft's AI code is not compiled into the APK until phase 2; CI keeps the full ArtCraft Android build compiling so phase 2 is a switch. |
| PDF engine | MuPDF through the `mupdf` Rust crate. This makes the whole project AGPL-3.0. The repo is public, which satisfies the AGPL. |
| DOCX / PPTX editing | Rust inside the APK. Edits the OOXML parts directly. Untouched parts are copied byte for byte. No Python in the APK. |
| Page rendering and Office to PDF | LibreOffice in an optional Termux helper, kept warm while you work and stopped after idle time. |
| Editing model | Full on-canvas editing for Word pages and slides. Typing shows at once; the changed page re-renders behind it. Falls back to a variables panel when the helper is not running. |
| OCR | Offline, in the app, English. Equation OCR dropped (Tesseract's equation pack only runs on its legacy engine and gives poor results). |
| File access | Android Storage Access Framework picker. Pinned folders. No "All files access". |
| Save policy | Every save is a new copy next to the original, e.g. `report (edited 2026-11-29 14.05).pdf`. The original is never written. |
| Verification | Every output is written to a temp file, reopened and checked, then saved. A failed check blocks the save. |
| Recovery | Every change goes to an operation journal in app storage. A crash or an Android kill restores the session with its undo history. |
| Input | Pen draws, finger pans and zooms, palm ignored. Floating toolbar, right-handed defaults. Customisable shortcuts with standard defaults. |
| Entry points | Share / Open with, recent files home, batch queue, drag from split screen. |
| Word output | Clean edits, not tracked changes. |
| Templates | Canva-style: every text box, placeholder, image and table cell is editable on the canvas. |
| Fonts | Free metric-compatible fonts (Carlito, Caladea, Liberation) plus a Fonts folder for your own font files. |
| Sync | Every 3 months and on demand. Failures open a GitHub issue and start a Claude Code fix on a separate branch. Nothing merges by itself. |
| Release | Green builds become draft GitHub Releases. You publish. Obtainium on the Pad installs. |
| Signing key | GitHub Actions secret, with a backup in a private Google Drive folder that you keep. |
| Tests | Generated fixtures in the repo. An optional private set of real documents stays on the Pad and is never uploaded. |

## Optimizations added under proxy

1. **Upstream as a pinned submodule plus a patch series, not a merged fork.**
   `upstream/` is a git submodule pinned to a release tag. Our changes to
   upstream files live in `surgery/patches/` as a few small patches. A sync
   moves the pin and re-applies the patches. The repo stays small, our history
   never mixes with upstream history, and a conflict is a single patch that
   fails to apply.
2. **Native Termux LibreOffice.** Termux's `x11-repo` packages LibreOffice
   directly, so the helper needs no proot Debian. That saves about 1 GB and
   starts faster.
3. **One render path.** LibreOffice renders only the changed page to PDF.
   MuPDF draws it and reports text geometry for tap targets. The PDF viewer and
   the Word / slide canvas share one engine and one cache. LibreOffice never
   saves the document; `doc_core` makes every edit, which avoids LibreOffice
   round-trip losses.
4. **Lean MuPDF.** Built with only the `tesseract`, `docx-output` and `img`
   features. Bundled OCR uses Tesseract's fast English model, roughly 3x faster
   on the tablet than the best model.
5. **Tablet tuning.** Tile rendering with a low-resolution first pass. A page
   cache capped by available memory. Thumbnails cached on disk by file hash.
   Batch workers sized to performance cores and slowed when Android reports
   thermal pressure. Long jobs run in a foreground service.
6. **Fast, safe Office saves.** Untouched ZIP entries are raw-copied without
   recompression, so saves are fast and the check is a hash comparison.
7. **Slim phase 1 APK.** Measured: MuPDF is at most 23 MB of the 89 MB native
   library that the full ArtCraft build produced. The other ~66 MB is AI
   code phase 1 never runs (an AV1 video encoder, a second TLS stack for
   browser emulation, the provider clients). Phase 1 therefore ships
   `surgery/app`, a small Tauri app with only `doc_core`, the plugin and an
   offline React UI. Its CSP allows only its own bundled files. Release
   profile: size-optimised, with the document engine and MuPDF kept at full
   speed. The full ArtCraft build still runs in CI (type-check for Android)
   so phase 2 is one switch, not a port.
   Result: the APK went from 96 MB to 12 MB. The C++ runtime is linked
   statically into the one native library (about 1 MB) instead of shipping
   the NDK's 9 MB `libc++_shared.so`.
8. **Fast CI.** arm64 only for release. Rust, Gradle and C caches. Host tests of
   `doc_core` run first, so a broken change fails in minutes, not after a full
   Android build.
9. **Privacy.** Upstream's `index.html` loads Google Analytics and Microsoft
   Clarity (session recording, which would capture what is on screen) plus
   remote Google Fonts. Patch 0002 removes all three and leaves harmless
   stubs, so documents stay private and the app works offline. CI fails if
   they ever come back.
10. **Own Android identity.** Package id `app.surgeryforfiles`, name "Surgery
    for Files". It can never clash with an official ArtCraft Android app.
    Set by `surgery/android/tauri.android.conf.json`, which Tauri merges only
    on Android, so it needs no patch.
11. **Lockfile stays out of patches.** Cargo adds our crates to `Cargo.lock`
    by itself, so upstream lockfile changes can never cause a sync conflict.

## Patches to upstream (M0)

| Patch                            | What it changes                                          |
|----------------------------------|----------------------------------------------------------|
| 0001-docs-tab                    | adds the Document Surgery tab; default on Android        |
| 0002-no-trackers-offline         | removes analytics, session recording and remote fonts    |
| 0003-android-windows             | mobile main window; pop-up sign-in windows say "not yet" |
| 0004-register-doc-surgery        | registers the plugin and its permission                  |

## Layout

```
upstream/                         ArtCraft, git submodule, pinned to a release tag
surgery/
  app/                            the phase-1 Android app (React UI + src-tauri/)
  crates/doc_core/                pure Rust engine: MuPDF, OOXML, safe save, journal
  crates/tauri-plugin-doc-surgery Tauri commands + Android (Kotlin) pieces
  frontend/doc-surgery/           shared React workspace (used by app/ and by ArtCraft)
  artcraft-android/               phase 2: ArtCraft's Android project and identity
  termux-helper/                  installer and warm LibreOffice service
  patches/                        the small set of changes to upstream files
  scripts/                        assemble.sh, sync-upstream.sh
.github/workflows/                build, sync, Claude fix
docs/                             this plan and setup guides
```

`surgery/app` builds on its own. `surgery/scripts/assemble.sh` builds the
phase-2 work tree at `build/artcraft` from the pinned upstream tag, applies the
patches and copies our code in. The submodule itself stays clean.

## Milestones

- **M0** Repo setup, upstream pin, assemble and sync scripts, `doc_core`
  foundations, ArtCraft shell on Android, CI, signing, draft releases.
- **M1** PDF: merge, split, reorder, delete, stylus markup, signatures, true
  redaction, OCR, compression, text and image extraction. No Termux needed.
- **M2** Termux helper, Word find and replace across formatting, templates,
  tables, on-canvas Word editing, Word to PDF.
- **M3** PPTX: merge decks, extract slides, bulk text and image swaps, speaker
  notes, on-canvas slide editing, PPTX to PDF.
- **M4** Batch queue polish, split-screen drag, PDF to Office conversion.
- **Phase 2** ArtCraft's AI features on Android.

## Risks

1. **Termux setup.** Termux must come from F-Droid or GitHub, not the Play
   Store. `allow-external-apps = true` must be set once in `termux.properties`.
2. **On-canvas Word editing has limits.** Text, images, table cells and basic
   formatting. Anything unsupported is reported in the UI, never faked.
3. **Upstream may drop Tauri.** Its rules prefer Rust-only apps. `doc_core`
   would be unaffected; the React UI would need porting.
4. **Split-screen drag** needs a Kotlin bridge. If it is not smooth it is
   dropped and reported.
5. **Claude fix** needs an `ANTHROPIC_API_KEY` secret or the Claude GitHub App,
   and each attempt costs tokens.
6. **Build time.** About 20 to 40 minutes per Android build. Free on a public
   repo.
7. **AGPL.** This project cannot be contributed back to ArtCraft upstream.


## Build log and decisions after the plan

- **M0–M1** done: engine, safe saves, workspace with crash-safe undo, PDF
  pages and markup, true redaction, OCR, optimize, slim APK (12–18 MB).
- **M2/M3** done in Rust inside the APK (no Python): Word and PowerPoint
  editing on the file's XML with untouched parts kept byte for byte.
- **Merging two PowerPoint decks is not offered.** Copying slides with
  their layouts, masters, themes and media between decks cannot be made
  safe enough. "Open as PDF" + "Add PDF pages" combines decks reliably.
- **Termux's LibreOffice has no Python UNO** (built with --disable-python),
  so the helper keeps one listening LibreOffice running and hands each
  conversion to it, instead of the UNO server first planned.
- **On-canvas editing** for Word and PowerPoint: the helper draws the real
  pages; tapping a line finds that text and opens it for editing. Text
  changes go through the Rust engine, never through LibreOffice saving the
  file.
- **Equation OCR dropped** (Tesseract's equation model only runs on its old
  engine and gives poor results). Arabic and other languages can be added.
- **M1b** done: Share, Open with, drag from split screen, recent files.
- **M4** done: PDF to editable Word, batch queue, shortcut editor.
- **Not yet verified on the tablet**: everything Android-specific (file
  picker, Share, drag-in, stylus, Termux start). No emulator was available
  in the build machine; GitHub runners can host one for a CI smoke test.
- **Pictures (1.1.0)**: JPG and PNG open as one-page PDFs (A4 wide, height
  follows the picture, phone rotation applied, JPG data copied without
  re-compressing) and stitch with each other and with PDFs. Sharing several
  photos to the app stitches them into one PDF. Pictures come in through
  Share and the picker only, not "Open with", so the app never offers itself
  as a photo viewer. HEIC and WebP are not supported (MuPDF cannot read them).
- **PDF text boxes (1.2.0)**: the Text tool outlines every line on a page;
  tap one to edit it in place (text, size, font, bold, italic, colour), drag
  its grip to move it, drag its edge to wrap it, or tap empty space to add
  text. The old letters are removed (background, pictures and lines stay)
  and the new text is drawn in the nearest standard font (Helvetica, Times
  or Courier). The check proves every other word on the page is unchanged
  and the new text reads back exactly. Limits: the PDF's own embedded fonts
  are usually partial copies, so edited lines use the nearest standard font;
  a line with mixed styles takes the style of its first letter; letters
  outside Western European (for example ₱) are refused with a clear
  message; edited text is read last when the page's text is copied.
- **Tools (1.3.0)**: an "I love PDF"-style tools grid, designed as a
  recursive mind map (docs/TOOLS.md: category, tool, then Input / Options /
  Engine / Check / Output for every tool). New: compress (PDF, Word,
  PowerPoint and pictures; Light, Recommended, Strong), watermark, page
  numbers, crop, insert blank page, duplicate page, split every N pages or
  by ranges, repair, protect (AES-256, saved as a copy), unlock, PDF to
  JPG/PNG, extract pictures, sign (drawn once, kept on the tablet), Excel /
  OpenDocument / RTF / text / web pages / old Office to PDF through the
  helper, and batch compress / watermark / page numbers. Each result is
  checked like the others: stamped text reads back and every other word
  stays in place; crops give the asked size; protected copies need the
  password and open with it; pictures decode at the right size; compressed
  pages look the same at a small size. Phone photos keep their turn when
  compressed (the turn is drawn into the pixels); mirrored photos, and
  turned photos inside Word, PowerPoint or PDFs, are left as they are.
  Not built: PDF to PowerPoint, PDF to Excel and PDF/A (reasons in
  docs/TOOLS.md).
- **Compression that reaches the size (1.3.1)**: 1.3.0 made a 100+ MB file
  only 1% smaller because it skipped most kinds of pictures. Now every PDF
  picture is read the way a viewer draws it (JPEG 2000, CMYK print photos,
  palettes, 16-bit), photo PNGs/TIFFs/BMPs inside Word and PowerPoint become
  JPEGs (links and content types follow the rename), and a measured
  photo-or-not test keeps screenshots and diagrams lossless so text never
  smudges. New: a Smallest level, "aim for a size" (tries Recommended,
  Strong, Smallest in turn), and a note of what is still inside (pictures,
  video and sound, fonts, attached files) so a file that cannot shrink says
  why. Test: a 121 MB, 30-page photo PDF reached 3.7 MB in 7 s on a laptop.
- **Send to Claude (1.4.0)**: when a file can't be made small enough, or is a
  PowerPoint, it becomes files any Claude chat reads well: the text as
  Markdown (slides with titles, tables and speaker notes; Word with tables,
  headers and footers), the pages as PDF parts of at most 90 pages under a
  chosen size, and optional page pictures. They go out through the share
  sheet, are saved into a remembered folder (to attach from an existing
  chat), or are copied as text. Compress offers it when a size can't be
  reached.
- **Handwriting kept, photos first (1.4.1)**: a real annotated lecture deck
  came out of 1.4.0 as text with "Ink 1" and "Object 3" where the
  handwriting and equations were. LibreOffice drops PowerPoint/Word pen
  strokes; now each stroke's own picture is put in its place before the
  helper draws the file, which fixes slide photos, PDFs, previews and Save
  as PDF. Send to Claude now makes photos of every slide by default for
  slides, the text points to the photo that shows each slide's handwriting
  and equations, and over 20 files can be shared one group per message.
- **PowerPoint / Word to JPG or PNG (1.4.2)**: a tool of its own under
  "Convert from Word / PowerPoint": every slide or page as a picture with
  handwriting kept, three sizes, shared to any app or saved as separate
  files for the gallery. Photos of PDF pages in Send to Claude now include
  the PDF's own annotations (highlights, pen, notes).
- **Helper starts by itself (1.4.3)**: "Make the pictures" and "Make the
  files" start the helper in Termux when it is not running (up to 40 s)
  instead of failing with "tap Start helper". MuPDF 1.27's own Office
  reader was tried as a no-helper way to draw slides: it turns slides into
  flowing text with no layout, so it is not used.
- **Helper setup in the app (1.4.4)**: the helper card always shows the
  three set-up steps with a Copy button for the install line and an Open
  Termux button, and a failed start explains Termux's "allow-external-apps"
  message (it means the installer has not been run yet).
- **Why the helper did not start (1.4.5)**: the app now gives Termux a
  PendingIntent with the start command, so when the helper stops or cannot
  run, Termux sends back its error and output and the app shows them
  instead of waiting 40 s and guessing.
- **Helper start fix (1.4.6)**: Termux ran the helper's
  `#!/usr/bin/env python3` line as plain `env`, which failed with "No such
  file or directory". The app now starts Termux's `python3` with the script
  as its argument, so existing installs work without reinstalling. The
  installer also points the script's first line at Termux's Python, and the
  helper looks for LibreOffice in Termux's own folders as well as on PATH.
- **Batches and leaving files out (1.4.7)**: "Ready for Claude" now opens
  with the batches at the top (10 or 20 files each, remembered), each with
  Share and Save (a batch saves to its own folder, "… (2 of 3)"), a tick on
  the ones done and a primary "Share batch N of M" for the next. Files can
  be ticked and left out of the set (and put back); batches regroup.
  PowerPoint slides can be ticked and deleted (or kept) together, then
  applied, like PDF pages in the page grid.
- **Learned from JellyKit and Acrobat (1.5.0)**: select pages by typing
  or Odd / Even; Find, highlight, redact; Front & back scans; auto-crop;
  Send to Claude or Gemini with batch messages and a study ask. Details in
  docs/TOOLS.md.
- **1.5.1**: Handouts (1 to 9 a sheet, note lines), Header & footer,
  Remove hidden info (PDF, Word, PowerPoint), Why is it big. Details in
  docs/TOOLS.md.
