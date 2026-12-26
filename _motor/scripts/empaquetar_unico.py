#!/usr/bin/env python3
"""
Empaquetador opcional a UN SOLO ARCHIVO HTML autocontenido.
Embebido: CSS, JS (incluido search-index.js) y todas las imágenes en base64.

Uso:
  python _motor/scripts/empaquetar_unico.py --src ... --out ...                       # PNG original
  python _motor/scripts/empaquetar_unico.py --webp --quality 90 --hybrid --src ...    # WebP híbrido (min(q90, lossless))
  python _motor/scripts/empaquetar_unico.py --webp --lossless --src ...               # WebP sin pérdida
"""

import argparse
import base64
import io
import mimetypes
import re
from pathlib import Path

from PIL import Image


def encode_image(path: Path, use_webp: bool, quality: int, lossless: bool = False, hybrid: bool = False) -> str:
    if use_webp:
        with Image.open(path) as src_im:
            if src_im.mode in ("RGBA", "LA") or (src_im.mode == "P" and "transparency" in src_im.info):
                rgba = src_im.convert("RGBA")
                bg = Image.new("RGB", rgba.size, (255, 255, 255))
                bg.paste(rgba, mask=rgba.getchannel("A"))
                im = bg
            else:
                im = src_im.convert("RGB")
        if lossless:
            buf = io.BytesIO()
            im.save(buf, format="WEBP", lossless=True, method=4)
            b64 = base64.b64encode(buf.getvalue()).decode("ascii")
            return f"data:image/webp;base64,{b64}"
        buf_q = io.BytesIO()
        im.save(buf_q, format="WEBP", quality=quality, method=6)
        raw = buf_q.getvalue()
        if hybrid:
            buf_l = io.BytesIO()
            im.save(buf_l, format="WEBP", lossless=True, method=4)
            raw_l = buf_l.getvalue()
            if len(raw_l) <= len(raw):
                raw = raw_l
        b64 = base64.b64encode(raw).decode("ascii")
        return f"data:image/webp;base64,{b64}"
    mime, _ = mimetypes.guess_type(str(path))
    if not mime:
        mime = "image/png"
    b64 = base64.b64encode(path.read_bytes()).decode("ascii")
    return f"data:{mime};base64,{b64}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", default="salida_html/index.html")
    ap.add_argument("--out", default="salida_html/libro_completo.html")
    ap.add_argument("--webp", action="store_true", help="Recomprimir imágenes a WebP para reducir peso")
    ap.add_argument("--quality", type=int, default=90, help="Calidad WebP (1-100, default 90)")
    ap.add_argument("--lossless", action="store_true", help="Usar WebP sin pérdida (lossless)")
    ap.add_argument("--hybrid", action="store_true", help="Elegir por imagen el menor entre WebP q=quality y WebP lossless")
    args = ap.parse_args()

    src = Path(args.src)
    base_dir = src.parent
    html = src.read_text(encoding="utf-8")

    # Inline images BEFORE inlining JS/CSS so regex never matches inside scripts
    embedded = 0
    missing = 0
    cache = {}

    def inline_img(m):
        nonlocal embedded, missing
        quote = m.group(1)
        rel = m.group(2)
        if rel.startswith("data:") or rel.startswith("http"):
            return m.group(0)
        img_path = base_dir / rel
        if not img_path.exists():
            missing += 1
            return m.group(0)
        if rel not in cache:
            cache[rel] = encode_image(img_path, args.webp, args.quality, lossless=args.lossless, hybrid=args.hybrid)
        embedded += 1
        return f'src={quote}{cache[rel]}{quote}'

    html = re.sub(r'src=(["\'])([^"\']+\.(?:png|jpg|jpeg|webp|gif))\1', inline_img, html, flags=re.I)

    # Inline CSS <link rel="stylesheet" href="...">
    def inline_css(m):
        css_path = base_dir / m.group(1)
        if not css_path.exists():
            return m.group(0)
        css = re.sub(r"</(style)", r"<\/\1", css_path.read_text(encoding="utf-8"), flags=re.I)
        return f"<style>\n{css}\n</style>"

    html = re.sub(r'<link\b[^>]*rel="stylesheet"[^>]*href="([^"]+)"[^>]*/?>', inline_css, html, flags=re.I)

    # Inline JS <script src="..."></script>
    def inline_js(m):
        js_path = base_dir / m.group(1)
        if not js_path.exists():
            return m.group(0)
        js = re.sub(r"</(script)", r"<\/\1", js_path.read_text(encoding="utf-8"), flags=re.I)
        return f"<script>\n{js}\n</script>"

    html = re.sub(r'<script\b[^>]*src="([^"]+)"[^>]*></script>', inline_js, html, flags=re.I)

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(html, encoding="utf-8")
    size_mb = out_path.stat().st_size / (1024 * 1024)
    print(f"Archivo único generado: {out_path} ({size_mb:.1f} MB) | {embedded} imágenes embebidas | {missing} faltantes")


if __name__ == "__main__":
    main()
