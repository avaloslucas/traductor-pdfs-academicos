# Historial de versiones — Traductor PDF a HTML

## v1.8.3 — 2026-12-29
- **Descarga de actualizaciones ultrarrápida (curl + streaming), progreso en vivo, timeouts y cancelación**:
  - Resuelto el bloqueo/lentitud extrema en la descarga (`0.4 MB/s` en `reqwest` acumulando 136 MB en RAM sin escribir a disco hasta terminar): ahora descarga prioritariamente con `curl` (Happy Eyeballs IPv4/IPv6 + HTTP/2, **~50–70 MB/s**, actualización completa en ~3–4 s) con fallback en streaming por bloques (`reqwest` + `BufWriter` 64 KB), protección contra cortes (`--connect-timeout 20 --speed-time 25`) y timeout de `90 s` + `stdin=null` en `appimage-setup`.
  - Nueva barra de progreso en tiempo real con porcentaje, MB descargados/totales, velocidad (`MB/s`), etapas claras (descarga → SHA-256 → instalación/lanzador GNOME → reinicio) y botón **Cancelar** en el cartel inicial, «Acerca de» y la barra superior.
  - Ocultada la barra superior duplicada mientras el cartel modal «Actualización disponible» está abierto y corregido el glifo `->` en la comparación de versiones.

## v1.8.2 — 2026-12-29
- **Botón «Acerca de» con mayor protagonismo visual**:
  - Sustituido el botón fantasma sin borde de la barra superior por un botón elevado con fondo (`BG_SURFACE_ALT`), borde definido (`BORDER_STRONG`), tipografía en negrita, cursor de mano al pasar el ratón y resaltado azul (`ACCENT`) cuando está abierto o hay una actualización pendiente.

## v1.8.1 — 2026-12-29
- **Comprobación de actualizaciones fiable al iniciar y cartel emergente**:
  - Corregido el refresco en Wayland/X11 durante la consulta inicial (`checking_startup_update` integrado en el bucle de repintado) para que el aviso nunca quede retenido hasta mover el ratón.
  - Si hay una versión nueva en GitHub Releases, se muestra un **cartel emergente («Actualización disponible»)** con versión actual → nueva, botones **Actualizar ahora** y **Más tarde**; si no hay actualizaciones (o sin conexión), no muestra nada.
  - Fallback automático sin límite de peticiones vía `github.com/<repo>/releases/latest` cuando `api.github.com` devuelve HTTP 403/429 (*rate limit*), mensaje explícito en «Acerca de» comparando versión local vs GitHub, y nuevo diagnóstico CLI `--check-update`.
- **Confirmación de borrado de datos residuales al desinstalar**:
  - Al pulsar **Desinstalar**, se abre un diálogo de confirmación listando los directorios residuales detectados y su tamaño (`~/.config/traductorpdfahtml`, `~/.cache/traductorpdfahtml`, temporales) con opción para eliminarlos o conservarlos.
  - Evita recrear `config.json` al cerrar la app tras purgar los datos residuales (`skip_save_on_exit`) y añade `--purge` / pregunta interactiva en `appimage-setup --uninstall`.

## v1.8.0 — 2026-12-29
- **Enfoque editorial general y «Tematizar portada»**:
  - Reemplazada la opción **«Trazado ECG»** por **«Tematizar portada»** (`--tematizar-portada`): extrae automáticamente una paleta editorial accesible (contraste WCAG ≥ 7:1) a partir de la imagen de portada del libro para el fondo degradado, el filete editorial y los acentos de estadísticas, con vista previa en vivo de 3 muestras de color en la GUI.
  - Reemplazado el icono de pulso ECG de la barra superior del HTML por un icono universal de libro abierto y neutralizados textos del lector HTML (*«Buscar en el libro...»*, *«Tablas»*, *«PUNTO CLAVE»*).
  - Prompts de IA generalizados para cualquier disciplina (ciencia, ingeniería, humanidades, literatura, derecho o medicina) y eliminada la nota artificial *«sin bloque externo de guías clínicas»* cuando no se incluyen guías.
