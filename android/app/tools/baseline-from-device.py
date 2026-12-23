#!/usr/bin/env python3
"""Convierte el perfil que ART juntó en un dispositivo a reglas de `src/main/baseline-prof.txt`.

Uso, con la app ya usada un rato en el dispositivo (menús, detalles, series, reproducción):

    adb shell cmd package dump-profiles io.github.drnagel.rustreamtv
    adb pull /data/misc/profman/io.github.drnagel.rustreamtv-primary.prof.txt perfil.txt
    python3 -I app/tools/baseline-from-device.py perfil.txt

Con `--add` conserva las reglas que hay y suma solo las de la app y las de las ventanas emergentes:
es lo que hace falta al agregar pantallas (un perfil completo de una app ya compilada trae también
las reglas de las bibliotecas, que ellas mismas aportan al compilar).

Un perfil base le dice a ART qué compilar al instalar la app. Sin él, Compose corre interpretado
hasta que el JIT lo calienta y, en una caja barata, los menús van lentos los primeros minutos.
(Las reglas con comodines no se expanden con este AGP, por eso se usa el perfil medido.)
"""
import os, re, sys

PRIMS = {"int": "I", "long": "J", "float": "F", "double": "D", "boolean": "Z",
         "byte": "B", "char": "C", "short": "S", "void": "V"}


def desc(t):
    t = t.strip()
    dims = 0
    while t.endswith("[]"):
        dims += 1
        t = t[:-2]
    base = PRIMS.get(t) or "L" + t.replace(".", "/") + ";"
    return "[" * dims + base


def split_args(s):
    return [a for a in (x.strip() for x in s.split(",")) if a]


rules, classes = set(), set()
section = None
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    stripped = line.strip()
    if stripped.endswith(":") and stripped[:-1] in ("hot methods", "startup methods", "post startup methods", "classes"):
        section = stripped[:-1]
        continue
    if stripped.startswith("base.apk"):
        section = None
        continue
    if section is None or not stripped:
        continue
    stripped = stripped.rstrip(",").strip()
    if section == "classes":
        classes.add("L" + stripped.replace(".", "/") + ";")
        continue
    m = re.match(r"^(\S+) (\S+)\.([^.(]+)\((.*?)\)(\[.*\])?$", stripped)
    if not m:
        continue
    ret, cls, name, args = m.groups()[:4]
    flags = "H" + ("S" if section == "startup methods" else "P" if section == "post startup methods" else "")
    sig = "(" + "".join(desc(a) for a in split_args(args)) + ")" + desc(ret)
    rules.add("%sL%s;->%s%s" % (flags, cls.replace(".", "/"), name, sig))
    classes.add("L" + cls.replace(".", "/") + ";")

ADDED = ("Lio/github/drnagel/", "Landroidx/compose/ui/window/")

out = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "src/main/baseline-prof.txt")
if "--add" in sys.argv:
    own = lambda rule: rule[rule.index("L"):].startswith(ADDED)
    rules, classes = set(filter(own, rules)), set(filter(own, classes))
    for line in open(out, encoding="utf-8"):
        line = line.strip()
        if line and not line.startswith("#"):
            (rules if "->" in line else classes).add(line)
with open(out, "w") as f:
    f.write("# Generado por app/tools/baseline-from-device.py desde un perfil medido. No editar a mano.\n")
    f.write("\n".join(sorted(rules)) + "\n" + "\n".join(sorted(classes)) + "\n")
print(len(rules), "métodos,", len(classes), "clases")
