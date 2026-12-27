#!/usr/bin/env python3
"""
Extractor completo de Zipes - Clinical Arrhythmology and Electrophysiology (3rd ed., 2018).
- Segmenta los 32 capítulos usando el árbol de marcadores nativo (TOC).
- Extrae texto ordenado (2 columnas) conservando marcadores de página, tablas, figuras y referencias.
- Recorta cada figura (raster + etiquetas vectoriales + trazos SVG/vectoriales puros) a 220 DPI PNG
  sin perder texto superpuesto ni incluir el pie de foto ni el cuerpo del texto.
- Genera work/cap_XX/{source.txt, references.txt, manifest.json} y work/libro_manifest.json.
"""

import json
import re
import sys
from pathlib import Path

import fitz  # PyMuPDF
from PIL import Image
import numpy as np

PDF_PATH = Path(
    "Douglas P. Zipes - Clinical Arrhythmology and Electrophysiology_ A Companion to Braunwald’s Heart Disease-Elsevier (2018).pdf"
)
OUT_IMG_ROOT = Path("salida_html/assets/img")
WORK_ROOT = Path("work")

HEADER_Y_MAX = 42.0
FOOTER_Y_MIN = 748.0
CUSTOM_FOOTER_Y = False
DPI = 220
SCALE = DPI / 72.0

FIG_CAP_RE = re.compile(
    r"^(e?Fig(?:ure|ura)?\.?|Gr[aá]fico|Esquema)\s+([A-Za-z]?\d+(?:[.\-–—]\d+)*[A-Za-z]?)(?:\s|[:.)\]]|[\u2003\u2002\xa0]|$)",
    re.I,
)
TBL_CAP_RE = re.compile(
    r"^(?:Table|Tabla|Cuadro)\s+([A-Za-z]?\d+(?:[.\-–—]\d+)*[A-Za-z]?)(?:\s|[:.)\]]|[\u2003\u2002\xa0]|$)",
    re.I,
)
PAGE_NUM_RE = re.compile(r"^\d{1,4}$")


def page_footer_y(page: fitz.Page) -> float:
    """Dynamic footer threshold so A4 (842pt) or taller PDFs never lose bottom ~11% content."""
    if CUSTOM_FOOTER_Y:
        return FOOTER_Y_MIN
    return max(FOOTER_Y_MIN, page.rect.height - 44.0)


def fig_key(prefix: str, num: str):
    is_efig = prefix.lower().startswith("e") and not prefix.lower().startswith("esquema")
    tag = "efig" if is_efig else "fig"
    norm_num = re.sub(r"[–—]", "-", num.strip())
    safe_file_num = re.sub(r"[^A-Za-z0-9]+", "_", norm_num).strip("_").lower()
    safe_id_num = re.sub(r"[^A-Za-z0-9]+", "-", norm_num).strip("-").lower()
    label = f"eFig. {norm_num}" if is_efig else f"Fig. {norm_num}"
    return is_efig, tag, label, f"{tag}_{safe_file_num}.png", f"{tag}-{safe_id_num}"


def norm_spaces(s: str) -> str:
    s = s.replace("\u2003", " ").replace("\u2002", " ").replace("\xa0", " ")
    s = s.replace("\xad", "")
    # Fix soft line-break hyphens inside words
    s = re.sub(r"([a-zA-Z])-\s*\n\s*([a-zA-Z])", r"\1\2", s)
    s = re.sub(r"\s+", " ", s)
    return s.strip()


def mask_header_footer(img: Image.Image, clip: fitz.Rect, raw_blocks, footer_y: float = FOOTER_Y_MIN) -> Image.Image:
    """Erase any running header/footer text box accidentally overlapping the figure's white margin."""
    from PIL import ImageDraw
    draw = ImageDraw.Draw(img)
    for b in raw_blocks:
        bx0, by0, bx1, by1, btxt, _, btype = b
        if btype != 0:
            continue
        t = norm_spaces(btxt)
        is_hdr = (by1 <= 40.5) and (t.startswith("CHAPTER") or PAGE_NUM_RE.match(t) or "·" in t and by1 < 40)
        is_ftr = (by0 >= footer_y)
        if not (is_hdr or is_ftr):
            continue
        r = fitz.Rect(bx0, by0, bx1, by1) & clip
        if r.is_empty:
            continue
        px0 = max(0, int((r.x0 - clip.x0) * SCALE) - 4)
        py0 = max(0, int((r.y0 - clip.y0) * SCALE) - 4)
        px1 = min(img.width, int((r.x1 - clip.x0) * SCALE) + 4)
        py1 = min(img.height, int((r.y1 - clip.y0) * SCALE) + 4)
        draw.rectangle([px0, py0, px1, py1], fill=(255, 255, 255))
    return img


def trim_whitespace(img: Image.Image, pad: int = 10, bg_thresh: int = 250) -> Image.Image:
    """Trim nearly pure-white borders while preserving a crisp breathing margin."""
    arr = np.array(img.convert("RGB"))
    mask = np.any(arr < bg_thresh, axis=2)
    coords = np.argwhere(mask)
    if coords.size == 0:
        return img
    y0, x0 = coords.min(axis=0)
    y1, x1 = coords.max(axis=0) + 1
    h, w = arr.shape[:2]
    x0 = max(0, x0 - pad)
    y0 = max(0, y0 - pad)
    x1 = min(w, x1 + pad)
    y1 = min(h, y1 + pad)
    return img.crop((x0, y0, x1, y1))


def is_body_prose_block(txt: str, width: float) -> bool:
    """Heuristic: distinguishes body prose paragraphs from short figure labels/axis ticks."""
    t = norm_spaces(txt)
    if not t:
        return False
    if FIG_CAP_RE.match(t) or TBL_CAP_RE.match(t):
        return False
    if t.upper() in {"OUTLINE", "REFERENCES", "KEY POINTS", "SUMMARY"}:
        return False
    # Body paragraphs in Elsevier 2-col layout are ~240-260pt wide and multi-word sentences
    words = t.split()
    if width > 195 and len(words) >= 14:
        return True
    if width > 170 and len(t) >= 95 and ("." in t or "," in t):
        return True
    # Multiple full lines of running text
    if txt.count("\n") >= 3 and len(words) >= 20:
        return True
    # Table rows often look long too, detect full-width sentences
    if len(words) >= 25:
        return True
    return False


