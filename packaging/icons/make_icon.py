"""Genera el ícono de la app (PNG 1024 y 256, e .ico) a partir de icon.svg.

Uso: python3 packaging/icons/make_icon.py packaging/icons   (macOS, requiere Pillow)

icon.svg es el logo de 0.5.0 (generado con Recraft; los conceptos quedan en la carpeta local
`prototypes/logos-0.5`, que no está en el repositorio), sin el fondo blanco, encuadrado con el margen de los íconos de macOS y con un borde claro sutil para que
se vea sobre fondos oscuros). Se rasteriza con AppKit (svg2png.swift) para conservar la
transparencia.
"""
import pathlib
import subprocess
import sys
import tempfile

from PIL import Image

here = pathlib.Path(__file__).parent
out = pathlib.Path(sys.argv[1])
with tempfile.TemporaryDirectory() as tmp:
    big = pathlib.Path(tmp) / "icon.png"
    subprocess.run(
        ["swift", str(here / "svg2png.swift"), str(here / "icon.svg"), str(big), "2048"],
        check=True,
    )
    icon = Image.open(big).convert("RGBA").resize((1024, 1024), Image.LANCZOS)
icon.save(out / "icon-1024.png")
icon.resize((256, 256), Image.LANCZOS).save(out / "icon-256.png")
icon.save(out / "icon.ico", sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
