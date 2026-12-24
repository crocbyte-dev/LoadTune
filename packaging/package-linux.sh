#!/bin/sh
# Builds the PC app for Linux and packs it: dist/loadtune_<version>_amd64.deb and a plain .tar.gz.
set -e
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' desktop/Cargo.toml | head -1)
# Keeps this computer's folder names out of the app.
export RUSTFLAGS="--remap-path-prefix=$HOME=~"
(cd desktop && cargo build --release)
BIN="${CARGO_TARGET_DIR:-$PWD/desktop/target}/release/loadtune"
T=$(mktemp -d); D=$T/deb; chmod 755 "$T"
install -Dm755 "$BIN" "$D/usr/bin/loadtune"
install -Dm644 packaging/loadtune.desktop "$D/usr/share/applications/loadtune.desktop"
install -Dm644 desktop/assets/icon.png "$D/usr/share/icons/hicolor/256x256/apps/loadtune.png"
install -Dm644 design/logo.svg "$D/usr/share/icons/hicolor/scalable/apps/loadtune.svg"
install -d "$D/usr/share/doc/loadtune"
cat NOTICE.md THIRD-PARTY-NOTICES.txt > "$D/usr/share/doc/loadtune/copyright"
install -m644 LICENSE NOTICE.md THIRD-PARTY-NOTICES.txt "$D/usr/share/doc/loadtune"
chmod 644 "$D/usr/share/doc/loadtune/copyright"
mkdir -p "$D/DEBIAN"
GLIBC=$(objdump -T "$BIN" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1 | cut -d_ -f2)
cat > "$D/DEBIAN/control" <<C
Package: loadtune
Version: $V
Architecture: amd64
Maintainer: Crocbyte <crocbyte.dev@outlook.com>
Depends: libc6 (>= $GLIBC), libasound2t64 | libasound2
Recommends: fontconfig
Section: sound
Priority: optional
Installed-Size: $(du -sk "$D/usr" | cut -f1)
Description: Play your phone's music in your PC's headphones
 Receives music from the Loadtune Android app over Wi-Fi or USB and places it
 around you, so it doesn't cover the sounds of your game.
C
mkdir -p dist
dpkg-deb --root-owner-group --build "$D" "$T/l.deb" >/dev/null && cp "$T/l.deb" "dist/loadtune_${V}_amd64.deb"
S="$T/loadtune-$V-linux-x86_64"; mkdir "$S"
cp "$BIN" packaging/loadtune.desktop desktop/assets/icon.png LICENSE NOTICE.md THIRD-PARTY-NOTICES.txt "$S"; chmod 755 "$S/loadtune"
tar --owner=0 --group=0 -C "$T" -czf "dist/loadtune-$V-linux-x86_64.tar.gz" "$(basename "$S")"
rm -r "$T"
echo "needs glibc $GLIBC or newer"