def find_figure_bbox(page: fitz.Page, cap_bbox, all_caps_rects, all_tbl_rects, text_blocks_raw):
    """
    Find the tight bounding box of the figure belonging to the caption at cap_bbox.
    Handles:
      - Full-width figures (caption spans across center)
      - Single-column figures (left or right column)
      - Stacked figures (same column, one above the other)
      - Side-by-side figures (left & right columns)
      - Pure vector figures (0 raster images)
      - Raster images with overlaid/adjacent vector text labels
    """
    pw, ph = page.rect.width, page.rect.height
    cx0, cy0, cx1, cy1 = cap_bbox
    cap_w = cx1 - cx0

    # Determine horizontal band of this figure
    mid_x = pw / 2.0  # 306
    spans_center = (cx0 < mid_x - 35) and (cx1 > mid_x + 35)
    is_left_col = (cx1 <= mid_x + 15)
    is_right_col = (cx0 >= mid_x - 15)

    # Elsevier centered single-col or wide figures have captions starting around x=111..120 to x=497..504
    if spans_center or cap_w > 290:
        band_x0, band_x1 = 22.0, pw - 22.0
        col_mode = "full"
    elif is_left_col:
        band_x0, band_x1 = 22.0, mid_x + 4.0
        col_mode = "left"
    elif is_right_col:
        band_x0, band_x1 = mid_x - 4.0, pw - 22.0
        col_mode = "right"
    else:
        band_x0, band_x1 = 22.0, pw - 22.0
        col_mode = "full"

    # Find floor above this caption: highest bottom edge (y1) of any *barrier* block strictly above cy0
    # Barriers:
    #   - Running header (y_floor = HEADER_Y_MAX)
    #   - Another Fig caption or Table caption strictly above cy0 that overlaps horizontally
    #   - Body prose block strictly above cy0 that overlaps horizontally
    y_floor = HEADER_Y_MAX - 12.0  # allow figs very close to top like Fig 1.2 (y=31)
    # Check if there is a running header directly overlapping band; use 41 if page has standard header above figs
    header_present = False
    for b in text_blocks_raw:
        bx0, by0, bx1, by1, btxt, _, btype = b
        if btype == 0 and by1 <= 42.0 and norm_spaces(btxt).startswith("CHAPTER"):
            # Only push floor below header if figure image doesn't start above header
            header_present = True

    def h_overlap(ax0, ax1, bx0, bx1, min_ov=15.0):
        return (min(ax1, bx1) - max(ax0, bx0)) > min_ov

    # Gather image bboxes and drawing rects that sit strictly above cy0 (or overlap bottom minimally)
    img_rects = []
    for info in page.get_image_info(xrefs=False):
        r = fitz.Rect(info["bbox"])
        # Filter tiny decorative bullets/lines or full-page white masks
        if r.width < 12 or r.height < 12:
            continue
        if r.y1 > cy0 + 8:
            continue
        if r.y0 < 15:
            continue
        if h_overlap(r.x0, r.x1, band_x0, band_x1):
            img_rects.append(r)

    # Check if a raster image actually belongs to another caption strictly above cy0
    other_caps_above = [
        fitz.Rect(cr) for cr in (all_caps_rects + all_tbl_rects)
        if cr[3] <= cy0 + 2 and h_overlap(cr[0], cr[2], band_x0, band_x1, min_ov=25.0)
    ]
    for cr in other_caps_above:
        if cr.y1 > y_floor:
            y_floor = cr.y1 + 2.0

    # Filter prose blocks strictly above cy0 that are NOT overlapping an image rect above them
    # (Wait: a body prose block above the figure acts as a floor!)
    prose_barriers = []
    for b in text_blocks_raw:
        bx0, by0, bx1, by1, btxt, _, btype = b
        if btype != 0:
            continue
        if by1 <= 41.0:
            continue
        if by1 > cy0 + 1.0:
            continue
        if by0 >= cy0 - 2.0:
            continue
        if not h_overlap(bx0, bx1, band_x0, band_x1, min_ov=20.0):
            continue
        t = norm_spaces(btxt)
        if FIG_CAP_RE.match(t) or TBL_CAP_RE.match(t):
            continue
        if is_body_prose_block(btxt, bx1 - bx0):
            # Ignore if this text block sits strictly *inside* an image bbox (unlikely for prose, safe guard)
            inside_img = any(
                fitz.Rect(bx0, by0, bx1, by1).intersects(ir) and
                (ir.width > 120 and ir.height > 80) and
                (by0 > ir.y0 + 5 and by1 < ir.y1 - 5)
                for ir in img_rects
            )
            if not inside_img:
                prose_barriers.append(fitz.Rect(bx0, by0, bx1, by1))

    # Also check short section headers (like uppercase titles above figures)
    for b in prose_barriers:
        if b.y1 > y_floor:
            # Make sure we don't accidentally put floor below an image that's actually BELOW the prose? No, y_floor only moves DOWN.
            # Guard: only move floor if it's genuinely above the caption with room for a figure (>= 30pt)
            if cy0 - b.y1 >= 25.0:
                y_floor = b.y1 + 2.0

    # Now filter raster images inside [band_x0, y_floor, band_x1, cy0 + 4]
    kept_imgs = []
    for r in img_rects:
        if r.y1 > y_floor + 5 and r.y0 >= y_floor - 18:
            # Ensure image isn't primarily in the OTHER column when col_mode != 'full'
            if col_mode == "left" and (r.x0 + r.x1) / 2.0 > mid_x + 25:
                continue
            if col_mode == "right" and (r.x0 + r.x1) / 2.0 < mid_x - 25:
                continue
            kept_imgs.append(r)

    # Also gather vector drawings inside [band_x0, y_floor, band_x1, cy0 + 2]
    # Ignore thin full-page border lines or tiny 1pt rules under headers
    footer_y = page_footer_y(page)
    draw_rects = []
    for d in page.get_drawings():
        r = d["rect"]
        if r.y1 <= y_floor - 4 or r.y0 >= cy0 + 3:
            continue
        if r.y0 < 18 or r.y1 > footer_y:
            continue
        # Skip horizontal page rules near header/footer
        if r.width > 480 and r.height < 3.0 and r.y0 < 45:
            continue
        # Skip full-page white background fill rects
        if r.width > 550 and r.height > 700:
            continue
        if not h_overlap(r.x0, r.x1, band_x0, band_x1, min_ov=2.0):
            continue
        if col_mode == "left" and r.x1 > mid_x + 12 and r.width < 250:
            continue
        if col_mode == "right" and r.x0 < mid_x - 12 and r.width < 250:
            continue
        # Also skip thin column divider/table rules directly touching prose floor
        if r.height < 1.5 and r.width > 180 and abs(r.y0 - y_floor) < 8:
            continue
        if r.width < 0.2 and r.height < 0.2:
            continue
        draw_rects.append(r)

    # Core graphic bbox (raster + drawings)
    core_rects = kept_imgs + draw_rects
    if not core_rects:
        return None, col_mode, "NO_GRAPHIC_CONTENT"

    # Compute union of raster images first; if drawings exist far from images (e.g. a nearby table or line), filter them
    if kept_imgs:
        union_r = fitz.Rect(kept_imgs[0])
        for r in kept_imgs[1:]:
            union_r.include_rect(r)
        # Include drawings that are close to kept_imgs (within 40pt)
        expanded = fitz.Rect(union_r.x0 - 48, max(y_floor - 4, union_r.y0 - 30), union_r.x1 + 48, min(cy0 + 2, union_r.y1 + 25))
        for r in draw_rects:
            if r.intersects(expanded):
                union_r.include_rect(r)
    else:
        # Pure vector figure! Take union of drawings in band
        # Skip isolated page-top rules
        v_draws = [r for r in draw_rects if r.y0 > 40 or r.height > 5]
        if not v_draws:
            v_draws = draw_rects
        union_r = fitz.Rect(v_draws[0])
        for r in v_draws[1:]:
            union_r.include_rect(r)

    # Expand union_r to include ALL adjacent vector text labels (panel letters A/B/C, axis labels, ECG leads, msec, mV, etc.)
    # Iterative expansion handles labels stacked beside axis ticks.
    # Strictly avoid: caption itself, running header, running footer, prose blocks, other captions.
    label_blocks = []
    for b in text_blocks_raw:
        bx0, by0, bx1, by1, btxt, _, btype = b
        if btype != 0:
            continue
        br = fitz.Rect(bx0, by0, bx1, by1)
        t = norm_spaces(btxt)
        if not t:
            continue
        # Never swallow running header/footer
        if by1 <= 40.5 and (t.startswith("CHAPTER") or PAGE_NUM_RE.match(t)):
            continue
        if by0 >= footer_y:
            continue
        # Never swallow any caption
        if FIG_CAP_RE.match(t) or TBL_CAP_RE.match(t):
            continue
        # Never swallow prose barriers
        if any(br.intersects(pb) and br.width > 120 for pb in prose_barriers):
            continue
        # Must sit above caption (allow tiny 2pt descender tolerance) and below y_floor
        if by0 >= cy0 - 1.5 or by1 <= y_floor - 4.0:
            continue
        # Must stay inside horizontal band
        if br.x1 < band_x0 - 2 or br.x0 > band_x1 + 2:
            continue
        if col_mode == "left" and br.x1 > mid_x + 12:
            continue
        if col_mode == "right" and br.x0 < mid_x - 12:
            continue
        if is_body_prose_block(btxt, br.width):
            continue
        label_blocks.append(br)

    # Iteratively include label blocks near union_r
    # Up to 4 passes
    included_labels = set()
    for _ in range(4):
        pad_x = 45.0
        pad_y = 26.0
        probe = fitz.Rect(union_r.x0 - pad_x, union_r.y0 - pad_y, union_r.x1 + pad_x, union_r.y1 + pad_y)
        changed = False
        for idx, br in enumerate(label_blocks):
            if idx in included_labels:
                continue
            if br.intersects(probe):
                # Do not accidentally pull a label that sits past a prose barrier!
                union_r.include_rect(br)
                included_labels.add(idx)
                changed = True
        if not changed:
            break

    # Final clamp: never bleed into caption cy0, never bleed below page header if header_present and image didn't start above header
    min_img_y0 = min((r.y0 for r in kept_imgs), default=999.0)
    clamp_y0 = max(6.0, union_r.y0 - 6.0)
    if header_present and min_img_y0 >= 41.0:
        clamp_y0 = max(clamp_y0, 41.0)
    # Also respect y_floor tightly if there was a prose/caption barrier
    if y_floor > 42.0:
        clamp_y0 = max(clamp_y0, y_floor + 0.5)

    clamp_y1 = min(cy0 - 0.5, union_r.y1 + 6.0)
    clamp_x0 = max(8.0, union_r.x0 - 8.0)
    clamp_x1 = min(pw - 8.0, union_r.x1 + 8.0)

    if clamp_y1 <= clamp_y0 + 10 or clamp_x1 <= clamp_x0 + 10:
        return None, col_mode, "DEGENERATE_BBOX"

    final_rect = fitz.Rect(clamp_x0, clamp_y0, clamp_x1, clamp_y1)
    status = "OK"
    if not kept_imgs:
        status = "OK_VECTOR"
    return final_rect, col_mode, status


