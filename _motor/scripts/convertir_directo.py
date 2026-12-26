#!/usr/bin/env python3
"""
Convierte directamente los capítulos extraídos por extraer_libro.py (work/cap_XX/source.txt
y manifest.json) en fragmentos HTML semánticos (work/cap_XX/article.html) SIN usar IA,
conservando 100 % el idioma original del PDF, figuras recortadas en su posición,
tablas, listas, encabezados, esquema del capítulo y referencias.

Uso:
  python _motor/scripts/convertir_directo.py --base-dir <dir> --titulo "<Título>" [--lang es|en] [1 2 ...]
"""

import argparse
import json
import re
import sys
from html import escape
from pathlib import Path

FIG_MARKER_RE = re.compile(
    r"^\[\[FIGURA:\s*([^|\]]+?)\s*\|\s*([^|\]]*?)\s*\|\s*([^\]]*?)\]\]\s*(.*)$",
    re.S,
)
TBL_MARKER_RE = re.compile(r"^\[\[TABLA:\s*([^\]]+?)\]\]\s*(.*)$", re.S)
INTERNAL_MARKER_RE = re.compile(r"^\[\[(?:PAGINA_PDF|RANGO_PDF):[^\]]*\]\]$")
BULLET_LINE_RE = re.compile(r"^\s*(?:[•▪▸◦‣●○■□–—-]|\*)\s+(.+)$")
NUMBERED_LINE_RE = re.compile(r"^\s*(?:\(?\d{1,3}[\.\)])\s+(.+)$")


def slugify(text: str, max_len: int = 44) -> str:
    s = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return (s[:max_len].strip("-")) or "sec"


