# Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
# Additional terms under section 7 apply, including credit: see NOTICE.md.

# Converts the MIT KEMAR compact set (elevation 0) to the receiver's embedded table.
# Usage: python3 -I kemar48.py <compact/elev0 dir> <out.bin>
import sys, os, numpy as np
from scipy.signal import resample_poly
src, out = sys.argv[1], sys.argv[2]
TAPS = int(sys.argv[3]) if len(sys.argv) > 3 else 128
irs = []
for az in range(0, 181, 5):
    raw = np.fromfile(os.path.join(src, f"H0e{az:03d}a.dat"), dtype=">i2").astype(np.float64)
    pair = []
    for ear in (raw[0::2], raw[1::2]):
        r = resample_poly(ear, 160, 147)          # 44.1 kHz -> 48 kHz
        pair.append(r)
    irs.append(pair)
irs = np.array(irs)                               # [37][2][n]
n = irs.shape[2]
tail = (irs[:, :, TAPS:] ** 2).sum() / (irs ** 2).sum()
irs = irs[:, :, :TAPS]
irs /= np.sqrt((irs[0, 0] ** 2).sum())            # front, left ear: unit energy
peak = np.abs(irs).max()
scale = 32767 / peak
print(f"resampled length {n}, kept {TAPS}, energy beyond kept {tail*100:.3f}%, peak {peak:.3f}, scale {scale:.1f}")
q = np.round(irs * scale).astype("<i2")
q.tofile(out)
print("wrote", out, q.nbytes, "bytes; SCALE =", scale)
