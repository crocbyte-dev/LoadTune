The .ttf files are Latin-only subsets of open-licensed fonts from Google Fonts, for the window's text
(licences in ../../licences): Gugi and Barlow for Hi-Fi Deck, Shrikhand and Figtree for Coloured
Pressing. The phone app uses the same files. Made with:
  pyftsubset <font>.ttf --unicodes="U+0020-007E,U+00A0-017F,U+2010-2027,U+2030-203A,U+20AC,U+2212" --layout-features=kern --no-hinting --desubroutinize
(Figtree's two weights, 500 and 650, were first cut from its variable font with fonttools instancer.)

icon.ico, icon.png and icon64.rgba (64x64 raw RGBA) are drawn from ../../design/logo.svg.

kemar48.bin holds head-related impulse responses for the 3D placement (src/spatial.rs), from the
MIT KEMAR "compact" set, elevation 0, azimuths 0-180 degrees in 5-degree steps:
  Bill Gardner and Keith Martin, "HRTF Measurements of a KEMAR Dummy-Head Microphone",
  MIT Media Lab, 1994 (https://sound.media.mit.edu/resources/KEMAR.html).
  "This data is Copyright 1994 by the MIT Media Laboratory. It is provided free with no
  restrictions on use, provided the authors are cited when the data is used in any research or
  commercial application."
Converted with tools/kemar48.py: resampled from 44.1 to 48 kHz, cut to 128 taps (keeps 99.99% of
the energy), scaled so the front response at the left ear has unit energy, and stored as
little-endian i16 in the order [azimuth step][ear: left, right][tap], divided by 41409.6 to use.
