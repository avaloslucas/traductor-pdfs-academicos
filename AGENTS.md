# Reglas del Proyecto — Flujo de Traducción de PDFs Académicos

## Orden `traducir`

Cuando el usuario escriba **`traducir`** (o pida traducir el/los PDFs colocados en la carpeta `pdf/`):

1. Procesar **todos** los archivos `pdf/*.pdf` presentes, creando una carpeta aislada `libros/<slug>/` mediante `_motor/scripts/nuevo_libro.py` y moviendo cada PDF a `libros/<slug>/original/`.
2. Ejecutar el pipeline de extracción y preparación:
   - Extracción completa (portada real `portada.png`, texto en orden de lectura, referencias en idioma original y figuras renderizadas a ≥220 DPI PNG sobre fondo blanco) con `_motor/scripts/extraer_libro.py`.
   - División de capítulos largos con `_motor/scripts/dividir_fuente.py`.
3. Realizar la traducción íntegra al español académico (sin resumir ni omitir contenido), conservando:
   - Cajas de conceptos clave (`caja-indispensable` y `<mark class="indispensable">`).
   - Todas las figuras y tablas HTML verificadas contra el manifiesto del capítulo.
   - Sección opcional de actualización de guías clínicas vigentes (verificando siempre fuentes reales y vigentes, sin inventar citas).
   - Referencias bibliográficas en su idioma original.
4. Envolver y validar obligatoriamente con `_motor/scripts/unir_partes.py`, `_motor/scripts/envolver_capitulo.py` y `_motor/scripts/validar_html.py` (0 errores críticos antes de empaquetar).
5. Ensamblar el índice maestro con `_motor/scripts/ensamblar_indice.py` y empaquetar en un único HTML autocontenido dentro de `biblioteca/<Título Real del Libro>.html` usando:
   ```bash
   python _motor/scripts/empaquetar_unico.py --webp --quality 90 --hybrid \
     --src "libros/<slug>/salida_html/index.html" \
     --out "biblioteca/<Título Real del Libro>.html"
   ```
6. Utilizar el entorno Python del proyecto (con `PyMuPDF`, `Pillow` y `numpy` instalados desde `requirements.txt`, o la variable de entorno `PDF_PYTHON` si se usa un entorno externo).
