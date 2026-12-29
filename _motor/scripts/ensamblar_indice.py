#!/usr/bin/env python3
"""
Ensambla todos los capítulos individuales (salida_html/capitulos/cap_XX.html)
en un único documento maestro navegable (salida_html/index.html) con:
- Portada editorial y estadísticas globales
- Índice lateral multinivel (capítulos + secciones)
- Buscador interactivo precompilado (funciona offline en file:// sin CORS)
- Rutas de imágenes ajustadas a assets/img/cap_XX/...
"""

import json
import re
import unicodedata
from pathlib import Path
from html import unescape

CAP_DIR = Path("salida_html/capitulos")
OUT_INDEX = Path("salida_html/index.html")
SEARCH_JS = Path("salida_html/assets/js/search-index.js")

TAG_STRIP_RE = re.compile(r"<[^>]+>")


def strip_tags(s: str) -> str:
    return unescape(re.sub(r"\s+", " ", TAG_STRIP_RE.sub(" ", s))).strip()


def norm_search(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFD", s) if unicodedata.category(c) != "Mn"
    ).lower()


def extract_article(html_text: str):
    m = re.search(r"(<article\b[^>]*>.*?</article>)", html_text, re.S | re.I)
    if not m:
        return None
    art = m.group(1)
    # Fix relative image paths (../assets/, ./../assets/, /assets/) -> assets/
    art = re.sub(r'(src|href)=(["\'])(?:\./)?(?:\.\./|/)assets/', r'\1=\2assets/', art, flags=re.I)
    # Rewrite inter-chapter links to internal anchors inside master index.html
    art = re.sub(r'href="cap_(\d+)\.html#([^"]+)"', r'href="#\2"', art)
    art = re.sub(r'href="cap_(\d+)\.html"', lambda mm: f'href="#cap-{int(mm.group(1)):02d}"', art)
    # Ensure every content image is lazy-loaded and async-decoded for fast scroll/open
    art = re.sub(r'<img\b(?![^>]*loading=)', '<img loading="lazy"', art, flags=re.I)
    art = re.sub(r'<img\b(?![^>]*decoding=)', '<img decoding="async"', art, flags=re.I)
    return art


def extract_headings(article_html: str):
    """Extract h1 title and h2 headings with IDs for sidebar TOC."""
    h1m = re.search(r"<h1[^>]*>(.*?)</h1>", article_html, re.S | re.I)
    title = strip_tags(h1m.group(1)) if h1m else "Capítulo"
    h2s = []
    for m in re.finditer(r'<h2\b[^>]*id="([^"]+)"[^>]*>(.*?)</h2>', article_html, re.S | re.I):
        h2s.append((m.group(1), strip_tags(m.group(2))))
    return title, h2s


def build_search_records(cap_num: int, cap_title: str, article_html: str):
    """Extract compact search records for client-side instant search."""
    recs = []
    art_id_m = re.search(r'<article\b[^>]*id="([^"]+)"', article_html)
    art_id = art_id_m.group(1) if art_id_m else f"cap-{cap_num:02d}"

    # Precompute character ranges for <section class="actualizacion-guias"...> and indispensable boxes
    guias_ranges = [
        (gm.start(), gm.end())
        for gm in re.finditer(r'<section\b[^>]*class="[^"]*actualizacion-guias[^"]*"[^>]*>.*?</section>', article_html, re.S | re.I)
    ]
    indisp_ranges = [
        (im.start(), im.end())
        for im in re.finditer(r'<(?:aside|div)\b[^>]*data-indispensable="true"[^>]*>.*?</(?:aside|div)>', article_html, re.S | re.I)
    ]

    def in_ranges(pos, ranges):
        return any(a <= pos < b for a, b in ranges)

    # Track current heading id as we scan blocks (backreference \2 avoids closing on nested </p>)
    cur_id = art_id
    block_re = re.compile(
        r'(<(h2|h3|p|li|figcaption|tr)\b([^>]*)>(.*?)</\2>)',
        re.S | re.I,
    )
    for m in block_re.finditer(article_html):
        pos = m.start()
        attrs = m.group(3)
        inner = m.group(4)
        idm = re.search(r'id="([^"]+)"', attrs)
        if idm:
            cur_id = idm.group(1)
        txt = strip_tags(inner)
        if len(txt) < 20:
            continue
        full_tag = m.group(1).lower()
        if in_ranges(pos, guias_ranges) or "actualizacion-guias" in attrs:
            typ = "Guías"
        elif in_ranges(pos, indisp_ranges) or "indispensable" in attrs or "perla-clinica" in attrs or "indispensable" in inner:
            typ = "Indispensable"
        elif full_tag.startswith("<figcaption"):
            typ = "Figura"
        elif full_tag.startswith("<h2") or full_tag.startswith("<h3"):
            typ = "Sección"
        else:
            typ = "Texto"
        snippet = txt[:320]
        recs.append({
            "c": cap_num,
            "title": f"Cap. {cap_num}: {cap_title}",
            "type": typ,
            "text": snippet,
            "lower": norm_search(snippet),
            "href": f"#{cur_id}",
        })
    return recs


