#!/usr/bin/env python3
"""
Une las partes HTML traducidas (libros/<slug>/work/cap_XX/chunks/part_*.html) en
work/cap_XX/article.html, envuelve en salida_html/capitulos/cap_XX.html y valida.

Uso:
  python _motor/scripts/unir_partes.py [--libro slug] 15 18
"""

import re
import subprocess
import sys
from pathlib import Path

PDF2ZH_PY = Path("/var/home/lucas/.local/share/uv/tools/pdf2zh/bin/python")
PY = str(PDF2ZH_PY) if PDF2ZH_PY.exists() else sys.executable
SCRIPTS = Path(__file__).resolve().parent


def stitch_chapter(cnum: int, libro: str | None = None, base_dir: str | None = None, solo_unir: bool = False):
    import json
    if base_dir:
        base = Path(base_dir)
    elif libro:
        base = Path("libros") / libro
    else:
        base = Path(".")
    slug = f"cap_{cnum:02d}"
    cdir = base / "work" / slug / "chunks"
    chunks_json = cdir / "chunks.json"
    if chunks_json.exists():
        meta = json.loads(chunks_json.read_text(encoding="utf-8"))
        parts = [Path(item["out_html"]) for item in meta]
        missing = [p for p in parts if not p.exists()]
        if missing:
            print(f"ERROR: faltan partes traducidas en {cdir}: {[p.name for p in missing]}")
            return False
    else:
        parts = sorted(cdir.glob("part_*.html"))
    if not parts:
        print(f"ERROR: no hay part_*.html en {cdir}")
        return False

    pieces = []
    for i, pf in enumerate(parts, 1):
        raw = pf.read_text(encoding="utf-8").strip()
        m = re.match(r"^\s*<article\b[^>]*>(.*)</article>\s*$", raw, re.S | re.I)
        if m:
            raw = m.group(1).strip()
        else:
            raw = re.sub(r"^\s*<article\b[^>]*>\s*", "", raw, count=1, flags=re.I)
            raw = re.sub(r"\s*</article>\s*$", "", raw, count=1, flags=re.I)
        pieces.append(f"<!-- === PARTE {i} === -->\n{raw}")

    combined = (
        f'<article class="articulo-medico" id="cap-{cnum:02d}">\n'
        + "\n\n".join(pieces)
        + "\n</article>\n"
    )
    out = base / "work" / slug / "article.html"
    out.write_text(combined, encoding="utf-8")
    print(f"Unidas {len(parts)} partes -> {out} ({len(combined):,} bytes)")

    if solo_unir:
        return True

    flag = ["--base-dir", base_dir] if base_dir else (["--libro", libro] if libro else [])
    py_exe = sys.executable if Path(sys.executable).exists() else PY
    subprocess.run([py_exe, str(SCRIPTS / "envolver_capitulo.py"), *flag, str(cnum)], check=True)
    res = subprocess.run([py_exe, str(SCRIPTS / "validar_html.py"), *flag, str(cnum)])
    return res.returncode == 0


def main():
    args = sys.argv[1:]
    libro = None
    base_dir = None
    solo_unir = False
    nums = []
    i = 0
    while i < len(args):
        if args[i] == "--libro" and i + 1 < len(args):
            libro = args[i + 1]
            i += 2
        elif args[i] == "--base-dir" and i + 1 < len(args):
            base_dir = args[i + 1]
            i += 2
        elif args[i] == "--solo-unir":
            solo_unir = True
            i += 1
        else:
            nums.append(int(args[i]))
            i += 1
    ok_all = True
    for n in nums:
        if not stitch_chapter(n, libro, base_dir, solo_unir=solo_unir):
            ok_all = False
    if not ok_all:
        sys.exit(1)


if __name__ == "__main__":
    main()
