# Loadtune

![Loadtune on a phone and a PC](docs/screenshots/banner.png)

**Play your phone's music in your PC's headphones, without a browser tab or music app on the PC.**

Loadtune sends the music playing on your Android phone to a tiny app on your Windows or Linux PC, over
Wi-Fi or a USB cable. Your laptop keeps its memory for the game, and you change songs on the phone, or
from the PC, without leaving the game.

![The PC app in its four looks](docs/screenshots/pc.png)

[Watch it working](docs/demo.mp4) (52 seconds, with sound).

## What it does

- **Saves memory:** the PC app needs only a few megabytes (about 7 MB measured on Linux), where a
  browser tab can take hundreds.
- **Places the music around you:** drag the needle on the record, and the music stays there, out of the
  way of your game.
- **Footstep cut:** softens the part of the music that hides footsteps.
- **Controls:** play, pause and skip from the PC, with song titles if you want them. On Windows, the
  keyboard's media keys work too.
- **Wi-Fi or USB cable:** it finds the phone by itself and switches to the cable when it's there.
- **Private:** paired with a code, encrypted, no account, no ads, nothing collected.
- **Two looks,** Hi-Fi Deck and Coloured Pressing, each in light and dark.

## Download

Get the files from the [latest release](../../releases/latest).

| | File | Needs |
|---|---|---|
| Windows | `Loadtune-Setup-….exe` | 64-bit Windows 10 or 11. Installs without administrator rights |
| Windows, without installing | `loadtune-…-windows-x64.zip` | The same app. Unzip and run `Loadtune.exe` |
| Ubuntu, Mint, Debian | `loadtune_…_amd64.deb` | glibc 2.39 or newer (Ubuntu 24.04, Mint 22, Debian 13) |
| Other Linux | `loadtune-…-linux-x86_64.tar.gz` | glibc 2.39 or newer |
| Phone | `Loadtune-….apk` | Android 10 or newer. Allow your browser to install apps when Android asks |

The Windows files aren't signed, so Windows may warn about an unknown publisher: choose **More info**, then
**Run anyway**.

## Setting it up

<img src="docs/screenshots/phone-setup.png" width="640" alt="The setup steps on the phone">

The phone app shows these steps the first time it opens. They're also in its settings.

1. Install Loadtune on the PC and open it.
2. Put the phone and PC on the same Wi-Fi, or connect a USB cable and turn on **USB tethering**.
3. On the phone, tap **Start sharing** and allow what Android asks. When it asks what to share, choose
   **a single app, then Loadtune**. Music from any app still comes through.
4. The first time, both screens show a code. If it's the same, accept on both. Then play music.

If the PC can't find the phone, start it with the phone's IP address: `loadtune 192.168.1.30`.

## Good to know

- **Snapchat and some other apps may say you're screen recording** if you share the entire screen.
  Loadtune only takes the sound, but Android uses one permission for both. Sharing only Loadtune avoids
  that on Android 15 and newer. On older versions, stop sharing before you open such an app.
- **There's a slight loss in quality,** which most people won't hear.
- **There's a delay of about a third of a second.** That's fine for music, but video on the phone will be
  out of step.
- **The phone uses more battery and gets a little warm,** more so with a hotspot or USB tethering.
- **Spotify doesn't work.** It blocks other apps from capturing its sound, and so do most film and TV apps,
  such as Netflix. Loadtune respects that. YouTube works. To check another app, play something in it: if
  the ring on the phone app's record moves, it works.

More answers are in the app, under **About**. How it all works, how to build it, and the protocol are in
[docs/DETAILS.md](docs/DETAILS.md).

## Privacy

Loadtune collects nothing. See the [privacy policy](docs/privacy.html).

## Problems and ideas

Please open an issue. For a problem, say which phone, Android version and PC system you have, and whether
you used Wi-Fi or USB.

## How it was made

The concept, the design and everything else about Loadtune, including the testing, are mine (Crocbyte). I
used [Claude](https://claude.ai), Anthropic's AI, to make the software.

Loadtune isn't affiliated with or endorsed by Anthropic, Spotify, YouTube, Snapchat or Google.

## Licence

Copyright © 2026 **Crocbyte**. Loadtune is free software under the
[GNU General Public License, version 3](LICENSE), with extra terms on credit in [NOTICE.md](NOTICE.md).
In short:

- You can use, study, change and share it, and even charge for it.
- If you share it or something based on it, give people the source code under the same licence.
- Keep the credit: *Based on Loadtune by Crocbyte*, with a link here.
- Give changed versions their own name and logo.

It includes open-source libraries, fonts and sound data by others, listed in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