THEME_CATALOG = [
    ("light", "Libro Clásico", "#f2f5f8", "#0d3254"),
    ("sepia", "Edición Bolsillo", "#f9f5ec", "#6e4e2a"),
    ("ivory", "Revista Literaria", "#faf8f3", "#6d1b2d"),
    ("nyt", "New York Times", "#ffffff", "#121212"),
    ("esc", "Oxford / Académico", "#eef3f9", "#003366"),
    ("aha", "The Economist", "#f8f4f5", "#c10e21"),
    ("hrs", "Nature / Ciencia", "#eef5f7", "#00838f"),
    ("sage", "Biblioteca Verde", "#f8fbf9", "#114d3f"),
    ("contrast", "Tinta Negra (AAA)", "#ffffff", "#000000"),
    ("dark", "Lectura Nocturna", "#111b27", "#5ba4df"),
    ("nord", "Nórdico / Pizarra", "#2e3440", "#88c0d0"),
    ("oled", "Noche OLED", "#000000", "#79c0ff"),
]


def extract_cover_palette(cover_path: Path):
    """Extrae una paleta editorial accesible (WCAG >= 7:1 con texto blanco) desde la portada."""
    if not cover_path.is_file():
        return None
    try:
        import colorsys
        from PIL import Image

        with Image.open(cover_path) as im:
            rgb = im.convert("RGB")
            rgb.thumbnail((96, 96))
            quant = rgb.quantize(colors=8, method=Image.Quantize.MEDIANCUT)
            pal = quant.getpalette() or []
            counts = quant.getcolors(maxcolors=16) or []
    except Exception:
        return None

    total_px = sum(c for c, _ in counts) or 1
    candidates = []
    for count, idx in counts:
        base = idx * 3
        if base + 2 >= len(pal):
            continue
        r, g, b = pal[base], pal[base + 1], pal[base + 2]
        h, l, s = colorsys.rgb_to_hls(r / 255.0, g / 255.0, b / 255.0)
        area = count / total_px
        is_neutral = s < 0.14 or l > 0.90 or l < 0.08
        score = area * (0.22 if is_neutral else (0.55 + s * 1.45))
        candidates.append((score, h, l, s, is_neutral))

    if not candidates:
        return None
    candidates.sort(key=lambda x: x[0], reverse=True)
    chromatic = [c for c in candidates if not c[4]]

    if not chromatic:
        return {
            "bg": "linear-gradient(140deg, #14161a 0%, #23272e 58%, #353b45 100%)",
            "accent": "#e8cf8a",
            "kicker": "#d8dee9",
            "sub": "#cfd6e0",
        }

    def hls_hex(h: float, l: float, s: float) -> str:
        rr, gg, bb = colorsys.hls_to_rgb(h % 1.0, max(0.0, min(1.0, l)), max(0.0, min(1.0, s)))
        return f"#{int(round(rr * 255)):02x}{int(round(gg * 255)):02x}{int(round(bb * 255)):02x}"

    h1, s1 = chromatic[0][1], chromatic[0][3]
    h2, s2 = (h1 + 0.04) % 1.0, min(0.68, max(0.28, s1 * 0.85))
    for cand in chromatic[1:]:
        dh = min(abs(cand[1] - h1), 1.0 - abs(cand[1] - h1))
        if dh >= 0.06:
            h2, s2 = cand[1], min(0.72, max(0.25, cand[3] * 0.85))
            break

    sat_bg = min(0.62, max(0.24, s1 * 0.78))
    c_deep = hls_hex(h1, 0.10, sat_bg * 0.90)
    c_mid = hls_hex(h1, 0.17, sat_bg)
    c_light = hls_hex(h2, 0.22, min(0.62, s2 * 0.85))
    accent_h = h2 if len(chromatic) > 1 else (h1 + 0.09) % 1.0
    c_accent = hls_hex(accent_h, 0.78, min(0.88, max(0.45, s1)))
    c_kicker = hls_hex(h1, 0.84, min(0.72, max(0.28, s1 * 0.65)))
    c_sub = hls_hex(h1, 0.86, min(0.32, sat_bg * 0.45))

    return {
        "bg": f"linear-gradient(140deg, {c_deep} 0%, {c_mid} 58%, {c_light} 100%)",
        "accent": c_accent,
        "kicker": c_kicker,
        "sub": c_sub,
    }


