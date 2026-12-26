# Historial de versiones — Traductor PDF a HTML

## v1.2.0 — 2026-12-26
- **Modo «Automático» (cero configuración)**: al abrir la app, detecta automáticamente las herramientas de IA ya instaladas o con sesión iniciada en el equipo para que el usuario solo tenga que colocar el PDF y traducir:
  - **CLIs con sesión propia (sin API Key)**: **Antigravity (`agy`)**, **Gemini CLI (`gemini`)**, **Claude Code (`claude`)** y **Codex CLI (`codex`)**, enviando los capítulos por entrada estándar (`stdin`) y limpiando variables del entorno Python embebido.
  - **Servidores locales**: detección automática de **Ollama** (`localhost:11434`) y **LM Studio** (`localhost:1234/v1`) con selección del mejor modelo disponible.
  - **Variables de entorno**: detección automática de `$GEMINI_API_KEY`, `$GOOGLE_API_KEY`, `$OPENAI_API_KEY`, `$OPENROUTER_API_KEY` y `$DEEPSEEK_API_KEY`.
- **Selector rápido en la GUI**: banner verde *«IA lista automáticamente»*, conmutador en un clic cuando hay varias IAs detectadas y botón *Reescanear*.
- Diagnóstico ampliado en `--check-env` con `detected_ai=...`.

## v1.1.0 — 2026-12-26
- **Rebranding completo a «Traductor PDF a HTML»**:
  - Nuevo nombre de paquete y binario (`traductor-pdf-a-html`), ventana, lanzador `.desktop`, icono editorial SVG `PDF → HTML` y archivo `Traductor_PDF_a_HTML-v1.1.0-x86_64.AppImage`.
  - Migración automática de la configuración del usuario desde `v1.0.0` (claves API, proveedor, tema y preferencias se preservan sin reconfigurar).
  - Limpieza de categorías `.desktop` (0 avisos en `desktop-file-validate`).
  - Se conserva `Traductor_Medico-v1.0.0-x86_64.AppImage` archivada en `traductor-gui/releases/`.

## v1.0.0 — 2026-12-26
- **GUI nativa en Rust (`egui`/`eframe`)** empaquetada como `.AppImage` autocontenida (`x86_64`) con Python 3.12 portable + `PyMuPDF`, `Pillow` y `numpy` embebidos.
- **Protección del PDF original**: lectura no destructiva desde caché temporal; nunca mueve ni borra el PDF del usuario.
- **Guardado libre de colección**: al finalizar, abre el diálogo nativo *Guardar como* para guardar el HTML único autocontenido donde el usuario elija.
- **Opciones de portada de página principal** con vista previa: imagen extraída del PDF (página configurable) o externa, portada solo editorial, o sin portada + trazado ECG opcional.
- **8 temas editoriales** seleccionables como tema predeterminado desde la GUI y mediante menú desplegable con muestras de color en el HTML final: *Claro clínico*, *Sepia estudio*, *Marfil editorial (Lancet)*, *Quirófano verde*, *Alto contraste (WCAG AAA)*, *Oscuro guardia*, *Nord azul* y *Noche OLED*.
- **Motor multi-proveedor**: Gemini API (con opción de Google Search Grounding para guías clínicas vigentes), OpenAI-compatible y Ollama local.
- **Ventana dedicada de progreso en vivo**: etapas del flujo, barra de progreso con porcentaje, tiempo transcurrido y ETA, tabla capítulo por capítulo con estado en tiempo real, registro técnico y acciones directas de cancelación/guardado.
- **Versionado automatizado de builds**: `--version`, `X-AppImage-Version`, archivo versionado, checksum `.sha256` y manifiesto `build-vX.Y.Z.json` en `traductor-gui/releases/`.
