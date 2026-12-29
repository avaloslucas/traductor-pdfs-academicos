<div align="center">
  <img src="assets/banner.svg" alt="PDF to HTML Translator — Academic Books & PDFs to Offline HTML" width="100%" />

  <br/><br/>

  [![Español](https://img.shields.io/badge/🇪🇸_Español-Leer_en_Español-1e293b?style=for-the-badge)](README.md)
  [![English](https://img.shields.io/badge/🇬🇧_English-Active-d97706?style=for-the-badge)](README.en.md)
  [![Download Linux](https://img.shields.io/badge/📦_Download_.AppImage-16a34a?style=for-the-badge)](https://github.com/avaloslucas/traductor-pdfs-academicos/releases/latest)

  <br/>
  <a href="https://github.com/avaloslucas/traductor-pdfs-academicos/releases/latest"><img src="https://img.shields.io/github/v/release/avaloslucas/traductor-pdfs-academicos?style=flat-square&color=d97706&label=release" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Modes-AI_&_No--AI_HTML-0284c7?style=flat-square" alt="Modes" />
  <img src="https://img.shields.io/badge/UI-Spanish_&_English-334155?style=flat-square" alt="ES/EN" />
</div>

---

# PDF to HTML Translator — Desktop App & Engine (v1.8.2)

**Turn long textbooks and PDFs into a single clean `.html` reader with cropped figures, structured tables, instant search, and 12 editorial themes — 100% offline.** Ships as a self-contained Linux `.AppImage` (bilingual **English & Spanish**) with 3 modes: **AI Translate**, **HTML Only (100% No-AI)**, and **AI Layout**.

> **Important note:** This repository contains only the desktop GUI (`traductor-gui/`), editorial templates, and processing engine (`_motor/`). **No copyrighted books or PDFs are included.** Users process their own documents locally.

## ✨ What's New in v1.8.2

- **Prominent «About» button in the top bar (`v1.8.2`):** elevated button styling with clear border, bold label, pointer cursor, and accent highlight when open or when an update is available.
- **Reliable startup update dialog & optional cleanup on uninstall (`v1.8.1`):** fixed Wayland/X11 repaint during startup checks with a clean **Update available** dialog, automatic `releases/latest` fallback when GitHub API returns HTTP 403/429 rate limits, `--check-update` CLI diagnostics, and an uninstall confirmation dialog listing residual config/cache directories with optional purge (`--purge`).
- **General-purpose editorial focus, «Theme Cover» & 12 refreshed themes (`v1.8.0`):** automatic WCAG ≥ 7:1 editorial palette extraction from the book cover with live 3-swatch preview, opt-in clinical guidelines (off by default for non-medical books across science, engineering, humanities, or literature), and 12 classic book/publication themes (*Classic Book, New York Times, Oxford, The Economist, Nature, Night Reading, OLED Night…*). Full history in [traductor-gui/CHANGELOG.md](traductor-gui/CHANGELOG.md).

## What You Get in the Final HTML Reader

- **One single 100% offline `.html` file:** cover page (with optional cover-extracted palette), chapter sidebar navigation, instant offline search, optimized WebP figures, and 12 editorial reading themes (*Classic Book, Paperback, New York Times, Oxford, The Economist, Nature, Night Reading, OLED Night…*).
- **3 flexible modes:**
  1. **Translate (AI):** faithful academic Spanish translation, automatic book-title translation, preserved figures/tables, and clinical guideline callouts.
  2. **HTML Only (No-AI):** instant, 100% offline conversion in the original language — no API key or quota required.
  3. **AI Layout:** keeps the original PDF language while cleanly rebuilding complex tables and key callouts.
- **1-click install & updates:** smart **Install / Uninstall** and **Update** controls in **About**, verified via **SHA-256**.

## Quick Start (Linux `.AppImage`)

1. Download `Traductor_PDF_a_HTML-v1.8.2-x86_64.AppImage` from **[Latest Release (v1.8.2)](https://github.com/avaloslucas/traductor-pdfs-academicos/releases/latest)**.
2. Make it executable and launch it:
   ```bash
   chmod +x Traductor_PDF_a_HTML-v1.8.2-x86_64.AppImage
   ./Traductor_PDF_a_HTML-v1.8.2-x86_64.AppImage
   ```
3. Drag in your PDF, pick a mode (*HTML Only*, *Translate*, or *AI Layout*) and a reading theme. Open **About** to install it to your desktop menu and check for updates in 1 click.

<details>
<summary><b>🛠️ Advanced CLI workflow & repository layout (developers)</b></summary>

### Layout
```text
traductor-pdfs-academicos/
├── traductor-gui/   # Rust desktop app (egui/eframe) + build_appimage.sh
├── _motor/
│   ├── scripts/     # Python pipeline (extraction, chunking, validation, parallel WebP bundler)
│   └── plantilla/   # academico.css & app.js
├── AGENTS.md        # Guided workflow rules for AI assistants
├── requirements.txt # Python dependencies (PyMuPDF, Pillow, numpy)
├── pdf/             # Local PDF inbox (git-ignored)
├── libros/          # Per-book working directory (git-ignored)
└── biblioteca/      # Final single-file HTML outputs (git-ignored)
```

### CLI Pipeline (Python 3.10+)
```bash
python3 -m venv .venv && source .venv/bin/activate
pip install -r requirements.txt

python _motor/scripts/nuevo_libro.py my-book-2026 --titulo "Book Title" --titulo-archivo "Final Title" --subtitulo "Authors · Publisher"
python _motor/scripts/extraer_libro.py --libro my-book-2026
python _motor/scripts/dividir_fuente.py --libro my-book-2026
# (Translate or format each chapter in work/cap_XX/)
python _motor/scripts/unir_partes.py --libro my-book-2026 <chapters>
python _motor/scripts/envolver_capitulo.py --libro my-book-2026 all
python _motor/scripts/validar_html.py --libro my-book-2026
python _motor/scripts/ensamblar_indice.py --libro my-book-2026
python _motor/scripts/empaquetar_unico.py --webp --quality 90 --hybrid \
  --src "libros/my-book-2026/salida_html/index.html" \
  --out "biblioteca/Final Title.html"
```

</details>

## ❤️ Support the Project

If this tool helps your studies or reading workflow, you can support ongoing development with a voluntary contribution:

[![Support via PayPal](https://img.shields.io/badge/Support_via_PayPal-00457C?style=for-the-badge&logo=paypal&logoColor=white)](https://paypal.me/lavalos84)

## License

© 2026 Dr. Lucas Serafín Ávalos. **All rights reserved.** See [LICENSE](LICENSE) for details.