def render_theme_picker(default_theme: str) -> str:
    label_map = {
        "light": "Clásico",
        "sepia": "Bolsillo",
        "ivory": "Literaria",
        "nyt": "NYT",
        "esc": "Oxford",
        "aha": "Economist",
        "hrs": "Nature",
        "sage": "Biblioteca",
        "contrast": "Tinta AAA",
        "dark": "Nocturna",
        "nord": "Nórdico",
        "oled": "OLED",
    }
    cur_label = label_map.get(default_theme, "Clásico")
    opts = []
    for tid, tname, bg, acc in THEME_CATALOG:
        act = " active" if tid == default_theme else ""
        opts.append(
            f'<button class="theme-option{act}" type="button" data-theme-opt="{tid}">'
            f'<span class="theme-swatch" style="background:linear-gradient(135deg,{bg} 50%,{acc} 50%);"></span>'
            f'<span>{tname}</span>'
            f'<span class="theme-option-check">✓</span>'
            f'</button>'
        )
    return (
        '<div class="theme-picker" id="theme-picker">'
        '<button class="btn-ui" id="btn-theme" type="button" aria-expanded="false" title="Elegir tema de lectura">'
        '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>'
        f'<span class="theme-lbl hide-sm">{cur_label}</span>'
        '</button>'
        f'<div class="theme-menu" id="theme-menu" role="menu">{"".join(opts)}</div>'
        '</div>'
    )