def find_side_figure_bbox(page: fitz.Page, cap_bbox, all_caps_rects, text_blocks_raw):
    """
    Fallback for Elsevier side-by-side layouts where the caption sits in a narrow column
    to the LEFT or RIGHT of the figure (e.g., Fig. 6.1, 6.10, 15.25, 15.30, 22.7, 22.8, 32.9).
    """
    pw, ph = page.rect.width, page.rect.height
    footer_y = page_footer_y(page)
    cx0, cy0, cx1, cy1 = cap_bbox
    cap_rect = fitz.Rect(cap_bbox)

    # Search BOTH left side of caption and right side of caption
    side_regions = []
    if cx0 > 180:
        side_regions.append(("side_left", fitz.Rect(10.0, 41.0, cx0 - 3.0, footer_y)))
    if cx1 < pw - 180:
        side_regions.append(("side_right", fitz.Rect(cx1 + 3.0, 41.0, pw - 10.0, footer_y)))

    best = None
    best_area = 0.0
    best_mode = "side"

    # Collect raster images that vertically overlap [cy0 - 60, cy1 + 60]
    for mode, srect in side_regions:
        cand_imgs = []
        for info in page.get_image_info(xrefs=False):
            r = fitz.Rect(info["bbox"])
            if r.width < 40 or r.height < 40:
                continue
            if not r.intersects(srect):
                continue
            # Must mostly reside inside srect horizontally
            ov_x = min(r.x1, srect.x1) - max(r.x0, srect.x0)
            if ov_x < 0.65 * r.width:
                continue
            # Vertically overlap caption band (expanded generously to catch A/B/C stacked panels!)
            if r.y1 < cy0 - 180 or r.y0 > cy1 + 180:
                continue
            # Avoid stealing an image that belongs directly to another caption right below it
            belongs_to_other = False
            for ocr in all_caps_rects:
                if abs(ocr[1] - cy0) < 2 and abs(ocr[0] - cx0) < 2:
                    continue
                other_r = fitz.Rect(ocr)
                # If another side caption is MUCH closer vertically to this image, skip
                dist_self = max(0, max(r.y0 - cy1, cy0 - r.y1))
                dist_other = max(0, max(r.y0 - other_r.y1, other_r.y0 - r.y1))
                if other_r.x0 > srect.x1 - 20 or other_r.x1 < srect.x0 + 20:
                    if dist_other == 0 and dist_self > 15:
                        belongs_to_other = True
                # If another full-width caption sits strictly between this image and our caption vertically
                if other_r.width > 200 and r.y1 <= other_r.y0 + 5 and other_r.y1 <= cy0 + 5:
                    belongs_to_other = True
            if not belongs_to_other:
                cand_imgs.append(r)

        if not cand_imgs:
            continue

        # Also group stacked panels belonging to the same side figure (unless separated by huge gap > 45pt)
        cand_imgs.sort(key=lambda r: r.y0)
        # Seed with image having max vertical overlap with cap_rect
        seed = max(cand_imgs, key=lambda r: max(0.0, min(r.y1, cy1 + 40) - max(r.y0, cy0 - 40)) * r.width)
        cluster = [seed]
        changed = True
        while changed:
            changed = False
            cur = fitz.Rect(cluster[0])
            for rr in cluster[1:]:
                cur.include_rect(rr)
            for rr in cand_imgs:
                if rr in cluster:
                    continue
                # Adjacent horizontally or vertically within 35pt
                if rr.intersects(fitz.Rect(cur.x0 - 30, cur.y0 - 35, cur.x1 + 30, cur.y1 + 35)):
                    cluster.append(rr)
                    changed = True

        union_r = fitz.Rect(cluster[0])
        for rr in cluster[1:]:
            union_r.include_rect(rr)

        # Pull nearby vector labels (ECG leads I, II, III, V1, aVR, A/B/C/D, msec, title)
        label_blocks = []
        for b in text_blocks_raw:
            bx0, by0, bx1, by1, btxt, _, btype = b
            if btype != 0:
                continue
            br = fitz.Rect(bx0, by0, bx1, by1)
            t = norm_spaces(btxt)
            if not t or by1 <= 40.5 or by0 >= footer_y:
                continue
            if FIG_CAP_RE.match(t) or TBL_CAP_RE.match(t):
                continue
            if is_body_prose_block(btxt, br.width):
                continue
            if br.intersects(srect):
                label_blocks.append(br)

        included = set()
        for _ in range(3):
            probe = fitz.Rect(union_r.x0 - 45, union_r.y0 - 22, union_r.x1 + 45, union_r.y1 + 22)
            probe = probe & srect
            chg = False
            for idx, br in enumerate(label_blocks):
                if idx not in included and br.intersects(probe):
                    union_r.include_rect(br)
                    included.add(idx)
                    chg = True
            if not chg:
                break

        clamp = fitz.Rect(
            max(8.0, union_r.x0 - 6.0),
            max(41.0, union_r.y0 - 6.0),
            min(srect.x1, union_r.x1 + 6.0),
            min(footer_y, union_r.y1 + 6.0),
        )
        area = clamp.width * clamp.height
        if area > best_area:
            best_area = area
            best = clamp
            best_mode = mode

    if best is not None:
        return best, best_mode, "OK_SIDE"
    return None, "none", "NO_GRAPHIC_CONTENT"


