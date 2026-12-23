#!/usr/bin/env python3
"""Arma el .dmg de una versión en esta Mac y, si se pide, lo agrega al release en borrador.

    python3 packaging/macos/release.py             # arma y revisa dist/Rustream-Player-X.Y.Z-….dmg
    python3 packaging/macos/release.py --upload    # además lo sube al borrador vX.Y.Z

El .dmg no se arma en GitHub porque sus máquinas con macOS a veces tardan horas en estar libres.
Hace falta una Mac con Apple Silicon, Rust, Xcode y, para subirlo, `gh`. Sirve desde macOS 15,
sin importar la versión de esta máquina: ver fetch_mpv.py.
"""

import argparse
import json
import os
import plistlib
import subprocess
import sys
from pathlib import Path

import bundle

ROOT = bundle.ROOT
MINIMUM = "15.0"
TAG = "arm64_sequoia"
WORK = ROOT / "target/macos-release"
OUT = ROOT / "dist"


def output(*args):
    return subprocess.run(args, check=True, text=True, capture_output=True, cwd=ROOT).stdout.strip()


def check_tag(tag):
    """Lo que se sube tiene que salir exactamente del código del tag."""
    if output("git", "status", "--porcelain"):
        sys.exit("Hay cambios sin guardar en un commit: el .dmg no coincidiría con el tag.")
    remote = output("git", "ls-remote", "origin", f"refs/tags/{tag}", f"refs/tags/{tag}^{{}}")
    if not remote:
        sys.exit(f"El tag {tag} no está en GitHub.")
    # La última línea es el commit al que apunta (los tags anotados tienen dos).
    if remote.splitlines()[-1].split()[0] != output("git", "rev-parse", "HEAD"):
        sys.exit(f"El commit actual no es el del tag {tag}.")


def build(prefix):
    home = Path.home()
    cargo = Path(os.environ.get("CARGO_HOME", home / ".cargo"))
    # Sin esto, el ejecutable lleva las rutas de esta máquina, con el nombre del usuario.
    # Vale la última regla que coincide: de la más general a la más específica.
    remap = [(home, "/home"), (cargo, "/cargo"), (ROOT, "/rustream")]
    env = dict(
        os.environ,
        MPV_LIB_DIR=str(prefix / "lib"),
        MACOSX_DEPLOYMENT_TARGET=MINIMUM,
        CARGO_TARGET_DIR=str(WORK / "build"),
        CARGO_ENCODED_RUSTFLAGS="\x1f".join(f"--remap-path-prefix={a}={b}" for a, b in remap),
        CC_SHELL_ESCAPED_FLAGS="1",
        CFLAGS=" ".join(f"'-ffile-prefix-map={a}={b}'" for a, b in remap),
        CXXFLAGS=" ".join(f"'-ffile-prefix-map={a}={b}'" for a, b in remap),
    )
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "rustream-app"],
                   check=True, cwd=ROOT, env=env)
    return WORK / "build/release" / bundle.EXECUTABLE


def check_app(app):
    contents = app / "Contents"
    with open(contents / "Info.plist", "rb") as f:
        info = plistlib.load(f)
    if info["LSMinimumSystemVersion"] != MINIMUM:
        sys.exit(f"La app pide macOS {info['LSMinimumSystemVersion']} y no {MINIMUM}.")
    private = [str(Path.home()).encode(), str(ROOT).encode()]
    for path in [contents / "MacOS" / bundle.EXECUTABLE, *(contents / "Frameworks").iterdir()]:
        for name in bundle.dependencies(path):
            if not bundle.is_system(name) and not name.startswith("@executable_path/"):
                sys.exit(f"{path.name} busca {name} fuera de la app.")
        data = path.read_bytes()
        for text in private:
            if text in data:
                at = data.index(text)
                sys.exit(f"{path.name} incluye una ruta de esta máquina: {data[at:at + 120]!r}")
    print(f"Revisado: macOS {MINIMUM}, sin bibliotecas de afuera ni rutas de esta máquina")


def check_draft(tag):
    found = subprocess.run(["gh", "release", "view", tag, "--json", "isDraft"],
                           text=True, capture_output=True, cwd=ROOT)
    if found.returncode != 0:
        sys.exit(f"No hay release {tag} (el borrador se crea cuando termina Release en GitHub): "
                 f"{found.stderr.strip()}")
    if not json.loads(found.stdout)["isDraft"]:
        sys.exit(f"{tag} ya está publicada: no se reemplaza su .dmg.")


def upload(tag, dmg):
    check_draft(tag)
    subprocess.run(["gh", "release", "upload", tag, str(dmg), "--clobber"], check=True, cwd=ROOT)
    assets = json.loads(output("gh", "release", "view", tag, "--json", "assets"))["assets"]
    print(f"{tag} en borrador, con {len(assets)} archivos:")
    for asset in assets:
        print(f"  {asset['name']} ({asset['size'] / 1e6:.1f} MB)")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--upload", action="store_true", help="agregarlo al release en borrador")
    args = parser.parse_args()

    version = bundle.version()
    tag = f"v{version}"
    if args.upload:
        check_tag(tag)
        check_draft(tag)

    here = Path(__file__).parent
    prefix = WORK / "mpv"
    subprocess.run([sys.executable, str(here / "fetch_mpv.py"), str(prefix), "--tag", TAG], check=True)
    binary = build(prefix)
    subprocess.run([sys.executable, str(here / "bundle.py"), "--prefix", str(prefix),
                    "--binary", str(binary), "--out", str(OUT)], check=True)
    check_app(OUT / f"{bundle.APP_NAME}.app")
    dmg = OUT / f"Rustream-Player-{version}-macos-arm64.dmg"
    if args.upload:
        upload(tag, dmg)


if __name__ == "__main__":
    main()
