# Tools: recursive mind map

Every "I love PDF / I love PPT / I love Word" job, offline on the tablet.
The map is recursive: each branch splits until it reaches a tool, and every
tool splits the same way (the leaf template below). A tool is only built
when every one of its leaves can be done well. If a leaf cannot (for
example, a check that would prove the result is good), the tool is marked
**not built** with the reason, instead of shipping a poor result.

Status: ✅ built · 🆕 built in the tools round (1.3.0, compression reworked in 1.3.1, Send to Claude in 1.4.0) · ⛔ not built (reason given)

```mermaid
mindmap
  root((Surgery for Files))
    Organize
      Merge PDFs and pictures ✅
      Split ✅🆕
        Split before a page ✅
        Every N pages 🆕
        Page ranges 🆕
      Remove / keep / reorder / rotate ✅
      Insert blank page 🆕
      Duplicate page 🆕
      Photos to one PDF ✅
      Front & back scans 🆕 1.5.0
      Select by typing 2-4, 9 / Odd / Even 🆕 1.5.0
    Optimize
      Compress 🆕
        PDF: Light / Recommended / Strong
      Why is it big 🆕 1.5.1
        Word and PowerPoint: pictures inside
        JPG and PNG pictures
      Repair PDF 🆕
      Make searchable OCR ✅
    Convert to PDF
      JPG and PNG ✅
      Word and PowerPoint ✅ helper
      Excel, ODF, RTF, TXT, HTML, old Office 🆕 helper
    Convert from Word / PowerPoint
      PowerPoint / Word to JPG or PNG 🆕 helper, handwriting kept
    Convert from PDF
      Word ✅
      JPG / PNG pages 🆕
      Extract pictures 🆕
      Text ✅
      PowerPoint ⛔
      Excel ⛔
      PDF/A ⛔
    Edit
      Edit text in place ✅
      Pen, highlight, note ✅
      Sign 🆕
      Watermark 🆕
      Page numbers 🆕
      Header & footer 🆕 1.5.1
      Crop 🆕
        Find the empty edges by itself 🆕 1.5.0
      Find, highlight, redact every hit 🆕 1.5.0
    Security
      Protect with password 🆕
      Unlock 🆕
      Redact ✅
      Remove hidden info 🆕 1.5.1
    Word and PowerPoint
      Edit any text, find and replace, templates ✅
      Slides, notes, pictures, table rows ✅
      Compress 🆕
    Batch
      One change on many files ✅
      Compress, watermark, page numbers 🆕
    Study and share
      Handouts 🆕 1.5.1
        1, 2, 3, 4, 6 or 9 a sheet, lines for notes with 1 to 3
      Send to Claude or Gemini 🆕
        Batches of 20 (Claude) or 10 (Gemini), a message per batch
        Ask: summary, study guide, flashcards, quiz, mind map
        Photos of every slide or page, handwriting kept
        Text as Markdown
        PDF parts under a size
```

## The leaf template (applied to every tool)

```
Tool
├── Input     which files, how many, picked / shared / already open
├── Options   the few choices that matter, with a safe default
├── Engine    the one doc_core function that does it
├── Check     how the result is proven good before it is kept
└── Output    new tab (undoable) or a saved file; the original is never written
```

## Expanded branches

### Share › Send to Claude

New in 1.4.0. For a file that is still too big, or a PowerPoint Claude
should read slide by slide: it makes files that any Claude chat (the Claude
app, Claude Code, Cowork) reads well, and sends them three ways.

```
Send to Claude
├── Options
│   ├── Photos         every slide or page as a JPG, exactly as it looks
│   │                  (handwriting, equations, drawings); on by default for
│   │                  slides; Word and PowerPoint need the helper. Without
│   │                  it, slides get no photos (pictures cut out of their
│   │                  slides are not useful) and the helper card shows
│   ├── The text       on by default; small, searchable, quotable
│   ├── One PDF        on by default except for slides; helper for Office
│   └── Largest file   25 MB by default
├── Engine (doc_core::claude::make)
│   ├── Text      one Markdown file: "## Page N" for PDFs; for slides the
│   │             title, text, tables as tables, picture names and the
│   │             speaker notes; for Word the paragraphs, tables, picture
│   │             names, headers and footers. Over 200,000 characters it is
│   │             cut at paragraph breaks into "text part k of n". Plain
│   │             shape names ("Picture 4", "Object 3", "Ink 1") are not
│   │             passed off as descriptions: the slide says "Only in the
│   │             photo of this slide (… slide 05.jpg): handwriting, and 3
│   │             pictures or equations with no description".
│   ├── PDF       equal parts of at most 90 pages ("part 1 of 3 (pages
│   │             1-67)"); a part over the size is compressed toward it
│   │             (compress::to_size), then halved until each part fits
│   └── Photos    JPEG at 1568 px on the long edge, named by page or slide
├── Check    every PDF part opens and its pages match the source pages in
│            order; every file is under the size; the original is untouched
└── Output   a list "send them in this order", then
    ├── Batches           (1.4.7) at the top when there are more files than
    │                     one message takes: 10 or 20 per batch
    │                     (remembered); each batch has Share and Save (its
    │                     own folder, "… (2 of 3)") and gets a tick when
    │                     done; the main button is "Share batch N of M"
    ├── Leave out         tick files in the list and leave them out of the
    │                     set (Put them back undoes it); batches regroup
    ├── Share…            the Android share sheet: Claude or any app
    ├── Save to a folder  a new folder inside a folder you pick once
    │                     (remembered); in any chat, new or old, tap + and
    │                     pick the files
    └── Copy              the text of a Markdown file, to paste in any chat
```

