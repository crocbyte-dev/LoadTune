# Loadtune: how it works

The details behind the [README](../README.md): USB, pairing, the PC window, building and the protocol.

## USB cable

Connect the phone with a data cable and turn on **USB tethering** (in the phone app: **USB cable**,
then **Open settings**). The PC sees the phone as a small network of its own, with no drivers or
developer options, and Loadtune prefers it: it switches over by itself, and goes back to Wi-Fi
when the cable is unplugged. While tethering is on, the PC may also use the phone for internet,
which can use mobile data and warms the phone. On Linux, **Use Wi-Fi for internet** in the PC app's
settings prevents that. On Windows,
raise the phone connection's metric (the steps are in the app's About page).

## Pairing and security

- Only paired devices can connect. Everything between them is encrypted (P-256 key exchange,
  ChaCha20-Poly1305), with fresh keys for each connection. Anyone else on the Wi-Fi gets no
  audio, and discovery replies don't reveal the phone's name or let it be tracked.
- The phone starts in pairing mode when it has no paired PC; otherwise tap **Pair a new PC**.
  Pairing mode ends after one pairing, or when cancelled.
- **Forget** a PC in the phone's list to stop it connecting. The PC keeps its keys in
  `~/.config/loadtune` (Linux) or `%APPDATA%\Loadtune` (Windows); delete that folder to forget
  every phone.

By default the music plays on both the phone and the PC. Tap **Mute phone (PC only)** (in the
app or the notification) to hold the phone's media volume at 0; capture isn't affected by it.
Volume keys can't unmute it, and your previous volume comes back when you unmute or stop.

If the PC drops off while music is playing, the phone pauses it, so it doesn't carry on unheard
or suddenly play from the phone; if the PC is back within a minute, it resumes.

**Quick Settings tile:** add the Loadtune tile to start or stop sharing from anywhere. Starting
opens the app, because only an app can show Android's capture prompt.

**Song titles** need Notification access, because Android only shares what's playing with
notification-access apps. Android's page warns that such an app could read notifications and
change Do Not Disturb (the access comes as one block); Loadtune only reads the song's title and
artist while sharing, and the app explains this before opening that page.

Stop from the app or its notification; that ends everything, including the notification. Closing
only the phone app keeps the music going. Closing the receiver just disconnects; the phone keeps
waiting and the receiver reconnects when started again. After 10 minutes without a PC, sharing
stops by itself.

## The PC window

- **The record** is the space around you, seen from above: your head is the label, facing "Front",
  and the needle is where the music comes from. Drag it anywhere. The music comes from a narrow
  10° slice, the song's left and right channels at its two edges, heard through measured
  head-related responses (MIT KEMAR): each ear gets what it would from a small speaker there. In
  front it's a little brighter and behind a little muffled, so the two are easy to tell apart.
  Further out it's quieter (24 dB from near to the edge) and softer.
- **Kept free for the game:** inside your head (the label): let go of the needle there and it
  glides out. Right behind you, where you most need to hear the game, the sound is nudged up to
  10° to the side; hearing is least precise there, so the needle stays where you put it.
- **Volume:** move the slider, or scroll anywhere.
- **Game mode** (on by default): the placement above plus the footstep cut. Off = the arm rests
  beside the record and the music is played as it is.
- **Footstep cut:** a dip around 1.5-5 kHz where the tick and scuff of footsteps give away their
  direction (0-12 dB, default 7). Raise it if footsteps still get lost, lower it if the music
  sounds thin. The slider is on the main window in Hi-Fi Deck, and in
  the settings for both looks.
- **Previous, play/pause, next** control whatever is playing on the phone. The song's title and
  artist show once **Song titles on the PC** is turned on in the phone app's settings.
- **About** (in the settings, on the phone too): what Loadtune is for and common questions. Both
  apps use the same text, `android/app/src/main/res/raw/about.txt`.
- **Settings** (the two-slider button): the look (Hi-Fi Deck or Coloured Pressing; light, dark or
  as the computer is set), the footstep cut, and on Windows the media keys: the keyboard's own, or
  Ctrl+Alt with Home (play/pause), Page Down (next) and Page Up (previous). They're only taken
  while a phone is connected.

