# Makes the setup wizard's pictures from assets/lightline.ico:
#   wizard-large*.png  the left side of the Welcome and Finish pages
#   wizard-small*.png  the top-right corner of the other pages
# Run from the repository root after the icon changes:  python installer/make_images.py
from PIL import Image

ICON = "assets/lightline.ico"
BACKGROUND = (13, 21, 38)  # LightLine's dark title bar


def icon(size):
    image = Image.open(ICON)
    image.size = (256, 256)
    return image.convert("RGBA").resize((size, size), Image.LANCZOS)


def save(name, size, mark, background):
    canvas = Image.new("RGBA", size, background)
    art = icon(mark)
    canvas.alpha_composite(art, ((size[0] - mark) // 2, (size[1] - mark) // 2))
    canvas.convert("RGB").save(f"installer/{name}.png", optimize=True)


# 100%, 150% and 200% display scaling; Inno Setup picks the closest.
for scale, suffix in [(1, ""), (1.5, "-150"), (2, "-200")]:
    save(f"wizard-large{suffix}", (round(164 * scale), round(314 * scale)),
         round(96 * scale), BACKGROUND + (255,))
    save(f"wizard-small{suffix}", (round(55 * scale), round(55 * scale)),
         round(48 * scale), (255, 255, 255, 255))
