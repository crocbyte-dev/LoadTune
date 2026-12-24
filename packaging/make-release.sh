#!/bin/sh
# Fills release/ with what goes on GitHub: the source and docs, and in release-files/ the downloads to
# attach to the release. Run it again after any change; a .git folder in there is left alone.
set -e
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' desktop/Cargo.toml | head -1)
mkdir -p release/release-files
rsync -rt --delete --exclude=/.git --exclude=/.github --exclude=/release-files --exclude=/android/app/release --exclude=/android/app/debug \
  --exclude=/release --exclude=/dist --exclude=/store --exclude=/.sandbox --exclude='/design/turntable-options*' \
  --exclude=target/ --exclude=build/ --exclude=.gradle/ --exclude=.kotlin/ --exclude=.idea/ \
  --exclude=local.properties --exclude=keystore.properties --exclude='*.jks' --exclude='*.keystore' --exclude="*.p12" --exclude="*.pem" --exclude="*.apk" --exclude="*.aab" \
  ./ release/
F=release/release-files
rm -f $F/loadtune* $F/Loadtune* $F/SHA256SUMS.txt $F/RELEASE-NOTES.md
cp "dist/loadtune_${V}_amd64.deb" "dist/loadtune-$V-linux-x86_64.tar.gz" "dist/loadtune-$V-windows-x64.zip" "dist/Loadtune-Setup-$V.exe" $F/
# Only a phone app signed with the release key: people couldn't update from a test build.
if [ -f "dist/Loadtune-$V.apk" ]; then cp "dist/Loadtune-$V.apk" $F/; else echo "no signed phone app yet, so it's left out"; fi
cp packaging/RELEASE-NOTES.md $F/
(cd $F && sha256sum loadtune* $(ls Loadtune* 2>/dev/null) > SHA256SUMS.txt)
echo "release/ is ready for $V"
