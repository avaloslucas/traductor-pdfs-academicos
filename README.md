# Traductor de PDFs Académicos — Motor HTML y GUI (v1.7.0)

Aplicación de escritorio en **Rust (`egui`/`eframe`)** empaquetada como `.AppImage` autocontenida (**Traductor PDF a HTML**) junto con la plantilla de carpeta y el motor Python/HTML/CSS/JS para **organizar, extraer, traducir (o convertir directamente sin IA), validar y empaquetar libros y textos académicos en PDF en un único archivo HTML navegable y 100% offline**.

📦 **Descargar GUI `.AppImage` para Linux:** [Último Release (v1.7.0)](https://github.com/avaloslucas/traductor-pdfs-academicos/releases/latest)

> **Nota importante:** Este repositorio contiene únicamente la aplicación GUI (`traductor-gui/`), la estructura de trabajo, la plantilla editorial y los scripts del motor (`_motor/`). **No incluye libros ni PDFs protegidos por derechos de autor.** Cada usuario procesa sus propios documentos localmente.

## Novedades de la última versión (v1.7.0)

- **Traducción automática del título del libro al español:** en modo *Traducir*, el título se traduce al español editorial (cacheado en `work/titulo_es.txt`) y se aplica al nombre sugerido del `.html`, la portada y el índice maestro.
- **Gestión inteligente de instalación y actualizaciones en «Acerca de»:** detección automática del estado instalado en el menú y `~/AppImages/`, botón dinámico **Instalar / Desinstalar** y botón **Actualizar** en 1 clic con verificación **SHA-256**, escritura atómica de `.desktop` y limpieza automática de versiones anteriores.
- **Optimización de velocidad (hasta 3×–6× más rápido en empaquetado):** preparación en paralelo (`tokio::join!`), caché inteligente de extracción PDF al reanudar (`work/.extract_sig.json`), fragmentos ampliados, pooling HTTP/2 (`tcp_nodelay`) y codificación WebP paralela multihilo en `_motor/scripts/empaquetar_unico.py`.
- **Extracción y recorte universal de figuras (`_motor/scripts/extraer_libro.py`):** soporte ampliado para pies editoriales (`FIGURE 1-1`, `Fig. 1.1`, `Figura 1.1`, `Tabla`, `Cuadro`, `eFig.`, `Fig. S1`), figuras con pie por encima y marcadores automáticos `[[FIGURA: ...]]` para imágenes relevantes sin pie estándar.
- **Limpieza de código y QA:** eliminado código muerto y ampliada la suite de pruebas unitarias. Ver historial completo en [traductor-gui/CHANGELOG.md](traductor-gui/CHANGELOG.md).

## Estructura de la carpeta

```text
traductor-pdfs-academicos/
├── traductor-gui/             # Aplicación de escritorio en Rust (egui/eframe) + build_appimage.sh
├── pdf/                       # 1. Colocá aquí tus archivos .pdf a procesar (ignorado por Git)
├── AGENTS.md                  # Reglas de flujo para trabajar con un asistente/agente de IA
├── requirements.txt           # Dependencias Python (PyMuPDF, Pillow, numpy)
├── _motor/
│   ├── scripts/               # Pipeline de extracción, división, validación y empaquetado
│   └── plantilla/             # Hojas de estilo (academico.css) y visor/buscador (app.js)
├── libros/                    # Espacio temporal de trabajo por libro (ignorado por Git)
└── biblioteca/                # Destino de los HTML únicos finales (ignorado por Git)
```

## Requisitos e instalación

Requiere **Python 3.10+**:

```bash
python3 -m venv .venv
source .venv/bin/activate
pip install -r requirements.txt
```

## Cómo utilizar esta carpeta para traducir PDFs

### Flujo asistido con un agente de IA (recomendado)
1. Cloná este repositorio y abrí la carpeta en tu editor o CLI con agente de IA (que lee `AGENTS.md`).
2. Colocá el o los archivos `.pdf` dentro de la carpeta `pdf/`.
3. Escribí **`traducir`** en tu asistente para ejecutar el flujo completo definido en `AGENTS.md`.
4. Al finalizar, encontrarás el libro traducido en un solo archivo autocontenido dentro de `biblioteca/`.

### Flujo manual paso a paso (CLI)

```bash
# 1. Crear la estructura aislada de un nuevo libro en libros/<slug>/
python _motor/scripts/nuevo_libro.py mi-libro-2026 \
  --titulo "Título en Español" \
  --titulo-archivo "Título Final del Libro" \
  --subtitulo "Autores · Editorial · Edición"

# 2. Colocar el PDF en libros/mi-libro-2026/original/ y extraer texto + figuras (≥220 DPI)
python _motor/scripts/extraer_libro.py --libro mi-libro-2026

# 3. Dividir capítulos extensos en fragmentos manejables para traducir
python _motor/scripts/dividir_fuente.py --libro mi-libro-2026

# 4. (Traducir cada capítulo/fragmento a HTML semántico en work/cap_XX/)

# 5. Unir fragmentos traducidos, envolver capítulos y validar integridad (figuras, tablas y texto)
python _motor/scripts/unir_partes.py --libro mi-libro-2026 <nums_de_capitulos>
python _motor/scripts/envolver_capitulo.py --libro mi-libro-2026 all
python _motor/scripts/validar_html.py --libro mi-libro-2026

# 6. Ensamblar índice + buscador offline y empaquetar en un único archivo HTML (WebP híbrido)
python _motor/scripts/ensamblar_indice.py --libro mi-libro-2026
python _motor/scripts/empaquetar_unico.py --webp --quality 90 --hybrid \
  --src "libros/mi-libro-2026/salida_html/index.html" \
  --out "biblioteca/Título Final del Libro.html"
```

## Qué ofrece el HTML final empaquetado

- **Un solo archivo `.html` 100% offline** con CSS, JS, buscador precompilado e imágenes optimizadas (WebP híbrido) embebidas.
- Navegación lateral multinivel por capítulos y secciones.
- Cajas editoriales destacadas, soporte para tablas, figuras de alta resolución y referencias bibliográficas originales.

## Apoyar el proyecto

Si este flujo de trabajo te resultó útil para tus estudios o traducciones, podés apoyar su desarrollo con una contribución voluntaria:

[![Contribuir con PayPal](https://img.shields.io/badge/Contribuir-PayPal-00457C?style=for-the-badge&logo=paypal&logoColor=white)](https://paypal.me/lavalos84)

## Licencia

© 2026 Dr. Lucas Serafín Ávalos. **Todos los derechos reservados.** Ver el archivo [LICENSE](LICENSE) para más detalles.
