#!/usr/bin/env python3
"""
Envuelve el fragmento <article id="cap-XX">...</article> (guardado en work/cap_XX/article.html)
dentro de una página HTML autónoma completa en salida_html/capitulos/cap_XX.html,
Uso:
  python _motor/scripts/envolver_capitulo.py [--libro slug] [1 8 | all]
"""

import re
import sys
from html import unescape
from pathlib import Path

WORK_DIR = Path("work")
CAP_DIR = Path("salida_html/capitulos")


def strip_tags(s: str) -> str:
    s = re.sub(r'<span[^>]*class="pag-pdf"[^>]*>.*?</span>', "", s, flags=re.S | re.I)
    return unescape(re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", s))).strip()


def ensure_h2_ids(art: str, cnum: int) -> str:
    """Guarantee every <h2> has a unique id."""
    idx = 0

    def repl(m):
        nonlocal idx
        attrs = m.group(1)
        inner = m.group(2)
        if 'id="' in attrs:
            return m.group(0)
        idx += 1
        slug = re.sub(r"[^a-z0-9]+", "-", strip_tags(inner).lower()).strip("-")[:45]
        return f'<h2{attrs} id="cap-{cnum:02d}-sec-{idx}-{slug}">{inner}</h2>'

    return re.sub(r"<h2([^>]*)>(.*?)</h2>", repl, art, flags=re.S | re.I)


def wrap_chapter(cnum: int, total_caps: int = 32, book_title: str = "", book_slug: str = "", default_theme: str = "light"):
    from html import escape
    slug = f"cap_{cnum:02d}"
    art_path = WORK_DIR / slug / "article.html"
    if not art_path.exists():
        print(f"Falta {art_path}")
        return False

    art = art_path.read_text(encoding="utf-8").strip()
    if "<article" not in art[:200].lower():
        art = f'<article class="articulo-medico" id="cap-{cnum:02d}">\n{art}\n</article>'
    else:
        if f'id="cap-{cnum:02d}"' not in art[:250]:
            art = re.sub(r"<article\b", f'<article id="cap-{cnum:02d}"', art, count=1, flags=re.I)
        if "</article>" not in art.lower():
            art = art + "\n</article>"
    art = ensure_h2_ids(art, cnum)

    # Ensure every content image is lazy-loaded and async-decoded
    art = re.sub(r'<img\b(?![^>]*loading=)', '<img loading="lazy"', art, flags=re.I)
    art = re.sub(r'<img\b(?![^>]*decoding=)', '<img decoding="async"', art, flags=re.I)
    # Also auto-wrap references from work/cap_XX/references.txt if not already present inside article
    refs_path = WORK_DIR / slug / "references.txt"
    if 'class="referencias"' not in art and refs_path.exists():
        raw_refs = refs_path.read_text(encoding="utf-8").strip()
        if raw_refs:
            art = inject_references(art, raw_refs, cnum)

    h1m = re.search(r"<h1[^>]*>(.*?)</h1>", art, re.S | re.I)
    title = strip_tags(h1m.group(1)) if h1m else f"Capítulo {cnum}"
    title_esc = escape(title)

    toc_items = []
    for m in re.finditer(r'<h2\b[^>]*id="([^"]+)"[^>]*>(.*?)</h2>', art, re.S | re.I):
        toc_items.append(f'<li><a href="#{escape(m.group(1))}">{escape(strip_tags(m.group(2)))}</a></li>')

    prev_link = (
        f'<a class="prev" href="cap_{cnum-1:02d}.html">← Capítulo {cnum-1}</a>'
        if cnum > 1
        else '<a class="prev" href="../index.html">← Índice Maestro</a>'
    )
    next_link = (
        f'<a class="next" href="cap_{cnum+1:02d}.html">Capítulo {cnum+1} →</a>'
        if cnum < total_caps
        else '<a class="next" href="../index.html">Índice Maestro →</a>'
    )

    title_suffix = f" — {escape(book_title)}" if book_title else ""
    slug_attr = f' data-book-slug="{escape(book_slug)}"' if book_slug else ""
    theme_body_attr = f' data-default-theme="{escape(default_theme)}"'
    html_theme_attr = "" if default_theme == "light" else f' data-theme="{escape(default_theme)}"'
    page_html = f"""<!DOCTYPE html>
<html lang="es"{html_theme_attr}>
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>Cap. {cnum}: {title_esc}{title_suffix}</title>
  <link rel="stylesheet" href="../assets/css/academico.css">
</head>
<body{slug_attr}{theme_body_attr}>
  <div id="progress-bar"></div>

  <header class="topbar">
    <div class="topbar-left">
      <button class="btn-ui icon-only" id="btn-toggle-sidebar" aria-expanded="true" title="Mostrar u ocultar barra lateral (Ctrl+B o [)">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="9" y1="4" x2="9" y2="20"/></svg>
      </button>
      <a class="brand-group" href="../index.html">
        <span class="brand-mark" aria-hidden="true">
          <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polyline points="2 13 6 13 8.5 7 12 18 15 10 17.5 13 22 13"/></svg>
        </span>
        <span class="brand-text">
          <span class="brand-title">← Índice Maestro · Cap. {cnum}</span>
          <span class="brand-crumb">{title_esc}</span>
        </span>
      </a>
    </div>
    <div class="topbar-actions">
      <button class="btn-ui search-trigger" id="btn-open-search" title="Buscar en este capítulo (Ctrl+K o /)">
        <span class="search-trigger-left">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.5" y2="16.5"/></svg>
          <span class="lbl">Buscar en capítulo...</span>
        </span>
        <span class="search-kbd">Ctrl+K</span>
      </button>
      <button class="btn-ui" id="btn-open-marks" title="Ver, exportar o importar tus resaltados, subrayados y notas">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 11l-6 6v3h9l3-3"/><path d="M22 12l-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4"/></svg>
        <span class="hide-sm">Mis marcas</span>
        <span class="marks-count" id="marks-count" data-n="0"></span>
      </button>
      <button class="btn-ui" id="btn-theme" title="Cambiar tema de lectura (Claro / Sepia / Oscuro)">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
        <span class="theme-lbl hide-sm">Claro</span>
      </button>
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

  <aside class="sidebar" aria-label="Índice del capítulo">
    <div class="sidebar-top">
      <div class="sidebar-header-row">
        <span class="sidebar-header">Capítulo {cnum:02d} · Índice</span>
        <button class="sidebar-close-btn" id="btn-close-sidebar" type="button" title="Ocultar barra lateral (Ctrl+B o [)" aria-label="Ocultar barra lateral">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
        </button>
      </div>
      <div class="sidebar-filter-wrap">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.5" y2="16.5"/></svg>
        <input type="search" class="sidebar-filter" id="sidebar-filter" placeholder="Filtrar secciones..." autocomplete="off">
      </div>
    </div>
    <nav class="sidebar-scroll" aria-label="Secciones del capítulo">
      <ul class="toc-list">
        <li><a href="../index.html"><span class="toc-cap-badge">IN</span><span>Volver al Índice Maestro</span></a></li>
        <li><a href="#cap-{cnum:02d}"><span class="toc-cap-badge">{cnum:02d}</span><span>Inicio del capítulo</span></a></li>
        {''.join(toc_items)}
      </ul>
    </nav>
  </aside>

  <main class="main-shell">
    {art}

    <nav class="cap-nav-footer" aria-label="Navegación entre capítulos">
      {prev_link}
      <a href="../index.html" style="text-align:center;">Índice General</a>
      {next_link}
    </nav>
  </main>

  <button class="btn-top" id="btn-back-top" type="button" title="Volver al inicio" aria-label="Volver al inicio">
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="18 15 12 9 6 15"/></svg>
  </button>

  <div class="modal-overlay" id="search-modal" role="dialog" aria-modal="true" aria-label="Buscador">
    <div class="search-modal">
      <div class="search-input-wrap">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.5" y2="16.5"/></svg>
        <input id="search-input" type="search" placeholder="Buscar en este capítulo..." autocomplete="off">
        <button class="btn-ui" id="btn-close-search">Esc</button>
      </div>
      <div class="search-filters" role="group" aria-label="Filtrar resultados por tipo">
        <button class="search-pill active" data-filter="ALL" type="button">Todo</button>
        <button class="search-pill" data-filter="Guías" type="button">Guías clínicas</button>
        <button class="search-pill" data-filter="Indispensable" type="button">Indispensable</button>
        <button class="search-pill" data-filter="Figura" type="button">Figuras</button>
        <button class="search-pill" data-filter="Sección" type="button">Secciones</button>
      </div>
      <div class="search-results" id="search-results"></div>
    </div>
  </div>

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

  <div class="lightbox-overlay" id="lightbox" role="dialog" aria-modal="true" aria-label="Visor de figura">
    <div class="lightbox-controls">
      <button class="btn-ui" id="lb-zoom-out">−</button>
      <button class="btn-ui" id="lb-zoom-reset">100%</button>
      <button class="btn-ui" id="lb-zoom-in">+</button>
      <button class="btn-ui" id="lb-close">Cerrar (Esc)</button>
    </div>
    <div class="lightbox-img-wrap">
      <img id="lightbox-img" src="" alt="Figura ampliada">
    </div>
    <div class="lightbox-caption" id="lightbox-caption"></div>
  </div>

  <script src="../assets/js/app.js" defer></script>
</body>
</html>
"""
    CAP_DIR.mkdir(parents=True, exist_ok=True)
    out_path = CAP_DIR / f"{slug}.html"
    out_path.write_text(page_html, encoding="utf-8")
    print(f"Envuelto {out_path} ({len(toc_items)} secciones h2)")
    return True


def inject_references(art: str, raw_refs: str, cnum: int) -> str:
    """Format English references verbatim as an ordered list and inject before </article>."""
    from html import escape

    # Merge lines into numbered entries
    text = re.sub(r"\[\[PAGINA_PDF:\s*\d+\]\]", "", raw_refs)
    text = re.sub(r"^\s*REFERENCES\s*", "", text, flags=re.I)
    # Collapse internal soft wraps
    lines = [ln.strip() for ln in text.splitlines() if ln.strip()]
    joined = "\n".join(lines)
    # Split on start of numbered reference "1. ", "2. ", etc.
    parts = re.split(r"(?m)^(\d+)\.\s+", joined)
    items = []
    if len(parts) > 2:
        for i in range(1, len(parts), 2):
            num = parts[i]
            body = re.sub(r"\s+", " ", parts[i + 1]).strip()
            body = re.sub(r"([a-zA-Z])-\s+([a-zA-Z])", r"\1\2", body)
            if body:
                items.append(f'<li value="{num}">{escape(body)}</li>')
    else:
        for p in re.split(r"\n\n+", text):
            p = re.sub(r"\s+", " ", p).strip()
            if p and p.upper() != "REFERENCES":
                items.append(f"<li>{escape(p)}</li>")

    ref_html = (
        f'\n<section class="referencias" id="cap-{cnum:02d}-referencias">\n'
        f'  <h2 id="cap-{cnum:02d}-referencias-titulo">Referencias bibliográficas (originales en inglés)</h2>\n'
        f'  <ol class="lista-referencias">\n    ' + "\n    ".join(items) + "\n  </ol>\n</section>\n"
    )
    if "</article>" in art:
        return art.replace("</article>", ref_html + "</article>", 1)
    return art + ref_html


def main():
    global WORK_DIR, CAP_DIR
    import argparse, json
    ap = argparse.ArgumentParser(description="Envuelve capítulos article.html en páginas HTML autónomas.")
    ap.add_argument("--libro", default=None, help="Slug del libro bajo libros/<slug>/")
    ap.add_argument("--base-dir", default=None, help="Directorio de trabajo aislado (alternativa a --libro)")
    ap.add_argument("--titulo", default="", help="Título corto del libro para el <title>")
    ap.add_argument("--tema", default="", help="Tema predeterminado")
    ap.add_argument("chapters", nargs="+", help="Números de capítulo o 'all'")
    parsed = ap.parse_args()

    if parsed.base_dir:
        libro_dir = Path(parsed.base_dir)
    elif parsed.libro:
        libro_dir = Path("libros") / parsed.libro
    else:
        libro_dir = Path(".")
    WORK_DIR = libro_dir / "work"
    CAP_DIR = libro_dir / "salida_html/capitulos"

    meta = {}
    meta_path = libro_dir / "libro_meta.json"
    if meta_path.exists():
        meta = json.loads(meta_path.read_text(encoding="utf-8"))
    book_title = parsed.titulo or meta.get("titulo", "")
    book_slug = parsed.libro or meta.get("slug", "") or libro_dir.name
    default_theme = parsed.tema or meta.get("tema_defecto", "light")

    all_nums = sorted(
        int(m.group(1))
        for p in WORK_DIR.glob("cap_*/article.html")
        if (m := re.search(r"cap_(\d+)", str(p)))
    )
    total_caps = max(all_nums) if all_nums else 32
    if parsed.chapters[0] == "all":
        nums = all_nums
    else:
        nums = [int(x) for x in parsed.chapters]
    for n in nums:
        wrap_chapter(n, total_caps=total_caps, book_title=book_title, book_slug=book_slug, default_theme=default_theme)


if __name__ == "__main__":
    main()
