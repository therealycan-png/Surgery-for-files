# Tools: recursive mind map

Every "I love PDF / I love PPT / I love Word" job, offline on the tablet.
The map is recursive: each branch splits until it reaches a tool, and every
tool splits the same way (the leaf template below). A tool is only built
when every one of its leaves can be done well. If a leaf cannot (for
example, a check that would prove the result is good), the tool is marked
**not built** with the reason, instead of shipping a poor result.

Status: ✅ built · 🆕 built in this round (1.3.0) · ⛔ not built (reason given)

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
    Optimize
      Compress 🆕
        PDF: Light / Recommended / Strong
        Word and PowerPoint: pictures inside
        JPG and PNG pictures
      Repair PDF 🆕
      Make searchable OCR ✅
    Convert to PDF
      JPG and PNG ✅
      Word and PowerPoint ✅ helper
      Excel, ODF, RTF, TXT, HTML, old Office 🆕 helper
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
      Crop 🆕
    Security
      Protect with password 🆕
      Unlock 🆕
      Redact ✅
    Word and PowerPoint
      Edit any text, find and replace, templates ✅
      Slides, notes, pictures, table rows ✅
      Compress 🆕
    Batch
      One change on many files ✅
      Compress, watermark, page numbers 🆕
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

### Optimize › Compress

```
Compress
├── PDF
│   ├── Input    an open PDF (or many, through Batch)
│   ├── Options  Light (lossless) · Recommended · Strong
│   ├── Engine   compress::pdf
│   │   ├── Light        clean and recompress streams, drop unused objects
│   │   ├── Recommended  pictures over 1800 px scaled down, JPEG quality 72
│   │   └── Strong       pictures over 1100 px scaled down, JPEG quality 50
│   │       └── per picture
│   │           ├── JPEG data     decoded by MuPDF
│   │           ├── 8-bit RGB / grey, Flate   decoded from samples
│   │           ├── anything else (masks, CMYK Flate, 16-bit, indexed…) → left alone
│   │           └── kept only when the new data is clearly smaller
│   ├── Check    same pages, same text on every page, each page looks the same
│   │            (small drawings compared), and the file is smaller
│   └── Output   new version of the tab (Undo restores), with "12.4 MB → 3.1 MB"
├── Word / PowerPoint
│   ├── Engine   compress::office: pictures in word/media or ppt/media,
│   │            same names and formats (JPEG stays JPEG, PNG stays PNG)
│   ├── Check    every other part byte for byte the same, every picture still
│   │            opens with the same shape
│   └── Output   new version of the tab
└── Pictures (JPG / PNG)
    ├── Input    one or many pictures
    ├── Engine   compress::pictures (same picture code as above); a phone
    │            photo's turn is drawn into the pixels so it stays upright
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
