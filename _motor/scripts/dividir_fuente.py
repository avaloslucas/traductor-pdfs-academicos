#!/usr/bin/env python3
"""
Divide work/cap_XX/source.txt en chunks limpios de ~15.000-20.000 palabras
cortando exclusivamente en límites de página ([[PAGINA_PDF: N]]) o encabezados (### ).
Solo divide capítulos con >25.000 palabras (o los indicados por CLI).
"""

import json
import re
import sys
from pathlib import Path

WORK = Path("work")
TARGET_WORDS = 18000
MAX_WORDS = 25000


def split_chapter(cnum: int):
    slug = f"cap_{cnum:02d}"
    sp = WORK / slug / "source.txt"
    if not sp.exists():
        return
    txt = sp.read_text(encoding="utf-8")
    total_w = len(txt.split())
    if total_w <= MAX_WORDS:
        # Clean stale chunks directory if chapter no longer needs splitting
        stale_cdir = WORK / slug / "chunks"
        if stale_cdir.exists():
            import shutil
            shutil.rmtree(stale_cdir, ignore_errors=True)
        return

    # Split at [[PAGINA_PDF: N]] markers
    blocks = re.split(r"(?=\[\[PAGINA_PDF:\s*\d+\]\])", txt)
    header = blocks[0].strip() if blocks and not blocks[0].startswith("[[PAGINA_PDF") else ""
    page_blocks = blocks[1:] if header else blocks

    chunks = []
    cur = []
    cur_w = 0
    for pb in page_blocks:
        w = len(pb.split())
        if cur and (cur_w + w > TARGET_WORDS * 1.15):
            chunks.append("\n\n".join(cur))
            cur = [pb]
            cur_w = w
        else:
            cur.append(pb)
            cur_w += w
    if cur:
        # Avoid tiny trailing chunk: merge only if proportional to TARGET_WORDS and won't exceed MAX_WORDS
        min_tail = max(1200, int(TARGET_WORDS * 0.35))
        if chunks and cur_w < min_tail and (len(chunks[-1].split()) + cur_w <= MAX_WORDS):
            chunks[-1] = chunks[-1] + "\n\n" + "\n\n".join(cur)
        else:
            chunks.append("\n\n".join(cur))

    cdir = WORK / slug / "chunks"
    cdir.mkdir(exist_ok=True)
    meta = []
    for i, ch in enumerate(chunks, 1):
        out = cdir / f"part_{i:02d}.txt"
        out.write_text((header + "\n\n" if i == 1 and header else "") + ch.strip(), encoding="utf-8")
        figs = re.findall(r"\[\[FIGURA:\s*([^|]+)\|", ch)
        tbls = re.findall(r"\[\[TABLA:\s*([^\]]+)\]\]", ch)
        pages = re.findall(r"\[\[PAGINA_PDF:\s*(\d+)\]\]", ch)
        meta.append({
            "part": i,
            "file": str(out),
            "out_html": str(cdir / f"part_{i:02d}.html"),
            "words": len(ch.split()),
            "pages": [int(pages[0]), int(pages[-1])] if pages else [],
            "figures": [f.strip() for f in figs],
            "tables": [t.strip() for t in tbls],
        })
    # Clean up stale part files from previous runs with more chunks
    for old_f in cdir.glob("part_*.*"):
        m = re.match(r"part_(\d+)\.", old_f.name)
        if m and int(m.group(1)) > len(chunks):
            old_f.unlink(missing_ok=True)
    (cdir / "chunks.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"Cap {cnum:02d}: {total_w:,} pal -> {len(chunks)} partes ({', '.join(str(x['words']) for x in meta)})")


def main():
    global WORK, TARGET_WORDS, MAX_WORDS
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--libro", default=None, help="Slug del libro bajo libros/<slug>/")
    ap.add_argument("--base-dir", default=None, help="Directorio de trabajo aislado (alternativa a --libro)")
    ap.add_argument("--target-words", type=int, default=TARGET_WORDS, help="Palabras objetivo por chunk")
    ap.add_argument("--max-words", type=int, default=MAX_WORDS, help="Umbral para dividir un capítulo")
    ap.add_argument("chapters", nargs="*", type=int, help="Capítulos a evaluar (vacío = todos)")
    args = ap.parse_args()

    TARGET_WORDS = args.target_words
    MAX_WORDS = args.max_words
    if args.base_dir:
        base = Path(args.base_dir)
    elif args.libro:
        base = Path("libros") / args.libro
    else:
        base = Path(".")
    WORK = base / "work"

    if args.chapters:
        nums = args.chapters
    else:
        nums = sorted(
            int(m.group(1))
            for p in WORK.glob("cap_*/source.txt")
            if (m := re.search(r"cap_(\d+)", p.parent.name))
        )
    for n in nums:
        split_chapter(n)


if __name__ == "__main__":
    main()