- **Guías clínicas vigentes activables / desactivables**:
  - Opción **«Guías clínicas vigentes (medicina)»** desactivada por defecto para uso general y activable en 1 clic: al activarla busca siempre las últimas guías publicadas (expiración de caché tras 24 h para evitar guías desactualizadas) y habilita el filtro *Guías* y el glosario de siglas médicas (`data-medical-glossary="1"`), evitando falsos positivos en libros de otras materias (ej. `AI`, `CS`, `HR`).
- **Catálogo renovado de 12 temas de publicaciones y libros clásicos**:
  - *Libro Clásico*, *Edición Bolsillo*, *Revista Literaria*, *New York Times*, *Oxford / Académico*, *The Economist*, *Nature / Ciencia*, *Biblioteca Verde*, *Tinta Negra (AAA)*, *Lectura Nocturna*, *Nórdico / Pizarra* y *Noche OLED* (100 % compatibles con preferencias guardadas).

## v1.7.5 — 2026-12-27
- **Comprobación silenciosa de actualizaciones al iniciar**:
  - Al abrir la app, consulta en segundo plano GitHub Releases (`check_startup_update`). Si no hay nueva versión (o sin conexión), no muestra absolutamente nada.
  - Si existe un release más reciente, muestra una barra discreta bajo la cabecera ofreciendo **Actualizar ahora** (descarga, actualiza `~/AppImages/` + lanzador GNOME, borra la versión previa y reinicia automáticamente) o **Más tarde**.
- **Sincronización garantizada del lanzador `.desktop` de GNOME al actualizar**:
  - Nueva función `sync_desktop_launcher` en `updater.rs` ejecutada siempre tras instalar/actualizar: verifica y reescribe atómicamente `~/.local/share/applications/appimage-setup-traductor-pdf-a-html.desktop` con `Exec=`, `X-AppImage-Setup-Path=`, `X-AppImage-Setup-File=`, `X-AppImage-Version=` y `StartupWMClass=traductor-pdf-a-html` apuntando a la nueva `.AppImage`, elimina lanzadores `.desktop` duplicados/obsoletos y refresca `update-desktop-database` e iconos.
  - `appimage-setup` actualizado para escribir `X-AppImage-Setup=true` / `X-AppImage-Setup-File`, deducir `X-AppImage-Version` del nombre del archivo si falta y limpiar variantes obsoletas por `StartupWMClass`.

## v1.7.4 — 2026-12-27
- **Recordatorio automático de última posición de lectura en los HTML generados**:
  - `_motor/plantilla/app.js` guarda automáticamente por libro (`localStorage`, clave `<bookSlug>_reading_pos_v1`) el capítulo, bloque/párrafo exacto y posición relativa al desplazarse (con debounce de 450 ms, `visibilitychange`, `pagehide` y `beforeunload`).
  - Al volver a abrir el archivo `.html`, restaura automáticamente el punto exacto de lectura (respetando anclas explícitas `#cap-XX` y sin interferir si el usuario empieza a hacer scroll manual) y muestra un aviso discreto flotante (**«Continuando en Cap. X · YY% · Ir al inicio»**), adaptado a los 12 temas editoriales y oculto al imprimir.

## v1.7.3 — 2026-12-27
- **Actualización totalmente automática con reinicio integrado**:
  - Al pulsar **Actualizar**, si hay una nueva versión en GitHub Releases (o ya existe una versión instalada más reciente que la ventana abierta), se descarga, verifica integridad ELF + SHA-256, instala la nueva `.AppImage` en `~/AppImages/` y el menú del sistema, elimina por completo cualquier versión `.AppImage`, icono o lanzador `.desktop` previo, y **reinicia automáticamente** la aplicación en la nueva versión mediante una sesión desacoplada (`setsid`) con entorno limpio.
  - Limpieza reforzada tanto en `appimage-setup` (búsqueda insensible a mayúsculas/guiones para `Traductor*PDF*HTML*.AppImage` y `.desktop`/iconos previos) como en `updater.rs` (verificación defensiva de borrado de la `.AppImage` anterior en `~/AppImages/`).
  - Deshabilitado **Actualizar / Desinstalar** mientras hay una traducción activa para evitar interrupciones.

