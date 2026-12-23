#!/usr/bin/env python3
"""Arma "Rustream Player.app" y el .dmg a partir del binario compilado.

Uso (desde la raíz del repositorio, después de `cargo build --release -p rustream-app`):

    python3 packaging/macos/bundle.py [--binary target/release/rustream-player] [--out dist]

Las bibliotecas de Homebrew instaladas piden el macOS de esta máquina. El .dmg de cada versión,
que tiene que abrir desde macOS 15, se arma con packaging/macos/release.py.

- Copia libmpv y todas sus dependencias que no son del sistema (Homebrew) a
  Contents/Frameworks y corrige las rutas con install_name_tool.
- Declara los esquemas rustream:// y stremio:// en el Info.plist. stremio:// solo pasa a
  Rustream si se activa en Ajustes (Launch Services).
- Firma todo con una firma local ("ad-hoc"), que en Apple Silicon es obligatoria para que
  los binarios modificados carguen. No es una firma de desarrollador: al abrir la app bajada
  de internet, macOS pide confirmarlo (clic derecho > Abrir).
"""

import argparse
import os
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

APP_NAME = "Rustream Player"
EXECUTABLE = "rustream-player"
BUNDLE_ID = "io.github.drnagel.rustream-player"
ROOT = Path(__file__).resolve().parents[2]
# Carpetas de Homebrew donde se buscan las bibliotecas que se referencian con @rpath.
PREFIXES = [Path("/opt/homebrew"), Path("/usr/local")]


def run(*args, capture=False):
    result = subprocess.run(args, check=True, text=True, capture_output=capture)
    return result.stdout if capture else None


def version():
    text = (ROOT / "Cargo.toml").read_text()
    match = re.search(r'^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"', text, re.M | re.S)
    return match.group(1) if match else "0.0.0"


def dependencies(path):
    """Las bibliotecas que carga `path`, tal como aparecen en el binario."""
    lines = run("otool", "-L", str(path), capture=True).splitlines()[1:]
    deps = []
    for line in lines:
        name = line.strip().split(" (")[0]
        if name:
            deps.append(name)
    return deps


def rpaths(path):
    out = run("otool", "-l", str(path), capture=True)
    return re.findall(r"cmd LC_RPATH\n\s+cmdsize \d+\n\s+path (.+?) \(offset", out)


def is_system(name):
    return name.startswith(("/usr/lib/", "/System/"))


def expand(name):
    """Los paquetes de Homebrew sin instalar (`--prefix`) traen marcas en lugar de rutas."""
    return (name.replace("@@HOMEBREW_PREFIX@@", str(PREFIXES[0]))
            .replace("@@HOMEBREW_CELLAR@@", str(PREFIXES[0] / "Cellar")))


def resolve(name, origin):
    """Ruta real de una dependencia, o None si es del sistema o ya está dentro de la app."""
    name = expand(name)
    if is_system(name) or name.startswith("@executable_path"):
        return None
    if name.startswith("@loader_path/"):
        return (origin.parent / name[len("@loader_path/"):]).resolve()
    if name.startswith("@rpath/"):
        rest = name[len("@rpath/"):]
        candidates = []
        for rpath in rpaths(origin):
            rpath = expand(rpath).replace("@loader_path", str(origin.parent))
            candidates.append(Path(rpath) / rest)
        candidates += [p / "lib" / rest for p in PREFIXES]
        for candidate in candidates:
            if candidate.exists():
                return candidate.resolve()
        sys.exit(f"No se encontró {name} (pedida por {origin})")
    return Path(name).resolve()


def bundle_libraries(executable, frameworks):
    """Copia las dependencias no del sistema y corrige las rutas, de forma recursiva."""
    copied = {}  # nombre del archivo -> ruta original
    pending = [(executable, executable)]  # (archivo dentro de la app, ruta original)
    while pending:
        target, origin = pending.pop()
        for name in dependencies(target):
            real = resolve(name, origin)
            if real is None:
                continue
            file_name = real.name
            if real == origin.resolve():
                continue
            new_name = f"@executable_path/../Frameworks/{file_name}"
            if file_name not in copied:
                copied[file_name] = real
                destination = frameworks / file_name
                shutil.copy2(real, destination)
                os.chmod(destination, 0o755)
                run("install_name_tool", "-id", new_name, str(destination), capture=True)
                pending.append((destination, real))
            run("install_name_tool", "-change", name, new_name, str(target), capture=True)
    return copied


def min_macos(files):
    """La versión de macOS más nueva que pide alguno de los binarios (minos de LC_BUILD_VERSION).

    Las bibliotecas de Homebrew se compilan para la versión del sistema donde se instalan, así que
    el .dmg sirve desde esa versión en adelante; el Info.plist lo declara para que macOS avise
    en vez de cerrar la app al abrirla."""
    best = (11, 0)
    for path in files:
        out = run("otool", "-l", str(path), capture=True)
        for found in re.findall(
            r"(?:minos|LC_VERSION_MIN_MACOSX\n\s+cmdsize \d+\n\s+version) (\d+)\.(\d+)", out):
            best = max(best, (int(found[0]), int(found[1])))
    return f"{best[0]}.{best[1]}"


