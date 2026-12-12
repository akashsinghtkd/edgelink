"""Draws the Microsoft Store / Start menu images for the MSIX package into ./Assets.
Uses the same logo drawing as the Windows icon (pure Python, no libraries)."""
import os, sys
here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(here, "..", "windows"))
from make_icon import png

out = os.path.join(here, "Assets")
os.makedirs(out, exist_ok=True)

def write(name, w, h, logo):
    with open(os.path.join(out, name), "wb") as f:
        f.write(png(w, h, logo))

# The package can't carry a resources.pri (that needs Windows tools), so Windows
# uses these files exactly as named. They are drawn at 200% so they stay sharp
# on high-DPI screens; Windows scales them down where needed.
write("Square150x150Logo.png", 300, 300, 192)
write("Wide310x150Logo.png", 620, 300, 192)
write("Square44x44Logo.png", 88, 88, 80)
write("StoreLogo.png", 100, 100, 100)
print("wrote", len(os.listdir(out)), "images to", out)