## v1.7.2 — 2026-12-26
- **Corrección de desborde vertical y redimensionado en «Progreso» y «Acerca de»**:
  - Eliminado el bucle de autoexpansión vertical en `progress_body_scroll` (`auto_shrink([false, true])` + reserva exacta de `64 px` para el pie de ventana) que hacía crecer la ventana de progreso hasta salirse por el borde inferior del monitor y ocultaba el tirador de redimensionado (especialmente con zoom ≥120%).
  - Nuevo helper unificado `modal_window_bounds` que descuenta barra de título y márgenes externos (`40 × 84 px`) y aplica `.constrain_to(...)`, garantizando que ambos modales quepan íntegros dentro del monitor y permitan redimensionarse libremente en cualquier resolución o nivel de zoom (`70%–200%`).
  - Truncado adaptativo de columnas en la tabla de capítulos para permitir estrechar la ventana horizontalmente sin trabas.

## v1.7.1 — 2026-12-26
- **Corrección de errores y optimización (auditoría QA)**:
  - Caché del título traducido en `work/titulo_es.json` con clave de título fuente (`src`/`es`), invalidando automáticamente si el usuario edita el título manualmente antes de reanudar.
  - `dividir_fuente.py` se ejecuta antes de lanzar en paralelo título + guías clínicas (fallo rápido sin esperar llamadas IA).
  - `validar_html.py` ahora soporta `--directo` y `--sin-guias` (0 falsos errores en modo *Solo HTML* o sin guías) y valida tablas numeradas con guion/inglés (`TABLE 1-1` / `Table`).
  - `extraer_libro.py` limpia PNGs previos de cada capítulo al re-extraer, evitando acumulación de archivos huérfanos.
  - `ensamblar_indice.py`: `unicodedata` movido al nivel de módulo, normalización robusta de rutas `./../assets/` y conteo correcto de figuras/tablas con comillas simples o múltiples clases.
  - `llm.rs`: evita reintentos inútiles ante errores permanentes `auto-denied` de CLIs.
  - Limpieza de rama redundante en `updater.rs` y comentario obsoleto en `app.js`.

## v1.7.0 — 2026-12-26
- **Traducción automática del título del libro al español**:
  - En modo *Traducir*, el título del libro se traduce al español editorial (cacheado en `work/titulo_es.txt`) y se aplica al nombre sugerido del archivo final `.html`, la portada y el índice maestro.
- **Gestión inteligente de instalación y actualizaciones en «Acerca de»**:
  - Detección automática del estado instalado en el menú y `~/AppImages/` (`detect_installed_app`), mostrando versión instalada o modo portátil.
  - Botón dinámico **Instalar / Desinstalar** según el estado detectado + botón **Actualizar** en 1 clic que comprueba GitHub Releases, descarga/verifica SHA-256, instala la nueva versión y elimina la anterior limpiamente.
- **Optimización de velocidad de traducción y empaquetado**:
  - Preparación en paralelo (`tokio::join!`) de fragmentación, traducción del título y guías clínicas.
  - Caché inteligente de extracción PDF (`work/.extract_sig.json`) al reanudar, evitando re-extraer páginas y figuras sin cambios.
  - Fragmentos ampliados (`7500 / 10500` palabras, ~25 % menos arranques de CLI), concurrencia optimizada (hasta 3 hilos CLI / 8 hilos API), pooling HTTP/2 (`tcp_nodelay`) y backoff más ágil.
  - Codificación WebP paralela multihilo (`ThreadPoolExecutor`, `method=4`) en `_motor/scripts/empaquetar_unico.py` (3×–6× más rápido en libros con muchas figuras).
