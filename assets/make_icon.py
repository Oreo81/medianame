"""Génère le logo de medianame (assets/medianame.png et assets/medianame.ico).

    python assets/make_icon.py      (nécessite Pillow)

Clap de cinéma blanc avec une flèche (= renommer) sur fond dégradé bleu → violet.
"""
from pathlib import Path

from PIL import Image, ImageDraw

S = 1024  # dessin à 4x puis réduction pour un anti-crénelage propre
K = 4
TOP, BOTTOM = (59, 130, 246), (109, 40, 217)
INK = (67, 56, 202)
WHITE = (255, 255, 255)


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def draw(size_px: int) -> Image.Image:
    n = S * K
    s = lambda v: round(v * K)  # noqa: E731

    # fond : carré arrondi en dégradé
    grad = Image.new("RGB", (1, n))
    for y in range(n):
        grad.putpixel((0, y), lerp(TOP, BOTTOM, y / (n - 1)))
    grad = grad.resize((n, n))
    mask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, n - 1, n - 1], radius=s(210), fill=255)
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    img.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(img)

    # corps du clap
    x0, x1 = 190, 834
    d.rounded_rectangle([s(x0), s(450), s(x1), s(830)], radius=s(56), fill=WHITE)
    # bande rayée en haut du corps
    band = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    bd = ImageDraw.Draw(band)
    bd.rectangle([s(x0), s(450), s(x1), s(540)], fill=WHITE)
    for i in range(-1, 5):
        bx = x0 + 20 + i * 160
        bd.polygon([(s(bx), s(540)), (s(bx + 80), s(540)), (s(bx + 125), s(450)), (s(bx + 45), s(450))], fill=INK)
    bmask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(bmask).rounded_rectangle([s(x0), s(450), s(x1), s(600)], radius=s(56), fill=255)
    ImageDraw.Draw(bmask).rectangle([s(x0), s(540), s(x1), s(600)], fill=0)
    img.paste(band, (0, 0), bmask)

    # claquette du haut, inclinée autour de la charnière gauche
    clap = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    cd = ImageDraw.Draw(clap)
    cd.rounded_rectangle([s(x0), s(330), s(x1), s(420)], radius=s(30), fill=WHITE)
    for i in range(0, 5):
        bx = x0 + 70 + i * 160
        cd.polygon([(s(bx), s(420)), (s(bx + 80), s(420)), (s(bx + 125), s(330)), (s(bx + 45), s(330))], fill=INK)
    cmask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(cmask).rounded_rectangle([s(x0), s(330), s(x1), s(420)], radius=s(30), fill=255)
    clap_only = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    clap_only.paste(clap, (0, 0), cmask)
    clap_only = clap_only.rotate(14, resample=Image.BICUBIC, center=(s(x0 + 30), s(425)))
    img.alpha_composite(clap_only)
    # charnière
    d.ellipse([s(x0), s(395), s(x0 + 60), s(455)], fill=WHITE)

    # flèche « renommer » dans le corps
    ay = 690
    d.rounded_rectangle([s(290), s(ay - 40), s(600), s(ay + 40)], radius=s(40), fill=INK)
    d.polygon([(s(560), s(ay - 110)), (s(740), s(ay)), (s(560), s(ay + 110))], fill=INK)

    return img.resize((size_px, size_px), Image.LANCZOS)


def main():
    out = Path(__file__).resolve().parent
    big = draw(1024)
    big.resize((256, 256), Image.LANCZOS).save(out / "medianame.png")
    big.save(out / "medianame-1024.png")
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    big.save(out / "medianame.ico", sizes=[(x, x) for x in sizes])
    print("ok :", out)


if __name__ == "__main__":
    main()
