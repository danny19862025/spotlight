#!/usr/bin/env bash
# Bundle spotlight.exe with the GTK 4 runtime into a portable zip.
# Run inside an MSYS2 UCRT64 shell after: cargo build --release --locked
set -euo pipefail
cd "$(dirname "$0")/../.."
prefix=${MINGW_PREFIX:-/ucrt64}
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
binary=${SPOTLIGHT_BINARY:-target/release/spotlight.exe}
[ -f "$binary" ] || { echo "Build $binary first with cargo build --release --locked" >&2; exit 1; }
name="Spotlight-$version-windows-x64"
root="dist/$name"
rm -rf "$root" "dist/$name.zip"
mkdir -p "$root/bin" "$root/lib" "$root/share/glib-2.0" "$root/share/icons/hicolor/scalable/apps"

cp "$binary" "$root/bin/spotlight.exe"
# ripgrep powers file content search (rg phrase, in: folder phrase).
if [ -f "$prefix/bin/rg.exe" ]; then cp "$prefix/bin/rg.exe" "$root/bin/"; fi

# GDK-Pixbuf loaders (SVG, PNG, ...) and the loader cache.
pixbuf=lib/gdk-pixbuf-2.0
if [ -d "$prefix/$pixbuf" ]; then
    cp -r "$prefix/$pixbuf" "$root/lib/"
fi

# Every MSYS2 DLL that the program or a loader needs, found recursively by ldd.
{
    ldd "$root/bin/spotlight.exe"
    if [ -f "$root/bin/rg.exe" ]; then ldd "$root/bin/rg.exe"; fi
    find "$root/lib" -name '*.dll' -exec ldd {} \;
} | awk -v p="$prefix/bin/" 'index($3, p) == 1 { print $3 }' | sort -u | while read -r dll; do
    cp -n "$dll" "$root/bin/"
done
# Helpers GLib uses to start processes. gdbus.exe is left out on purpose: without
# it GLib does not start a private D-Bus daemon for the KDE-only features.
for helper in gspawn-win64-helper.exe gspawn-win64-helper-console.exe; do
    if [ -f "$prefix/bin/$helper" ]; then cp "$prefix/bin/$helper" "$root/bin/"; fi
done

# Settings schemas, icon themes (symbolic icons come from Adwaita).
cp -r "$prefix/share/glib-2.0/schemas" "$root/share/glib-2.0/"
glib-compile-schemas "$root/share/glib-2.0/schemas"
for theme in Adwaita hicolor; do
    [ -d "$prefix/share/icons/$theme" ] || continue
    cp -r "$prefix/share/icons/$theme" "$root/share/icons/"
    rm -rf "$root/share/icons/$theme/cursors"
done
cp assets/spotlight.svg "$root/share/icons/hicolor/scalable/apps/"
gtk4-update-icon-cache -q -t -f "$root/share/icons/hicolor" 2>/dev/null || true
gtk4-update-icon-cache -q -t -f "$root/share/icons/Adwaita" 2>/dev/null || true

cp packaging/windows/install.ps1 packaging/windows/uninstall.ps1 "$root/"
cp "packaging/windows/Install Spotlight.cmd" "$root/"
cp packaging/windows/README.txt "$root/README.txt"
cp LICENSE "$root/LICENSE.txt"
cp docs/community-plugins.toml "$root/bin/"

(cd dist && zip -qr9 "$name.zip" "$name" && sha256sum "$name.zip" > "$name.zip.sha256")
printf 'Created dist/%s.zip (%s)\n' "$name" "$(du -h "dist/$name.zip" | cut -f1)"
