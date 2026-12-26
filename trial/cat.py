"""cat.py <y0> <y1> [picture]: the ginger fur between two heights of the screen: middle x, middle y, how much."""
import sys
import numpy as np
from PIL import Image, ImageGrab
picture = Image.open(sys.argv[3]) if len(sys.argv) > 3 else ImageGrab.grab()
p = np.asarray(picture.convert("RGB")).astype(float)
y0, y1 = max(0, int(float(sys.argv[1]))), int(float(sys.argv[2])); r, g, b = np.moveaxis(p[y0:y1], 2, 0)
d = r - b; k = np.divide(g - b, d, out=np.zeros_like(d), where=d > 80); m = (r > 170) & (d > 80) & (k > 0.32) & (k < 0.62)
n = np.convolve(m.sum(0), np.ones(70), "valid"); x = int(n.argmax())
if n[x] < 60: print("-"); sys.exit()
ys, xs = np.nonzero(m[:, x:x + 70]); print(round(x + xs.mean(), 1), round(y0 + ys.mean(), 1), int(n[x]))