The slice's width can be changed only in the settings file (`cone=`, 0-60 degrees, default 10).
Settings are saved in the config folder with the keys (`~/.config/loadtune` or
`%APPDATA%\Loadtune`). Only one receiver runs at a time; starting it again brings the existing
window to the front.

Measured on Linux (release build, streaming, window open): 7.4 MB of RAM (PSS: shared libraries
counted proportionally) and about 2% of one CPU core, including decryption and the 3D sound. The window only redraws
when something changes and draws straight into the OS's pixel buffer, with no GPU or UI
framework. Without a display (e.g. over SSH) the receiver plays and prints its status instead.

## Notes

- Tested on a Galaxy S24 (Android 17) with YouTube over the phone's hotspot.
- Apps can opt out of being captured. If the level bar stays flat while music plays, that app
  blocks it, and the app shows a warning after 5 seconds.
- The receiver follows the default output device, so switching or reconnecting Bluetooth
  headphones is picked up within ~2 seconds.
- Audio is sent as uncompressed 48 kHz stereo (~1.5 Mbit/s on the local link only), so the PC
  does almost no decoding work. The quality loss is slight: Android hands the sound over in one
  fixed format, and the PC adjusts its speed a little (below). About 300 ms of buffering smooths out Wi-Fi hiccups.
- Only media audio (music, videos) is captured; game, ringtone and notification sounds stay on
  the phone. The phone sends in ~80 ms bursts so its radio can rest in between, and
  sends no sound at all while nothing is playing.
- The phone and PC clocks never match exactly; the receiver plays up to 0.3% faster or slower
  (inaudible) to keep its buffer steady instead of skipping.

## Building

The PC app is in `desktop/` (Rust); the same code builds on Windows and Linux.

```sh
cd desktop
cargo build --release            # → target/release/loadtune (loadtune.exe on Windows)
```

- **Windows:** Rust with the MSVC build tools.
- **Android:** JDK 17 or newer and the Android SDK (its folder goes in `android/local.properties`
  as `sdk.dir=...`).
- **Linux:** needs `libasound2-dev` and `pkg-config` to build. The window works on X11 and Wayland;
  their libraries are loaded at runtime. The Windows build can be type-checked from Linux with
  `rustup target add x86_64-pc-windows-gnu` and `cargo check --target x86_64-pc-windows-gnu`.
- **Packages:** `packaging/package-linux.sh` makes the `.deb` and `.tar.gz`. `packaging/package-windows.sh`
  makes the Windows installer and `.zip` from Linux, and needs `mingw-w64`, `nsis` and `zip`.

```sh
# Test the receiver without a phone: a fake phone in pairing mode that serves 30 s of a quiet beep
cargo run --release --example fake_sender -- 30 --pair --tone
target/release/loadtune 127.0.0.1   # in a second terminal; accept its code in the window
# Also: --drift=PPM (phone clock fast/slow) and --version=N (test the mismatch message).
# The fake phone also answers discovery, but only from another machine: broadcasts don't loop back.
# Debug builds print the buffer level and speed steering every 5 s.

# Check the phone and PC crypto agree (Android unit test against values printed by the PC side)
cargo run --example crypto_vectors
cd ../android && ./gradlew testDebugUnitTest

# Packages for release: notices, then the .deb and .tar.gz
python3 packaging/notices.py && packaging/package-linux.sh

# Android app (from the project folder)
cd android
./gradlew assembleDebug          # → app/build/outputs/apk/debug/app-debug.apk
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

## Protocol

Version 3; the full description is at the top of `desktop/src/net.rs`, and the crypto in
`desktop/src/pairing.rs`.

- Discovery: the PC broadcasts `LDTN? <nonce>` on UDP 50506 on every
  network it's on (and asks each router directly, for the phone's own hotspot and USB tethering). The phone replies `LDTN <version> <port> <id>`, where
  the id only means something to a PC that knows its key; in pairing mode it adds its name.
- Stream: the PC connects to the phone on TCP 50505. Both sides send `"LDTN"` + version, then the
  PC asks to pair (code comparison, the phone committing to its key first) or to connect
  (three-way key exchange, then encrypted frames: format and audio from the phone, a ping every
  second from the PC). Either side drops the connection after 5 s of silence, and a version
  mismatch is shown on both sides.
