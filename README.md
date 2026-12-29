<div align="center">
  <img src="assets/banner.svg" alt="Traductor PDF a HTML — Libros y PDFs académicos a HTML offline" width="100%" />

  <br/><br/>

  [![Español](https://img.shields.io/badge/🇪🇸_Español-Activo-d97706?style=for-the-badge)](README.md)
  [![English](https://img.shields.io/badge/🇬🇧_English-Read_in_English-1e293b?style=for-the-badge)](README.en.md)
  [![Descargar Linux](https://img.shields.io/badge/📦_Descargar_.AppImage-16a34a?style=for-the-badge)](https://github.com/avaloslucas/traductor-pdfs-academicos/releases/latest)

  <br/>
  <a href="https://github.com/avaloslucas/traductor-pdfs-academicos/releases/latest"><img src="https://img.shields.io/github/v/release/avaloslucas/traductor-pdfs-academicos?style=flat-square&color=d97706&label=release" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Modos-IA_&_Solo_HTML_sin_IA-0284c7?style=flat-square" alt="Modos" />
  <img src="https://img.shields.io/badge/Idioma-Español_&_English-334155?style=flat-square" alt="ES/EN" />
</div>

---

# Traductor PDF a HTML — Motor y App de Escritorio (v1.8.2)

**Convertí y traducí libros o PDFs largos en un único archivo `.html` cómodo de leer, con figuras recortadas, tablas, buscador instantáneo y 12 temas editoriales — 100 % offline.** Incluye aplicación gráfica autocontenida para Linux (`.AppImage`) en **Español e Inglés** y 3 modos de uso: **Traducir con IA**, **Solo HTML (100 % sin IA)** y **Maquetar con IA**.

> **Nota importante:** Este repositorio contiene únicamente la aplicación (`traductor-gui/`), la plantilla editorial y el motor (`_motor/`). **No incluye libros ni PDFs protegidos por derechos de autor.** Cada usuario procesa sus propios archivos localmente.

## ✨ Novedades de la última versión (v1.8.2)

- **Botón «Acerca de» con mayor protagonismo visual (`v1.8.2`):** botón elevado con fondo, borde definido, tipografía en negrita, cursor de mano y resaltado azul cuando está abierto o hay una actualización pendiente.
- **Actualizador inicial fiable + borrado de datos residuales al desinstalar (`v1.8.1`):** refresco corregido en Wayland/X11 con cartel emergente **«Actualización disponible»**, fallback automático vía `releases/latest` ante *rate limit* HTTP 403/429 de GitHub API, diagnóstico `--check-update` y diálogo de confirmación al desinstalar para purgar opcionalmente configuración/caché (`--purge`).
- **Enfoque editorial general, «Tematizar portada» y 12 temas renovados (`v1.8.0`):** extracción automática de paleta accesible (WCAG ≥ 7:1) desde la portada del libro con vista previa en vivo, guías clínicas vigentes opcionales (desactivadas por defecto para evitar falsos positivos en libros de ciencia, ingeniería, derecho o literatura) y 12 nuevos temas clásicos (*Libro Clásico, New York Times, Oxford, The Economist, Nature, Lectura Nocturna, Noche OLED…*). Ver historial completo en [traductor-gui/CHANGELOG.md](traductor-gui/CHANGELOG.md).

## ¿Qué ofrece el HTML final que genera?

- **Un único archivo `.html` 100 % offline:** incluye portada (con tematización automática opcional), índice navegable por capítulos, buscador rápido, figuras optimizadas (WebP) y 12 temas editoriales (*Libro Clásico, Edición Bolsillo, New York Times, Oxford, The Economist, Nature, Lectura Nocturna, Noche OLED…*).
- **3 modos a elección:**
  1. **Traducir (IA):** traducción fiel al español editorial + traducción automática del título + tablas, figuras y guías clínicas.
  2. **Solo HTML (sin IA):** conversión instantánea y 100 % offline en el idioma original, sin API keys ni cuota.
  3. **Maquetar IA:** conserva el idioma original del PDF mientras mejora tablas, jerarquía y destacados clave.
- **Instalación y actualización en 1 clic:** botón inteligente **Instalar / Desinstalar** y **Actualizar** desde **Acerca de**, con verificación **SHA-256**.

## Cómo usarlo en 3 pasos (App Linux `.AppImage`)

1. Descargá `Traductor_PDF_a_HTML-v1.8.2-x86_64.AppImage` desde **[Último Release (v1.8.2)](https://github.com/avaloslucas/traductor-pdfs-academicos/releases/latest)**.
2. Dale permiso de ejecución y abrila:
   ```bash
   chmod +x Traductor_PDF_a_HTML-v1.8.2-x86_64.AppImage
   ./Traductor_PDF_a_HTML-v1.8.2-x86_64.AppImage
   ```
3. Arrastrá tu PDF, elegí el modo (*Solo HTML*, *Traducir* o *Maquetar IA*) y el tema de lectura. Desde **Acerca de** podés integrarla al menú y mantenerla actualizada en 1 clic.

<details>
<summary><b>🛠️ Uso avanzado por consola (CLI) y estructura del repositorio</b></summary>

### Estructura
```text
traductor-pdfs-academicos/
├── traductor-gui/   # App de escritorio en Rust (egui/eframe) + build_appimage.sh
├── _motor/
│   ├── scripts/     # Pipeline Python (extracción, división, validación y empaquetado WebP)
│   └── plantilla/   # academico.css y app.js
├── AGENTS.md        # Flujo guiado para asistentes de IA
├── requirements.txt # Dependencias Python (PyMuPDF, Pillow, numpy)
├── pdf/             # Carpeta local para tus PDFs (ignorada por Git)
├── libros/          # Trabajo temporal por libro (ignorado por Git)
└── biblioteca/      # HTML finales autocontenidos (ignorado por Git)
```

### Flujo CLI (Python 3.10+)
```bash
python3 -m venv .venv && source .venv/bin/activate
pip install -r requirements.txt

python _motor/scripts/nuevo_libro.py mi-libro-2026 --titulo "Título en Español" --titulo-archivo "Título Final" --subtitulo "Autores · Editorial"
python _motor/scripts/extraer_libro.py --libro mi-libro-2026
python _motor/scripts/dividir_fuente.py --libro mi-libro-2026
# (Traducir cada capítulo en work/cap_XX/)
python _motor/scripts/unir_partes.py --libro mi-libro-2026 <caps>
python _motor/scripts/envolver_capitulo.py --libro mi-libro-2026 all
python _motor/scripts/validar_html.py --libro mi-libro-2026
python _motor/scripts/ensamblar_indice.py --libro mi-libro-2026
python _motor/scripts/empaquetar_unico.py --webp --quality 90 --hybrid \
  --src "libros/mi-libro-2026/salida_html/index.html" \
  --out "biblioteca/Título Final.html"
```

</details>

## ❤️ Apoyar el proyecto

Si esta herramienta te ahorra tiempo en tus estudios o traducciones, podés apoyar su desarrollo con una contribución voluntaria:

[![Contribuir con PayPal](https://img.shields.io/badge/Contribuir_con_PayPal-00457C?style=for-the-badge&logo=paypal&logoColor=white)](https://paypal.me/lavalos84)

## Licencia

© 2026 Dr. Lucas Serafín Ávalos. **Todos los derechos reservados.** Ver el archivo [LICENSE](LICENSE) para más detalles.