def main():
    global CAP_DIR, OUT_INDEX, SEARCH_JS
    import argparse
    from html import escape
    ap = argparse.ArgumentParser(description="Ensambla capítulos en un index.html maestro.")
    ap.add_argument("--libro", default=None, help="Slug del libro bajo libros/<slug>/")
    ap.add_argument("--base-dir", default=None, help="Directorio de trabajo aislado (alternativa a --libro)")
    ap.add_argument("--titulo", default="", help="Título principal del libro")
    ap.add_argument("--subtitulo", default="", help="Subtítulo / autores / edición")
    ap.add_argument("--kicker", default="", help="Etiqueta superior de portada")
    ap.add_argument("--tema", default="", help="Tema predeterminado del HTML final")
    ap.add_argument("--modo-portada", choices=["imagen", "editorial", "ninguna"], default="", help="Modo de portada principal")
    ap.add_argument("--tematizar-portada", action="store_true", help="Extrae colores de la portada del libro para tematizar la cabecera")
    ap.add_argument("--sin-tematizar-portada", action="store_true", help="Usa el color del tema seleccionado en la portada")
    ap.add_argument("--glosario-medico", action="store_true", help="Habilita tooltips bilingües de abreviaturas médicas")
    ap.add_argument("--ecg", action="store_true", help="Mostrar trazado ECG decorativo en portada (compatibilidad libros cardiología)")
    ap.add_argument("--sin-ecg", action="store_true", help="Ocultar trazado ECG decorativo en portada")
    ap.add_argument("--capitulos", nargs="*", type=int, default=None, help="Lista explícita de capítulos a incluir")
    args = ap.parse_args()

    is_legacy = not args.base_dir and not args.libro
    if args.base_dir:
        libro_dir = Path(args.base_dir)
    elif args.libro:
        libro_dir = Path("libros") / args.libro
    else:
        libro_dir = Path(".")

    meta = {}
    meta_path = libro_dir / "libro_meta.json"
    if meta_path.exists():
        meta = json.loads(meta_path.read_text(encoding="utf-8"))

    valid_themes = {t[0] for t in THEME_CATALOG}
    book_slug = args.libro or meta.get("slug", "") or libro_dir.name
    book_title = args.titulo or meta.get("titulo") or ("Arritmología y Electrofisiología Clínica" if is_legacy else "Documento Traducido")
    raw_subtitle = args.subtitulo if args.subtitulo else meta.get("subtitulo", "")
    if not raw_subtitle and is_legacy and not meta:
        book_subtitle_html = "Complemento de <em>Braunwald's Heart Disease</em> · Douglas P. Zipes, José Jalife, William G. Stevenson (Elsevier, 3.ª edición, 2018)"
    elif args.base_dir:
        # User-provided subtitle in GUI is plain text: escape safely
        book_subtitle_html = escape(raw_subtitle)
    else:
        book_subtitle_html = raw_subtitle
    book_kicker = args.kicker or meta.get("kicker") or "Edición Académica en Español"
    default_theme = args.tema or meta.get("tema_defecto", "light")
    if default_theme not in valid_themes:
        default_theme = "light"
    modo_portada = args.modo_portada or meta.get("modo_portada", "imagen")
    if args.sin_ecg:
        show_ecg = False
    elif args.ecg:
        show_ecg = True
    else:
        show_ecg = bool(meta.get("mostrar_ecg", False))
    if args.sin_tematizar_portada:
        theme_cover = False
    elif args.tematizar_portada:
        theme_cover = True
    else:
        theme_cover = bool(meta.get("tematizar_portada", True))

    CAP_DIR = libro_dir / "salida_html/capitulos"
    OUT_INDEX = libro_dir / "salida_html/index.html"
    SEARCH_JS = libro_dir / "salida_html/assets/js/search-index.js"

    def cap_sort_key(p: Path):
        m = re.search(r"cap_(\d+)\.html", p.name)
        return int(m.group(1)) if m else 999999

    cap_files = sorted(CAP_DIR.glob("cap_*.html"), key=cap_sort_key)
    if args.capitulos:
        wanted = set(args.capitulos)
        cap_files = [
            cf for cf in cap_files
            if (mm := re.search(r"cap_(\d+)\.html", cf.name)) and int(mm.group(1)) in wanted
        ]
    if not cap_files:
        print("No se encontraron capítulos en", CAP_DIR)
        return

    articles_html = []
    toc_html = []
    cap_cards = []
    all_search = []
    total_figs = 0
    total_tbls = 0
    total_words = 0

    for idx_cap, cf in enumerate(cap_files):
        m = re.search(r"cap_(\d+)\.html", cf.name)
        if not m:
            continue
        cnum = int(m.group(1))
        raw = cf.read_text(encoding="utf-8")
        art = extract_article(raw)
        if not art:
            print(f"AVISO: {cf.name} no contiene <article>")
            continue
        title, h2s = extract_headings(art)
        title_esc = escape(title)
        # Ensure article has id
        if 'id="cap-' not in art[:200]:
            art = re.sub(r"<article\b", f'<article id="cap-{cnum:02d}"', art, count=1)
        art_id = f"cap-{cnum:02d}"

        articles_html.append(art)
        total_figs += len(re.findall(r'<figure\b[^>]*class=["\'][^"\']*\bfig-medica\b', art, flags=re.I))
        total_tbls += len(re.findall(r'<table\b[^>]*class=["\'][^"\']*\btabla-medica\b', art, flags=re.I))
        plain = strip_tags(art)
        total_words += len(plain.split())

        sub_items = "".join(
            f'<li><a href="#{escape(hid)}">{escape(htitle)}</a></li>' for hid, htitle in h2s
        )
        open_cls = " open" if idx_cap == 0 else ""
        exp_val = "true" if idx_cap == 0 else "false"
        toc_html.append(
            f'<li class="toc-group{open_cls}">'
            f'<div class="toc-item-row">'
            f'<button class="toc-toggle" type="button" aria-expanded="{exp_val}" aria-label="Desplegar secciones del capítulo {cnum}">'
            f'<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>'
            f'</button>'
            f'<a href="#{art_id}"><span class="toc-cap-badge">{cnum:02d}</span><span>{title_esc}</span></a>'
            f'</div>'
            f'<ul class="toc-sub">{sub_items}</ul>'
            f'</li>'
        )
        cap_cards.append(
            f'<a class="cap-card" href="#{art_id}">'
            f'<span class="cap-card-num">{cnum:02d}</span>'
            f'<span class="cap-card-title">{title_esc}</span>'
            f'</a>'
        )
        all_search.extend(build_search_records(cnum, title, art))

    # Write external search index JS (works offline under file://)
    SEARCH_JS.parent.mkdir(parents=True, exist_ok=True)
    SEARCH_JS.write_text(
        "window.BOOK_SEARCH_INDEX = " + json.dumps(all_search, ensure_ascii=False) + ";\n",
        encoding="utf-8",
    )

    n_caps = len(articles_html)
    has_guides = any(r.get("type") == "Guías" for r in all_search)
    medical_glossary = bool(args.glosario_medico or has_guides or book_slug == "zipes" or meta.get("glosario_medico"))

    default_crumb = f"Edición HTML · {n_caps} capítulos"
    slug_attr = f' data-book-slug="{escape(book_slug)}"' if book_slug else ""
    theme_body_attr = f' data-default-theme="{escape(default_theme)}"'
    glossary_attr = ' data-medical-glossary="1"' if medical_glossary else ""
    html_theme_attr = "" if default_theme == "light" else f' data-theme="{escape(default_theme)}"'
    cover_path = libro_dir / "salida_html/assets/img/portada.png"
    has_cover = (modo_portada == "imagen") and cover_path.exists()
    cover_palette = extract_cover_palette(cover_path) if (has_cover and theme_cover) else None
    portada_cls = "portada-libro con-imagen" if has_cover else "portada-libro"
    if cover_palette:
        portada_cls += " portada-tematizada"
    portada_style_attr = (
        f' style="--portada-bg:{cover_palette["bg"]};--portada-accent:{cover_palette["accent"]};'
        f'--portada-kicker:{cover_palette["kicker"]};--portada-sub:{cover_palette["sub"]};"'
        if cover_palette
        else ""
    )
    cover_html = (
        f'<div class="portada-cover-wrap">'
        f'<img class="portada-cover-img" src="assets/img/portada.png" alt="Portada de {escape(book_title)}" decoding="async">'
        f'</div>'
        if has_cover
        else ""
    )
    if show_ecg:
        cover_accent_html = (
            '<svg class="portada-ecg-line" viewBox="0 0 900 40" preserveAspectRatio="none" aria-hidden="true">'
            '<polyline fill="none" stroke="#6ec1f0" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round" '
            'points="0,24 90,24 102,20 114,24 132,24 138,29 146,5 154,35 162,24 180,24 196,17 212,24 310,24 322,20 334,24 352,24 358,29 366,5 374,35 382,24 400,24 416,17 432,24 540,24 552,20 564,24 582,24 588,29 596,5 604,35 612,24 630,24 646,17 662,24 760,24 772,20 784,24 802,24 808,29 816,5 824,35 832,24 850,24 866,17 882,24 900,24"/>'
            '</svg>'
        )
    else:
        cover_accent_html = '<div class="portada-rule" aria-hidden="true"></div>'
    if modo_portada == "ninguna":
        portada_section_html = ""
        top_anchor = "#tabla-contenidos-rapida"
        toc_top_label = "Tabla de Contenidos"
    else:
        top_anchor = "#portada"
        toc_top_label = "Portada y Tabla de Contenidos"
        sub_line = f'        <p class="portada-sub">{book_subtitle_html}</p>\n' if book_subtitle_html else ""
        portada_section_html = (
            f'    <section class="{portada_cls}" id="portada"{portada_style_attr}>\n'
            f'      <div class="portada-body">\n'
            f'        <div class="portada-kicker">{escape(book_kicker)}</div>\n'
            f'        <h1>{escape(book_title)}</h1>\n'
            f'{sub_line}'
            f'        {cover_accent_html}\n'
            f'        <div class="portada-stats">\n'
            f'          <div class="stat-card"><strong>{n_caps}</strong><span>Capítulos</span></div>\n'
            f'          <div class="stat-card"><strong>{total_figs:,}</strong><span>Figuras</span></div>\n'
            f'          <div class="stat-card"><strong>{total_tbls:,}</strong><span>Tablas</span></div>\n'
            f'          <div class="stat-card"><strong>{total_words:,}</strong><span>Palabras</span></div>\n'
            f'        </div>\n'
            f'      </div>\n'
            f'      {cover_html}\n'
            f'    </section>\n'
        )
    brand_icon_svg = (
        '<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polyline points="2 13 6 13 8.5 7 12 18 15 10 17.5 13 22 13"/></svg>'
        if show_ecg
        else '<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 5.5A2.5 2.5 0 0 1 4.5 3H11a3 3 0 0 1 3 3v15a2.5 2.5 0 0 0-2.5-2.5H4.5A2.5 2.5 0 0 1 2 16V5.5z"/><path d="M22 5.5A2.5 2.5 0 0 0 19.5 3H13a3 3 0 0 0-3 3v15a2.5 2.5 0 0 1 2.5-2.5h7A2.5 2.5 0 0 0 22 16V5.5z"/></svg>'
    )
    guides_pill_html = (
        '        <button class="search-pill" data-filter="Guías" type="button">Guías clínicas</button>\n'
        if has_guides
        else ""
    )
    search_cats_hint = (
        "<em>Guías</em>, <em>Indispensable</em>, <em>Figura</em>, <em>Sección</em>"
        if has_guides
        else "<em>Indispensable</em>, <em>Figura</em>, <em>Sección</em>"
    )
    search_placeholder = (
        "Buscar concepto, término, figura, sección o guía..."
        if has_guides
        else "Buscar concepto, término, figura o sección en todo el libro..."
    )
    theme_picker_html = render_theme_picker(default_theme)
    index_html = f"""<!DOCTYPE html>
<html lang="es"{html_theme_attr}>
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>{escape(book_title)}</title>
  <link rel="stylesheet" href="assets/css/academico.css">
</head>
<body{slug_attr}{theme_body_attr}{glossary_attr} data-default-crumb="{escape(default_crumb)}">
  <div id="progress-bar"></div>

  <header class="topbar">
    <div class="topbar-left">
      <button class="btn-ui icon-only" id="btn-toggle-sidebar" aria-expanded="true" title="Mostrar u ocultar barra lateral (Ctrl+B o [)">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="9" y1="4" x2="9" y2="20"/></svg>
      </button>
      <a class="brand-group" href="{top_anchor}">
        <span class="brand-mark" aria-hidden="true">
          {brand_icon_svg}
        </span>
        <span class="brand-text">
          <span class="brand-title">{escape(book_title)}</span>
          <span class="brand-crumb" id="brand-crumb">{escape(default_crumb)}</span>
        </span>
      </a>
    </div>
    <div class="topbar-actions">
      <button class="btn-ui search-trigger" id="btn-open-search" title="Buscar en todo el libro (Ctrl+K o /)">
        <span class="search-trigger-left">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.5" y2="16.5"/></svg>
          <span class="lbl">Buscar en el libro...</span>
        </span>
        <span class="search-kbd">Ctrl+K</span>
      </button>
      <button class="btn-ui" id="btn-open-marks" title="Ver, exportar o importar tus resaltados, subrayados y notas">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 11l-6 6v3h9l3-3"/><path d="M22 12l-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4"/></svg>
        <span class="hide-sm">Mis marcas</span>
        <span class="marks-count" id="marks-count" data-n="0"></span>
      </button>
      {theme_picker_html}
      <button class="btn-ui icon-only" onclick="window.print()" title="Imprimir o guardar como PDF">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 6 2 18 2 18 9"/><path d="M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2"/><rect x="6" y="14" width="12" height="8"/></svg>
      </button>
    </div>
  </header>

  <div class="sidebar-backdrop" id="sidebar-backdrop" aria-hidden="true"></div>

  <button class="sidebar-reopen-tab" id="btn-reopen-sidebar" type="button" title="Mostrar índice lateral (Ctrl+B o [)">
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>
    <span>Índice</span>
  </button>

  <aside class="sidebar" aria-label="Índice general">
    <div class="sidebar-top">
      <div class="sidebar-header-row">
        <span class="sidebar-header">Índice General · {n_caps} Capítulos</span>
        <button class="sidebar-close-btn" id="btn-close-sidebar" type="button" title="Ocultar barra lateral (Ctrl+B o [)" aria-label="Ocultar barra lateral">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
        </button>
      </div>
      <div class="sidebar-filter-wrap">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.5" y2="16.5"/></svg>
        <input type="search" class="sidebar-filter" id="sidebar-filter" placeholder="Filtrar capítulos o temas..." autocomplete="off">
      </div>
      <div class="sidebar-controls">
        <button class="sidebar-mini-btn" id="btn-toc-expand" type="button">Expandir todo</button>
        <button class="sidebar-mini-btn" id="btn-toc-collapse" type="button">Contraer todo</button>
      </div>
    </div>
    <nav class="sidebar-scroll" aria-label="Capítulos y secciones">
      <ul class="toc-list">
        <li><a href="{top_anchor}"><span class="toc-cap-badge">IN</span><span>{toc_top_label}</span></a></li>
        {''.join(toc_html)}
      </ul>
    </nav>
  </aside>

  <main class="main-shell">
{portada_section_html}
    <section class="articulo-medico" id="tabla-contenidos-rapida" style="padding:30px 36px;">
      <h2 style="margin-top:0;">Tabla de contenidos interactiva</h2>
      <p style="font-family:var(--font-sans);font-size:0.84rem;color:var(--text-muted);margin-bottom:16px;text-align:left;">
        Atajos de lectura: <strong>Ctrl+K</strong> (o <code>/</code>) para buscar con filtros por categoría ({search_cats_hint}), <strong>Ctrl+B</strong> (o <code>[</code>) para ocultar o desplegar la barra lateral, y clic en cualquier imagen para ampliar con zoom. Tu última posición de lectura se guarda automáticamente.
      </p>
      <div class="toc-grid">{''.join(cap_cards)}</div>
    </section>

    {''.join(articles_html)}
  </main>

  <button class="btn-top" id="btn-back-top" type="button" title="Volver al inicio" aria-label="Volver al inicio">
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="18 15 12 9 6 15"/></svg>
  </button>

  <!-- Modal Buscador -->
  <div class="modal-overlay" id="search-modal" role="dialog" aria-modal="true" aria-label="Buscador del libro">
    <div class="search-modal">
      <div class="search-input-wrap">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.5" y2="16.5"/></svg>
        <input id="search-input" type="search" placeholder="{escape(search_placeholder)}" autocomplete="off">
        <button class="btn-ui" id="btn-close-search">Esc</button>
      </div>
      <div class="search-filters" role="group" aria-label="Filtrar resultados por tipo">
        <button class="search-pill active" data-filter="ALL" type="button">Todo</button>
{guides_pill_html}        <button class="search-pill" data-filter="Indispensable" type="button">Indispensable</button>
        <button class="search-pill" data-filter="Figura" type="button">Figuras</button>
        <button class="search-pill" data-filter="Sección" type="button">Secciones</button>
      </div>
      <div class="search-results" id="search-results"></div>
    </div>
  </div>

  <!-- Modal Mis marcas -->
  <div class="modal-overlay" id="marks-modal" role="dialog" aria-modal="true" aria-label="Mis marcas y notas">
    <div class="search-modal">
      <div class="search-input-wrap" style="justify-content:space-between;">
        <span style="font-weight:700;color:var(--accent-primary);">Mis resaltados, subrayados y notas</span>
        <button class="btn-ui" id="btn-close-marks">Esc</button>
      </div>
      <div class="marks-toolbar">
        <div style="display:flex;gap:6px;flex-wrap:wrap;">
          <button class="btn-ui" id="btn-export-marks" type="button">Exportar JSON</button>
          <button class="btn-ui" id="btn-import-marks" type="button">Importar JSON</button>
          <input type="file" id="inp-import-marks" accept=".json,application/json" style="display:none;">
        </div>
        <button class="btn-ui" id="btn-clear-marks" type="button" style="color:var(--accent-warn);">Borrar todo</button>
      </div>
      <div class="marks-list" id="marks-list"></div>
    </div>
  </div>

  <!-- Lightbox de Figuras -->
  <div class="lightbox-overlay" id="lightbox" role="dialog" aria-modal="true" aria-label="Visor de figura">
    <div class="lightbox-controls">
      <button class="btn-ui" id="lb-zoom-out" title="Alejar">−</button>
      <button class="btn-ui" id="lb-zoom-reset" title="Restablecer zoom">100%</button>
      <button class="btn-ui" id="lb-zoom-in" title="Acercar">+</button>
      <button class="btn-ui" id="lb-close">Cerrar (Esc)</button>
    </div>
    <div class="lightbox-img-wrap">
      <img id="lightbox-img" src="" alt="Figura ampliada">
    </div>
    <div class="lightbox-caption" id="lightbox-caption"></div>
  </div>

  <script src="assets/js/search-index.js" defer></script>
  <script src="assets/js/app.js" defer></script>
</body>
</html>
"""
    OUT_INDEX.write_text(index_html, encoding="utf-8")
    print(f"Generado {OUT_INDEX} ({n_caps} caps, {total_figs} figs, {total_tbls} tbls, {len(all_search)} entradas de búsqueda)")


if __name__ == "__main__":
    main()