def find_below_figure_bbox(page: fitz.Page, cap_bbox, all_caps_rects, all_tbl_rects, text_blocks_raw):
    """
    Fallback for layouts where the caption (e.g. FIGURE 1-1 ...) sits ABOVE the figure.
    """
    pw, ph = page.rect.width, page.rect.height
    footer_y = page_footer_y(page)
    cx0, cy0, cx1, cy1 = cap_bbox
    cap_w = cx1 - cx0
    mid_x = pw / 2.0
    spans_center = (cx0 < mid_x - 35) and (cx1 > mid_x + 35)
    is_left_col = (cx1 <= mid_x + 15)
    is_right_col = (cx0 >= mid_x - 15)

    if spans_center or cap_w > 290:
        band_x0, band_x1, col_mode = 18.0, pw - 18.0, "below_full"
    elif is_left_col:
        band_x0, band_x1, col_mode = 18.0, mid_x + 6.0, "below_left"
    elif is_right_col:
        band_x0, band_x1, col_mode = mid_x - 6.0, pw - 18.0, "below_right"
    else:
        band_x0, band_x1, col_mode = 18.0, pw - 18.0, "below_full"

    def h_ov(ax0, ax1, bx0, bx1, min_ov=15.0):
        return (min(ax1, bx1) - max(ax0, bx0)) > min_ov

    y_ceil = footer_y
    for cr in (all_caps_rects + all_tbl_rects):
        if cr[1] > cy1 + 10 and h_ov(cr[0], cr[2], band_x0, band_x1, min_ov=25.0):
            if cr[1] - 2.0 < y_ceil:
                y_ceil = cr[1] - 2.0

    for b in text_blocks_raw:
        bx0, by0, bx1, by1, btxt, _, btype = b
        if btype != 0 or by0 <= cy1 + 18.0 or by0 >= y_ceil:
            continue
        if not h_ov(bx0, bx1, band_x0, band_x1, min_ov=20.0):
            continue
        t = norm_spaces(btxt)
        if FIG_CAP_RE.match(t) or TBL_CAP_RE.match(t):
            continue
        if is_body_prose_block(btxt, bx1 - bx0):
            if by0 - cy1 >= 45.0:
                y_ceil = min(y_ceil, by0 - 2.0)

    imgs = []
    for info in page.get_image_info(xrefs=False):
        r = fitz.Rect(info["bbox"])
        if r.width < 25 or r.height < 25:
            continue
        if r.y0 < cy1 - 8 or r.y1 > y_ceil + 6:
            continue
        if not h_ov(r.x0, r.x1, band_x0, band_x1):
            continue
        imgs.append(r)

    draws = []
    if not imgs:
        for d in page.get_drawings():
            r = d["rect"]
            if r.y0 < cy1 - 4 or r.y1 > y_ceil:
                continue
            if r.width > 550 and r.height > 700:
                continue
            if r.height < 1.5 and r.width > 180:
                continue
            if h_ov(r.x0, r.x1, band_x0, band_x1, min_ov=2.0):
                draws.append(r)

    core = imgs if imgs else draws
    if not core:
        return None, col_mode, "NO_GRAPHIC_CONTENT"

    union_r = fitz.Rect(core[0])
    for r in core[1:]:
        union_r.include_rect(r)

    # Pull nearby vector labels inside [cy1, y_ceil]
    for b in text_blocks_raw:
        bx0, by0, bx1, by1, btxt, _, btype = b
        if btype != 0 or by0 < cy1 + 1 or by1 > y_ceil:
            continue
        br = fitz.Rect(bx0, by0, bx1, by1)
        t = norm_spaces(btxt)
        if not t or FIG_CAP_RE.match(t) or TBL_CAP_RE.match(t) or is_body_prose_block(btxt, br.width):
            continue
        probe = fitz.Rect(union_r.x0 - 40, union_r.y0 - 22, union_r.x1 + 40, union_r.y1 + 22)
        if br.intersects(probe):
            union_r.include_rect(br)

    clamp = fitz.Rect(
        max(8.0, union_r.x0 - 8.0),
        max(cy1 + 0.5, union_r.y0 - 6.0),
        min(pw - 8.0, union_r.x1 + 8.0),
        min(y_ceil, union_r.y1 + 6.0),
    )
    if clamp.width < 35 or clamp.height < 35:
        return None, col_mode, "DEGENERATE_BBOX"
    return clamp, col_mode, ("OK_BELOW" if imgs else "OK_BELOW_VECTOR")


def find_next_page_figure_bbox(doc: fitz.Document, pno: int):
    """Fallback when Elsevier puts caption at bottom of page pno and full-page figure on pno+1."""
    if pno >= len(doc):
        return None
    npage = doc[pno]  # 0-indexed next page
    nfooter_y = page_footer_y(npage)
    ntxt_blocks = npage.get_text("blocks")
    # Verify next page has NO captions and almost no body prose
    has_cap = any(
        b[6] == 0 and (FIG_CAP_RE.match(norm_spaces(b[4])) or TBL_CAP_RE.match(norm_spaces(b[4])))
        for b in ntxt_blocks
    )
    prose_cnt = sum(
        1 for b in ntxt_blocks
        if b[6] == 0 and b[1] > 41 and b[3] < nfooter_y and is_body_prose_block(b[4], b[2] - b[0])
    )
    if has_cap or prose_cnt > 1:
        return None
    imgs = [fitz.Rect(inf["bbox"]) for inf in npage.get_image_info(xrefs=False) if inf["bbox"][2] - inf["bbox"][0] > 40 and inf["bbox"][3] - inf["bbox"][1] > 40]
    if not imgs:
        return None
    u = fitz.Rect(imgs[0])
    for r in imgs[1:]:
        u.include_rect(r)
    for b in ntxt_blocks:
        if b[6] == 0 and b[1] > 41 and b[3] < nfooter_y:
            t = norm_spaces(b[4])
            if not t.startswith("CHAPTER") and not PAGE_NUM_RE.match(t) and len(t) < 40:
                u.include_rect(fitz.Rect(b[:4]))
    return (fitz.Rect(max(8, u.x0 - 8), max(41, u.y0 - 8), min(npage.rect.width - 8, u.x1 + 8), min(nfooter_y, u.y1 + 8))) & npage.rect


