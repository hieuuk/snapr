#!/usr/bin/env bash
# Build and install snapr for the current user on KDE Plasma (Kubuntu etc.). No root needed.
#
#   packaging/linux/install.sh              build, install, enable start at login, start it
#   packaging/linux/install.sh --no-autostart
#   PREFIX=~/.local packaging/linux/install.sh
#
# The .desktop file matters beyond the menu entry: KWin only lets a program use its silent
# screenshot API (org.kde.KWin.ScreenShot2) if a .desktop file whose Exec is that program's
# absolute path lists the interface under X-KDE-DBUS-Restricted-Interfaces.
set -euo pipefail

autostart=1
for a in "$@"; do
    case "$a" in
        --no-autostart) autostart=0 ;;
        -h|--help) sed -n '2,9p' "$0"; exit 0 ;;
        *) echo "unknown option: $a" >&2; exit 2 ;;
    esac
done

repo="$(cd "$(dirname "$0")/../.." && pwd)"
prefix="${PREFIX:-$HOME/.local}"
bin="$prefix/bin/snapr"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop="$data/applications/io.github.hieuuk.snapr.desktop"
icon="$data/icons/hicolor/256x256/apps/snapr.png"
autostart_file="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/snapr.desktop"

echo "==> building release binary"
(cd "$repo" && cargo build --release --locked)

echo "==> stopping a running snapr (if any)"
if pgrep -x snapr >/dev/null; then
    pkill -x snapr || true
    for _ in $(seq 30); do pgrep -x snapr >/dev/null || break; sleep 0.1; done
fi

echo "==> installing to $prefix"
install -Dm755 "$repo/target/release/snapr" "$bin"
install -Dm644 "$repo/assets/icon-256.png" "$icon"
mkdir -p "$(dirname "$desktop")"
# Exec must be the canonical absolute path: KWin compares it with /proc/<pid>/exe.
real_bin="$(readlink -f "$bin")"
sed "s|@BIN@|$real_bin|g" "$repo/packaging/linux/snapr.desktop.in" > "$desktop"
chmod 644 "$desktop"

if [ "$autostart" = 1 ]; then
    mkdir -p "$(dirname "$autostart_file")"
    cat > "$autostart_file" <<AUTOSTART
[Desktop Entry]
Type=Application
Name=Snapr
Comment=Screenshot tool
Exec="$real_bin"
Icon=snapr
Terminal=false
X-GNOME-Autostart-enabled=true
X-KDE-autostart-phase=2
AUTOSTART
    echo "==> start at login: on (turn off in Snapr Settings)"
fi

echo "==> refreshing the KDE service cache"
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
command -v update-desktop-database >/dev/null && update-desktop-database -q "$(dirname "$desktop")" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$data/icons/hicolor" 2>/dev/null || true

case ":$PATH:" in
    *":$prefix/bin:"*) ;;
    *) echo "note: $prefix/bin is not on PATH; the menu entry and autostart still work" ;;
esac

echo "==> starting snapr"
setsid -f "$real_bin" >/dev/null 2>&1 < /dev/null
echo "done. Default hotkeys: Ctrl+Shift+1 region, Ctrl+Shift+2 fullscreen, Ctrl+Shift+3 window."