def parse_tabular_block(block: str):
    """Detect if a multi-line text block looks like a table and split into rows."""
    lines = [ln.strip() for ln in block.splitlines() if ln.strip()]
    if len(lines) < 2:
        return None
    # Split on tabs or 2+ spaces
    split_rows = []
    multi_col_count = 0
    for ln in lines:
        if "\t" in ln:
            cols = [c.strip() for c in ln.split("\t") if c.strip()]
        else:
            cols = [c.strip() for c in re.split(r"\s{2,}", ln) if c.strip()]
        if len(cols) >= 2:
            multi_col_count += 1
        split_rows.append(cols)
    if multi_col_count >= max(2, len(lines) // 2):
        max_cols = max(len(r) for r in split_rows)
        if 2 <= max_cols <= 10:
            norm_rows = [r + [""] * (max_cols - len(r)) for r in split_rows]
            return norm_rows
    return None


def render_table_html(tid: str, caption_text: str, rows, lang: str) -> str:
    safe_id = f"tabla-{slugify(tid, 24)}"
    label_word = "Table" if lang == "en" else "Tabla"
    cap_clean = caption_text.strip()
    # Avoid duplicating "Table X.Y" if caption already begins with it
    if re.match(r"^(?:Table|Tabla)\s+", cap_clean, re.I):
        cap_html = escape(cap_clean)
    else:
        cap_html = f"<strong>{label_word} {escape(tid)}.</strong> {escape(cap_clean)}"

    if rows and len(rows) >= 2:
        header = "".join(f"<th>{escape(c)}</th>" for c in rows[0])
        body_rows = []
        for r in rows[1:]:
            tds = "".join(f"<td>{escape(c)}</td>" for c in r)
            body_rows.append(f"<tr>{tds}</tr>")
        return (
            f'<div class="table-wrap">'
            f'<table class="tabla-medica" id="{safe_id}">'
            f"<caption>{cap_html}</caption>"
            f"<thead><tr>{header}</tr></thead>"
            f"<tbody>{''.join(body_rows)}</tbody>"
            f"</table></div>"
        )
    return (
        f'<div class="table-wrap">'
        f'<table class="tabla-medica" id="{safe_id}">'
        f"<caption>{cap_html}</caption>"
        f"<tbody></tbody>"
        f"</table></div>"
    )


def render_figure_html(label: str, rel_path: str, caption_text: str, fig_id_counts: dict, base_dir: Path, cap_slug: str) -> str:
    base_id = f"fig-{slugify(label, 32)}"
    cnt = fig_id_counts.get(base_id, 0) + 1
    fig_id_counts[base_id] = cnt
    html_id = base_id if cnt == 1 else f"{base_id}-{cnt}"

    cap_clean = caption_text.strip()
    if cap_clean.lower().startswith(label.lower()):
        cap_html = f"<strong>{escape(label)}</strong>{escape(cap_clean[len(label):])}"
    elif cap_clean:
        cap_html = f"<strong>{escape(label)}.</strong> {escape(cap_clean)}"
    else:
        cap_html = f"<strong>{escape(label)}</strong>"

    rel_clean = rel_path.strip()
    img_exists = False
    if rel_clean:
        # Resolve relative to salida_html/capitulos/
        candidate = (base_dir / "salida_html" / "capitulos" / rel_clean).resolve()
        img_exists = candidate.is_file()
        if not img_exists:
            alt_candidate = base_dir / "salida_html" / "assets" / "img" / cap_slug / Path(rel_clean).name
            if alt_candidate.is_file():
                rel_clean = f"../assets/img/{cap_slug}/{Path(rel_clean).name}"
                img_exists = True

    if img_exists:
        return (
            f'<figure class="fig-medica" id="{html_id}">'
            f'<img src="{escape(rel_clean)}" alt="{escape(label)}" loading="lazy" decoding="async">'
            f"<figcaption>{cap_html}</figcaption>"
            f"</figure>"
        )
    return (
        f'<figure class="fig-medica" id="{html_id}">'
        f"<figcaption>{cap_html}</figcaption>"
        f"</figure>"
    )


def convert_chapter(base_dir: Path, cnum: int, book_title: str, lang: str = "es") -> bool:
    slug = f"cap_{cnum:02d}"
    cdir = base_dir / "work" / slug
    src_path = cdir / "source.txt"
    man_path = cdir / "manifest.json"
    if not src_path.is_file():
        print(f"Falta {src_path}", file=sys.stderr)
        return False

    manifest = {}
    if man_path.is_file():
        try:
            manifest = json.loads(man_path.read_text(encoding="utf-8"))
        except Exception:
            manifest = {}

    chap_title = (manifest.get("title_en") or f"Chapter {cnum}").strip()
    toc_levels = {}
    for entry in manifest.get("toc_outline") or []:
        t = re.sub(r"\s+", " ", str(entry.get("title", "")).strip()).lower()
        lvl = int(entry.get("level", 2) or 2)
        if t:
            toc_levels[t] = lvl

    raw_src = src_path.read_text(encoding="utf-8")
    raw_blocks = [b.strip() for b in re.split(r"\n{2,}", raw_src) if b.strip()]

    html_parts = []
    h2_outline = []
    h2_counter = 0
    fig_id_counts = {}
    emitted_fig_rels = set()

    i = 0
    n = len(raw_blocks)
    while i < n:
        blk = raw_blocks[i]

        # Skip chapter banner already rendered in <header> and internal markers
        if blk.startswith("# CAPÍTULO ") or INTERNAL_MARKER_RE.match(blk):
            i += 1
            continue

        # Figure marker
        fm = FIG_MARKER_RE.match(blk)
        if fm:
            label, rel_path, _dims, caption = (
                fm.group(1).strip(),
                fm.group(2).strip(),
                fm.group(3).strip(),
                fm.group(4).strip(),
            )
            if rel_path:
                emitted_fig_rels.add(Path(rel_path).name)
            html_parts.append(
                render_figure_html(label, rel_path, caption, fig_id_counts, base_dir, slug)
            )
            i += 1
            continue

        # Table marker (peek next block for tabular rows)
        tm = TBL_MARKER_RE.match(blk)
        if tm:
            tid, caption = tm.group(1).strip(), tm.group(2).strip()
            rows = None
            if i + 1 < n:
                nxt = raw_blocks[i + 1]
                if not nxt.startswith("### ") and not nxt.startswith("[["):
                    cand_rows = parse_tabular_block(nxt)
                    if cand_rows is not None:
                        rows = cand_rows
                        i += 1
            html_parts.append(render_table_html(tid, caption, rows, lang))
            i += 1
            continue

        # Heading
        if blk.startswith("### "):
            htext = re.sub(r"\s+", " ", blk[4:].strip())
            if htext and htext.lower() != chap_title.lower():
                lvl = toc_levels.get(htext.lower(), 2)
                if lvl >= 3:
                    html_parts.append(f"<h3>{escape(htext)}</h3>")
                else:
                    h2_counter += 1
                    hid = f"cap-{cnum:02d}-sec-{h2_counter}-{slugify(htext)}"
                    h2_outline.append((hid, htext))
                    html_parts.append(f'<h2 id="{hid}">{escape(htext)}</h2>')
            i += 1
            continue

        # Multi-line lists or tables
        lines = [ln.strip() for ln in blk.splitlines() if ln.strip()]
        if len(lines) >= 2:
            if all(BULLET_LINE_RE.match(ln) for ln in lines):
                items = "".join(
                    f"<li>{escape(BULLET_LINE_RE.match(ln).group(1).strip())}</li>"
                    for ln in lines
                )
                html_parts.append(f"<ul>{items}</ul>")
                i += 1
                continue
            if all(NUMBERED_LINE_RE.match(ln) for ln in lines):
                items = "".join(
                    f"<li>{escape(NUMBERED_LINE_RE.match(ln).group(1).strip())}</li>"
                    for ln in lines
                )
                html_parts.append(f"<ol>{items}</ol>")
                i += 1
                continue
            cand_rows = parse_tabular_block(blk)
            if cand_rows is not None and len(cand_rows) >= 3:
                header = "".join(f"<th>{escape(c)}</th>" for c in cand_rows[0])
                body = "".join(
                    "<tr>" + "".join(f"<td>{escape(c)}</td>" for c in r) + "</tr>"
                    for r in cand_rows[1:]
                )
                html_parts.append(
                    f'<div class="table-wrap"><table class="tabla-medica">'
                    f"<thead><tr>{header}</tr></thead><tbody>{body}</tbody>"
                    f"</table></div>"
                )
                i += 1
                continue

        # Single bullet line merged with consecutive single-bullet blocks
        if len(lines) == 1 and BULLET_LINE_RE.match(lines[0]):
            items = []
            while i < n:
                b_lines = [ln.strip() for ln in raw_blocks[i].splitlines() if ln.strip()]
                if len(b_lines) == 1 and BULLET_LINE_RE.match(b_lines[0]):
                    items.append(
                        f"<li>{escape(BULLET_LINE_RE.match(b_lines[0]).group(1).strip())}</li>"
                    )
                    i += 1
                else:
                    break
            html_parts.append(f"<ul>{''.join(items)}</ul>")
            continue

        # Default paragraph (join internal line breaks cleanly)
        para_text = re.sub(r"\s+", " ", blk).strip()
        if para_text:
            html_parts.append(f"<p>{escape(para_text)}</p>")
        i += 1

    # Append any extracted figures from manifest that did not appear via marker in source.txt
    missing_figs = []
    for fe in manifest.get("figures") or []:
        rel = str(fe.get("image_rel", "")).strip()
        if not rel:
            continue
        if Path(rel).name not in emitted_fig_rels:
            missing_figs.append(fe)
    if missing_figs:
        sec_title = "Chapter Figures" if lang == "en" else "Figuras del capítulo"
        h2_counter += 1
        hid = f"cap-{cnum:02d}-sec-{h2_counter}-figuras"
        h2_outline.append((hid, sec_title))
        html_parts.append(f'<h2 id="{hid}">{escape(sec_title)}</h2>')
        for fe in missing_figs:
            html_parts.append(
                render_figure_html(
                    str(fe.get("id", "Figure")),
                    str(fe.get("image_rel", "")),
                    str(fe.get("caption_en", "")),
                    fig_id_counts,
                    base_dir,
                    slug,
                )
            )

    kicker_word = "Chapter" if lang == "en" else "Capítulo"
    outline_word = "Chapter Outline" if lang == "en" else "Esquema del capítulo"

    outline_html = ""
    if h2_outline:
        li_items = "".join(
            f'<li><a href="#{hid}">{escape(ht)}</a></li>' for hid, ht in h2_outline
        )
        outline_html = f'<nav class="cap-esquema"><h3>{outline_word}</h3><ul>{li_items}</ul></nav>\n'

    subtitle_html = (
        f'<p class="cap-subtitle-en">{escape(book_title)}</p>\n' if book_title.strip() else ""
    )

    article_html = (
        f'<article class="articulo-medico" id="cap-{cnum:02d}">\n'
        f'<header class="cap-header">\n'
        f'  <div class="cap-kicker">{kicker_word} {cnum}</div>\n'
        f"  <h1>{escape(chap_title)}</h1>\n"
        f"  {subtitle_html}"
        f"</header>\n"
        f"{outline_html}"
        + "\n".join(html_parts)
        + "\n</article>\n"
    )

    out_path = cdir / "article.html"
    tmp_path = cdir / "article.html.tmp"
    tmp_path.write_text(article_html, encoding="utf-8")
    tmp_path.replace(out_path)
    print(f"Cap. {cnum:02d} convertido directamente sin IA ({len(article_html)} bytes, {len(h2_outline)} secciones)")
    return True


def main():
    parser = argparse.ArgumentParser(description="Conversión directa PDF->HTML sin IA.")
    parser.add_argument("--base-dir", required=True, help="Directorio de trabajo del libro")
    parser.add_argument("--titulo", default="", help="Título del libro")
    parser.add_argument("--lang", default="es", choices=["es", "en"], help="Idioma de etiquetas estructurales")
    parser.add_argument("capitulos", nargs="*", help="Números de capítulo (vacío = todos en libro_manifest.json)")
    args = parser.parse_args()

    base_dir = Path(args.base_dir).resolve()
    if args.capitulos:
        nums = [int(c) for c in args.capitulos]
    else:
        man_file = base_dir / "work" / "libro_manifest.json"
        if not man_file.is_file():
            print(f"ERROR: No existe {man_file}", file=sys.stderr)
            sys.exit(1)
        chapters = json.loads(man_file.read_text(encoding="utf-8"))
        nums = [int(c["chapter"]) for c in chapters]

    ok = True
    for cnum in nums:
        if not convert_chapter(base_dir, cnum, args.titulo, lang=args.lang):
            ok = False
    if not ok:
        sys.exit(1)


if __name__ == "__main__":
    main()