def make_icns(resources):
    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "AppIcon.iconset"
        iconset.mkdir()
        source = ROOT / "packaging/icons/icon-1024.png"
        for size in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                pixels = size * scale
                suffix = "@2x" if scale == 2 else ""
                run("sips", "-z", str(pixels), str(pixels), str(source),
                    "--out", str(iconset / f"icon_{size}x{size}{suffix}.png"), capture=True)
        run("iconutil", "-c", "icns", str(iconset), "-o", str(resources / "AppIcon.icns"))


def info_plist(version, minimum):
    return {
        "CFBundleName": APP_NAME,
        "CFBundleDisplayName": APP_NAME,
        "CFBundleExecutable": EXECUTABLE,
        "CFBundleIdentifier": BUNDLE_ID,
        "CFBundleIconFile": "AppIcon",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "CFBundleInfoDictionaryVersion": "6.0",
        "LSMinimumSystemVersion": minimum,
        "LSApplicationCategoryType": "public.app-category.entertainment",
        "NSHighResolutionCapable": True,
        "NSHumanReadableCopyright": "Rustream Player — licencia MIT",
        # Chromecast: macOS pide permiso de "Red local" para buscar dispositivos y conectarse.
        "NSLocalNetworkUsageDescription":
            "Rustream busca Chromecast en tu red para enviarles lo que estás viendo.",
        "NSBonjourServices": ["_googlecast._tcp"],
        "CFBundleURLTypes": [
            {"CFBundleURLName": "Rustream addon", "CFBundleURLSchemes": ["rustream"]},
            {"CFBundleURLName": "Stremio addon", "CFBundleURLSchemes": ["stremio"],
             "LSHandlerRank": "Alternate"},
        ],
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(ROOT / "target/release" / EXECUTABLE))
    parser.add_argument("--out", default=str(ROOT / "dist"))
    parser.add_argument("--no-dmg", action="store_true")
    parser.add_argument("--prefix", help="carpeta armada con fetch_mpv.py, en vez de Homebrew")
    args = parser.parse_args()
    if args.prefix:
        PREFIXES[:] = [Path(args.prefix).resolve()]

    binary = Path(args.binary)
    if not binary.exists():
        sys.exit(f"No existe {binary}: compilar antes con `cargo build --release -p rustream-app`.")
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    app = out / f"{APP_NAME}.app"
    if app.exists():
        shutil.rmtree(app)
    contents = app / "Contents"
    macos = contents / "MacOS"
    frameworks = contents / "Frameworks"
    resources = contents / "Resources"
    for folder in (macos, frameworks, resources):
        folder.mkdir(parents=True)

    executable = macos / EXECUTABLE
    shutil.copy2(binary, executable)
    copied = bundle_libraries(executable, frameworks)
    print(f"Bibliotecas copiadas: {len(copied)}")

    ver = version()
    minimum = min_macos([executable, *frameworks.iterdir()])
    print(f"macOS mínimo: {minimum}")
    with open(contents / "Info.plist", "wb") as f:
        plistlib.dump(info_plist(ver, minimum), f)
    (contents / "PkgInfo").write_text("APPL????")
    make_icns(resources)
    for name in ("LICENSE", "packaging/THIRD-PARTY-NOTICES.md"):
        shutil.copy2(ROOT / name, resources / Path(name).name)

    # Firma local: primero las bibliotecas, después la app entera.
    for lib in sorted(frameworks.iterdir()):
        run("codesign", "--force", "--sign", "-", str(lib), capture=True)
    run("codesign", "--force", "--sign", "-", str(app), capture=True)
    run("codesign", "--verify", "--strict", str(app))
    print(f"Listo: {app}")

    if args.no_dmg:
        return
    arch = run("uname", "-m", capture=True).strip()
    dmg = out / f"Rustream-Player-{ver}-macos-{arch}.dmg"
    if dmg.exists():
        dmg.unlink()
    with tempfile.TemporaryDirectory() as tmp:
        staging = Path(tmp) / "dmg"
        staging.mkdir()
        shutil.copytree(app, staging / app.name, symlinks=True)
        os.symlink("/Applications", staging / "Applications")
        # `diskutil image` reemplaza a `hdiutil` (obsoleto desde macOS 26). En macOS 15 existe
        # pero con otras opciones, así que si falla se usa hdiutil.
        made = subprocess.run(
            ["diskutil", "image", "create", "from", "--format", "UDZO",
             "--volumeName", APP_NAME, str(staging), str(dmg)],
            capture_output=True).returncode == 0
        if not made:
            if dmg.exists():
                dmg.unlink()
            run("hdiutil", "create", "-volname", APP_NAME, "-srcfolder", str(staging),
                "-ov", "-format", "UDZO", str(dmg), capture=True)
    print(f"Listo: {dmg}")


if __name__ == "__main__":
    main()
