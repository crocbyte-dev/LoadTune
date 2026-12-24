# Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
# Additional terms under section 7 apply, including credit: see NOTICE.md.

"""Writes THIRD-PARTY-NOTICES.txt: every library in the PC app, with its licence, plus fonts and data."""
import glob, json, os, subprocess, sys
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
seen, texts = {}, {}
for target in ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu"):
    out = subprocess.run(["cargo", "tree", "-e", "normal", "--target", target, "--prefix", "none", "-f", "{p}|{l}"],
                         cwd=root + "/desktop", capture_output=True, text=True, check=True).stdout
    for line in out.splitlines():
        pkg, lic = line.replace(" (*)", "").rsplit("|", 1)
        name, ver = pkg.split()[:2]
        if name != "loadtune":
            seen[(name, ver.lstrip("v"))] = lic
o = ["Loadtune includes the following third-party work.", "", "LIBRARIES (PC app)", ""]
missing = []
for (n, v), lic in sorted(seen.items()):
    d = glob.glob(os.path.expanduser(f"~/.cargo/registry/src/*/{n}-{v}"))
    files = sorted(f for f in glob.glob(d[0] + "/*") if os.path.basename(f).upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")) and os.path.isfile(f)) if d else []
    if not files: missing.append(n)
    o.append(f"{n} {v}: {lic}")
    for f in files:
        texts.setdefault(open(f, errors="replace").read().strip(), []).append(n)
o += ["", "PHONE APP", "", "Kotlin standard library, Copyright JetBrains s.r.o. and Kotlin Programming Language contributors: Apache-2.0", "",
      "FONTS (SIL Open Font License 1.1, full text below)", ""]
for f in sorted(glob.glob(root + "/licences/OFL-*.txt")):
    t = open(f).read().strip(); o.append(t.splitlines()[0]); texts.setdefault(t, []).append("font " + os.path.basename(f)[4:-4])
o += ["", "SOUND DATA", "", "Bill Gardner and Keith Martin, HRTF Measurements of a KEMAR Dummy-Head Microphone, MIT Media Lab, 1994.",
      "Copyright 1994 by the MIT Media Laboratory. Provided free with no restrictions on use, provided the authors are cited."]
apache = next(t for t in texts if "Apache License" in t and "Version 2.0" in t)
texts[apache].append("Kotlin standard library")
for t, names in texts.items():
    o += ["", "=" * 80, "Applies to: " + ", ".join(sorted(set(names))), "", t]
open(root + "/THIRD-PARTY-NOTICES.txt", "w").write("\n".join(o) + "\n")
print(len(seen), "libraries; without a licence file in the package:", missing)