Offered by Compress when "aim for a size" cannot reach the size.

Handwriting (1.4.1): PowerPoint and Word keep pen strokes as InkML inside
`mc:AlternateContent`, with a picture of the strokes as the Fallback.
LibreOffice takes the Choice and drops the strokes (tested with 24.2: 0
strokes drawn, with or without the Fallback). Before any file goes to the
helper, a copy gets each Fallback picture in the strokes' place
(`ooxml::ink::drawable`), so slide photos, PDFs, previews and Save as PDF
show the handwriting. Strokes with no picture in the file are counted and
reported. The user's file is never changed.

### Convert from Word / PowerPoint › to JPG / PNG

New in 1.4.2. Every slide or page as a picture, drawn by the helper (with
handwriting put back first, see Send to Claude), at 1568 px (what Claude
reads), 1920 px or 3840 px on the long side, JPG or PNG. Uses the same
engine and ready screen as Send to Claude: Share… to any app (in groups of
20 when there are more), or save as separate files into a folder (inside
Pictures they show in the gallery). Not a ZIP: a gallery cannot open one.
Without the helper it says so and shows how to start it.

### Optimize › Compress

Reworked in 1.3.1: 1.3.0 skipped most picture kinds, so some big files got
only 1% smaller. Now every picture a viewer can draw can be made smaller.

```
Compress
├── Options
│   ├── Aim for a size   "at most 30 MB": compress::to_size tries
│   │                    Recommended → Strong → Smallest, keeps the first
│   │                    that fits, else the smallest it made; when the parts
│   │                    that are not pictures are already over the size it
│   │                    goes straight to Smallest
│   └── Pick a level     Light (lossless) · Recommended 1800 px q72 ·
│                        Strong 1100 px q50 · Smallest 900 px q40
├── Photo or not (compress::is_photo, same answer at every level)
│   ├── test     JPEG q80 of the picture (≤ 1000 px), compared pixel by pixel
│   ├── photo    < 0.06% of pixels off by more than 40 and mean change < 4
│   │            (measured: photos and smooth art ≤ 0.02%; screenshots,
│   │            charts, diagrams with text 0.1%–6%)
│   └── use      a lossless picture becomes JPEG only when it is a photo and
│                the JPEG is at least 30% smaller; otherwise it stays
│                lossless and is only scaled down
├── PDF (compress::pdf)
│   ├── per picture (16 KB and up)
│   │   ├── read      drawn by MuPDF on a page of a scratch file, exactly as a
│   │   │             viewer shows it: JPEG, JPEG 2000, Flate, CMYK, Decode
│   │   │             arrays, palettes, 16-bit, ICC colours, filter chains
│   │   ├── left alone  stencil masks, colour-key masks, see-through layers,
│   │   │               JPEG 2000 with its own alpha, black-and-white scans,
│   │   │               JPEGs with a turn tag
│   │   ├── JPEG / JPEG 2000 in   → JPEG out when ≥ 10% smaller
│   │   └── lossless in           → JPEG (photo) or Flate (scaled down)
│   ├── Check    same pages, same text on every page, each page looks the same
│   │            (small drawings compared), and the file is ≥ 1% smaller
│   └── Output   new version of the tab (Undo restores), with the sizes and,
│                for big files, what is still inside
├── Word / PowerPoint (compress::office)
│   ├── JPEG          scaled and stored again, same name
│   ├── PNG/TIFF/BMP  photo and opaque → JPEG under a new name (.jpeg);
│   │                 otherwise PNG, scaled down (TIFF/BMP become PNG)
│   ├── renames       every .rels link to the picture follows it; the content
│   │                 types gain jpeg/png; parts with their own content type
│   │                 entry keep their type
│   ├── Check    same parts (renamed pictures under their new names); links
│   │            changed only to follow renamed pictures; content types only
│   │            gained picture types; every changed picture opens with the
│   │            same shape; everything else byte for byte the same
│   └── ⛔ video and sound: cannot be re-encoded offline here; the result
│       says how much of the file they are
├── What is inside (compress::contents)
│   └── pictures · video and sound · fonts · attached files · the rest,
│       shown after compressing a file over 2 MB, and when it cannot shrink
└── Pictures (JPG / PNG)
    ├── Input    one or many pictures
    ├── Engine   compress::pictures; a phone photo's turn is drawn into the
    │            pixels so it stays upright
    ├── Check    opens, same shape, looks the same, smaller
    └── Output   one picture, or one ZIP for many
```

### Security › Protect / Unlock

