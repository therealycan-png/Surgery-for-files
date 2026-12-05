#!/data/data/com.termux/files/usr/bin/bash
# Installs the Surgery for Files helper in Termux (one time).
#
#   curl -fsSL https://raw.githubusercontent.com/therealycan-png/Surgery-for-files/HEAD/surgery/termux-helper/install.sh | bash
#
# What it does:
#   1. Installs LibreOffice (Termux x11-repo), Python and DejaVu fonts.
#   2. Adds free fonts with the same sizes as Word's Calibri, Cambria,
#      Arial, Times New Roman and Courier New, so line breaks match Word.
#   3. Lets the app start the helper (Termux "allow-external-apps").
#   4. Installs the `surgery-helper` command.
# It needs about 1 GB of space and a few minutes.
set -euo pipefail

RAW="https://raw.githubusercontent.com/therealycan-png/Surgery-for-files/HEAD/surgery/termux-helper"
FONTS="$HOME/.local/share/fonts/surgery"

say() { printf '\n== %s\n' "$*"; }

say "Installing LibreOffice, Python and fonts (this takes a while)"
pkg update -y
pkg install -y x11-repo
pkg install -y libreoffice python ttf-dejavu fontconfig fontconfig-utils curl

say "Adding Word-compatible fonts"
mkdir -p "$FONTS"
fetch() { curl -fsSL --retry 3 -o "$FONTS/$2" "$1" || echo "  (could not download $2; layouts may differ slightly)"; }
GF="https://raw.githubusercontent.com/google/fonts/main/ofl"
for f in Carlito-Regular Carlito-Bold Carlito-Italic Carlito-BoldItalic; do fetch "$GF/carlito/$f.ttf" "$f.ttf"; done
for f in Caladea-Regular Caladea-Bold Caladea-Italic Caladea-BoldItalic; do fetch "$GF/caladea/$f.ttf" "$f.ttf"; done
LIB="https://github.com/liberationfonts/liberation-fonts/files/7261482/liberation-fonts-ttf-2.1.5.tar.gz"
if curl -fsSL --retry 3 -o "$TMPDIR/liberation.tgz" "$LIB"; then
  tar -xzf "$TMPDIR/liberation.tgz" -C "$TMPDIR" && cp "$TMPDIR"/liberation-fonts-ttf-*/*.ttf "$FONTS/" && rm -rf "$TMPDIR"/liberation*
else
  echo "  (could not download Liberation fonts; layouts may differ slightly)"
fi
if command -v fc-cache >/dev/null; then fc-cache -f "$FONTS" >/dev/null || true; fi

say "Letting the Surgery for Files app start the helper"
mkdir -p "$HOME/.termux"
PROPS="$HOME/.termux/termux.properties"
touch "$PROPS"
if grep -q '^ *allow-external-apps' "$PROPS"; then
  sed -i 's/^ *allow-external-apps.*/allow-external-apps = true/' "$PROPS"
else
  echo "allow-external-apps = true" >> "$PROPS"
fi
termux-reload-settings 2>/dev/null || true

say "Installing the helper command"
curl -fsSL --retry 3 -o "$PREFIX/bin/surgery-helper" "$RAW/surgery-helper"
chmod 755 "$PREFIX/bin/surgery-helper"
# Point the script straight at Termux's Python, so it starts however it is run.
sed -i "1s|.*|#!$PREFIX/bin/python3|" "$PREFIX/bin/surgery-helper"

say "Optional: your own fonts"
echo "Put .ttf or .otf files in Documents/Surgery Fonts on the tablet;"
echo "the helper picks them up the next time it starts."
echo "(Run 'termux-setup-storage' once if you have not, so Termux can see that folder.)"

say "Done. Go back to Surgery for Files and tap 'Start helper'."
