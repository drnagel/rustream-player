#!/usr/bin/env python3
"""Baja libmpv y sus dependencias, precompiladas por Homebrew para otra versión de macOS.

    python3 packaging/macos/fetch_mpv.py carpeta [--tag arm64_sequoia]

Homebrew instala siempre los paquetes de la versión de macOS de la máquina, y un .dmg armado con
ellos no abre en versiones anteriores. Este script arma en `carpeta` un prefijo aparte (`lib`,
`opt`, `Cellar`) con los paquetes de `--tag`, sin tocar lo que haya instalado. Lo usa release.py.

Las direcciones y las sumas SHA-256 salen del catálogo de Homebrew (formulae.brew.sh).
"""

import argparse
import concurrent.futures
import hashlib
import json
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path

API = "https://formulae.brew.sh/api/formula/{}.json"
# Programas que mpv usa aparte: no son bibliotecas y no van dentro de la app.
SKIP = {"yt-dlp", "deno"}


class NoAuthRedirect(urllib.request.HTTPRedirectHandler):
    """El registro redirige a otro servidor, que no tiene que recibir la autorización."""

    def redirect_request(self, *args):
        new = super().redirect_request(*args)
        if new is not None:
            new.headers.pop("Authorization", None)
        return new


OPENER = urllib.request.build_opener(NoAuthRedirect)


def get(url, headers=None):
    request = urllib.request.Request(url, headers={"User-Agent": "curl/8", **(headers or {})})
    for attempt in range(3):
        try:
            with OPENER.open(request, timeout=60) as response:
                return response.read()
        except OSError:
            if attempt == 2:
                raise


def formulas(root):
    """`root` y todo lo que necesita al ejecutarse, por nombre."""
    found = {}
    level = {root}
    with concurrent.futures.ThreadPoolExecutor(12) as pool:
        while level:
            for data in pool.map(lambda n: json.loads(get(API.format(n))), sorted(level)):
                found[data["name"]] = data
            level = {d for f in found.values() for d in f["dependencies"]} - set(found) - SKIP
    return found


def download(formula, tag, cache):
    files = formula["bottle"]["stable"]["files"]
    entry = files.get(tag) or files.get("all")
    if entry is None:
        sys.exit(f"{formula['name']} no tiene paquete para {tag}")
    path = cache / f"{entry['sha256']}.tar.gz"
    if not path.exists():
        # Autorización anónima: la misma que usa Homebrew para sus paquetes públicos.
        data = get(entry["url"], {"Authorization": "Bearer QQ=="})
        if hashlib.sha256(data).hexdigest() != entry["sha256"]:
            sys.exit(f"{formula['name']}: la suma SHA-256 no coincide")
        partial = path.with_suffix(".part")
        partial.write_bytes(data)
        partial.rename(path)
    return path


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("prefix")
    parser.add_argument("--tag", default="arm64_sequoia")
    args = parser.parse_args()

    prefix = Path(args.prefix).resolve()
    cache = prefix / "downloads"
    cache.mkdir(parents=True, exist_ok=True)
    for name in ("Cellar", "opt", "lib"):
        shutil.rmtree(prefix / name, ignore_errors=True)
        (prefix / name).mkdir()

    found = formulas("mpv")
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        archives = dict(zip(found, pool.map(lambda f: download(f, args.tag, cache), found.values())))
    for name, archive in sorted(archives.items()):
        subprocess.run(["tar", "-xzf", str(archive), "-C", str(prefix / "Cellar")], check=True)
        keg = next((prefix / "Cellar" / name).iterdir())
        (prefix / "opt" / name).symlink_to(keg)
        if not found[name]["keg_only"]:
            for lib in (keg / "lib").glob("*.dylib"):
                link = prefix / "lib" / lib.name
                if not link.is_symlink():
                    link.symlink_to(lib)
    size = sum(a.stat().st_size for a in archives.values()) / 1e6
    print(f"{len(archives)} paquetes ({size:.0f} MB) en {prefix}; mpv {found['mpv']['versions']['stable']}")


if __name__ == "__main__":
    main()
