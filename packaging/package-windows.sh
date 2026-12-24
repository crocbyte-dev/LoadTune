#!/bin/sh
# Builds the PC app for Windows (from Linux, with mingw-w64 and NSIS) and packs it:
# dist/Loadtune-Setup-<version>.exe, and a .zip that needs no installing.
set -e
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' desktop/Cargo.toml | head -1)
T=x86_64-pc-windows-gnu
# Keeps this computer's folder names out of the app.
export RUSTFLAGS="--remap-path-prefix=$HOME=~"
(cd desktop && cargo build --release --target $T)
W=$(mktemp -d); D=$W/Loadtune; mkdir "$D"; mkdir -p dist
cp "${CARGO_TARGET_DIR:-$PWD/desktop/target}/$T/release/loadtune.exe" "$D/Loadtune.exe"
crlf() { sed 's/\r*$/\r/' "$1"; }
crlf LICENSE > "$D/LICENSE.txt"; crlf NOTICE.md > "$D/NOTICE.txt"
crlf THIRD-PARTY-NOTICES.txt > "$D/THIRD-PARTY-NOTICES.txt"
(cd "$W" && zip -qr l.zip Loadtune); cp "$W/l.zip" "dist/loadtune-$V-windows-x64.zip"
R=android/app/src/main/res/raw
{ printf '\357\273\277'; cat $R/notice.txt; echo; cat $R/gpl.txt; } | sed 's/\r*$/\r/' > "$W/terms.txt"
makensis -V2 -INPUTCHARSET UTF8 -DVERSION="$V" -DROOT="$PWD" -DFILES="$D" -DTERMS="$W/terms.txt" \
  -DOUT="$W/Loadtune-Setup.exe" packaging/windows-installer.nsi
cp "$W/Loadtune-Setup.exe" "dist/Loadtune-Setup-$V.exe"
rm -r "$W"