```
Protect
├── Options  password (asked twice)
├── Engine   pdf::export::protect: AES-256, printing and copying allowed
├── Check    the saved copy needs the password, and opens with it
└── Output   a saved copy only (the working copy stays unlocked so you can
             keep editing)
Unlock
├── Input    a locked PDF and its password
├── Engine   opened with the password, saved without encryption
├── Check    opens without a password, same pages and text
└── Output   a new tab
```

### Edit › Watermark / Page numbers / Crop / Sign

```
Watermark      text, size, colour, see-through, diagonal or straight, which pages
               check: other text unchanged, the watermark text is on every chosen page
Page numbers   "1", "Page 1", "1 of 12", "Page 1 of 12"; position; start number; skip first page
               check: each chosen page reads back its number
Crop           margins in mm, which pages (sets the visible area; nothing is deleted)
               check: same text, new page sizes
Sign           draw your signature once (kept on this device), tap to place it, resize
               check: the markup check (it is pen ink)
```

### Convert from PDF › images

```
PDF to JPG / PNG
├── Options  JPG or PNG, 72 / 150 / 300 dpi, all pages or chosen pages
├── Engine   pdf::render pages
├── Check    every page written and decodable
└── Output   one picture, or one ZIP
Extract pictures
├── Engine   every picture stored in the PDF, in its own format (JPEG stays
│            JPEG, others as PNG), duplicates once
└── Output   one ZIP
```

## Not built, and why

| Tool | Why not |
|---|---|
| PDF to PowerPoint | Offline converters only make one picture per slide, which cannot be edited. Use PDF to Word for editable text, or PDF to JPG for slides. |
| PDF to Excel | Guessing tables from page text is wrong often enough to cause silent errors in numbers. |
| PDF/A | Needs a converter and a validator (veraPDF) that do not run on the tablet. A file labelled PDF/A that fails validation is worse than none. |
| Compare PDFs | Not yet: next round (text difference page by page, highlighted). |
| Add picture to a PDF page | Not yet: next round, with the text tool. |

## Learned from JellyKit and Acrobat (1.5.0)

Compared in December 2026 with JellyKit's 61 browser PDF tools and
Adobe Acrobat for Android (Student Spaces study tools). Built in 1.5.0:

- **Select pages by typing** ("2-4, 9") or **Odd / Even**, in the PDF
  page grid and the PowerPoint slide list (JellyKit's "remove pages by
  range" and "odd or even pages").
- **Find, highlight, redact** (`pdf::search`): every hit of a word or
  phrase in any letter case, listed by page (tap to open the page), then
  Highlight all or Redact all (after a second tap) through the usual
  checked markup edit (JellyKit's secure redact by search).
- **Front & back scans** (`pdf::interleave`): fronts in this PDF, backs in
  another; backs scanned last page first by default; extra pages go at
  the end (JellyKit's "merge front & back scans").
- **Crop › Find the empty edges for me** (`pdf::pages::auto_crop`): each
  page is drawn small in grey, the white border around everything on it
  is measured, 10 pt is kept around the content and never less than the
  72 pt smallest crop; blank pages are left alone (JellyKit's crop with
  white-space detection).
- **Send to Claude or Gemini**: the files go straight into the chosen app
  (share sheet if it is not installed) in batches it accepts (Claude 20,
  Gemini 10 per message, smaller sizes offered); each batch carries a
  message ("Batch 2 of 5… reply OK until I send batch 5") and the last one
  carries the ask: summary, study guide, flashcards, quiz or mind map
  (Acrobat's study tools, done by the chat the user already has). The
  message is also put on the clipboard, and Save copies it too.

Built in 1.5.1:

- **Handouts** (`pdf::handout`): 1, 2, 3, 4, 6 or 9 slides or pages a
  sheet on A4 or Letter, upright or sideways (whichever makes them
  bigger). With 1 to 3 a sheet there can be lines for notes: under a
  single slide, beside each slide otherwise (Acrobat and PowerPoint's
  handout layouts). The slides are drawn as they are, so text stays text;
  the check counts the sheets and that each sheet still has its slides'
  words. Word and PowerPoint go through the helper first. Opens as a new
  PDF.
- **Header & footer** (`pdf::stamp::header_footer`): left, middle and
  right text at the top and bottom, with File name, Date, Page and Pages
  to tap in; the first page can stay plain. Long text gets smaller rather
  than run off the page. Same checked stamping as page numbers (JellyKit's
  "add header & footer").
- **Remove hidden info** (`hidden`): lists and takes out what nobody sees
  on the page. PDF: the details (author, made with, dates, title...), XMP,
  editing-app data, attached files and scripts. Word and PowerPoint:
  author, last saved by, dates, times saved, company, manager, template,
  editing time and custom details. Pages, text and pictures stay the same,
  and the check reads the result again to make sure nothing is left
  (Acrobat's "remove hidden information", JellyKit's "metadata scrubber").
- **Why is it big** (`compress::size_report`): the size split into
  pictures, video and sound, fonts, attached files and the rest, a bar and
  the biggest things inside with the page or slide each one is on (tap to
  open a PDF page), plus what to do: Compress, or Remove hidden info for
  attached files.

Planned next (chosen by the user): scan with the camera, compare
versions. Not chosen: read aloud.

