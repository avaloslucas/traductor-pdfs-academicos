#!/usr/bin/env python3
"""
Crea la estructura aislada para un nuevo libro bajo libros/<slug>/
y copia los archivos maestros (academico.css, app.js) desde _motor/plantilla/.

Uso:
  python _motor/scripts/nuevo_libro.py braunwald-cardiologia-2022
"""

import argparse
import json
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PLANTILLA = ROOT / "_motor" / "plantilla"


def main():
    ap = argparse.ArgumentParser(description="Crea la estructura aislada para un nuevo libro.")
    ap.add_argument("slug", help="Identificador corto (ej. braunwald-cardiologia-2022)")
    ap.add_argument("--titulo", default="", help="Título en español del libro")
    ap.add_argument("--titulo-archivo", default="", help="Nombre base del HTML único final (sin .html)")
    ap.add_argument("--subtitulo", default="", help="Subtítulo / autores / edición original")
    ap.add_argument("--kicker", default="Edición Académica Médica en Español", help="Etiqueta superior de portada")
    ap.add_argument("--ecg", action="store_true", help="Mostrar línea decorativa ECG en portada")
    args = ap.parse_args()

    slug = args.slug.strip()
    base = ROOT / "libros" / slug
    for sub in ["original", "guias", "work", "salida_html/capitulos", "salida_html/assets/css", "salida_html/assets/js", "salida_html/assets/img"]:
        (base / sub).mkdir(parents=True, exist_ok=True)

    shutil.copy2(PLANTILLA / "academico.css", base / "salida_html/assets/css/academico.css")
    shutil.copy2(PLANTILLA / "app.js", base / "salida_html/assets/js/app.js")

    meta_path = base / "libro_meta.json"
    if not meta_path.exists():
        meta = {
            "slug": slug,
            "titulo": args.titulo or slug.replace("-", " ").title(),
            "titulo_archivo": args.titulo_archivo or args.titulo or slug.replace("-", " ").title(),
            "subtitulo": args.subtitulo,
            "kicker": args.kicker,
            "mostrar_ecg": args.ecg,
        }
        meta_path.write_text(json.dumps(meta, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    print(f"Estructura creada en: {base}")
    print(f"Metadatos en:         {meta_path}")
    print(f"Coloca el PDF en:     {base / 'original'}/")


if __name__ == "__main__":
    main()
