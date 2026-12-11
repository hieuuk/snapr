#!/usr/bin/env bash
# Remove what install.sh put in place. Config and screenshots are kept.
set -euo pipefail
prefix="${PREFIX:-$HOME/.local}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
pkill -x snapr 2>/dev/null || true
rm -f "$prefix/bin/snapr" \
      "$data/applications/io.github.hieuuk.snapr.desktop" \
      "$data/icons/hicolor/256x256/apps/snapr.png" \
      "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/snapr.desktop"
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
echo "snapr removed. Config (~/.config/snapr) and screenshots were left alone."
echo "Its shortcuts may still be listed in System Settings > Keyboard > Shortcuts > Snapr; remove them there."
