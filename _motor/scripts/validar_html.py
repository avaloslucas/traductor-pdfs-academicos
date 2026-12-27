#!/usr/bin/env python3
"""
Validador estructural y de integridad para cada capítulo HTML traducido (cap_XX.html).
Comprueba:
- Existencia de <article id="cap-XX">, encabezado <h1>, caja indispensable, sección de guías y referencias en inglés.
- Coincidencia 100% de figuras recortadas en manifest.json vs <img src="..."> en el HTML (y que los archivos existan).
- Presencia de todas las tablas numeradas del manifiesto.
- Proporción de palabras (español vs inglés) para detectar posibles resúmenes u omisiones.
- Etiquetas HTML básicas balanceadas y ausencia de placeholders sin resolver.
"""

import json
import re
import sys
from html import unescape
from pathlib import Path

CAP_DIR = Path("salida_html/capitulos")
WORK_DIR = Path("work")


def strip_tags(s: str) -> str:
    return unescape(re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", s))).strip()


def validate_chapter(cnum: int, direct_mode: bool = False, no_guidelines: bool = False):
    slug = f"cap_{cnum:02d}"
    html_path = CAP_DIR / f"{slug}.html"
    manifest_path = WORK_DIR / slug / "manifest.json"
    errors = []
    warnings = []

    if not html_path.exists():
        return {"chapter": cnum, "status": "MISSING", "errors": [f"No existe {html_path}"], "warnings": []}

    html = html_path.read_text(encoding="utf-8")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8")) if manifest_path.exists() else {}

    # Check required structural sections
    if f'id="cap-{cnum:02d}"' not in html:
        errors.append(f'Falta id="cap-{cnum:02d}" en <article>')
    if "<h1" not in html:
        errors.append("Falta <h1>")
    if not direct_mode and ('caja-indispensable' not in html or 'data-indispensable="true"' not in html):
        errors.append("Falta caja de Puntos Indispensables")
    if not direct_mode and not no_guidelines and 'actualizacion-guias' not in html:
        errors.append("Falta sección .actualizacion-guias")
    if manifest.get("word_count_refs_en", 0) > 50 and 'referencias' not in html:
        errors.append("Falta sección de referencias en inglés")

    # Check figures
    expected_figs = manifest.get("figures", [])
    html_imgs = [m[1] for m in re.findall(r'src=(["\'])(\.\./assets/img/[^"\']+)\1', html)]
    html_img_set = set(html_imgs)
    missing_refs = []
    missing_files = []
    for f in expected_figs:
        rel = f.get("image_rel", "")
        if not rel:
            continue
        fp = Path(f.get("image_file", ""))
        if not fp.exists():
            fp = CAP_DIR.parent.parent / fp
        if not fp.exists():
            missing_files.append(rel)
        if rel not in html_img_set:
            missing_refs.append(f"{f['id']} ({rel})")
    if missing_files:
        errors.append(f"Archivos PNG faltantes en disco: {len(missing_files)} -> {missing_files[:5]}")
    if missing_refs:
        errors.append(f"Figuras del manifiesto NO insertadas en HTML: {len(missing_refs)} -> {missing_refs[:8]}")

    # Check tables
    expected_tbls = manifest.get("tables", [])
    for t in expected_tbls:
        safe_id = re.sub(r"[^A-Za-z0-9]+", "-", str(t["id"]).strip()).strip("-").lower()
        tid = t.get("html_id") or f"tabla-{safe_id}"
        if tid not in html and f"Tabla {t['id']}" not in html and f"Table {t['id']}" not in html:
            warnings.append(f"Tabla {t['id']} no detectada en HTML")

    # Check leftover placeholders
    for pat in [r"\[\[FIGURA:", r"\[\[TABLA:", r"\[\[PAGINA_PDF:", r"\[\[RANGO_PDF:", r"TODO:", r"Lorem ipsum"]:
        if re.search(pat, html):
            errors.append(f"Placeholder sin resolver detectado: {pat}")

    # Check word ratio (only inside <article>, excluding references/guidelines/outline chrome)
    art_m = re.search(r"<article\b[^>]*>(.*?)</article>", html, re.S | re.I)
    art_body = art_m.group(1) if art_m else html
    art_body = re.split(r'<section[^>]*class="[^"]*referencias[^"]*"', art_body, flags=re.I)[0]
    art_body = re.sub(r'<section[^>]*class="[^"]*actualizacion-guias[^"]*"[^>]*>.*?</section>', "", art_body, flags=re.S | re.I)
    art_body = re.sub(r'<nav[^>]*class="[^"]*cap-esquema[^"]*"[^>]*>.*?</nav>', "", art_body, flags=re.S | re.I)
    body_words_es = len(strip_tags(art_body).split())
    body_words_en = manifest.get("word_count_body_en", 0)
    ratio = (body_words_es / body_words_en) if body_words_en > 0 else 1.0
    if body_words_en > 500 and ratio < 0.72:
        errors.append(f"Posible omisión/resumen: ratio palabras ES/EN = {ratio:.2f} ({body_words_es} ES vs {body_words_en} EN)")
    elif body_words_en > 500 and ratio < 0.85:
        warnings.append(f"Ratio ES/EN ligeramente bajo: {ratio:.2f} ({body_words_es} ES vs {body_words_en} EN)")

    # Check balanced core tags
    for tag in ["article", "section", "figure", "table", "aside"]:
        op = len(re.findall(rf"<{tag}\b", html, re.I))
        cl = len(re.findall(rf"</{tag}>", html, re.I))
        if op != cl:
            errors.append(f"Etiqueta <{tag}> desbalanceada: {op} aperturas vs {cl} cierres")

    # Image quality checks (tiny, extreme strips, duplicate hashes inside same chapter)
    try:
        import hashlib
        from PIL import Image
        seen_hashes = {}
        for rel in sorted(html_img_set):
            fp = (html_path.parent / rel).resolve()
            if not fp.exists():
                continue
            sz_kb = fp.stat().st_size / 1024.0
            h = hashlib.sha256(fp.read_bytes()).hexdigest()
            if h in seen_hashes:
                warnings.append(f"Imagen duplicada exacta en capítulo: {rel} == {seen_hashes[h]}")
            else:
                seen_hashes[h] = rel
            with Image.open(fp) as im:
                w, ht = im.size
            ar = w / max(1, ht)
            if w < 180 or ht < 100 or sz_kb < 4.0:
                warnings.append(f"Imagen muy pequeña/diminuta ({w}x{ht}px, {sz_kb:.1f} KB): {rel}")
            elif ar > 6.5 or ar < 0.15:
                warnings.append(f"Posible recorte de franja extrema (ar={ar:.1f}, {w}x{ht}px): {rel}")
    except Exception as exc:
        warnings.append(f"No se pudo inspeccionar calidad de imágenes: {exc}")

    status = "FAIL" if errors else ("WARN" if warnings else "PASS")
    return {
        "chapter": cnum,
        "status": status,
        "words_es": body_words_es,
        "words_en": body_words_en,
        "ratio": round(ratio, 2),
        "figs_ok": len(expected_figs) - len(missing_refs),
        "figs_total": len(expected_figs),
        "tbls_total": len(expected_tbls),
        "errors": errors,
        "warnings": warnings,
    }


def parse_libro_arg(args):
    libro_dir = Path(".")
    direct_mode = False
    no_guidelines = False
    rest = []
    i = 0
    while i < len(args):
        if args[i] == "--libro" and i + 1 < len(args):
            libro_dir = Path("libros") / args[i + 1]
            i += 2
        elif args[i] == "--base-dir" and i + 1 < len(args):
            libro_dir = Path(args[i + 1])
            i += 2
        elif args[i] == "--directo":
            direct_mode = True
            i += 1
        elif args[i] == "--sin-guias":
            no_guidelines = True
            i += 1
        else:
            rest.append(args[i])
            i += 1
    return libro_dir, direct_mode, no_guidelines, rest


def main():
    global CAP_DIR, WORK_DIR
    libro_dir, direct_mode, no_guidelines, rest = parse_libro_arg(sys.argv[1:])
    CAP_DIR = libro_dir / "salida_html/capitulos"
    WORK_DIR = libro_dir / "work"
    if rest:
        nums = [int(x) for x in rest]
    else:
        found = set()
        for p in WORK_DIR.glob("cap_*/manifest.json"):
            if (m := re.search(r"cap_(\d+)", p.parent.name)):
                found.add(int(m.group(1)))
        for p in CAP_DIR.glob("cap_*.html"):
            if (m := re.search(r"cap_(\d+)\.html", p.name)):
                found.add(int(m.group(1)))
        nums = sorted(found) if found else list(range(1, 33))
    passed = failed = missing = 0
    for n in nums:
        r = validate_chapter(n, direct_mode=direct_mode, no_guidelines=no_guidelines)
        if r["status"] == "MISSING":
            missing += 1
            print(f"Cap {n:02d}: [FALTA]")
            continue
        mark = "OK" if r["status"] == "PASS" else ("AVISO" if r["status"] == "WARN" else "ERROR")
        print(
            f"Cap {n:02d}: [{mark}] {r['words_es']:6d}/{r['words_en']:6d} pal ({r['ratio']:.2f}x) | "
            f"figs {r['figs_ok']}/{r['figs_total']} | tbls {r['tbls_total']}"
        )
        for e in r["errors"]:
            print(f"   CRÍTICO: {e}")
        for w in r["warnings"]:
            print(f"   AVISO:   {w}")
        if r["status"] == "FAIL":
            failed += 1
        else:
            passed += 1
    print(f"\nResumen: {passed} aprobados/con aviso | {failed} con error | {missing} pendientes")
    sys.exit(1 if failed > 0 else 0)


if __name__ == "__main__":
    main()