def extract_page_ordered_text(page: fitz.Page, skip_rects, toc_titles_norm):
    """
    Extract text blocks in proper 2-column reading order (full-width top, then left col, then right col,
    or respecting full-width figure/table breaks).
    Skips running header/footer and text strictly inside figure crop rects (which are already in PNG!).
    """
    pw = page.rect.width
    mid_x = pw / 2.0
    footer_y = page_footer_y(page)
    d = page.get_text("dict")
    items = []
    for b in d.get("blocks", []):
        if b.get("type") != 0:
            continue
        br = fitz.Rect(b["bbox"])
        lines_text = []
        max_sz = 0.0
        is_bold = False
        for ln in b.get("lines", []):
            ltxt = "".join(sp["text"] for sp in ln.get("spans", []))
            if ltxt.strip():
                lines_text.append(ltxt.rstrip())
                for sp in ln.get("spans", []):
                    if sp["text"].strip():
                        if sp["size"] > max_sz:
                            max_sz = sp["size"]
                        if "bold" in sp.get("font", "").lower() or (sp.get("flags", 0) & 16):
                            is_bold = True
        raw_txt = "\n".join(lines_text).strip()
        if not raw_txt:
            continue
        clean = norm_spaces(raw_txt)

        # Skip running headers/footers
        if br.y1 <= 41.0 and (clean.startswith("CHAPTER") or PAGE_NUM_RE.match(clean) or len(clean) < 100 and max_sz < 10.0):
            continue
        if br.y0 >= footer_y:
            continue

        # Always KEEP captions even if touching skip_rects
        is_cap = bool(FIG_CAP_RE.match(clean) or TBL_CAP_RE.match(clean))
        if not is_cap:
            # Skip figure internal labels already captured in the cropped image!
            cx = (br.x0 + br.x1) / 2.0
            cy = (br.y0 + br.y1) / 2.0
            inside_fig = any(sr.contains(fitz.Point(cx, cy)) for sr in skip_rects)
            if inside_fig and not is_body_prose_block(raw_txt, br.width):
                continue

        # Classify column position (avoid misclassifying 1-column short lines as right column)
        w = br.width
        if br.x0 >= mid_x - 25.0:
            col = 2  # right column
        elif br.x1 <= mid_x + 18.0:
            col = 1  # left column
        else:
            col = 0  # full width (starts left, crosses center)

        # Preserve line breaks for tables, references, outlines, lists
        items.append({
            "rect": br,
            "col": col,
            "raw": raw_txt,
            "clean": clean,
            "max_sz": max_sz,
            "is_bold": is_bold,
            "is_cap": is_cap,
            "is_fig_cap": bool(FIG_CAP_RE.match(clean)),
            "is_tbl_cap": bool(TBL_CAP_RE.match(clean)),
        })

    # If the page has no genuine right-column blocks, treat it as single-column (top-to-bottom)
    has_right_col = any(it["col"] == 2 for it in items)
    if not has_right_col:
        return sorted(items, key=lambda x: (round(x["rect"].y0, 1), x["rect"].x0))

    # Order intelligently: segment vertically at full-width items (e.g. tables, full-width titles/captions)
    # Within each vertical band: left column top-to-bottom, then right column top-to-bottom.
    full_items = sorted([it for it in items if it["col"] == 0], key=lambda x: x["rect"].y0)
    col_items = [it for it in items if it["col"] != 0]

    ordered = []
    # Partition Y space by full-width blocks
    y_cursor = -1.0
    for fi in full_items:
        fy0 = fi["rect"].y0
        band_left = sorted([it for it in col_items if y_cursor < it["rect"].y0 <= fy0 and it["col"] == 1], key=lambda x: x["rect"].y0)
        band_right = sorted([it for it in col_items if y_cursor < it["rect"].y0 <= fy0 and it["col"] == 2], key=lambda x: x["rect"].y0)
        ordered.extend(band_left)
        ordered.extend(band_right)
        ordered.append(fi)
        y_cursor = fy0

    rem_left = sorted([it for it in col_items if it["rect"].y0 > y_cursor and it["col"] == 1], key=lambda x: x["rect"].y0)
    rem_right = sorted([it for it in col_items if it["rect"].y0 > y_cursor and it["col"] == 2], key=lambda x: x["rect"].y0)
    ordered.extend(rem_left)
    ordered.extend(rem_right)
    return ordered


