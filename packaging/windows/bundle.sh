#!/usr/bin/env bash
# Assemble a self-contained Windows build of Relatangle:
#
#   dist/Relatangle/
#     bin/relatangle.exe + every GTK/libadwaita DLL it needs
#     lib/gdk-pixbuf-2.0/…   image loaders (SVG icons) + loaders.cache
#     share/glib-2.0/schemas compiled GTK settings schemas
#     share/icons/…          Adwaita + hicolor icon themes, app icon
#
# Usage: packaging/windows/bundle.sh <ucrt64-prefix> <relatangle.exe> [out-dir]
#   <ucrt64-prefix>  an MSYS2 UCRT64 tree (e.g. C:/msys64/ucrt64, or packages extracted on Linux)
#
# Works on Linux (cross build; loaders.cache is generated with Wine) and in an MSYS2 shell.
set -euo pipefail

PREFIX=$(cd "$1" && pwd)
EXE=$2
OUT=${3:-dist/Relatangle}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OBJDUMP=$(command -v x86_64-w64-mingw32-objdump || command -v objdump)
LOADERS=lib/gdk-pixbuf-2.0/2.10.0/loaders

rm -rf "$OUT"
mkdir -p "$OUT/bin" "$OUT/$LOADERS" "$OUT/share/glib-2.0/schemas" "$OUT/share/icons"
OUT=$(cd "$OUT" && pwd) # absolute: some steps below run from inside $OUT
cp "$EXE" "$OUT/bin/relatangle.exe"

# Image loaders GTK needs for icons (SVG via librsvg, PNG).
cp "$PREFIX/$LOADERS/pixbufloader_svg.dll" "$PREFIX/$LOADERS/libpixbufloader-png.dll" "$OUT/$LOADERS/"

# Copy every DLL the exe and loaders import, recursively, from the prefix.
declare -A seen=()
queue=("$OUT/bin/relatangle.exe" "$OUT/$LOADERS"/*.dll)
while ((${#queue[@]})); do
    f=${queue[0]}
    queue=("${queue[@]:1}")
    while read -r dll; do
        key=${dll,,}
        [[ -n ${seen[$key]:-} ]] && continue
        seen[$key]=1
        src=$(find "$PREFIX/bin" -maxdepth 1 -iname "$dll" -print -quit)
        [[ -z $src ]] && continue # a Windows system DLL
        cp "$src" "$OUT/bin/"
        queue+=("$OUT/bin/$(basename "$src")")
    done < <("$OBJDUMP" -p "$f" | sed -n 's/^\s*DLL Name: //p')
done

# loaders.cache with paths relative to the install (gdk-pixbuf resolves them on Windows).
if [[ ${OSTYPE:-} == msys* || ${OSTYPE:-} == cygwin* ]]; then
    query() { "$OUT/bin/gdk-pixbuf-query-loaders.exe" "$@"; }
else
    query() { WINEPREFIX=${WINEPREFIX:-$HOME/.wine-relatangle} wine "$OUT/bin/gdk-pixbuf-query-loaders.exe" "$@"; }
fi
cp "$PREFIX/bin/gdk-pixbuf-query-loaders.exe" "$OUT/bin/"
(
    cd "$OUT"
    query "$LOADERS/pixbufloader_svg.dll" "$LOADERS/libpixbufloader-png.dll" | tr -d '\r' |
        sed -E 's|^"[^"]*(lib[/\\]+gdk-pixbuf-2\.0[/\\]+2\.10\.0[/\\]+loaders[/\\]+)([^"]+)"|"lib\\\\gdk-pixbuf-2.0\\\\2.10.0\\\\loaders\\\\\2"|' \
            >"$LOADERS/../loaders.cache"
)
rm "$OUT/bin/gdk-pixbuf-query-loaders.exe"
grep -q 'pixbufloader_svg' "$OUT/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache" || { echo "loaders.cache is empty" >&2; exit 1; }

# GTK settings schemas.
cp "$PREFIX"/share/glib-2.0/schemas/org.gtk.gtk4.Settings.*.gschema.xml "$OUT/share/glib-2.0/schemas/"
glib-compile-schemas "$OUT/share/glib-2.0/schemas"

# Icon themes and the app icon.
cp -r "$PREFIX/share/icons/Adwaita" "$PREFIX/share/icons/hicolor" "$OUT/share/icons/"
mkdir -p "$OUT/share/icons/hicolor/scalable/apps"
cp "$ROOT/data/icons/io.github.kabamj0.Relatangle.svg" "$OUT/share/icons/hicolor/scalable/apps/"
for t in Adwaita hicolor; do
    (command -v gtk4-update-icon-cache >/dev/null && gtk4-update-icon-cache -q -f -t "$OUT/share/icons/$t") || true
done

# Documentation and an example project.
cp "$ROOT/LICENSE" "$OUT/LICENSE.txt" 2>/dev/null || true
cp "$ROOT/docs/all-diagrams.uml.json" "$OUT/Examples.uml.json"

echo "Bundled $(ls "$OUT/bin" | wc -l) files in bin, $(du -sh "$OUT" | cut -f1) total -> $OUT"
