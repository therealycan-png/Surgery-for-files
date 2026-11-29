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

Milestone **M0** (foundations). The app installs and opens on the Document
Surgery screen, and the engine is in place, but the PDF tools are not wired
to the UI yet. They arrive in M1. The screen says so; it never pretends.

| Part                          | State                                           |
|-------------------------------|-------------------------------------------------|
| `doc_core` engine (MuPDF)     | merge, split, reorder, delete, with checks      |
| Safe save + crash journal     | done, tested                                    |
| ArtCraft on Android           | builds (4 patches)                              |
| Upstream sync                 | script + quarterly workflow                     |
| Signed APK + draft releases   | workflow ready, needs your signing key          |

## Layout

```
upstream/            ArtCraft, pinned to a release tag (never edited)
surgery/crates/      doc_core engine and the Tauri plugin
surgery/frontend/    React UI for the Document Surgery workspace
surgery/android/     Android project and app identity
surgery/patches/     the only changes made to ArtCraft files
surgery/scripts/     assemble, sync, Android toolchain env
```

## Build locally

```bash
git submodule update --init
surgery/scripts/assemble.sh             # build/artcraft = upstream + patches + ours
(cd surgery && cargo test -p doc_core)  # engine tests, Linux, about a minute
```

The full APK build is in `.github/workflows/android.yml`.

## Licence

AGPL-3.0-or-later, because the app links MuPDF. ArtCraft keeps its own MIT
or Apache-2.0 licence. See [NOTICE](NOTICE).