def process_chapter(doc: fitz.Document, chap_num: int, title: str, p_start: int, p_end: int, toc_tree: list):
    """Extract text, references, metadata and cropped figures for one chapter."""
    chap_slug = f"cap_{chap_num:02d}"
    img_dir = OUT_IMG_ROOT / chap_slug
    work_dir = WORK_ROOT / chap_slug
    img_dir.mkdir(parents=True, exist_ok=True)
    work_dir.mkdir(parents=True, exist_ok=True)
    # Remove stale PNG crops from prior extractions so orphan files never accumulate
    for old_png in img_dir.glob("*.png"):
        old_png.unlink(missing_ok=True)

    # Collect TOC headings for this chapter
    toc_titles_norm = {norm_spaces(t).lower() for _, t, _ in toc_tree}
    toc_outline = [{"level": lvl, "title": t, "page": pg} for lvl, t, pg in toc_tree]

    figures = []
    tables = []
    warnings = []
    orphan_images = []

    body_lines = []
    ref_lines = []
    in_references = False
    word_count_body = 0
    word_count_refs = 0

    body_lines.append(f"# CAPÍTULO {chap_num}: {title}")
    body_lines.append(f"[[RANGO_PDF: {p_start}-{p_end}]]")
    body_lines.append("")

    seen_fnames = set()
    claimed_fig_rects_by_page = {}

    for pno in range(p_start, p_end + 1):
        page = doc[pno - 1]
        footer_y = page_footer_y(page)
        raw_blocks = page.get_text("blocks")

        # Identify caption blocks on this page
        fig_caps = []
        tbl_caps = []
        for b in raw_blocks:
            if b[6] != 0:
                continue
            t = norm_spaces(b[4])
            fm = FIG_CAP_RE.match(t)
            if fm:
                is_efig, tag, label, fname, html_id = fig_key(fm.group(1), fm.group(2))
                fig_caps.append((label, fname, html_id, b[:4], t))
                continue
            tm = TBL_CAP_RE.match(t)
            if tm:
                tbl_caps.append((tm.group(1), b[:4], t))

        all_caps_rects = [c[3] for c in fig_caps]
        all_tbl_rects = [c[1] for c in tbl_caps]

        # Crop each figure on this page
        page_fig_rects = list(claimed_fig_rects_by_page.get(pno, []))
        fig_by_label = {}
        for label, fname, html_id, cbbox, ctxt in fig_caps:
            if fname in seen_fnames:
                stem, ext = fname.rsplit(".", 1)
                suffix = 2
                cand = f"{stem}_p{pno}.{ext}"
                while cand in seen_fnames:
                    cand = f"{stem}_p{pno}_{suffix}.{ext}"
                    suffix += 1
                fname = cand
                html_id = f"{html_id}-p{pno}"
            seen_fnames.add(fname)
            bbox, col_mode, status = find_figure_bbox(page, cbbox, all_caps_rects, all_tbl_rects, raw_blocks)
            used_page = page
            used_pno = pno
            used_blocks = raw_blocks

            # If above-caption failed or caught only a tiny sliver (< 45pt tall), try side-by-side layout!
            if bbox is None or bbox.height < 42.0 or bbox.width < 45.0:
                sb, sm, ss = find_side_figure_bbox(page, cbbox, all_caps_rects, raw_blocks)
                if sb is not None:
                    bbox, col_mode, status = sb, sm, ss

            # If still missing/tiny, try caption-ABOVE-figure layout (common in Wolters Kluwer/LWW/Springer)!
            if bbox is None or bbox.height < 42.0 or bbox.width < 45.0:
                bb, bm, bs = find_below_figure_bbox(page, cbbox, all_caps_rects, all_tbl_rects, raw_blocks)
                if bb is not None:
                    bbox, col_mode, status = bb, bm, bs

            # If still missing/tiny, try full-page figure on next page (e.g. Fig. 4.14 p.121 -> p.122)!
            if bbox is None or bbox.height < 42.0:
                nb = find_next_page_figure_bbox(doc, pno)
                if nb is not None:
                    bbox, col_mode, status = nb, "next_page", "OK_NEXTPAGE"
                    used_page = doc[pno]
                    used_pno = pno + 1
                    used_blocks = used_page.get_text("blocks")

            rel_path = f"../assets/img/{chap_slug}/{fname}"
            out_path = img_dir / fname

            fig_entry = {
                "id": label,
                "html_id": html_id,
                "page": used_pno,
                "col_mode": col_mode,
                "status": status,
                "caption_en": ctxt,
                "image_rel": rel_path,
                "image_file": str(out_path),
            }

            if bbox is not None:
                clip = bbox & used_page.rect
                pix = used_page.get_pixmap(clip=clip, dpi=DPI, alpha=False)
                img = Image.frombytes("RGB", [pix.width, pix.height], pix.samples)
                img = mask_header_footer(img, clip, used_blocks, footer_y=page_footer_y(used_page))
                img = trim_whitespace(img, pad=10, bg_thresh=250)
                img.save(out_path, optimize=True)
                fig_entry["bbox"] = [round(v, 1) for v in clip]
                fig_entry["width_px"] = img.width
                fig_entry["height_px"] = img.height
                if used_pno == pno:
                    page_fig_rects.append(clip)
                else:
                    claimed_fig_rects_by_page.setdefault(used_pno, []).append(clip)
                if img.width < 120 or img.height < 80:
                    warnings.append(f"p.{used_pno} {label}: imagen muy pequeña ({img.width}x{img.height}px)")
                if not status.startswith("OK"):
                    warnings.append(f"p.{used_pno} {label}: status={status}")
            else:
                warnings.append(f"p.{pno} {label}: NO SE PUDO RECORTAR ({status})")

            figures.append(fig_entry)
            fig_by_label.setdefault(label, []).append(fig_entry)

        # Check for orphan raster images not covered by any cropped figure rect (uncaptioned figures / non-standard captions)
        # Cluster adjacent uncovered raster regions on the same page so multi-panel figures stay unified.
        uncovered_rects = []
        pw_p, ph_p = page.rect.width, page.rect.height
        for info in page.get_image_info(xrefs=False):
            r = fitz.Rect(info["bbox"])
            if r.width < 55 or r.height < 45 or r.y0 < 15 or r.y1 > footer_y:
                continue
            # Ignore full-page background/watermark masks
            if r.width > pw_p * 0.96 and r.height > ph_p * 0.94:
                continue
            if not any(r.intersects(fr) for fr in page_fig_rects):
                uncovered_rects.append(r)

        orphan_clusters = []
        for ur in sorted(uncovered_rects, key=lambda x: (x.y0, x.x0)):
            merged = False
            for idx_c, cl in enumerate(orphan_clusters):
                if ur.intersects(fitz.Rect(cl.x0 - 24, cl.y0 - 24, cl.x1 + 24, cl.y1 + 24)):
                    cl.include_rect(ur)
                    merged = True
                    break
            if not merged:
                orphan_clusters.append(fitz.Rect(ur))

        page_orphan_entries = []
        for cl in orphan_clusters:
            if cl.width < 75 or cl.height < 55:
                continue
            oid = f"orphan_p{pno}_{len(orphan_images)+1}.png"
            opath = img_dir / oid
            oc = (fitz.Rect(max(10, cl.x0 - 22), max(41, cl.y0 - 16), min(pw_p - 10, cl.x1 + 22), min(footer_y, cl.y1 + 16))) & page.rect
            pix = page.get_pixmap(clip=oc, dpi=DPI, alpha=False)
            img = mask_header_footer(Image.frombytes("RGB", [pix.width, pix.height], pix.samples), oc, raw_blocks, footer_y=footer_y)
            img = trim_whitespace(img, pad=10, bg_thresh=250)
            if img.width < 120 or img.height < 80:
                continue
            img.save(opath, optimize=True)
            rel_o = f"../assets/img/{chap_slug}/{oid}"
            o_label = f"Fig. p.{pno}" if len(page_orphan_entries) == 0 else f"Fig. p.{pno}.{len(page_orphan_entries)+1}"
            o_entry = {
                "id": o_label,
                "html_id": f"fig-p{pno}-{len(orphan_images)+1}",
                "page": pno,
                "col_mode": "orphan_auto",
                "status": "OK_ORPHAN",
                "caption_en": f"{o_label} (p. {pno})",
                "image_rel": rel_o,
                "image_file": str(opath),
                "bbox": [round(v, 1) for v in oc],
                "width_px": img.width,
                "height_px": img.height,
            }
            orphan_images.append({
                "page": pno,
                "file": str(opath),
                "rel": rel_o,
                "bbox": [round(v, 1) for v in oc],
                "size_px": [img.width, img.height],
            })
            figures.append(o_entry)
            page_fig_rects.append(oc)
            page_orphan_entries.append((oc.y0, o_entry))
            warnings.append(f"p.{pno}: figura recortada automáticamente sin pie estándar -> {oid} ({img.width}x{img.height}px)")

        # Record tables
        for tid, tbbox, ttxt in tbl_caps:
            safe_tid = re.sub(r"[^A-Za-z0-9]+", "-", tid.strip()).strip("-").lower()
            tables.append({
                "id": tid,
                "html_id": f"tabla-{safe_tid}",
                "page": pno,
                "caption_en": ttxt,
            })

        # Ordered text extraction
        ordered = extract_page_ordered_text(page, page_fig_rects, toc_titles_norm)
        target_list = ref_lines if in_references else body_lines
        target_list.append(f"\n[[PAGINA_PDF: {pno}]]")

        # Interleave any auto-cropped orphan figures on this page at their approximate vertical position
        pending_orphans = sorted(page_orphan_entries, key=lambda x: x[0])

        for it in ordered:
            clean = it["clean"]
            raw = it["raw"]

            while not in_references and pending_orphans and pending_orphans[0][0] <= it["rect"].y0:
                _, oe = pending_orphans.pop(0)
                dims_o = f"{oe['width_px']}x{oe['height_px']}"
                target_list.append(f"[[FIGURA: {oe['id']} | {oe['image_rel']} | {dims_o}]] {oe['caption_en']}")

            # Detect start of References section (supports 1-page chapters too)
            min_ref_page = p_start if p_start == p_end else (p_start + max(1, (p_end - p_start) // 2))
            if not in_references and clean.upper() == "REFERENCES" and pno >= min_ref_page:
                in_references = True
                target_list = ref_lines
                target_list.append(f"[[PAGINA_PDF: {pno}]]")
                target_list.append("REFERENCES")
                continue

            if it["is_fig_cap"]:
                fm = FIG_CAP_RE.match(clean)
                if fm:
                    _, _, label, _, _ = fig_key(fm.group(1), fm.group(2))
                else:
                    label = "?"
                fe_list = fig_by_label.get(label, [])
                fe = fe_list.pop(0) if fe_list else {}
                rel = fe.get("image_rel", "")
                dims = f"{fe.get('width_px', 0)}x{fe.get('height_px', 0)}"
                target_list.append(f"[[FIGURA: {label} | {rel} | {dims}]] {clean}")
                word_count_body += len(clean.split())
                continue

            if it["is_tbl_cap"]:
                tm = TBL_CAP_RE.match(clean)
                tid = tm.group(1) if tm else "?"
                target_list.append(f"[[TABLA: {tid}]] {clean}")
                word_count_body += len(clean.split())
                continue

            # Heading marker check
            is_toc_h = clean.lower() in toc_titles_norm and len(clean) < 130
            if not in_references and (is_toc_h or (it["max_sz"] >= 11.2 and len(clean) < 120)):
                target_list.append(f"### {clean}")
            elif in_references:
                target_list.append(raw)
                word_count_refs += len(clean.split())
            else:
                # Preserve newlines for multi-line short items (likely table rows or outline)
                if raw.count("\n") >= 2 and (len(clean) / max(1, raw.count("\n") + 1) < 42):
                    target_list.append(raw)
                else:
                    target_list.append(clean)
                word_count_body += len(clean.split())

        # Flush any remaining auto-cropped figures at the end of this page
        if not in_references:
            for _, oe in pending_orphans:
                dims_o = f"{oe['width_px']}x{oe['height_px']}"
                target_list.append(f"[[FIGURA: {oe['id']} | {oe['image_rel']} | {dims_o}]] {oe['caption_en']}")

    source_path = work_dir / "source.txt"
    refs_path = work_dir / "references.txt"
    manifest_path = work_dir / "manifest.json"

    source_path.write_text("\n\n".join(l.strip("\n") for l in body_lines if l.strip()), encoding="utf-8")
    refs_path.write_text("\n\n".join(l.strip("\n") for l in ref_lines if l.strip()), encoding="utf-8")

    manifest = {
        "chapter": chap_num,
        "slug": chap_slug,
        "title_en": title,
        "pdf_start": p_start,
        "pdf_end": p_end,
        "num_pages": p_end - p_start + 1,
        "word_count_body_en": word_count_body,
        "word_count_refs_en": word_count_refs,
        "num_figures": len(figures),
        "num_tables": len(tables),
        "num_orphans": len(orphan_images),
        "warnings": warnings,
        "toc_outline": toc_outline,
        "figures": figures,
        "tables": tables,
        "orphan_images": orphan_images,
        "source_txt": str(source_path),
        "references_txt": str(refs_path),
    }
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    return manifest


def extract_cover_image(doc: fitz.Document, page_num: int, out_path: Path, dpi: int = 220) -> dict:
    """Renderiza una página del PDF (por defecto pág. 1) como imagen de portada PNG sobre fondo blanco."""
    idx = max(0, min(len(doc) - 1, page_num - 1))
    page = doc[idx]
    pix = page.get_pixmap(dpi=dpi, alpha=False)
    img = Image.frombytes("RGB", [pix.width, pix.height], pix.samples)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    img.save(out_path, optimize=True)
    return {
        "page": idx + 1,
        "file": str(out_path),
        "width_px": img.width,
        "height_px": img.height,
    }


def detect_chapters(doc: fitz.Document):
    """Build chapter list from TOC level 1 (numbered first if >=2 or only entry, fallback to all L1 entries, fallback to fixed page chunks)."""
    total_pages = len(doc)
    if total_pages == 0:
        return []
    toc = doc.get_toc()
    l1 = [
        (idx, lvl, t, max(1, min(total_pages, int(p))))
        for idx, (lvl, t, p) in enumerate(toc)
        if lvl == 1 and int(p) >= 1
    ]
    numbered = []
    seen_nums = set()
    for k, (idx, lvl, t, p) in enumerate(l1):
        m = re.match(r"^(\d{1,3})\s+(.+)$", t.strip())
        if not m:
            continue
        cnum = int(m.group(1))
        if cnum == 0 or cnum > 300 or cnum in seen_nums:
            continue
        seen_nums.add(cnum)
        ctitle = m.group(2).strip()
        p_end = l1[k + 1][3] - 1 if k + 1 < len(l1) else total_pages
        next_idx = l1[k + 1][0] if k + 1 < len(l1) else len(toc)
        sub_toc = toc[idx + 1 : next_idx]
        numbered.append((cnum, ctitle, p, max(p, p_end), sub_toc))

    # Avoid false positive when a single L1 entry starts with a year/number (e.g. "2024 Guidelines") while many other L1 entries exist
    if numbered and (len(numbered) >= 2 or len(l1) <= 2):
        return numbered

    chapters = []
    if l1:
        skip_re = re.compile(r"^(cover|title page|copyright|contents|preface|contributors|dedication|acknowledgm|index)\b", re.I)
        cnum = 0
        for k, (idx, lvl, t, p) in enumerate(l1):
            clean_t = t.strip()
            if skip_re.match(clean_t):
                continue
            cnum += 1
            p_end = l1[k + 1][3] - 1 if k + 1 < len(l1) else total_pages
            next_idx = l1[k + 1][0] if k + 1 < len(l1) else len(toc)
            sub_toc = toc[idx + 1 : next_idx]
            chapters.append((cnum, clean_t, p, max(p, p_end), sub_toc))

    if not chapters:
        chunk = 25
        for cnum, p_start in enumerate(range(1, total_pages + 1, chunk), 1):
            p_end = min(total_pages, p_start + chunk - 1)
            chapters.append((cnum, f"Sección {cnum} (p. {p_start}-{p_end})", p_start, p_end, []))
    return chapters


def main():
    global PDF_PATH, OUT_IMG_ROOT, WORK_ROOT, HEADER_Y_MAX, FOOTER_Y_MIN, CUSTOM_FOOTER_Y, DPI, SCALE, FIG_CAP_RE, TBL_CAP_RE
    import argparse
    ap = argparse.ArgumentParser(description="Extrae capítulos, texto ordenado, referencias y figuras desde un PDF.")
    ap.add_argument("--libro", default=None, help="Slug del libro bajo libros/<slug>/")
    ap.add_argument("--base-dir", default=None, help="Directorio de trabajo aislado (alternativa a --libro)")
    ap.add_argument("--pdf", default=None, help="Ruta al PDF (si se omite con --libro, busca en libros/<slug>/original/*.pdf)")
    ap.add_argument("--header-y", type=float, default=HEADER_Y_MAX, help="Límite Y superior del encabezado corrido")
    ap.add_argument("--footer-y", type=float, default=None, help="Límite Y inferior del pie de página (por defecto dinámico según altura)")
    ap.add_argument("--dpi", type=int, default=DPI, help="Resolución DPI de recorte de figuras")
    ap.add_argument("--fig-re", default=None, help="Regex personalizada para pies de figura")
    ap.add_argument("--tbl-re", default=None, help="Regex personalizada para títulos de tabla")
    ap.add_argument("--extract-cover", action="store_true", help="Extrae la portada del PDF a salida_html/assets/img/portada.png")
    ap.add_argument("--cover-page", type=int, default=1, help="Número de página del PDF a usar como portada (1-indexed)")
    ap.add_argument("--cover-out", default=None, help="Ruta personalizada para guardar la imagen de portada PNG")
    ap.add_argument("--meta-only", action="store_true", help="Solo imprime metadatos JSON del PDF y opcionalmente renderiza vista previa de portada")
    ap.add_argument("chapters", nargs="*", type=int, help="Capítulos específicos a extraer (vacío = todos)")
    args = ap.parse_args()

    HEADER_Y_MAX = args.header_y
    if args.footer_y is not None:
        FOOTER_Y_MIN = args.footer_y
        CUSTOM_FOOTER_Y = True
    DPI = args.dpi
    SCALE = DPI / 72.0
    if args.fig_re:
        FIG_CAP_RE = re.compile(args.fig_re, re.I)
    if args.tbl_re:
        TBL_CAP_RE = re.compile(args.tbl_re, re.I)

    if args.base_dir:
        libro_dir = Path(args.base_dir)
        OUT_IMG_ROOT = libro_dir / "salida_html/assets/img"
        WORK_ROOT = libro_dir / "work"
        if args.pdf:
            PDF_PATH = Path(args.pdf)
        else:
            pdfs = sorted((libro_dir / "original").glob("*.pdf"))
            if not pdfs:
                print(f"ERROR: No se encontró ningún PDF en {libro_dir / 'original'}")
                sys.exit(1)
            PDF_PATH = pdfs[0]
    elif args.libro:
        libro_dir = Path("libros") / args.libro
        OUT_IMG_ROOT = libro_dir / "salida_html/assets/img"
        WORK_ROOT = libro_dir / "work"
        if args.pdf:
            PDF_PATH = Path(args.pdf)
        else:
            pdfs = sorted((libro_dir / "original").glob("*.pdf"))
            if not pdfs:
                print(f"ERROR: No se encontró ningún PDF en {libro_dir / 'original'}")
                sys.exit(1)
            PDF_PATH = pdfs[0]
    elif args.pdf:
        PDF_PATH = Path(args.pdf)

    only_chaps = set(args.chapters) if args.chapters else None
    doc = fitz.open(PDF_PATH)
    chapters = detect_chapters(doc)

    if args.meta_only:
        cover_info = None
        if args.cover_out:
            cover_info = extract_cover_image(doc, args.cover_page, Path(args.cover_out), dpi=min(150, DPI))
        meta = doc.metadata or {}
        info = {
            "pdf_path": str(PDF_PATH),
            "num_pages": len(doc),
            "title": (meta.get("title") or "").strip(),
            "author": (meta.get("author") or "").strip(),
            "subject": (meta.get("subject") or "").strip(),
            "num_chapters": len(chapters),
            "chapters": [
                {"chapter": cnum, "title": ctitle, "pdf_start": ps, "pdf_end": pe}
                for cnum, ctitle, ps, pe, _ in chapters
            ],
            "cover_preview": cover_info,
        }
        print(json.dumps(info, ensure_ascii=False))
        return

    if args.extract_cover or args.cover_out:
        cover_target = Path(args.cover_out) if args.cover_out else (OUT_IMG_ROOT / "portada.png")
        cinfo = extract_cover_image(doc, args.cover_page, cover_target, dpi=DPI)
        print(f"Portada extraída: p.{cinfo['page']} -> {cinfo['file']} ({cinfo['width_px']}x{cinfo['height_px']}px)")

    summary = []
    for cnum, ctitle, p_start, p_end, sub_toc in chapters:
        if only_chaps and cnum not in only_chaps:
            continue
        m = process_chapter(doc, cnum, ctitle, p_start, p_end, sub_toc)
        print(
            f"Cap {cnum:02d} (p.{p_start:4d}-{p_end:4d}): "
            f"{m['word_count_body_en']:6d} pal. | "
            f"{m['num_figures']:2d} figs | "
            f"{m['num_tables']:2d} tbls | "
            f"{m['num_orphans']:2d} huérf. | "
            f"{len(m['warnings']):2d} avisos"
        )
        summary.append({
            "chapter": cnum,
            "slug": m["slug"],
            "title_en": ctitle,
            "pdf_start": p_start,
            "pdf_end": p_end,
            "num_pages": m["num_pages"],
            "word_count_body_en": m["word_count_body_en"],
            "word_count_refs_en": m["word_count_refs_en"],
            "num_figures": m["num_figures"],
            "num_tables": m["num_tables"],
            "num_orphans": m["num_orphans"],
            "num_warnings": len(m["warnings"]),
        })

    if not only_chaps or args.base_dir:
        WORK_ROOT.mkdir(parents=True, exist_ok=True)
        (WORK_ROOT / "libro_manifest.json").write_text(
            json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8"
        )
        tot_w = sum(x["word_count_body_en"] for x in summary)
        tot_f = sum(x["num_figures"] for x in summary)
        tot_t = sum(x["num_tables"] for x in summary)
        tot_o = sum(x["num_orphans"] for x in summary)
        tot_warn = sum(x["num_warnings"] for x in summary)
        print(f"\nTOTAL: {len(summary)} caps | {tot_w:,} pal. cuerpo | {tot_f} figs | {tot_t} tbls | {tot_o} huérfanas | {tot_warn} avisos")


if __name__ == "__main__":
    main()
