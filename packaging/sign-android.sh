#!/bin/bash
# Signs the built phone app with the release key: dist/Loadtune-<version>.apk for GitHub, and the .aab
# for Google Play. Makes the key the first time. The password is asked for here and never saved.
set -e
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' desktop/Cargo.toml | head -1)
KEY=${LOADTUNE_KEY:-$HOME/keys/loadtune.jks}
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}; BT=$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)
[ -n "$JAVA_HOME" ] || JAVA_HOME=$(ls -d "$HOME"/.jdks/* 2>/dev/null | tail -1)
export JAVA_HOME PATH="$JAVA_HOME/bin:$PATH"
O=android/app/build/outputs; APK=$O/apk/release/app-release-unsigned.apk; AAB=$O/bundle/release/app-release.aab
[ -f "$APK" ] && [ -f "$AAB" ] || { echo "Build first: cd android && ./gradlew assembleRelease bundleRelease"; exit 1; }
if [ ! -f "$KEY" ]; then
  echo "Making your release key: $KEY"
  echo "Choose a password of at least 6 characters. It can't be recovered, so keep it somewhere safe."
  read -rsp "New password: " LT_PASS; echo; read -rsp "Again: " AGAIN; echo
  [ "$LT_PASS" = "$AGAIN" ] && [ ${#LT_PASS} -ge 6 ] || { echo "They don't match, or it's too short. Nothing was made."; exit 1; }
  export LT_PASS; mkdir -p "$(dirname "$KEY")"
  (umask 077; keytool -genkeypair -keystore "$KEY" -storetype PKCS12 -alias loadtune -keyalg RSA -keysize 4096 \
    -validity 10950 -dname "CN=Crocbyte, O=Crocbyte" -storepass:env LT_PASS 2>/dev/null)
else
  read -rsp "Password for $KEY: " LT_PASS; echo; export LT_PASS
  keytool -list -keystore "$KEY" -storepass:env LT_PASS >/dev/null 2>&1 || { echo "Wrong password. Nothing was changed."; exit 1; }
fi
T=$(mktemp -d); trap 'rm -r "$T"' EXIT; mkdir -p dist
"$BT/zipalign" -f 4 "$APK" "$T/a.apk"
"$BT/apksigner" sign --ks "$KEY" --ks-key-alias loadtune --ks-pass env:LT_PASS --out "$T/s.apk" "$T/a.apk"
jarsigner -keystore "$KEY" -storepass:env LT_PASS -signedjar "$T/s.aab" "$AAB" loadtune >/dev/null
"$BT/apksigner" verify --print-certs "$T/s.apk" | grep -E "certificate (DN|SHA-256)"
cp "$T/s.apk" "dist/Loadtune-$V.apk"; cp "$T/s.aab" "dist/Loadtune-$V-play.aab"
echo "Signed: dist/Loadtune-$V.apk (GitHub) and dist/Loadtune-$V-play.aab (Google Play only)"
sh packaging/make-release.sh
echo "Now copy $KEY somewhere safe too, such as a USB stick. Without it you can't update the app."
