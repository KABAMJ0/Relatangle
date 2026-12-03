#!/usr/bin/env bash
# Build and install Relatangle.
#   ./install.sh                 -> installs for the current user (~/.local)
#   sudo PREFIX=/usr/local ./install.sh   -> system-wide install
#   ./install.sh --uninstall     -> remove it again
set -euo pipefail
cd "$(dirname "$0")"
APP_ID=io.github.kabamj0.Relatangle
if [ "$(id -u)" = 0 ]; then PREFIX="${PREFIX:-/usr/local}"; else PREFIX="${PREFIX:-$HOME/.local}"; fi

files=(
  "$PREFIX/bin/relatangle"
  "$PREFIX/share/applications/$APP_ID.desktop"
  "$PREFIX/share/icons/hicolor/scalable/apps/$APP_ID.svg"
  "$PREFIX/share/metainfo/$APP_ID.metainfo.xml"
  "$PREFIX/share/mime/packages/relatangle.xml"
)

refresh() {
  command -v update-desktop-database >/dev/null && update-desktop-database -q "$PREFIX/share/applications" || true
  command -v update-mime-database >/dev/null && update-mime-database "$PREFIX/share/mime" || true
  command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" || true
}

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "${files[@]}"; refresh; echo "Relatangle removed from $PREFIX"; exit 0
fi

if ! command -v cargo >/dev/null; then
  echo "Rust is missing. On Fedora run:"
  echo "  sudo dnf install rust cargo gcc gtk4-devel libadwaita-devel"
  exit 1
fi

cargo build --release
install -Dm755 target/release/relatangle "${files[0]}"
install -Dm644 "data/$APP_ID.desktop" "${files[1]}"
install -Dm644 "data/icons/$APP_ID.svg" "${files[2]}"
install -Dm644 "data/$APP_ID.metainfo.xml" "${files[3]}"
install -Dm644 data/relatangle-mime.xml "${files[4]}"
refresh
echo "Relatangle installed to $PREFIX — find it in GNOME Activities, or run: relatangle"