- **Limpieza de código muerto y QA**:
  - Eliminados todos los `#[allow(dead_code)]`, structs/campos/métodos sin uso (`ProviderKind::label`, `PhaseId::label`, `PdfChapterMeta`, `ThemeSpec` redundante, rutas heredadas `traductor-medico`) y ampliada la suite de pruebas unitarias.

## v1.6.5 — 2026-12-26
- **Extracción y recorte universal de figuras en `_motor/scripts/extraer_libro.py`**:
  - `FIG_CAP_RE` y `TBL_CAP_RE` ampliados para soportar editoriales con guion (`FIGURE 1-1`, `Figure 2–4`, `TABLE 1-1`, estilo Wolters Kluwer / LWW / *Josephson* / McGraw-Hill), punto (`Fig. 1.1`, Elsevier/Springer), español (`Figura 1.1`, `Tabla 1-1`, `Cuadro 1.1`, `Gráfico`), sin punto (`Fig 1-1`) y suplementarias (`eFig.`, `Fig. S1`).
  - Nuevo fallback `find_below_figure_bbox` para figuras cuyo pie aparece **encima** de la imagen.
  - Emisión automática de marcadores `[[FIGURA: ...]]` en `source.txt` para imágenes relevantes sin pie estándar (agrupadas por proximidad), garantizando que las figuras recortadas siempre se integren en el HTML final.
- **Actualizador y `appimage-setup` reforzados**:
  - `updater.rs` copia el script `appimage-setup` fuera del punto de montaje FUSE de la AppImage en ejecución, limpia variables heredadas (`APPIMAGE`, `APPDIR`, `PYTHONHOME`, `LD_LIBRARY_PATH`) y verifica en disco tanto el nuevo `.AppImage` en `~/AppImages/` como el lanzador `.desktop` antes de confirmar éxito.
  - `appimage-setup` escribe el `.desktop` de forma atómica y limpia cualquier lanzador `.desktop` o `.AppImage` previo obsoleto de la misma app para evitar accesos rotos en GNOME.

## v1.6.4 — 2026-12-26
- **Ventanas «Progreso» y «Acerca de» responsivas y redimensionables**:
  - Eliminado `.anchor(CENTER_CENTER)` y el bucle de expansión horizontal de `phases_grid` que hacía que la ventana de progreso sobrepasara los bordes de la pantalla y ocultara los tiradores de redimensionado (especialmente con zoom ≥110%).
  - Ahora ambas ventanas abren centradas dentro del viewport actual con `.constrain(true)`, `.resizable(true)` y `.max_size(...)` dinámico según el tamaño de pantalla y zoom.
  - Fases en 3 columnas responsivas (`ui.columns(3)`), truncado seguro de títulos/logs largos y pie de ventana siempre visible al redimensionar.

## v1.6.3 — 2026-12-26
- **Corrección del icono en GNOME Dash (Wayland y X11)**:
  - `app_id` / `WM_CLASS` estable (`traductor-pdf-a-html`) configurado en `eframe::run_native` y `ViewportBuilder::with_app_id`.
  - Icono PNG 256×256 (`traductor-pdf-a-html.png`) embebido directamente en la ventana vía `ViewportBuilder::with_icon` e incluido en la `.AppImage` (`256x256/apps/` y `.DirIcon`).
  - `StartupWMClass=traductor-pdf-a-html` añadido tanto a `assets/traductor-pdf-a-html.desktop` como al `.desktop` generado por `appimage-setup`.
  - `appimage-setup` ahora prioriza el icono exacto indicado en `Icon=` del `.desktop` (y `.DirIcon`) en lugar de un `find | head -n 1`.

## v1.6.2 — 2026-12-26
- **Repositorio oficial de actualizaciones corregido**: el campo GitHub predeterminado ahora apunta a `avaloslucas/traductor-pdfs-academicos` (con migración automática al iniciar si el usuario ya tenía guardado `avaloslucas/traductor-pdf-a-html` en `config.json`).

## v1.6.1 — 2026-12-26
- **Actualizador GitHub y `appimage-setup` mejorados**:
  - Fallback automático de `/releases/latest` a `/releases?per_page=5` (soporta *pre-releases*).
  - Diagnóstico preciso de HTTP 404: distingue si el repositorio público aún no existe/es privado frente a un repositorio sin releases publicados o sin `.AppImage` adjunto.
  - Soporte opcional para token `GITHUB_TOKEN` / `GH_TOKEN` en el entorno.
  - Mensajes de instalación y actualización 100 % bilingües (**Español / English**).

## v1.6.0 — 2026-12-26
- **Conversión PDF a HTML sin traducir (selector de modo)**:
  - **Traducir (IA)**: traducción completa al español académico con figuras, tablas, destacados *Indispensable* y guías clínicas (comportamiento clásico).
  - **Solo HTML (sin IA)**: nuevo conversor determinista 100 % offline e instantáneo (`_motor/scripts/convertir_directo.py`) que transforma el PDF a HTML único autocontenido en su **idioma original** con figuras recortadas en su posición, tablas, listas, encabezados, portada, índice, buscador offline y los 12 temas — sin requerir ninguna IA ni consumir cuota.
  - **Maquetar IA (sin traducir)**: conserva el texto en el idioma original del PDF sin traducir, aprovechando la IA para reconstruir tablas complejas, marcar puntos clave y añadir actualización de guías clínicas.
  - Caché de reanudación aislada por modo (`es`, `direct`, `fmt`) para evitar mezclar resultados al cambiar de modo sobre el mismo PDF.
- **Interfaz bilingüe (Español / English)**:
  - Nuevo módulo `i18n.rs` con traducción completa de toda la interfaz (barra superior, selector de modo, portada, 12 temas, motor de IA, opciones, ventana de progreso, ventana «Acerca de», diálogos nativos y título de ventana).
  - Selector rápido `ES | EN` en la barra superior con preferencia persistida en `config.json`.

## v1.5.0 — 2026-12-26
- **4 nuevos temas editoriales (12 temas en total)**:
  - **New York Times (`nyt`)**: estética de prensa clásica con papel blanco/crema, filetes tipográficos en tinta negra `#121212` y azul editorial `#326891`.
  - **Estilo ESC (`esc`)**: paleta oficial European Society of Cardiology (azul marino `#003366`, azul celeste `#0077c8` y acento dorado).
  - **Estilo AHA (`aha`)**: paleta oficial American Heart Association (rojo cardiovascular `#c10e21` y sidebar carbón cálido).
  - **Estilo HRS (`hrs`)**: paleta oficial Heart Rhythm Society (azul petróleo `#0b3959` y turquesa electrofisiología `#00838f`).
  - Grilla visual 4×3 actualizada en la GUI y menú desplegable de 12 temas en el HTML final.
- **Ventana «Acerca de»**: información de versión y autoría (**Avalos Lucas Serafín** · `avaloslucas@gmail.com`) con botones para copiar o escribir al correo.
- **Instalación y actualizaciones con `appimage-setup` desde GitHub**:
  - Script `traductor-gui/scripts/appimage-setup` (también embebido en `usr/bin/appimage-setup` dentro de la `.AppImage`) con soporte `--install`, `--install-github <usuario/repo>`, `--update <usuario/repo>`, `--list` y `--uninstall`, verificación SHA-256 y limpieza de versiones `.AppImage` anteriores en `~/AppImages/`.
  - Nuevo módulo `updater.rs` integrado en **Acerca de**: permite instalar la `.AppImage` actual en el menú del sistema, comprobar el último release en GitHub Releases y descargar/actualizar en 1 clic.

## v1.4.0 — 2026-12-26
- **Rediseño minimalista UI/UX (`ui_kit.rs` + `main.rs`)**:
  - Nueva estética limpia estilo macOS/Linear (superficies elevadas, menos texto, cero bloat, sin perder ninguna función).
  - Dropzone interactiva para PDF, control segmentado para portada (`Imagen | Editorial | Ninguna`), grilla compacta 4×2 de mini-previsualizaciones para los 8 temas (descripciones en tooltip), tira de estado de IA de 1 línea y secciones colapsables con resumen en vivo (*Metadatos editoriales* y *Avanzado*).
  - Eliminación del cuadro de registro vacío en pantalla principal (el log virtualizado con botón *Copiar* vive en la ventana de progreso).
  - Indicadores vectoriales dibujados con `egui::Painter` (puntos de estado, checkmarks, barras delgadas) reemplazando `[OK]`/`[X]`.
- **Correcciones de bugs (auditoría QA)**:
  - **Cancelación inmediata y cero procesos huérfanos**: `CancelSignal` (`AtomicBool` + `Notify`), `JoinSet` con aborto inmediato y `.kill_on_drop(true)` en todos los subprocesos (`agy`, `gemini`, `claude`, `codex` y scripts Python).
  - **Soporte completo para PDFs A4**: límite inferior dinámico por altura de página en `extraer_libro.py` (evita recortar el 11 % inferior en páginas A4) y mejora de orden de lectura en PDFs monocolumna.
  - **Chunking y límite de argumentos**: corrección de la fusión de colas en `dividir_fuente.py`, recorte proporcional de guías y guarda de 122 KB para `agy --print=`.
  - **Sin contaminación al reanudar**: `envolver_capitulo.py` y `ensamblar_indice.py --capitulos` empaquetan únicamente los capítulos del trabajo actual; `dividir_fuente.py` limpia chunks obsoletos; `unir_partes.py --solo-unir` propaga errores.
  - **Seguridad y persistencia**: clave de Gemini enviada en cabecera `x-goog-api-key` (nunca en URL/logs); `config.json` guardado atómicamente con permisos `0600` y al salir (`on_exit`); extensión `.html` preservada en títulos con puntos; `inspect_seq` evita sobrescribir el título al cambiar página de portada; hash FNV-1a estable para caché.
  - **Lector HTML (`app.js`, `academico.css`, `empaquetar_unico.py`)**: `localStorage` protegido con `try/catch`, restauración de subrayados multilínea corregida, tooltip de abreviaturas solo con coincidencia exacta (ya no salta en *"la"*, *"mi"*, *"va"*), composición sobre blanco de PNGs con transparencia, lightbox en la portada y variables completas en tema Sepia.

## v1.3.1 — 2026-12-26
- **Modo texto puro sin herramientas para CLIs agénticas (`agy`, `claude`, `codex`, `gemini`)**:
  - Se refuerzan los prompts de guías y traducción para prohibir la invocación de comandos de terminal, lectura/escritura de archivos o subagentes en modo headless (`--print`), evitando el error `a tool required the "command" permission that headless mode cannot prompt for`.
  - Se ejecuta cada CLI en un directorio temporal vacío y se limita la concurrencia CLI a un máximo de 2 turnos simultáneos para mayor estabilidad.
  - Si la etapa opcional de guías clínicas falla tras reintentar, registra el aviso y continúa traduciendo los capítulos sin abortar el trabajo.

## v1.3.0 — 2026-12-26
- **Corrección de Antigravity CLI (`agy`)**: se pasa el prompt adjunto en `--print=<prompt>` y `--output-format text --disable-slash-commands` antes de `--print`, resolviendo el error de argumento en modo automático y en *Probar conexión*. Fragmentación ajustada a 6.000–9.000 palabras por bloque para mayor fidelidad y compatibilidad con límites de argumentos.
- **Zoom / tamaño de texto en la interfaz**: soporte para aumentar/disminuir/restablecer el tamaño de la interfaz con **`Ctrl +`** (o `Ctrl =`), **`Ctrl -`**, **`Ctrl 0`**, **`Ctrl` + rueda del ratón** y botones rápidos **`A-` / `100%` / `A+`** en la barra superior (preferencia persistente entre sesiones).
- **Limpieza visual de glifos**: se reemplazaron iconos Unicode no soportados por la fuente predeterminada (que aparecían como cuadros `□`) por indicadores limpios y legibles.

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
